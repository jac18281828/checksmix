//! Names and invisible characters, and what stands where a statement starts:
//! the reading the preprocessor and the assembler share.

use super::MMixalParser;
use super::Rule;
use pest::Parser;
use pest::unicode::{DEFAULT_IGNORABLE_CODE_POINT, WHITE_SPACE};

/// What stands where a statement starts, past any blanks.
pub(super) enum Opening {
    /// A name, an ASCII digit or `:`.
    Statement,
    /// The same behind invisible characters, the first of them `character` at
    /// byte `at`.
    Hidden { at: usize, character: char },
    /// A comment whose first word, at byte `at`, opens outside ASCII and has
    /// an operation after it.
    LostOperation { at: usize },
    /// Any other comment, or nothing.
    Comment,
}

/// Reads what `text`, standing where a statement starts, opens with.
pub(super) fn opening(text: &str) -> Opening {
    let mut rest = text.trim_start_matches([' ', '\t', '\r']);
    let mut hidden = None;
    while let Some(character) = invisible(rest) {
        hidden.get_or_insert((text.len() - rest.len(), character));
        rest = rest[character.len_utf8()..].trim_start_matches([' ', '\t', '\r']);
    }
    let at = text.len() - rest.len();
    if rest.starts_with(|c: char| c.is_ascii_digit() || c == ':') || opens_name(rest) {
        match hidden {
            Some((at, character)) => Opening::Hidden { at, character },
            None => Opening::Statement,
        }
    } else if loses_operation(rest) {
        Opening::LostOperation { at }
    } else {
        Opening::Comment
    }
}

/// Whether `text` opens with a name.
pub(super) fn opens_name(text: &str) -> bool {
    match text.as_bytes().first() {
        Some(first) if first.is_ascii() => first.is_ascii_alphabetic() || *first == b'_',
        Some(_) => MMixalParser::parse(Rule::name_opener, first_two(text)).is_ok(),
        None => false,
    }
}

/// The first two characters of `text`, enough to tell what it opens with: a
/// parse that fails takes time in proportion to the text it is given.
fn first_two(text: &str) -> &str {
    let end = text.char_indices().nth(2).map_or(text.len(), |(at, _)| at);
    &text[..end]
}

/// `text` with a blank in place of each invisible character, and the first of
/// them with its byte, or `None` when it holds none.
pub(super) fn blank_invisibles(text: &str) -> Option<(String, usize, char)> {
    if !text.chars().any(can_hide) {
        return None;
    }
    let mut blanked = String::with_capacity(text.len());
    let mut first = None;
    let mut rest = text;
    while let Some(character) = rest.chars().next() {
        let taken = name_length(rest).unwrap_or(character.len_utf8());
        if invisible(rest).is_some() {
            first.get_or_insert((text.len() - rest.len(), character));
            blanked.push(' ');
        } else {
            blanked.push_str(&rest[..taken]);
        }
        rest = &rest[taken..];
    }
    first.map(|(at, character)| (blanked, at, character))
}

/// Whether `character` shows nothing on the screen and is no space, tab, line
/// feed or carriage return: a control character, the blank Braille pattern, or
/// white space or a default ignorable outside ASCII.
pub(super) fn can_hide(character: char) -> bool {
    match character {
        '\t' | '\n' | '\r' => false,
        '\u{2800}' => true,
        _ if character.is_control() => true,
        _ => {
            !character.is_ascii()
                && (WHITE_SPACE(character) || DEFAULT_IGNORABLE_CODE_POINT(character))
        }
    }
}

/// Whether `character` ends the first word of a comment: white space, a
/// control character or the blank Braille pattern.
pub(super) fn ends_word(character: char) -> bool {
    character.is_whitespace() || character.is_control() || character == '\u{2800}'
}

/// `text` past the white space and invisible characters it opens with.
pub(super) fn trim_unseen(text: &str) -> &str {
    text.trim_start_matches(|c: char| c.is_whitespace() || can_hide(c))
}

/// The invisible character that opens `text` past any blanks, with its byte.
pub(super) fn first_invisible(text: &str) -> Option<(usize, char)> {
    let rest = text.trim_start_matches([' ', '\t', '\r']);
    invisible(rest).map(|character| (text.len() - rest.len(), character))
}

/// The invisible character that opens `text`: one that shows nothing and opens
/// no name.
fn invisible(text: &str) -> Option<char> {
    let character = text.chars().next()?;
    (can_hide(character) && !opens_name(text)).then_some(character)
}

/// The bytes of the name that opens `text`.
fn name_length(text: &str) -> Option<usize> {
    if !opens_name(text) {
        return None;
    }
    let name = MMixalParser::parse(Rule::global_id_part, text)
        .ok()?
        .next()?;
    Some(name.as_span().end())
}

/// Whether `comment` opens with a word outside ASCII that an operation follows.
fn loses_operation(comment: &str) -> bool {
    !comment.starts_with(|c: char| c.is_ascii())
        && comment
            .split_once(ends_word)
            .is_some_and(|(_, rest)| opens_operation(trim_unseen(rest)))
}

/// Whether `text` opens with a mnemonic, a directive or `INCLUDE`, whatever
/// follows it.
fn opens_operation(text: &str) -> bool {
    if MMixalParser::parse(Rule::directive_word, text).is_ok() {
        return true;
    }
    match MMixalParser::parse(Rule::instruction, text) {
        Ok(_) => true,
        Err(error) => error_offset(&error) > 0,
    }
}

/// The byte of the parsed text at which `error` stands.
pub(super) fn error_offset(error: &pest::error::Error<Rule>) -> usize {
    match error.location {
        pest::error::InputLocation::Pos(at) | pest::error::InputLocation::Span((at, _)) => at,
    }
}
