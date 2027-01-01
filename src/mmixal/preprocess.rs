//! The [`Preprocessor`] every front end reads source through: `INCLUDE`
//! expansion, line directives and dropped lines.

use super::names::{self, Opening};
use crate::source_file::stray_carriage_return;
use std::io::{self, Write};
use std::ops::Range;
use std::path::{Component, Path, PathBuf};
use std::sync::Arc;

/// The U+FEFF a UTF-8 file may open with.
const BYTE_ORDER_MARK: char = '\u{FEFF}';

/// The most blank lines [`Preprocessor::write_to`] prints as empty lines; a
/// longer stretch prints a line directive.
const MAX_EMPTY_LINES: usize = 7;

/// The largest line or column a line directive holds.
const MAX_DIRECTIVE_NUMBER: usize = 999_999_999;

const MAX_INCLUDE_DEPTH: usize = 200;

/// MMIXAL source as the assembler reads it: the lines it parses, in assembly
/// order, each with the file, line and column it came from.
///
/// It drops blank lines, expanded `INCLUDE` lines, line directives and
/// whole-line comments, save those the assembler warns of or rejects. A line
/// directive, `# 13 "foo.mms"` or `# 13:5 "foo.mms"`, gives the line after it
/// that file, line and column. [`Preprocessor::write_to`] prints the lines with
/// the directives that keep their positions, so the printed text assembles as
/// the original files do.
///
/// ```
/// use checksmix::{MMixAssembler, Preprocessor};
///
/// let mut source = Preprocessor::new();
/// source.add_source("% header\nMain HALT\n", "a.mms");
///
/// let mut printed = Vec::new();
/// source.write_to(&mut printed).unwrap();
/// assert_eq!(printed, b"# 2 \"a.mms\"\nMain HALT\n");
///
/// let mut assembler = MMixAssembler::from_preprocessor(source);
/// assembler.parse().unwrap();
/// ```
#[derive(Clone, Debug, Default)]
pub struct Preprocessor {
    files: Vec<SourceFile>,
    runs: Vec<Run>,
    sources: Vec<Source>,
    stray_return: Option<String>,
}

/// A file the preprocessor read, under its own name.
#[derive(Clone, Debug)]
struct SourceFile {
    name: Arc<str>,
    text: String,
}

/// One source a caller added: its name, its runs, and whether it or a file it
/// includes held more than blanks.
#[derive(Clone, Debug)]
struct Source {
    name: Arc<str>,
    runs: Range<usize>,
    has_text: bool,
}

/// Consecutive kept lines of one file: their bytes in its text, the position
/// of the first, and whether a line directive set it.
#[derive(Clone, Debug)]
struct Run {
    file: usize,
    bytes: Range<usize>,
    start: Position,
    directed: bool,
}

/// The file, line and column of a line.
#[derive(Clone, Debug, Default)]
struct Position {
    file: Arc<str>,
    line: usize,
    column: usize,
}

impl Position {
    /// The line and column of `column`, `down` lines below this one. This
    /// line's column offsets this line alone.
    fn below(&self, down: usize, column: usize) -> (usize, usize) {
        let column = if down == 0 {
            column + self.column - 1
        } else {
            column
        };
        (self.line + down, column)
    }
}

/// Where a stretch of a piece's lines came from.
#[derive(Clone, Debug, Default)]
pub(super) struct Origin {
    piece_line: usize,
    start: Position,
}

impl Origin {
    pub(super) fn file(&self) -> &Arc<str> {
        &self.start.file
    }

    /// The line and column in the source of `line`:`column` in the piece.
    pub(super) fn position(&self, (line, column): (usize, usize)) -> (usize, usize) {
        self.start
            .below(line.saturating_sub(self.piece_line), column)
    }
}

/// A stretch of kept lines that the assembler parses at once.
#[derive(Debug, Default)]
pub(super) struct Piece {
    text: String,
    origins: Vec<Origin>,
}

impl Piece {
    pub(super) fn text(&self) -> &str {
        &self.text
    }

    /// Where line `line` of this piece came from.
    pub(super) fn origin(&self, line: usize) -> Option<&Origin> {
        let after = self
            .origins
            .partition_point(|origin| origin.piece_line <= line);
        self.origins.get(after.checked_sub(1)?)
    }
}

/// The kept lines, a piece at a time.
pub(super) struct Pieces<'a> {
    source: &'a Preprocessor,
    size: usize,
    run: usize,
    taken_bytes: usize,
    taken_lines: usize,
}

impl Pieces<'_> {
    /// Fills `piece` with the next lines, stopping at the end of the line that
    /// brings it to the size. Returns whether any line was left.
    pub(super) fn read_into(&mut self, piece: &mut Piece) -> bool {
        piece.text.clear();
        piece.origins.clear();
        let mut lines = 0;
        while piece.text.len() < self.size {
            let Some(run) = self.source.runs.get(self.run) else {
                break;
            };
            let text = self.source.text(run);
            let rest = &text[self.taken_bytes..];
            let needed = self.size - piece.text.len();
            let taken = rest
                .as_bytes()
                .get(needed - 1..)
                .and_then(|tail| tail.iter().position(|&byte| byte == b'\n'))
                .map_or(rest.len(), |newline| needed + newline);
            let chunk = &rest[..taken];

            if !piece.text.is_empty() && !piece.text.ends_with('\n') {
                piece.text.push('\n');
            }
            piece.text.push_str(chunk);
            let (line, column) = run.start.below(self.taken_lines, 1);
            let file = Arc::clone(&run.start.file);
            piece.origins.push(Origin {
                piece_line: lines + 1,
                start: Position { file, line, column },
            });

            let count = line_count(chunk);
            lines += count;
            self.taken_bytes += taken;
            if self.taken_bytes == text.len() {
                self.run += 1;
                self.taken_bytes = 0;
                self.taken_lines = 0;
            } else {
                self.taken_lines += count;
            }
        }
        !piece.text.is_empty()
    }
}

/// How `INCLUDE` lines expand: the reader of included files, and the files
/// being expanded, by which a file that includes itself is found.
struct Expansion<'a> {
    read: &'a dyn Fn(&Path) -> io::Result<String>,
    chain: Vec<PathBuf>,
}

impl Preprocessor {
    /// An empty `Preprocessor`, to fill with
    /// [`add_source`](Self::add_source) or
    /// [`add_source_with_includes`](Self::add_source_with_includes).
    pub fn new() -> Self {
        Self::default()
    }

    /// Adds `source`, read under `filename`. No file is opened: an `INCLUDE`
    /// line stays in the text, and the assembler rejects it. One leading byte
    /// order mark is dropped.
    pub fn add_source(&mut self, source: impl Into<String>, filename: &str) {
        let _ = self.add(source.into(), filename, None);
    }

    /// Adds `source`, read under `filename`, with every `INCLUDE <file>` line
    /// expanded in its place. A path resolves against the including file's
    /// directory, the first against `base_dir`, and `read` supplies its text.
    /// A quoted path ends at its closing quote and an unquoted one at the first
    /// blank or `%`. The rest of the line is a comment, but a `;` after the
    /// path fails as a file that cannot be read. An `INCLUDE` behind an
    /// invisible character includes nothing, and the assembler rejects its
    /// line.
    ///
    /// Returns whether the source, or anything it includes, held more than
    /// blanks.
    ///
    /// # Errors
    ///
    /// An `INCLUDE` that re-enters a file still being expanded, that nests
    /// more than 200 files deep, or whose file `read` cannot supply, is an
    /// error naming the line. An error leaves the `Preprocessor` unchanged.
    pub fn add_source_with_includes<R>(
        &mut self,
        source: impl Into<String>,
        filename: &str,
        base_dir: &Path,
        read: &R,
    ) -> Result<bool, String>
    where
        R: Fn(&Path) -> io::Result<String>,
    {
        let mut expansion = Expansion {
            read,
            chain: Vec::new(),
        };
        self.add(source.into(), filename, Some((base_dir, &mut expansion)))
    }

    /// Prints every kept line, followed by a newline, with a line directive
    /// wherever a reader would otherwise give the line another file, line or
    /// column, and wherever it dropped a comment, an `INCLUDE` or a line
    /// directive. Up to seven blank lines in a row print as empty lines.
    ///
    /// # Errors
    ///
    /// A write to `out` that fails, or, of kind
    /// [`std::io::ErrorKind::InvalidInput`]:
    ///
    /// * a carriage return within a line, before anything is written;
    /// * a directive that would not read as one: a name that is empty or holds
    ///   `"` or a newline, or a line or column above nine digits.
    pub fn write_to<W: Write>(&self, out: W) -> io::Result<()> {
        if let Some(error) = self.stray_return() {
            return Err(io::Error::new(io::ErrorKind::InvalidInput, error));
        }
        let mut out = io::BufWriter::new(out);
        for source in &self.sources {
            let mut expected: Option<(&Run, usize)> = None;
            for run in &self.runs[source.runs.clone()] {
                let Position { file, line, column } = &run.start;
                match expected {
                    Some((last, next))
                        if self.only_blanks_between(last, run)
                            && *line <= next + MAX_EMPTY_LINES =>
                    {
                        for _ in next..*line {
                            out.write_all(b"\n")?;
                        }
                    }
                    _ => write_directive(&mut out, file, *line, *column)?,
                }
                let text = self.text(run);
                out.write_all(text.as_bytes())?;
                if !text.ends_with('\n') {
                    out.write_all(b"\n")?;
                }
                expected = Some((run, line + line_count(text)));
            }
            if source.has_text && source.runs.is_empty() {
                write_directive(&mut out, &source.name, 1, 1)?;
            }
        }
        out.flush()
    }

    /// The name of the first source added.
    pub(super) fn first_name(&self) -> Arc<str> {
        self.sources
            .first()
            .map(|source| Arc::clone(&source.name))
            .unwrap_or_default()
    }

    /// The error for the first carriage return within a line, in assembly
    /// order.
    pub(super) fn stray_return(&self) -> Option<&str> {
        self.stray_return.as_deref()
    }

    pub(super) fn pieces(&self, size: usize) -> Pieces<'_> {
        Pieces {
            source: self,
            size,
            run: 0,
            taken_bytes: 0,
            taken_lines: 0,
        }
    }

    /// The text of `file`'s line `line`, without its line ending: a kept line
    /// that a directive placed there, else the line as the file held it.
    pub(super) fn source_text(&self, file: &str, line: usize) -> Option<&str> {
        let placed = self
            .runs
            .iter()
            .filter(|run| run.directed && &*run.start.file == file)
            .find_map(|run| {
                let index = line.checked_sub(run.start.line)?;
                self.text(run).lines().nth(index)
            });
        placed.or_else(|| {
            let held = self.files.iter().find(|held| &*held.name == file)?;
            held.text.lines().nth(line.checked_sub(1)?)
        })
    }

    /// Whether `run` follows `last` in one file with nothing but blanks between.
    fn only_blanks_between(&self, last: &Run, run: &Run) -> bool {
        last.file == run.file
            && self.files[run.file]
                .text
                .get(last.bytes.end..run.bytes.start)
                .is_some_and(|dropped| dropped.trim().is_empty())
    }

    fn text(&self, run: &Run) -> &str {
        &self.files[run.file].text[run.bytes.clone()]
    }

    fn add(
        &mut self,
        text: String,
        filename: &str,
        includes: Option<(&Path, &mut Expansion<'_>)>,
    ) -> Result<bool, String> {
        let files = self.files.len();
        let runs = self.runs.len();
        let had_stray_return = self.stray_return.is_some();
        match self.scan(text, filename, includes) {
            Ok(has_text) => {
                self.sources.push(Source {
                    name: filename.into(),
                    runs: runs..self.runs.len(),
                    has_text,
                });
                Ok(has_text)
            }
            Err(err) => {
                self.files.truncate(files);
                self.runs.truncate(runs);
                if !had_stray_return {
                    self.stray_return = None;
                }
                Err(err)
            }
        }
    }

    /// Reads one file's lines into runs, expanding its `INCLUDE` lines when
    /// `includes` supplies the reader and the file's directory.
    fn scan(
        &mut self,
        mut text: String,
        name: &str,
        mut includes: Option<(&Path, &mut Expansion<'_>)>,
    ) -> Result<bool, String> {
        if text.starts_with(BYTE_ORDER_MARK) {
            text.drain(..BYTE_ORDER_MARK.len_utf8());
        }
        let file = match self
            .files
            .iter()
            .position(|held| &*held.name == name && held.text == text)
        {
            Some(index) => index,
            None => {
                self.files.push(SourceFile {
                    name: name.into(),
                    text: String::new(),
                });
                self.files.len() - 1
            }
        };

        let mut next = Position {
            file: Arc::clone(&self.files[file].name),
            line: 1,
            column: 1,
        };
        let mut directed = false;
        let mut has_text = false;
        let mut end = 0;
        for raw in text.split_inclusive('\n') {
            let start = end;
            end += raw.len();
            let content = raw.strip_suffix('\n').unwrap_or(raw);
            let here = next.clone();
            next.line += 1;
            next.column = 1;
            self.note_stray_return(content, &here);

            if let Some((base_dir, expansion)) = includes.as_mut()
                && let Some(operand) = include_operand(content)
            {
                has_text |= self.include(&here, content, &operand, base_dir, expansion)?;
                continue;
            }
            if content.trim().is_empty() {
                continue;
            }
            has_text = true;
            if let Some((line, column, name)) = line_directive(content) {
                if &*next.file != name {
                    next.file = name.into();
                }
                next.line = line;
                next.column = column;
                directed = true;
            } else if !is_comment(content) {
                self.keep(file, start..end, here, directed);
            }
        }
        self.files[file].text = text;
        Ok(has_text)
    }

    fn note_stray_return(&mut self, content: &str, at: &Position) {
        if self.stray_return.is_some() {
            return;
        }
        if let Some(offset) = stray_carriage_return(content.as_bytes()) {
            let (line, column) = at.below(0, content[..offset].chars().count() + 1);
            self.stray_return = Some(format!(
                "{}:{line}:{column}: syntax error: a carriage return within the line; \
                 use LF or CRLF line endings",
                at.file
            ));
        }
    }

    fn include(
        &mut self,
        at: &Position,
        content: &str,
        operand: &str,
        base_dir: &Path,
        expansion: &mut Expansion<'_>,
    ) -> Result<bool, String> {
        let target = normalize_lexically(&base_dir.join(operand));
        let indent = content.chars().take_while(|c| c.is_whitespace()).count();
        let (line, column) = at.below(0, indent + 1);
        let site = format!("{}:{line}:{column}", at.file);
        if expansion.chain.contains(&target) {
            let mut names: Vec<String> = expansion
                .chain
                .iter()
                .map(|path| path.display().to_string())
                .collect();
            names.push(target.display().to_string());
            return Err(format!(
                "{site}: include cycle detected: {}",
                names.join(" -> ")
            ));
        }
        if expansion.chain.len() >= MAX_INCLUDE_DEPTH {
            return Err(format!(
                "{site}: INCLUDE nested more than {MAX_INCLUDE_DEPTH} files deep"
            ));
        }

        let text = (expansion.read)(&target).map_err(|err| {
            format!(
                "{site}: cannot read included file '{}': {err}",
                target.display()
            )
        })?;
        let name = target.display().to_string();
        let directory = target.parent().map(Path::to_path_buf).unwrap_or_default();
        expansion.chain.push(target);
        let has_text = self.scan(text, &name, Some((&directory, expansion)))?;
        expansion.chain.pop();
        Ok(has_text)
    }

    /// Adds the line at `bytes` of `file` to the runs, extending the last run
    /// when the line follows it in the file.
    fn keep(&mut self, file: usize, bytes: Range<usize>, start: Position, directed: bool) {
        match self.runs.last_mut() {
            Some(run) if run.file == file && run.bytes.end == bytes.start => {
                run.bytes.end = bytes.end;
            }
            _ => self.runs.push(Run {
                file,
                bytes,
                start,
                directed,
            }),
        }
    }
}

/// How many lines `text` holds, the last one counted whether or not it ends
/// in a newline.
fn line_count(text: &str) -> usize {
    let newlines = text.bytes().filter(|&byte| byte == b'\n').count();
    newlines + usize::from(!text.ends_with('\n'))
}

/// Whether a line is a comment the assembler says nothing of: it opens with no
/// name, ASCII digit or `:`, past invisible characters too, and no operation
/// follows a first word outside ASCII.
fn is_comment(content: &str) -> bool {
    matches!(names::opening(content), Opening::Comment)
}

/// The line, column and name a line directive gives, or `None` for any other
/// line.
fn line_directive(content: &str) -> Option<(usize, usize, &str)> {
    let blanks = [' ', '\t'];
    let rest = content.strip_prefix('#')?.trim_start_matches(blanks);
    let (line, rest) = directive_number(rest)?;
    let (column, rest) = match rest.strip_prefix(':') {
        Some(rest) => directive_number(rest)?,
        None => (1, rest),
    };
    let (name, _) = rest
        .trim_start_matches(blanks)
        .strip_prefix('"')?
        .split_once('"')?;
    (!name.is_empty()).then_some((line, column, name))
}

/// The number of one to nine digits, at least 1, that opens `text`, and what
/// follows it.
fn directive_number(text: &str) -> Option<(usize, &str)> {
    let rest = text.trim_start_matches(|c: char| c.is_ascii_digit());
    let digits = &text[..text.len() - rest.len()];
    if digits.len() > 9 {
        return None;
    }
    let number: usize = digits.parse().ok()?;
    (number >= 1).then_some((number, rest))
}

fn write_directive<W: Write>(
    out: &mut W,
    name: &str,
    line: usize,
    column: usize,
) -> io::Result<()> {
    let fault = if name.is_empty() {
        Some("the name is empty")
    } else if name.contains(['"', '\n']) {
        Some("the name holds a double quote or a newline")
    } else if line > MAX_DIRECTIVE_NUMBER || column > MAX_DIRECTIVE_NUMBER {
        Some("the line or column has more than nine digits")
    } else {
        None
    };
    if let Some(fault) = fault {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            format!("cannot write a line directive for '{name}': {fault}"),
        ));
    }
    if column == 1 {
        writeln!(out, "# {line} \"{name}\"")
    } else {
        writeln!(out, "# {line}:{column} \"{name}\"")
    }
}

/// The path `line` includes, if its first word is `INCLUDE` in upper case. A
/// quoted path ends at its closing quote and an unquoted one at the first blank
/// or `%`; the rest of the line is a comment. An `INCLUDE` line holds one
/// statement, so a `;` after the path makes the whole operand the path, which
/// no reader supplies. A line with an invisible character in front of `INCLUDE`
/// names no path, and the assembler rejects it.
fn include_operand(line: &str) -> Option<String> {
    let (keyword, operand) = line.trim().split_once(char::is_whitespace)?;
    if keyword != "INCLUDE" || matches!(names::opening(line), Opening::Hidden { .. }) {
        return None;
    }
    let operand = operand.trim_start();
    let quoted = operand
        .strip_prefix('"')
        .and_then(|quoted| quoted.split_once('"'));
    let (path, rest) = match quoted {
        Some(split) => split,
        None => {
            let end = operand
                .find(|c: char| c.is_whitespace() || c == '%')
                .unwrap_or(operand.len());
            let (path, rest) = operand.split_at(end);
            if path.is_empty() {
                return None;
            }
            (path, rest)
        }
    };
    let path = if names::trim_unseen(rest).starts_with(';') {
        operand
    } else {
        path
    };
    Some(path.to_string())
}

/// Lexically collapse `.`/`..` components without touching the filesystem
/// (unlike `fs::canonicalize`, which would defeat the injected reader in unit
/// tests and can fail on a nonexistent path).
fn normalize_lexically(path: &Path) -> PathBuf {
    let mut result = PathBuf::new();
    for component in path.components() {
        match component {
            Component::CurDir => {}
            Component::ParentDir => match result.components().next_back() {
                Some(Component::Normal(_)) => {
                    result.pop();
                }
                Some(Component::RootDir) => {}
                _ => result.push(".."),
            },
            other => result.push(other.as_os_str()),
        }
    }
    result
}
