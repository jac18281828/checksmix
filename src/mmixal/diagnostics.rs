//! Error and warning message construction: parse-error formatting, the text past a statement, and statement-shape diagnostics.

use super::MMixAssembler;
use super::MMixalParser;
use super::Rule;
use super::names::{self, Opening};

/// A byte offset in the piece being walked, with the line and column of the
/// source there.
#[derive(Clone, Copy)]
pub(super) struct Mark {
    offset: usize,
    line: usize,
    column: usize,
}

impl Default for Mark {
    fn default() -> Self {
        Self {
            offset: 0,
            line: 1,
            column: 1,
        }
    }
}

impl MMixAssembler {
    /// The line and column in the source of `pair`, a node of the line being
    /// walked.
    pub(super) fn position(&self, pair: &pest::iterators::Pair<Rule>) -> (usize, usize) {
        let Mark {
            offset,
            line,
            column,
        } = self.mark;
        match pair.get_input().get(offset..pair.as_span().start()) {
            Some(between) => (line, column + between.chars().count()),
            None => self.origin.position(pair.line_col()),
        }
    }

    /// Counts later positions from `pair`, which stands at `line` and `column`
    /// of the source.
    pub(super) fn count_from(
        &mut self,
        pair: &pest::iterators::Pair<Rule>,
        (line, column): (usize, usize),
    ) {
        self.mark = Mark {
            offset: pair.as_span().start(),
            line,
            column,
        };
    }

    /// Prefix a statement's error with its own `{file}:{line}:{col}: ` when
    /// it names no location of its own. Every reachable error already names
    /// its own precise column before reaching here; only a grammar-invariant
    /// arm (unreachable from valid source) is still unlocated when a
    /// statement's dispatch returns it.
    pub(super) fn locate_fallback(&self, err: String, line: usize, col: usize) -> String {
        if err.starts_with(&format!("{}:", self.current_filename)) {
            err
        } else {
            format!("{}:{}:{}: {}", self.current_filename, line, col, err)
        }
    }

    /// Format Pest parse errors in a user-friendly way. `source` is the piece
    /// the failed parse walked: an unterminated group reports as pest
    /// expecting more operator content (`weak_op`/`strong_op`/`group_ws`),
    /// never a missing `)`, so naming it takes a look at the source line
    /// rather than at pest's own positives.
    pub(super) fn format_parse_error(
        &self,
        error: &pest::error::Error<Rule>,
        source: &str,
    ) -> String {
        use pest::error::LineColLocation;

        let (line, col) = match error.line_col {
            LineColLocation::Pos((l, c)) => (l, c),
            LineColLocation::Span((l, c), _) => (l, c),
        };

        let unterminated = matches!(
            &error.variant,
            pest::error::ErrorVariant::ParsingError { positives, .. }
                if Self::expects_more_group_content(positives)
        ) && Self::line_has_unclosed_paren(source, line);
        let (line, col) = self.origin.position((line, col));
        let filename = &self.current_filename;

        if unterminated {
            return format!(
                "{}:{}:{}: syntax error: unterminated group",
                filename, line, col
            );
        }

        let expected_msg = Self::describe_expected(&error.variant);
        format!(
            "{}:{}:{}: syntax error: expected {}",
            filename, line, col, expected_msg
        )
    }

    /// Render a pest error's `positives` (or custom message) as the
    /// user-facing "expected ..." fragment. Shared by `format_parse_error`
    /// and `format_reparse_error`, which builds the same kind of line from
    /// a sub-parse pest never attempted at the top level.
    fn describe_expected(variant: &pest::error::ErrorVariant<Rule>) -> String {
        match variant {
            pest::error::ErrorVariant::ParsingError { positives, .. } => {
                if positives.is_empty() {
                    "valid MMIX instruction or directive".to_string()
                } else {
                    // Try to make the expected rules more user-friendly
                    let friendly: Vec<String> = positives
                        .iter()
                        .map(|r| match r {
                            Rule::instruction => "instruction".to_string(),
                            Rule::directive => "directive".to_string(),
                            Rule::directive_is => "IS directive (symbol definition)".to_string(),
                            Rule::directive_loc => "LOC directive".to_string(),
                            Rule::expr => "number or expression".to_string(),
                            Rule::global_id => "label or symbol name".to_string(),
                            Rule::identifier => "label or symbol name".to_string(),
                            // A data-list item holding no string parses through
                            // the same grammar as an instruction operand; its
                            // own rule names must never leak into a diagnostic
                            // that `expr` would report identically.
                            Rule::data_term => "data_value".to_string(),
                            Rule::data_primary => "primary".to_string(),
                            Rule::data_group_primary => "group_primary".to_string(),
                            _ => format!("{:?}", r),
                        })
                        .collect();

                    if friendly.len() == 1 {
                        friendly[0].clone()
                    } else {
                        format!("one of: {}", friendly.join(", "))
                    }
                }
            }
            pest::error::ErrorVariant::CustomError { message } => message.clone(),
        }
    }

    /// The line and column in the source of byte `offset` of `source`.
    fn position_at(&self, source: &str, offset: usize) -> (usize, usize) {
        let at = pest::Position::new(source, offset)
            .map(|p| p.line_col())
            .unwrap_or((1, 1));
        self.origin.position(at)
    }

    /// Format a re-parse `error` (from testing a substring of `source` in
    /// isolation) as a diagnostic in `source`'s own coordinates.
    /// `base_offset` is where that substring began in `source`; pest's own
    /// `error` reports a position relative to the substring, not `source`.
    fn format_reparse_error(
        &self,
        error: &pest::error::Error<Rule>,
        source: &str,
        base_offset: usize,
    ) -> String {
        let (line, col) = self.position_at(source, base_offset + names::error_offset(error));
        let filename = &self.current_filename;
        let expected_msg = Self::describe_expected(&error.variant);
        format!("{filename}:{line}:{col}: syntax error: expected {expected_msg}")
    }

    /// True when pest's positives suggest it was still trying to extend an
    /// expression -- the shape an unterminated group's failure takes.
    fn expects_more_group_content(positives: &[Rule]) -> bool {
        positives
            .iter()
            .any(|r| matches!(r, Rule::weak_op | Rule::strong_op | Rule::group_ws))
    }

    /// True when `line` (1-based, in `source`) has more `(` than `)`.
    /// Used only by `format_parse_error`, where pest has already failed to
    /// parse the whole input and there is no statement span to scope to.
    fn line_has_unclosed_paren(source: &str, line: usize) -> bool {
        let Some(text) = source.lines().nth(line - 1) else {
            return false;
        };
        Self::segment_has_unclosed_paren(text)
    }

    /// True when `segment` has more `(` than `)`, skipping the contents of
    /// any string or character literal so a quoted `(` or `)` is never
    /// counted. `diagnose_unrecognized_opcode` scopes `segment` to one
    /// statement's own span, never the whole physical line, so a sibling
    /// statement's parens (on either side of a `;`) can't be blamed on this
    /// one.
    fn segment_has_unclosed_paren(segment: &str) -> bool {
        let mut depth: i32 = 0;
        let mut chars = segment.char_indices();
        while let Some((_, ch)) = chars.next() {
            if Self::skip_literal(&mut chars, ch) {
                continue;
            }
            match ch {
                '(' => depth += 1,
                ')' => depth -= 1,
                _ => {}
            }
        }
        depth > 0
    }

    /// Advances `chars` past a string or character literal `ch` opens --
    /// a `"` consumes to the next `"`, a `'` consumes exactly one character
    /// plus the closing quote -- returning whether `ch` opened one. Shared
    /// by every scan that walks a segment's raw text ignoring literal
    /// contents, so a quoted `(`, `)` or `%` is never mistaken for this
    /// release's own syntax.
    fn skip_literal(chars: &mut std::str::CharIndices, ch: char) -> bool {
        match ch {
            '"' => {
                for (_, c) in chars.by_ref() {
                    if c == '"' {
                        break;
                    }
                }
                true
            }
            '\'' => {
                chars.next(); // the character
                chars.next(); // the closing quote, if present
                true
            }
            _ => false,
        }
    }

    /// Byte offset of the first of `stops` in `segment` that sits outside a
    /// string or character literal, or `segment.len()` when there is none.
    fn first_outside_literals(segment: &str, stops: &[char]) -> usize {
        let mut chars = segment.char_indices();
        while let Some((idx, ch)) = chars.next() {
            if Self::skip_literal(&mut chars, ch) {
                continue;
            }
            if stops.contains(&ch) {
                return idx;
            }
        }
        segment.len()
    }

    /// Whether `text` opens as a symbol or a number does: with a name or an
    /// ASCII digit.
    fn opens_with_symbol(text: &str) -> bool {
        text.starts_with(|c: char| c.is_ascii_digit()) || names::opens_name(text)
    }

    /// Whether `text` opens with words: a visible letter or digit of any
    /// script, `_` or an emoji.
    pub(super) fn opens_with_words(text: &str) -> bool {
        text.starts_with(|c: char| (c.is_alphanumeric() && !names::can_hide(c)) || c == '_')
            || names::opens_name(text)
    }

    /// Whether `text` could begin an operation or an operand: a word, `:`,
    /// `$`, a quote, `(`, `@` or a `#` number, unary operators aside.
    fn could_begin_operand(text: &str) -> bool {
        let operand = text.trim_start_matches(['+', '-', '~', '&']);
        match operand.strip_prefix('#') {
            Some(digits) => digits.starts_with(|c: char| c.is_ascii_hexdigit()),
            None => {
                Self::opens_with_symbol(operand)
                    || operand.starts_with([':', '$', '"', '\'', '(', '@'])
            }
        }
    }

    /// Formats "unknown operation: {statement}" for a bare word in the OP
    /// field, or for text standing where a statement starts: `segment`, up to
    /// its comment or the next statement and trimmed of blanks, is the
    /// statement the reader wrote.
    fn unknown_operation_error(segment: &str, filename: &str, line: usize, col: usize) -> String {
        let statement = segment[..Self::first_outside_literals(segment, &['%', ';'])].trim();
        format!("{filename}:{line}:{col}: syntax error: unknown operation: {statement}")
    }

    /// Checks `pair`, the text past the last statement of a line, which starts
    /// at byte `statement` of `source`. It is a comment unless it abuts the
    /// statement or hides code behind an invisible character, or unless it
    /// stands where a statement starts, after a `;` or with no statement ahead,
    /// and opens with a name, a digit or `:`, past invisible characters too.
    pub(super) fn check_remark(
        &self,
        pair: &pest::iterators::Pair<Rule>,
        source: &str,
        statement: Option<usize>,
    ) -> Result<(), String> {
        let text = pair.as_str();
        let mut start = pair.as_span().start();
        let end = pair.as_span().end();
        if let Some(after) = text.strip_prefix(';') {
            if statement.is_none() {
                return Ok(());
            }
            start = end - after.trim_start_matches([' ', '\t', '\r']).len();
        } else if let Some(statement) = statement {
            if text.is_empty() {
                return Ok(());
            }
            if matches!(source.as_bytes()[start - 1], b' ' | b'\t') {
                return self.reject_hidden_code(pair, source, statement);
            }
            let (line, col) = self.position(pair);
            return Err(format!(
                "{}:{line}:{col}: syntax error: a remark must be separated from the \
                 statement by a blank",
                self.current_filename
            ));
        }
        self.reject_statement(source, start, &source[start..end])
    }

    /// Rejects `text`, at byte `start` of `source` where a statement starts,
    /// when it opens as a statement, past invisible characters too.
    fn reject_statement(&self, source: &str, start: usize, text: &str) -> Result<(), String> {
        match names::opening(text) {
            Opening::Statement => {
                let (line, col) = self.position_at(source, start);
                Err(Self::unknown_operation_error(
                    text,
                    &self.current_filename,
                    line,
                    col,
                ))
            }
            Opening::Hidden { at, character } => {
                Err(self.hidden_statement_error(source, start + at, character))
            }
            Opening::LostOperation { .. } | Opening::Comment => Ok(()),
        }
    }

    /// The error for the invisible `character` at byte `offset` of `source`,
    /// in front of a statement.
    fn hidden_statement_error(&self, source: &str, offset: usize, character: char) -> String {
        self.invisible_error(source, offset, character, "before the statement")
    }

    /// The error for the invisible `character` at byte `offset` of `source`,
    /// behind a statement and in front of code.
    fn hidden_code_error(&self, source: &str, offset: usize, character: char) -> String {
        self.invisible_error(source, offset, character, "hides the code after it")
    }

    fn invisible_error(&self, source: &str, offset: usize, character: char, fault: &str) -> String {
        let (line, col) = self.position_at(source, offset);
        format!(
            "{}:{line}:{col}: syntax error: invisible character U+{:04X} {fault}; \
             delete it or type a space",
            self.current_filename,
            u32::from(character)
        )
    }

    /// Rejects `remark`, the comment behind the statement that starts at byte
    /// `start` of `source`, when an invisible character in it hides code: with
    /// a blank in place of each one, the line reads more than it does or
    /// reports an error.
    pub(super) fn reject_hidden_code(
        &self,
        remark: &pest::iterators::Pair<Rule>,
        source: &str,
        start: usize,
    ) -> Result<(), String> {
        let text = remark.as_str();
        if text.starts_with(';') {
            return Ok(());
        }
        let Some((blanked, at, character)) = names::blank_invisibles(text) else {
            return Ok(());
        };
        let before = &source[start..remark.as_span().start()];
        let statement_end = before.trim_end_matches([' ', '\t', '\r']).len();
        if !self.reads_code(&format!("{before}{blanked}"), statement_end) {
            return Ok(());
        }
        let offset = remark.as_span().start() + at;
        Err(self.hidden_code_error(source, offset, character))
    }

    /// Whether `line` reads past its first statement, whose text ends at byte
    /// `end`: as an operand, an operator's operand or another statement, or as
    /// an error.
    fn reads_code(&self, line: &str, end: usize) -> bool {
        use pest::Parser;

        let Ok(mut parsed) = MMixalParser::parse(Rule::line, line) else {
            return true;
        };
        let mut pairs = parsed
            .next()
            .into_iter()
            .flat_map(pest::iterators::Pair::into_inner);
        let Some(statement) = pairs.next() else {
            return false;
        };
        let remark = match pairs.next() {
            Some(pair) if pair.as_rule() != Rule::remark => return true,
            pair => pair,
        };
        let read = Self::last_branch(statement.clone())
            .last()
            .map_or(0, |leaf| leaf.as_span().end());
        if read > end {
            return self.reads_operand(line, end, statement);
        }
        let Some(remark) = remark.filter(|remark| !remark.as_str().is_empty()) else {
            return false;
        };
        if let Some(after) = remark.as_str().strip_prefix(';') {
            return matches!(names::opening(after), Opening::Statement);
        }
        Self::statement_is_label_only(&statement)
            && !statement
                .into_inner()
                .next()
                .is_some_and(|label| Self::lone_label_takes(&label, &remark, line))
    }

    /// Whether `statement`, which reads past byte `end` of `line`, takes an
    /// operand there: any but the undefined name with words after it that
    /// opens a comment.
    fn reads_operand(
        &self,
        line: &str,
        end: usize,
        statement: pest::iterators::Pair<Rule>,
    ) -> bool {
        match Self::last_worded_name(statement) {
            Some([operator, _, name])
                if line
                    .get(end..operator.as_span().start())
                    .is_some_and(|between| between.trim().is_empty()) =>
            {
                self.is_defined(name.as_str())
            }
            _ => true,
        }
    }

    /// Checks a label with no operation against `remark`, the text past it when
    /// no `;` follows the label. That text is a comment when a blank precedes
    /// it, the line has a label field, the label names no mnemonic or directive,
    /// the text could begin neither an operation nor an operand and no
    /// invisible character in it hides code.
    pub(super) fn check_lone_label(
        &self,
        label_pair: &pest::iterators::Pair<Rule>,
        remark: Option<&pest::iterators::Pair<Rule>>,
        source: &str,
        segment_start: usize,
        indented: bool,
    ) -> Result<(), String> {
        if let Some(remark) = remark
            && !remark.as_str().is_empty()
            && !remark.as_str().starts_with(';')
        {
            if let Some(err) = self.hidden_operand_error(label_pair, remark, source) {
                return Err(err);
            }
            if let Opening::Hidden { at, character } = names::opening(remark.as_str()) {
                let offset = remark.as_span().start() + at;
                return Err(self.hidden_statement_error(source, offset, character));
            }
            if !indented && Self::lone_label_takes(label_pair, remark, source) {
                return self.reject_hidden_code(remark, source, segment_start);
            }
            return self.diagnose_unrecognized_opcode(remark, source, segment_start);
        }
        if let Some(err) = self.bare_reserved_mnemonic_error(label_pair, source, segment_start) {
            return Err(err);
        }
        if indented {
            return Err(self.indented_bare_label_error(label_pair, source, segment_start));
        }
        remark.map_or(Ok(()), |remark| {
            self.check_remark(remark, source, Some(segment_start))
        })
    }

    /// The error for an invisible character between `label_pair`, which names
    /// a mnemonic or a directive, and the operand that opens `remark`.
    fn hidden_operand_error(
        &self,
        label_pair: &pest::iterators::Pair<Rule>,
        remark: &pest::iterators::Pair<Rule>,
        source: &str,
    ) -> Option<String> {
        let text = remark.as_str();
        let (at, character) = names::first_invisible(text)?;
        if Self::names_no_keyword(label_pair)
            || !Self::could_begin_operand(names::trim_unseen(text))
        {
            return None;
        }
        let offset = remark.as_span().start() + at;
        Some(self.hidden_code_error(source, offset, character))
    }

    /// Whether the label of `label_pair` is no mnemonic and no directive.
    /// A data directive is complete without values, so its name alone
    /// parses and gives no keyword error.
    fn names_no_keyword(label_pair: &pest::iterators::Pair<Rule>) -> bool {
        use pest::Parser;

        let name = label_pair
            .clone()
            .into_inner()
            .next()
            .map_or(label_pair.as_str(), |id| id.as_str());
        name.contains(':')
            || (MMixalParser::parse(Rule::data_directive, name).is_err()
                && Self::recognized_keyword_error(name, 0, name, 0).is_none())
    }

    /// Whether the label of `label_pair` takes `remark` as its comment.
    fn lone_label_takes(
        label_pair: &pest::iterators::Pair<Rule>,
        remark: &pest::iterators::Pair<Rule>,
        source: &str,
    ) -> bool {
        matches!(
            source.as_bytes()[remark.as_span().start() - 1],
            b' ' | b'\t'
        ) && !Self::could_begin_operand(remark.as_str())
            && Self::names_no_keyword(label_pair)
    }

    /// The last operator of `statement` and the operand it takes.
    fn last_link(
        statement: pest::iterators::Pair<Rule>,
    ) -> Option<(pest::iterators::Pair<Rule>, pest::iterators::Pair<Rule>)> {
        let mut link = None;
        let mut node = statement;
        loop {
            let mut parts = node.into_inner();
            let Some(last) = parts.next_back() else {
                return link;
            };
            if let Some(before) = parts.next_back()
                && matches!(before.as_rule(), Rule::weak_op | Rule::strong_op)
            {
                link = Some((before, last.clone()));
            }
            node = last;
        }
    }

    /// The last operator of `statement`, its operand and the name that operand
    /// holds, when [`Self::worded_name`] gives one.
    pub(super) fn last_worded_name(
        statement: pest::iterators::Pair<Rule>,
    ) -> Option<[pest::iterators::Pair<Rule>; 3]> {
        let (operator, operand) = Self::last_link(statement)?;
        let name = Self::worded_name(&operator, &operand)?;
        Some([operator, operand, name])
    }

    /// `statement`, its last child, that child's last child and so on down.
    fn last_branch(
        statement: pest::iterators::Pair<Rule>,
    ) -> impl Iterator<Item = pest::iterators::Pair<Rule>> {
        std::iter::successors(Some(statement), |pair| {
            pair.clone().into_inner().next_back()
        })
    }

    /// Whether `statement` ends in an expression.
    fn ends_in_expression(statement: pest::iterators::Pair<Rule>) -> bool {
        Self::last_branch(statement)
            .any(|pair| matches!(pair.as_rule(), Rule::expr | Rule::data_expr))
    }

    /// Whether the operation of `statement` takes an operand it may omit.
    fn takes_optional_operand(statement: pest::iterators::Pair<Rule>) -> bool {
        Self::last_branch(statement).any(|pair| {
            matches!(
                pair.as_rule(),
                Rule::inst_trap
                    | Rule::inst_trip
                    | Rule::inst_pop
                    | Rule::inst_resume
                    | Rule::inst_swym
                    | Rule::inst_sync
                    | Rule::greg_directive
            )
        })
    }

    /// The operator that opens `remark` with blanks on both sides, and the text
    /// past those blanks. The end of the line or a `;` counts as the blank
    /// after the operator.
    fn spaced_operator(remark: &str) -> Option<(&str, &str)> {
        let operator = ["<<", ">>", "+", "-", "|", "^", "*", "/", "&"]
            .into_iter()
            .find(|operator| remark.starts_with(operator))?;
        let rest = &remark[operator.len()..];
        let operand = rest.trim_start_matches([' ', '\t', '\r']);
        (operand.len() < rest.len() || operand.is_empty() || operand.starts_with(';'))
            .then_some((operator, operand))
    }

    /// The warning, with its line and column, for a name the last operator of
    /// `statement` takes with words after it.
    fn name_warning(
        &self,
        statement: pest::iterators::Pair<Rule>,
    ) -> Option<(usize, usize, String)> {
        let [operator, operand, name] = Self::last_worded_name(statement)?;
        let (line, col) = self.position(&operator);
        let quoted = format!("{} {}", operator.as_str(), operand.as_str());
        let message = if self.is_defined(name.as_str()) {
            format!("`{quoted}` is read as part of the expression, not a comment")
        } else {
            format!(
                "`{quoted}` is read as a comment: `{}` is not defined",
                name.as_str()
            )
        };
        Some((line, col, message))
    }

    /// The warning, with its line and column, for a spaced operator that opens
    /// `remark` after an expression, or where the operation of `statement`
    /// could have taken an operand.
    fn operator_warning(
        &self,
        statement: pest::iterators::Pair<Rule>,
        remark: &pest::iterators::Pair<Rule>,
    ) -> Option<(usize, usize, String)> {
        let (operator, operand) = Self::spaced_operator(remark.as_str())?;
        let after_expression = Self::ends_in_expression(statement.clone());
        if !after_expression && !Self::takes_optional_operand(statement) {
            return None;
        }
        let (line, col) = self.position(remark);
        let group = operand.trim_start_matches(['+', '-', '~', '$', '&']);
        let message = if after_expression && group.starts_with('(') {
            let unary = &operand[..operand.len() - group.len()];
            format!("`{operator} {unary}(` is read as a comment: the group is not an expression")
        } else {
            format!("`{operator}` is read as a comment: no operand follows it")
        };
        Some((line, col, message))
    }

    /// Warns, at the operator, of what rule 5 settles between `statement` and
    /// `remark`, the text past it: a name an operator takes with words after
    /// it, or a spaced operator that opens the comment.
    pub(super) fn warn_about_comment(
        &mut self,
        statement: pest::iterators::Pair<Rule>,
        remark: &pest::iterators::Pair<Rule>,
    ) {
        let warning = if Self::opens_with_words(remark.as_str()) {
            self.name_warning(statement)
        } else {
            self.operator_warning(statement, remark)
        };
        if let Some((line, col, message)) = warning {
            self.warn(line, col, message);
        }
    }

    /// Warns, at the first word of a comment that stands where a statement
    /// starts, when an operation follows that word. `remark` is the text past a
    /// line's last statement, when it has one.
    pub(super) fn warn_about_lost_operation(
        &mut self,
        remark: &pest::iterators::Pair<Rule>,
        behind_statement: bool,
    ) {
        let text = remark.as_str();
        let comment = match (text.strip_prefix(';'), behind_statement) {
            (Some(after), true) => after,
            (None, false) => text,
            _ => return,
        };
        let Opening::LostOperation { at } = names::opening(comment) else {
            return;
        };
        let Some(word) = comment[at..].split(names::ends_word).next() else {
            return;
        };
        let (line, col) = self.position(remark);
        let before = text.len() - comment.len() + at;
        self.warn(
            line,
            col + text[..before].chars().count(),
            format!("`{word}` cannot be a label, so the rest of the line is a comment"),
        );
    }

    /// A bare label whose statement position holds a word naming no
    /// instruction or directive. The diagnosis of that word is one of: an
    /// unclosed group that swallowed a real instruction whole, a known
    /// mnemonic or directive missing or malformed its operand, or, failing
    /// both, the statement itself so the reader can place the fault. Naming
    /// which specific word is at fault
    /// is ambiguous in general (a valid label followed by a bad mnemonic
    /// and a bad mnemonic swallowed as a label are the same shape).
    /// `segment_start` is where the label's statement begins; the
    /// unclosed-group check and the quoted statement run from there to the
    /// next `;` or to `pair`'s own end -- never into a sibling statement's
    /// text.
    pub(super) fn diagnose_unrecognized_opcode(
        &self,
        pair: &pest::iterators::Pair<Rule>,
        source: &str,
        segment_start: usize,
    ) -> Result<(), String> {
        let text = pair.as_str();
        if text.is_empty() {
            return Ok(());
        }
        let (line, col) = self.position(pair);
        let filename = &self.current_filename;

        // An unclosed group makes every instruction alternative fail deep
        // inside its operand, so `statement` falls back to reading the
        // mnemonic as a bare label and leaves the rest for `remark` --
        // trading the real problem for a confusing one unless caught here.
        // A comment after a *successful* match never reaches this
        // function, so a stray `(` in commentary is never mistaken for an
        // unterminated group.
        let segment = &source[segment_start..pair.as_span().end()];
        let segment = &segment[..Self::first_outside_literals(segment, &[';'])];
        if Self::segment_has_unclosed_paren(segment) {
            return Err(format!(
                "{filename}:{line}:{col}: syntax error: unterminated group"
            ));
        }
        let remark_start = pair.as_span().start();
        let text = &text[..Self::first_outside_literals(text, &[';'])];
        if let Some((error, base_offset)) =
            Self::recognized_keyword_error(text, remark_start, segment, segment_start)
        {
            return Err(self.format_reparse_error(&error, source, base_offset));
        }
        Err(Self::unknown_operation_error(segment, filename, line, col))
    }

    /// Directive keyword-only rules, paired with the full directive rule
    /// that gives a meaningful "missing/malformed operand" diagnostic once
    /// the keyword itself is confirmed present. `directive_is` isn't here:
    /// it is the one directive whose own grammar folds in the preceding
    /// label, so it needs the whole segment, not `remark_text` alone.
    const DIRECTIVE_KEYWORD_RULES: [(Rule, Rule); 10] = [
        (Rule::directive_loc, Rule::loc_directive),
        (Rule::directive_greg, Rule::greg_directive),
        (Rule::directive_prefix, Rule::prefix_directive),
        (Rule::directive_byte, Rule::data_directive),
        (Rule::directive_wyde, Rule::data_directive),
        (Rule::directive_tetra, Rule::data_directive),
        (Rule::directive_octa, Rule::data_directive),
        (Rule::directive_local, Rule::local_directive),
        (Rule::directive_bspec, Rule::bspec_directive),
        (Rule::directive_espec, Rule::espec_directive),
    ];

    /// When `remark_text` opens with a recognized mnemonic or directive
    /// keyword, re-parse the construct that keyword belongs to and return
    /// its own error, plus the byte offset (into the original source) that
    /// error's position is relative to -- so a known keyword with a
    /// missing or malformed operand (`Foo IS`, `Foo GREG`, `Foo SET`)
    /// reports what pest actually expected there, never a made-up
    /// "unknown operation". Every alternative in `instruction` opens with
    /// a literal mnemonic, so a failure at position 0 there means none
    /// matched even a prefix; a failure past position 0 means a mnemonic
    /// matched and only the operand is missing or malformed. `segment`
    /// (from `segment_start`) is `remark_text`'s own statement, label
    /// included, the only span `directive_is` can be re-parsed against,
    /// since its grammar requires that label as part of the rule itself.
    fn recognized_keyword_error(
        remark_text: &str,
        remark_start: usize,
        segment: &str,
        segment_start: usize,
    ) -> Option<(pest::error::Error<Rule>, usize)> {
        use pest::Parser;

        if MMixalParser::parse(Rule::directive_is, remark_text).is_ok()
            && let Err(e) = MMixalParser::parse(Rule::directive, segment)
        {
            return Some((e, segment_start));
        }
        for (keyword, full_rule) in Self::DIRECTIVE_KEYWORD_RULES {
            if MMixalParser::parse(keyword, remark_text).is_ok()
                && let Err(e) = MMixalParser::parse(full_rule, remark_text)
            {
                return Some((e, remark_start));
            }
        }
        if let Err(e) = MMixalParser::parse(Rule::instruction, remark_text)
            && names::error_offset(&e) > 0
        {
            return Some((e, remark_start));
        }
        None
    }

    /// True when `pair` (a `Rule::statement`) is a bare label with no
    /// instruction or directive attached -- the one shape whose following text
    /// [`Self::check_lone_label`] judges.
    pub(super) fn statement_is_label_only(pair: &pest::iterators::Pair<Rule>) -> bool {
        let mut inner = pair.clone().into_inner();
        matches!(
            inner.next().map(|p| p.as_rule()),
            Some(Rule::label_def | Rule::local_label_def)
        ) && inner.next().is_none()
    }

    /// Whether the line whose `Rule::line` pair starts at byte `start` in
    /// `source` opens with a blank or a tab. `program` is not atomic, so
    /// pest already skipped the run of blanks, tabs and carriage returns
    /// `WHITESPACE` consumes ahead of the pair's own span; walking that run
    /// back from `start` to the previous newline (or the start of file)
    /// finds the line's own first byte, with no rescan of the line's text
    /// beyond its own leading run.
    pub(super) fn line_opens_indented(source: &str, start: usize) -> bool {
        let bytes = source.as_bytes();
        let mut first = start;
        while first > 0 && matches!(bytes[first - 1], b' ' | b'\t' | b'\r') {
            first -= 1;
        }
        first < bytes.len() && matches!(bytes[first], b' ' | b'\t')
    }

    /// The label-shaped pair that opens `stmt_pair`'s match, and the pair
    /// right after it if the label was not the whole match: `label_def` or
    /// `local_label_def` from `statement`'s own label alternatives, paired
    /// with the instruction or directive that followed; or the local label
    /// / global id `is_directive` reads ahead of its own `IS` keyword --
    /// the one directive whose grammar folds a label into itself -- paired
    /// with `IS`'s own keyword pair. `(None, _)` when `stmt_pair` matched
    /// via `instruction` or a directive that carries no label.
    fn statement_label_split<'i>(
        stmt_pair: &pest::iterators::Pair<'i, Rule>,
    ) -> (
        Option<pest::iterators::Pair<'i, Rule>>,
        Option<pest::iterators::Pair<'i, Rule>>,
    ) {
        let mut inner = stmt_pair.clone().into_inner();
        let Some(first) = inner.next() else {
            return (None, None);
        };
        match first.as_rule() {
            Rule::label_def | Rule::local_label_def => {
                let after = inner.next();
                (Some(first), after)
            }
            Rule::directive => {
                let Some(d) = first.into_inner().next() else {
                    return (None, None);
                };
                if d.as_rule() == Rule::is_directive {
                    let mut is_inner = d.into_inner();
                    let label = is_inner.next();
                    let after = is_inner.next();
                    (label, after)
                } else {
                    (None, None)
                }
            }
            _ => (None, None),
        }
    }

    /// The label-shaped pair that opens `stmt_pair`'s match, if any. See
    /// `statement_label_split`.
    pub(super) fn statement_label_pair<'i>(
        stmt_pair: &pest::iterators::Pair<'i, Rule>,
    ) -> Option<pest::iterators::Pair<'i, Rule>> {
        Self::statement_label_split(stmt_pair).0
    }

    /// The pair right after `stmt_pair`'s opening label, if the label was
    /// not the whole match. See `statement_label_split`.
    fn statement_after_label<'i>(
        stmt_pair: &pest::iterators::Pair<'i, Rule>,
    ) -> Option<pest::iterators::Pair<'i, Rule>> {
        Self::statement_label_split(stmt_pair).1
    }

    /// An indented line has no label field, so a statement that opened by
    /// reading one is an unknown operation even when a real instruction or
    /// directive followed it (`\tFoo SET $2,9`, `\t2H JMP 2F`, an indented
    /// `Foo IS 5`). `{col}` lands on whatever
    /// followed the label -- the instruction, the directive, or `IS`'s own
    /// keyword -- matching where the same diagnostic already lands for a
    /// bare word followed by trailing text.
    pub(super) fn indented_label_statement_error(
        &self,
        stmt_pair: &pest::iterators::Pair<Rule>,
        label_pair: &pest::iterators::Pair<Rule>,
        source: &str,
        segment_start: usize,
    ) -> String {
        let segment = &source[segment_start..stmt_pair.as_span().end()];
        let (line, col) = Self::statement_after_label(stmt_pair)
            .map(|p| self.position(&p))
            .unwrap_or_else(|| self.position(label_pair));
        Self::unknown_operation_error(segment, &self.current_filename, line, col)
    }

    /// An indented line's lone word, with no words following it, is an
    /// unknown operation rather than a silently defined label. `{col}` is the
    /// word itself, since nothing follows it to point at; `{statement}` is
    /// formed the way the opcode-field diagnosis forms it, trimmed, since
    /// `label_pair`'s own span can carry trailing blanks that a following
    /// optional token left unconsumed.
    pub(super) fn indented_bare_label_error(
        &self,
        label_pair: &pest::iterators::Pair<Rule>,
        source: &str,
        segment_start: usize,
    ) -> String {
        let segment = &source[segment_start..label_pair.as_span().end()];
        let (line, col) = self.position(label_pair);
        Self::unknown_operation_error(segment, &self.current_filename, line, col)
    }

    /// `SAVE` and `UNSAVE` are the two of the seven bare mnemonics the
    /// reference's empty-field-is-0 rule does not cover: `SAVE` takes
    /// exactly two operands, so the one implicit operand an empty field
    /// gives is not enough to assemble it, and `UNSAVE`'s one-operand form
    /// reads that implicit operand as a register, which 0 is not.
    /// Both are errors in every position a bare word can
    /// appear -- indented, column 1, or after `;` -- never a silently
    /// defined label. `None` when `label_pair`'s name is neither. `SAVE`'s
    /// diagnostic names the statement as written -- `{statement}`, formed
    /// as `indented_bare_label_error` forms it -- so a trailing colon
    /// shows; `UNSAVE`'s does not name the word at all.
    pub(super) fn bare_reserved_mnemonic_error(
        &self,
        label_pair: &pest::iterators::Pair<Rule>,
        source: &str,
        segment_start: usize,
    ) -> Option<String> {
        let name = label_pair
            .clone()
            .into_inner()
            .next()
            .map(|p| p.as_str().to_string())
            .unwrap_or_default();
        let (line, col) = self.position(label_pair);
        let filename = &self.current_filename;
        match name.as_str() {
            "SAVE" => {
                let segment = &source[segment_start..label_pair.as_span().end()];
                Some(Self::unknown_operation_error(segment, filename, line, col))
            }
            "UNSAVE" => Some(format!(
                "{filename}:{line}:{col}: pure value 0 cannot be used where a register is required"
            )),
            _ => None,
        }
    }
}
