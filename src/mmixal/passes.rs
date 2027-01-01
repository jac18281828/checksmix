//! The two-pass walk: `parse`, per-statement dispatch, and special-mode (`BSPEC`/`ESPEC`) handling.

use super::MMixAssembler;
use super::MMixalParser;
use super::Rule;
use super::SymbolType;
use super::diagnostics::Mark;
use super::instructions::MMixInstruction;
use super::preprocess::{Origin, Piece};
use super::tree::Children;
use crate::encode::encode_instruction_bytes;
use crate::mmo::SpecialBlock;
use std::sync::Arc;
use tracing::debug;

/// A name at which a directive read the start of a comment in pass 1.
struct CommentName {
    qualified: String,
    file: Arc<str>,
    line: usize,
    column: usize,
}

/// Whether binding a statement's label first rejects a location counter
/// past the end of the address space. `Skipped` has three reasons: an arm
/// that has just aligned the counter was already rejected there, at its
/// item's site; pass 1's `LOC` checks its local label inline, ahead of its
/// operand; and `GREG`'s label and local label bind a register, not an
/// address.
#[derive(Clone, Copy, PartialEq, Eq)]
enum AddrCheck {
    Required,
    Skipped,
}

impl MMixAssembler {
    /// Return every field a parse writes to the state `new` and `add_source`
    /// built, so each `parse` starts from it. The source and the predefined
    /// names are inputs and stay.
    fn reset_parse_state(&mut self) {
        self.origin = Origin::default();
        self.mark = Mark::default();
        self.current_filename = self.source.first_name();
        self.current_prefix.clear();
        self.labels.clear();
        self.symbols = self.predefined_symbols.clone();
        self.label_origins.clear();
        self.symbol_origins.clear();
        self.instructions.clear();
        self.current_addr = 0;
        self.past_end = false;
        self.next_greg = Self::FIRST_GREG;
        self.greg_inits.clear();
        self.greg_inits_seen = 0;
        self.debug_info.clear();
        self.local_labels = Default::default();
        self.local_occurrence = [0; 10];
        self.local_pending_digit = None;
        self.local_declarations.clear();
        self.in_special_mode = false;
        self.bspec_open_site = None;
        self.special_blocks.clear();
        self.predefined_used_at.clear();
        self.warnings.clear();
    }

    /// Assembles every source added so far.
    ///
    /// # Errors
    ///
    /// The first error, as `file:line:col: message`. A carriage return within
    /// a line, in a statement, a comment or a string, is reported before any
    /// other.
    pub fn parse(&mut self) -> Result<(), String> {
        self.reset_parse_state();
        if let Some(error) = self.source.stray_return() {
            return Err(error.to_string());
        }

        debug!("Starting MMIXAL parsing (two-pass)");
        match self.parse_two_pass() {
            Ok(_) => {
                debug!(
                    instruction_count = self.instructions.len(),
                    label_count = self.labels.len(),
                    symbol_count = self.symbols.len(),
                    "Parsing completed successfully"
                );
                Ok(())
            }
            Err(e) => Err(e),
        }
    }

    /// Two-pass assembler:
    /// Pass 1: Collect all labels and their addresses, process IS directives
    /// Pass 2: Generate instructions with resolved label references
    ///
    /// Each pass walks every source line in command-line order, threading
    /// `current_addr`, `current_prefix`, and the symbol tables across files so
    /// the result matches assembling the concatenation of the inputs. The
    /// PREFIX state starts clear in each pass.
    fn parse_two_pass(&mut self) -> Result<(), String> {
        debug!("Pass 1: Collecting labels and symbols");

        let mut comment_names = Vec::new();
        self.walk_lines(|assembler, line_pair, source| {
            assembler.first_pass_line(line_pair, source, &mut comment_names)
        })?;

        self.reject_later_names(&comment_names)?;

        if let Some((file, line, col)) = &self.bspec_open_site {
            return Err(format!(
                "{file}:{line}:{col}: syntax error: BSPEC has no matching ESPEC before end of input"
            ));
        }

        // LOCAL's threshold is fixed only once every GREG has allocated:
        // one above the lowest register GREG handed out, `$31` at the
        // lowest -- $0..$31 are local on every MMIX regardless of GREG
        // activity.
        let threshold = (self.next_greg as u16).saturating_add(1).max(32);
        for (reg, file, line, col) in &self.local_declarations {
            if u16::from(*reg) >= threshold {
                return Err(format!(
                    "{file}:{line}:{col}: LOCAL ${reg} is not below the global threshold ${threshold}"
                ));
            }
        }

        debug!(
            "Pass 1 complete: {} labels, {} symbols",
            self.labels.len(),
            self.symbols.len()
        );

        let saved_addr = self.current_addr;
        let saved_past_end = self.past_end;
        self.current_addr = 0;
        self.past_end = false;
        self.current_prefix.clear();
        self.local_occurrence = [0; 10];
        self.in_special_mode = false;
        self.special_blocks.clear();
        self.greg_inits_seen = 0;

        debug!("Pass 2: Generating instructions");

        self.walk_lines(|assembler, line_pair, _| assembler.second_pass_line(line_pair))?;

        self.current_addr = saved_addr;
        self.past_end = saved_past_end;
        Ok(())
    }

    /// Parses the source a piece at a time and hands each line, with the
    /// text of its piece, to `visit`. Each parse tree drops before the next
    /// piece is parsed.
    fn walk_lines(
        &mut self,
        mut visit: impl FnMut(&mut Self, pest::iterators::Pair<Rule>, &str) -> Result<(), String>,
    ) -> Result<(), String> {
        use pest::Parser;
        use pest::error::LineColLocation;

        let source = Arc::clone(&self.source);
        let mut pieces = source.pieces(self.piece_size);
        let mut piece = Piece::default();
        while pieces.read_into(&mut piece) {
            let pairs = MMixalParser::parse(Rule::program, piece.text()).map_err(|e| {
                let (line, _) = match e.line_col {
                    LineColLocation::Pos(at) | LineColLocation::Span(at, _) => at,
                };
                self.enter(&piece, line);
                self.format_parse_error(&e, piece.text())
            })?;
            for pair in pairs {
                if pair.as_rule() == Rule::program {
                    for line_pair in pair.into_inner() {
                        if line_pair.as_rule() == Rule::line {
                            let at = line_pair.line_col();
                            self.enter(&piece, at.0);
                            self.count_from(&line_pair, self.origin.position(at));
                            visit(self, line_pair, piece.text())?;
                        }
                    }
                }
            }
        }
        Ok(())
    }

    /// Makes `line` of `piece` the line being walked.
    fn enter(&mut self, piece: &Piece, line: usize) {
        let Some(origin) = piece.origin(line) else {
            return;
        };
        if !Arc::ptr_eq(&self.current_filename, origin.file()) {
            self.current_filename = Arc::clone(origin.file());
        }
        self.origin = origin.clone();
    }

    /// Pass 1's per-line walk. A statement that is a bare label hands the text
    /// after it to the lone-label check, and any other statement to the remark
    /// check. The rule that an indented line has no label field applies only to
    /// a line's own first statement -- a statement after `;` keeps reading a
    /// label, wherever the physical line started.
    fn first_pass_line(
        &mut self,
        line_pair: pest::iterators::Pair<Rule>,
        source: &str,
        comment_names: &mut Vec<CommentName>,
    ) -> Result<(), String> {
        let line_indented = Self::line_opens_indented(source, line_pair.as_span().start());
        let mut last_start = None;
        let mut pairs = line_pair.into_inner().peekable();

        while let Some(stmt_pair) = pairs.next() {
            if stmt_pair.as_rule() != Rule::statement {
                self.check_remark(&stmt_pair, source, last_start)?;
                continue;
            }
            let segment_start = stmt_pair.as_span().start();
            let indented = last_start.replace(segment_start).is_none() && line_indented;
            let (line, col) = self.position(&stmt_pair);
            self.count_from(&stmt_pair, (line, col));
            if indented
                && let Some(label_pair) = Self::statement_label_pair(&stmt_pair)
                && stmt_pair.as_span().end() > label_pair.as_span().end()
            {
                return Err(self.indented_label_statement_error(
                    &stmt_pair,
                    &label_pair,
                    source,
                    segment_start,
                ));
            }
            if pairs
                .peek()
                .is_some_and(|next| next.as_rule() == Rule::remark)
            {
                comment_names.extend(self.directive_comment_name(&stmt_pair));
            }
            let bare_label = Self::statement_is_label_only(&stmt_pair)
                .then(|| stmt_pair.clone().into_inner().next())
                .flatten();
            self.first_pass_statement(stmt_pair)
                .map_err(|e| self.locate_fallback(e, line, col))?;
            if let Some(label_pair) = bare_label {
                let remark = pairs.next_if(|next| next.as_rule() == Rule::remark);
                self.check_lone_label(
                    &label_pair,
                    remark.as_ref(),
                    source,
                    segment_start,
                    indented,
                )?;
            }
        }
        Ok(())
    }

    /// Pass 2's per-line walk: assembles each statement, rejects a comment
    /// that hides code now that every name is defined, and warns of what rule
    /// 5 settles between the last statement and the text past it, and of an
    /// operation lost in a comment.
    fn second_pass_line(&mut self, line_pair: pest::iterators::Pair<Rule>) -> Result<(), String> {
        let mut last_statement = None;
        for pair in line_pair.into_inner() {
            match pair.as_rule() {
                Rule::statement => {
                    let (line, col) = self.position(&pair);
                    self.count_from(&pair, (line, col));
                    last_statement = Some(pair.clone());
                    self.second_pass_statement(pair)
                        .map_err(|e| self.locate_fallback(e, line, col))?;
                }
                Rule::remark => {
                    let statement = last_statement.take();
                    self.warn_about_lost_operation(&pair, statement.is_some());
                    if let Some(statement) = statement {
                        self.reject_hidden_code(
                            &pair,
                            pair.get_input(),
                            statement.as_span().start(),
                        )?;
                        self.warn_about_comment(statement, &pair);
                    }
                }
                _ => {}
            }
        }
        Ok(())
    }

    /// Rejects a name of `comment_names` that a later line defines: the
    /// directive that read it needed its value in pass 1.
    fn reject_later_names(&self, comment_names: &[CommentName]) -> Result<(), String> {
        for CommentName {
            qualified,
            file,
            line,
            column,
        } in comment_names
        {
            if self.labels.contains_key(qualified) || self.symbols.contains_key(qualified) {
                return Err(format!(
                    "{file}:{line}:{column}: Undefined symbol: {qualified}"
                ));
            }
        }
        Ok(())
    }

    /// The name at which a comment opens in the operand of `statement`, when it
    /// is a directive that takes that operand's value in pass 1.
    fn directive_comment_name(
        &self,
        statement: &pest::iterators::Pair<Rule>,
    ) -> Option<CommentName> {
        let directive = statement.clone().into_inner().next_back()?;
        if directive.as_rule() != Rule::directive
            || !matches!(
                directive.into_inner().next()?.as_rule(),
                Rule::is_directive
                    | Rule::greg_directive
                    | Rule::loc_directive
                    | Rule::local_directive
                    | Rule::bspec_directive
            )
        {
            return None;
        }
        let [_, _, name] = Self::last_worded_name(statement.clone())?;
        if self.is_defined(name.as_str()) {
            return None;
        }
        let (line, column) = self.position(&name);
        Some(CommentName {
            qualified: self.qualify_name(name.as_str()),
            file: Arc::clone(&self.current_filename),
            line,
            column,
        })
    }

    /// First pass: collect labels and process IS/PREFIX directives.
    /// Redefinition errors are reported here; the second pass overwrites
    /// silently because every label collected here will be re-encountered
    /// at the same address.
    fn first_pass_statement(&mut self, pair: pest::iterators::Pair<Rule>) -> Result<(), String> {
        let mut pending_label: Option<(String, usize, usize)> = None;
        let mut pending_local: Option<(u8, usize, usize)> = None;

        for inner_pair in pair.into_inner() {
            match inner_pair.as_rule() {
                Rule::label_def => {
                    let (line, col) = self.position(&inner_pair);
                    let ident = Children::of(inner_pair).required()?;
                    pending_label = Some((ident.as_str().to_string(), line, col));
                }
                Rule::local_label_def => {
                    let (line, col) = self.position(&inner_pair);
                    let digit = Self::local_digit(inner_pair.as_str());
                    pending_local = Some((digit, line, col));
                    self.local_pending_digit = Some(digit);
                }
                Rule::instruction => {
                    if self.in_special_mode {
                        return Err(self.special_mode_content_error(&inner_pair, "an instruction"));
                    }
                    let item = self.position(&inner_pair);
                    Self::require_addr(
                        self.align_current_addr(Self::INSTRUCTION_ALIGNMENT),
                        &self.current_filename,
                        Self::leftmost_site(&pending_label, &pending_local, item),
                    )?;
                    self.scan_uses_for_redefinition(&inner_pair);
                    let inst = self.peek_instruction_type(inner_pair)?;
                    let size = Self::instruction_size(&inst);
                    let here = SymbolType::Constant(self.current_addr);
                    self.bind_pending_label(&mut pending_label, here, AddrCheck::Skipped)?;
                    self.bind_pending_local(&mut pending_local, here, AddrCheck::Skipped)?;
                    Self::require_addr(self.place_item(size), &self.current_filename, item)?;
                }
                Rule::directive => {
                    let directive_pair = Children::of(inner_pair).required()?;
                    match directive_pair.as_rule() {
                        Rule::data_directive => {
                            if self.in_special_mode {
                                self.scan_uses_for_redefinition(&directive_pair);
                                let here = SymbolType::Constant(self.current_addr);
                                self.bind_pending_label(
                                    &mut pending_label,
                                    here,
                                    AddrCheck::Required,
                                )?;
                                self.bind_pending_local(
                                    &mut pending_local,
                                    here,
                                    AddrCheck::Required,
                                )?;
                            } else {
                                let item = self.position(&directive_pair);
                                self.scan_uses_for_redefinition(&directive_pair);
                                let alignment = Self::data_directive_alignment(&directive_pair)?;
                                Self::require_addr(
                                    self.align_current_addr(alignment),
                                    &self.current_filename,
                                    Self::leftmost_site(&pending_label, &pending_local, item),
                                )?;
                                let size = self.data_directive_size(directive_pair.clone())?;
                                let here = SymbolType::Constant(self.current_addr);
                                self.bind_pending_label(
                                    &mut pending_label,
                                    here,
                                    AddrCheck::Skipped,
                                )?;
                                self.bind_pending_local(
                                    &mut pending_local,
                                    here,
                                    AddrCheck::Skipped,
                                )?;
                                Self::require_addr(
                                    self.place_item(size),
                                    &self.current_filename,
                                    item,
                                )?;
                            }
                        }
                        Rule::loc_directive => {
                            if self.in_special_mode {
                                return Err(self.special_mode_content_error(&directive_pair, "LOC"));
                            }
                            // A label on a LOC line names the location the
                            // counter held before LOC moves it, per the
                            // MMIXAL reference's `X LOC @+500`. Both past-end
                            // checks run before the operand is evaluated, so
                            // an operand that itself needs the address (`@`)
                            // never outranks this line's own label or local
                            // label for which site gets reported. The local
                            // label's own value is still recorded after the
                            // operand, so a same-digit reference in it never
                            // resolves to itself.
                            let addr_before = self.current_addr;
                            self.bind_pending_label(
                                &mut pending_label,
                                SymbolType::Constant(addr_before),
                                AddrCheck::Required,
                            )?;
                            if let Some(&(_, line, col)) = pending_local.as_ref() {
                                self.require_valid((line, col))?;
                            }
                            self.scan_uses_for_redefinition(&directive_pair);
                            self.parse_loc_directive(directive_pair)?;
                            self.bind_pending_local(
                                &mut pending_local,
                                SymbolType::Constant(addr_before),
                                AddrCheck::Skipped,
                            )?;
                        }
                        Rule::greg_directive => {
                            // GREG allocates a global register; an attached
                            // label aliases the register, not an address.
                            // The reference starts the threshold at $255 and
                            // refuses a GREG once it reaches $32, so $32
                            // through $254 (223 registers) are the whole
                            // supply.
                            let allocated_reg = if self.next_greg < 32 {
                                let (line, col) = self.position(&directive_pair);
                                return Err(format!(
                                    "{}:{}:{}: GREG has no global register left: \
                                     $32 through $254 are all allocated",
                                    self.current_filename, line, col
                                ));
                            } else {
                                let reg = self.next_greg;
                                self.next_greg -= 1;
                                reg
                            };

                            // A GREG with no operand -- the empty field is
                            // 0 -- holds a global register at 0, per the
                            // reference's own reading of an empty operand
                            // field.
                            let mut greg_parts = directive_pair.clone().into_inner();
                            let _directive = greg_parts.next();
                            let value = match greg_parts.next() {
                                Some(operand) => {
                                    self.scan_uses_for_redefinition(&operand);
                                    self.parse_number(operand)?
                                }
                                None => 0,
                            };
                            self.greg_inits.push((allocated_reg, value));

                            let register = SymbolType::Register(allocated_reg);
                            self.bind_pending_label(
                                &mut pending_label,
                                register,
                                AddrCheck::Skipped,
                            )?;
                            self.bind_pending_local(
                                &mut pending_local,
                                register,
                                AddrCheck::Skipped,
                            )?;
                        }
                        Rule::is_directive => {
                            self.parse_is_directive(directive_pair, true)?;
                            // IS directive doesn't advance current_addr.
                        }
                        Rule::prefix_directive => {
                            self.parse_prefix_directive(directive_pair)?;
                        }
                        Rule::local_directive => {
                            Self::require_blank_label(
                                &self.current_filename,
                                "LOCAL",
                                Self::pending_label_loc(&pending_label, &pending_local),
                            )?;
                            self.handle_local_directive(directive_pair)?;
                        }
                        Rule::bspec_directive => {
                            Self::require_blank_label(
                                &self.current_filename,
                                "BSPEC",
                                Self::pending_label_loc(&pending_label, &pending_local),
                            )?;
                            self.open_special_mode(directive_pair)?;
                        }
                        Rule::espec_directive => {
                            Self::require_blank_label(
                                &self.current_filename,
                                "ESPEC",
                                Self::pending_label_loc(&pending_label, &pending_local),
                            )?;
                            self.close_special_mode(&directive_pair)?;
                        }
                        _ => {}
                    }
                }
                _ => {}
            }
        }

        // Standalone labels (no instruction or directive on the line)
        let here = SymbolType::Constant(self.current_addr);
        self.bind_pending_label(&mut pending_label, here, AddrCheck::Required)?;
        self.bind_pending_local(&mut pending_local, here, AddrCheck::Required)?;
        self.local_pending_digit = None;

        Ok(())
    }

    /// Binds the statement's label, if any, in pass 1: an address names a
    /// label and a register names a symbol, the same value the statement's
    /// local label takes.
    fn bind_pending_label(
        &mut self,
        pending: &mut Option<(String, usize, usize)>,
        value: SymbolType,
        check: AddrCheck,
    ) -> Result<(), String> {
        let Some((raw, line, col)) = pending.take() else {
            return Ok(());
        };
        if check == AddrCheck::Required {
            self.require_valid((line, col))?;
        }
        match value {
            SymbolType::Constant(addr) => self.define_label(&raw, addr, line, col),
            SymbolType::Register(_) => self.define_symbol(&raw, value, line, col),
        }
    }

    /// Records the statement's local label, if any, in pass 1.
    fn bind_pending_local(
        &mut self,
        pending: &mut Option<(u8, usize, usize)>,
        value: SymbolType,
        check: AddrCheck,
    ) -> Result<(), String> {
        let Some((digit, line, col)) = pending.take() else {
            return Ok(());
        };
        if check == AddrCheck::Required {
            self.require_valid((line, col))?;
        }
        self.record_local_label(digit, value, true);
        Ok(())
    }

    /// The leftmost site to report if `item` turns out past the end: a
    /// statement has at most one of `pending_label`/`pending_local`, and
    /// either one's own site sits ahead of `item`'s.
    fn leftmost_site(
        pending_label: &Option<(String, usize, usize)>,
        pending_local: &Option<(u8, usize, usize)>,
        item: (usize, usize),
    ) -> (usize, usize) {
        pending_label
            .as_ref()
            .map(|&(_, l, c)| (l, c))
            .or_else(|| pending_local.as_ref().map(|&(_, l, c)| (l, c)))
            .unwrap_or(item)
    }

    /// Diagnostic for an instruction or `LOC` found between `BSPEC` and
    /// `ESPEC`: only `IS`, `PREFIX`, `GREG`, `LOCAL` and the four data
    /// directives are legal there.
    fn special_mode_content_error(&self, pair: &pest::iterators::Pair<Rule>, what: &str) -> String {
        let (line, col) = self.position(pair);
        let filename = &self.current_filename;
        format!("{filename}:{line}:{col}: syntax error: {what} is not allowed inside BSPEC/ESPEC")
    }

    /// The line and column of whichever of a statement's label fields is
    /// pending, if any -- `pending_label` when both are somehow set, since
    /// grammar admits at most one.
    fn pending_label_loc(
        pending_label: &Option<(String, usize, usize)>,
        pending_local: &Option<(u8, usize, usize)>,
    ) -> Option<(usize, usize)> {
        pending_label
            .as_ref()
            .map(|&(_, line, col)| (line, col))
            .or_else(|| pending_local.as_ref().map(|&(_, line, col)| (line, col)))
    }

    /// `LOCAL`, `BSPEC` and `ESPEC` take no label field.
    fn require_blank_label(
        filename: &str,
        keyword: &str,
        pending_label_loc: Option<(usize, usize)>,
    ) -> Result<(), String> {
        if let Some((line, col)) = pending_label_loc {
            return Err(format!(
                "{filename}:{line}:{col}: syntax error: {keyword} takes no label"
            ));
        }
        Ok(())
    }

    /// `LOCAL expr`: `expr` must resolve to a register, checked at the
    /// close of assembly against the global threshold `next_greg` derives.
    fn handle_local_directive(&mut self, pair: pest::iterators::Pair<Rule>) -> Result<(), String> {
        let mut parts = Children::of(pair);
        let _keyword = parts.next();
        let operand = parts.required()?;
        let (line, col) = self.position(&operand);
        self.scan_uses_for_redefinition(&operand);
        let reg = self.parse_register(operand)?;
        self.local_declarations
            .push((reg, Arc::clone(&self.current_filename), line, col));
        Ok(())
    }

    /// `BSPEC expr`: opens special mode. `BSPEC` does not nest, and its
    /// operand must fit in two bytes.
    fn open_special_mode(&mut self, pair: pest::iterators::Pair<Rule>) -> Result<(), String> {
        let (line, col) = self.position(&pair);
        if self.in_special_mode {
            return Err(format!(
                "{}:{}:{}: syntax error: BSPEC does not nest",
                self.current_filename, line, col
            ));
        }
        let mut parts = Children::of(pair);
        let _keyword = parts.next();
        let operand = parts.required()?;
        let (op_line, op_col) = self.position(&operand);
        self.scan_uses_for_redefinition(&operand);
        let value = self.parse_number(operand)?;
        if value > 0xFFFF {
            return Err(format!(
                "{}:{}:{}: syntax error: BSPEC operand {} does not fit in two bytes",
                self.current_filename, op_line, op_col, value
            ));
        }
        self.in_special_mode = true;
        self.bspec_open_site = Some((Arc::clone(&self.current_filename), line, col));
        Ok(())
    }

    /// `ESPEC`: closes special mode; an `ESPEC` with no open `BSPEC` is an
    /// error.
    fn close_special_mode(&mut self, pair: &pest::iterators::Pair<Rule>) -> Result<(), String> {
        let (line, col) = self.position(pair);
        if !self.in_special_mode {
            return Err(format!(
                "{}:{}:{}: syntax error: ESPEC has no matching BSPEC",
                self.current_filename, line, col
            ));
        }
        self.in_special_mode = false;
        self.bspec_open_site = None;
        Ok(())
    }

    /// Pass 2's `BSPEC`: starts the block that collects the data until its
    /// `ESPEC`, recording the location counter's address unless it has
    /// passed the end of memory.
    fn begin_special_block(&mut self, pair: pest::iterators::Pair<Rule>) -> Result<(), String> {
        let mut parts = Children::of(pair);
        let _keyword = parts.next();
        let record_type = self.parse_number(parts.required()?)?;
        self.special_blocks.push(SpecialBlock::new(
            record_type as u16,
            (!self.past_end).then_some(self.current_addr),
        ));
        self.in_special_mode = true;
        Ok(())
    }

    /// Appends the bytes `instructions` assemble to the open special block.
    fn append_special_data(&mut self, instructions: &[MMixInstruction]) {
        let Some(block) = self.special_blocks.last_mut() else {
            return;
        };
        for instruction in instructions {
            block.append(&encode_instruction_bytes(instruction));
        }
    }

    /// Second pass: generate actual instructions with resolved labels.
    /// Labels and IS-bound symbols are re-inserted (overwriting the pass-1
    /// values with the same value) without redefinition checking, since
    /// PREFIX state is replayed identically and produces the same names.
    pub(super) fn second_pass_statement(
        &mut self,
        pair: pest::iterators::Pair<Rule>,
    ) -> Result<(), String> {
        // Captured before `into_inner()` consumes `pair`.
        let (line, _) = self.position(&pair);
        let mut label_name: Option<(String, usize, usize)> = None;
        let mut pending_local: Option<u8> = None;
        let mut inst: Option<(MMixInstruction, (usize, usize))> = None;

        for inner_pair in pair.into_inner() {
            match inner_pair.as_rule() {
                Rule::label_def => {
                    let ident = Children::of(inner_pair).required()?;
                    let (line, col) = self.position(&ident);
                    label_name = Some((ident.as_str().to_string(), line, col));
                }
                Rule::local_label_def => {
                    let digit = Self::local_digit(inner_pair.as_str());
                    pending_local = Some(digit);
                    self.local_pending_digit = Some(digit);
                }
                Rule::instruction => {
                    let item = self.position(&inner_pair);
                    Self::require_addr(
                        self.align_current_addr(Self::INSTRUCTION_ALIGNMENT),
                        &self.current_filename,
                        item,
                    )?;
                    self.restore_pending_label(&mut label_name, AddrCheck::Skipped)?;
                    // Evaluated before this line's own local label (if any)
                    // is recorded, so a same-digit reference in an operand
                    // never resolves to itself.
                    inst = Some((self.parse_instruction(inner_pair)?, item));
                    self.restore_pending_local(&mut pending_local);
                }
                Rule::directive => {
                    let directive_pair = Children::of(inner_pair).required()?;
                    match directive_pair.as_rule() {
                        Rule::data_directive => {
                            if self.in_special_mode {
                                self.restore_pending_label(&mut label_name, AddrCheck::Required)?;
                                let instructions = self.parse_data_directive(directive_pair)?;
                                self.append_special_data(&instructions);
                                self.restore_pending_local(&mut pending_local);
                            } else {
                                let item = self.position(&directive_pair);
                                let alignment = Self::data_directive_alignment(&directive_pair)?;
                                Self::require_addr(
                                    self.align_current_addr(alignment),
                                    &self.current_filename,
                                    item,
                                )?;
                                self.restore_pending_label(&mut label_name, AddrCheck::Skipped)?;
                                let instructions = self.parse_data_directive(directive_pair)?;
                                self.restore_pending_local(&mut pending_local);
                                for instruction in instructions {
                                    let size = Self::instruction_size(&instruction);
                                    self.record_debug_info(self.current_addr, line, size);
                                    self.instructions.push((self.current_addr, instruction));
                                    Self::require_addr(
                                        self.place_item(size),
                                        &self.current_filename,
                                        item,
                                    )?;
                                }
                            }
                        }
                        Rule::loc_directive => {
                            // Mirrors first pass: the label names the
                            // location before LOC moves the counter, and
                            // the operand is evaluated before this line's
                            // own local label is recorded.
                            self.restore_pending_label(&mut label_name, AddrCheck::Required)?;
                            self.parse_loc_directive(directive_pair)?;
                            self.restore_pending_local(&mut pending_local);
                        }
                        Rule::greg_directive => {
                            // GREG was already processed in first pass. The
                            // two-operand memory form's base-address search
                            // bounds itself to the GREGs seen by this point
                            // in source order, so pass 2 replays the count.
                            self.greg_inits_seen += 1;
                            if let Some((raw, _, _)) = label_name.take() {
                                let qualified = self.qualify_name(&raw);
                                if !self.symbols.contains_key(&qualified) {
                                    return Err(format!(
                                        "Internal error: GREG label '{}' not found in symbols from first pass",
                                        qualified
                                    ));
                                }
                            }
                            self.restore_pending_local(&mut pending_local);
                        }
                        Rule::is_directive => {
                            self.parse_is_directive(directive_pair, false)?;
                        }
                        Rule::prefix_directive => {
                            self.parse_prefix_directive(directive_pair)?;
                        }
                        Rule::local_directive => {}
                        Rule::bspec_directive => {
                            self.begin_special_block(directive_pair)?;
                        }
                        Rule::espec_directive => {
                            self.in_special_mode = false;
                        }
                        _ => {}
                    }
                }
                _ => {}
            }
        }

        if let Some((instruction, item)) = inst {
            let size = Self::instruction_size(&instruction);
            debug!(inst = ?instruction, addr = format!("0x{:X}", self.current_addr), size, "Added instruction");
            self.record_debug_info(self.current_addr, line, size);
            self.instructions.push((self.current_addr, instruction));
            Self::require_addr(self.place_item(size), &self.current_filename, item)?;
        }

        // Standalone labels (no instruction or directive on the line)
        self.restore_pending_label(&mut label_name, AddrCheck::Required)?;
        self.restore_pending_local(&mut pending_local);
        self.local_pending_digit = None;

        Ok(())
    }

    /// Re-inserts the statement's label, if any, at the current address in
    /// pass 2, without redefinition checking.
    fn restore_pending_label(
        &mut self,
        pending: &mut Option<(String, usize, usize)>,
        check: AddrCheck,
    ) -> Result<(), String> {
        let Some((raw, line, col)) = pending.take() else {
            return Ok(());
        };
        if check == AddrCheck::Required {
            self.require_valid((line, col))?;
        }
        let qualified = self.qualify_name(&raw);
        self.labels.insert(qualified, self.current_addr);
        Ok(())
    }

    /// Advances the digit's occurrence for the statement's local label, if
    /// any; pass 1 already recorded its value.
    fn restore_pending_local(&mut self, pending: &mut Option<u8>) {
        if let Some(digit) = pending.take() {
            self.record_local_label(digit, SymbolType::Constant(0), false);
        }
    }
}
