//! The specification of how the assembler ends a statement and reads a comment.
//! A document that disagrees with this file is wrong.
//!
//! 1. A line whose first nonblank character starts no name and is no ASCII
//!    digit or `:` is a comment. A name starts with a letter of any language, an
//!    emoji or `_`, and goes on with those or digits. A comment whose first word
//!    opens outside ASCII warns when an operation follows that word.
//! 2. The statement ends at the first blank after its operands. The rest of the
//!    line is a comment, `;` included, unless an invisible character hides code
//!    in it. After a label that has no operation, text that cannot be read as an
//!    operation or an operand is a comment, as in `Loop // top`.
//! 3. A `;` straight after the operands, blanks allowed, starts another
//!    statement. A `;` where a statement should start opens a comment.
//! 4. An operator with blanks on both sides continues the expression. `%` and
//!    `//` never do; after a blank they open a comment.
//! 5. When rule 4 meets a name with words after it, a defined name is part of
//!    the expression and an undefined one opens a comment. Both warn.
//!    Parentheses settle it without a warning. A `(` that opens no complete
//!    expression opens a comment too, with a warning, even when unary operators
//!    touch it. So does any other operator between blanks that no operand
//!    follows.
//!
//! "Words after it" means the next nonblank character after the name is a
//! visible letter or digit of any script, `_` or an emoji.
//!
//! An invisible character is a control character other than tab, line feed and
//! carriage return, such as a form feed; the blank Braille pattern U+2800; or
//! one outside ASCII that Unicode calls white space or default ignorable, such
//! as a no-break space. One that joins letters or emoji
//! belongs to a name when it follows a visible character outside ASCII, or
//! ends a keycap. It is an error in front of a statement, and in front of text
//! after a label that has no operation. Behind a statement the comment is read
//! with a blank in its place: when rules 2 to 5 would then read any of it as
//! code or report an error in it, the line is an error.
//!
//! Rules 1 to 3 are Knuth's (*The Art of Computer Programming*, volume 1,
//! fascicle 1, §1.3.2′). Rules 4 and 5 are checksmix's own, and so are the names
//! outside ASCII, the warning of rule 1 and the invisible characters.
//!
//! Each row is a line and its outcome. The assembler reads the line after a
//! prelude that defines `Base` as 100, `a` as 12 and `b` as 5 and sets the
//! location to `#100`.

use Outcome::{Fails, Is, Warns};
use checksmix::{MMixAssembler, MmoDecoder, Preprocessor};
use std::collections::BTreeMap;

const PRELUDE: &str = "Base IS 100\na IS 12\nb IS 5\n LOC #100\n";

const LOAD_ADDRESS: u64 = 0x100;

const SET_1_5_THEN_SET_2_6: &[u8] = &[0xe3, 1, 0, 5, 0xe3, 2, 0, 6];

const IN_EXPRESSION: &str = "is read as part of the expression";

const IN_COMMENT: &str = "is read as a comment";

/// The bytes of `SET $1,n`.
macro_rules! set1 {
    ($n:literal) => {
        &[0xe3, 0x01, 0x00, $n]
    };
}

/// The error for a no-break space in front of a statement, at column `$column`.
macro_rules! before {
    ($column:literal) => {
        concat!(
            "<row>:5:",
            $column,
            ": syntax error: invisible character U+00A0 before the statement; \
             delete it or type a space"
        )
    };
}

/// The error for a no-break space that hides code, at column `$column`.
macro_rules! hides {
    ($column:literal) => {
        concat!(
            "<row>:5:",
            $column,
            ": syntax error: invisible character U+00A0 hides the code after it; \
             delete it or type a space"
        )
    };
}

/// The warning for `$word` at column `$column`, a first word an operation
/// follows.
macro_rules! lost {
    ($column:literal, $word:literal) => {
        concat!(
            "<row>:5:",
            $column,
            ": warning: `",
            $word,
            "` cannot be a label, so the rest of the line is a comment"
        )
    };
}

#[derive(Debug)]
enum Outcome {
    /// Assembles to exactly these bytes, with no warning.
    Is(&'static [u8]),
    /// Assembles to these bytes, with one warning that holds the text.
    Warns(&'static [u8], &'static str),
    /// Fails with an error that holds the text.
    Fails(&'static str),
}

/// The bytes `line` loads at `#100` and above and the warnings it raises, or
/// the error it reports.
fn assemble(line: &str) -> Result<(Vec<u8>, Vec<String>), String> {
    let mut assembler = MMixAssembler::new(&format!("{PRELUDE}{line}\n"), "<row>");
    assembler.parse()?;
    let warnings = assembler.warnings().to_vec();
    if assembler.is_empty() {
        return Ok((Vec::new(), warnings));
    }
    let mut loaded = BTreeMap::new();
    MmoDecoder::new(assembler.generate_object_code()).decode(|address, byte| {
        if address >= LOAD_ADDRESS {
            loaded.insert(address, byte);
        }
    })?;
    Ok((loaded.into_values().collect(), warnings))
}

/// `bytes` as the loader places them, the last tetra filled with zeros.
fn whole_tetras(bytes: &[u8]) -> Vec<u8> {
    let mut filled = bytes.to_vec();
    filled.resize(bytes.len().next_multiple_of(4), 0);
    filled
}

fn fault(line: &str, expected: &Outcome) -> Option<String> {
    let actual = assemble(line);
    let holds = match (expected, &actual) {
        (Is(bytes), Ok((loaded, warnings))) => {
            *loaded == whole_tetras(bytes) && warnings.is_empty()
        }
        (Warns(bytes, text), Ok((loaded, warnings))) => {
            *loaded == whole_tetras(bytes)
                && matches!(warnings.as_slice(), [warning] if warning.contains(text))
        }
        (Fails(text), Err(error)) => error.contains(text),
        _ => false,
    };
    (!holds).then(|| format!("{line:?}: expected {expected:x?}, got {actual:x?}"))
}

#[track_caller]
fn check(rows: &[(&str, Outcome)]) {
    let faults: Vec<String> = rows
        .iter()
        .filter_map(|(line, expected)| fault(line, expected))
        .collect();
    assert!(faults.is_empty(), "\n{}\n", faults.join("\n"));
}

/// Checks `rows`, in which `~` stands for a no-break space.
#[track_caller]
fn check_no_break(rows: &[(&str, Outcome)]) {
    let faults: Vec<String> = rows
        .iter()
        .filter_map(|(line, expected)| fault(&line.replace('~', "\u{a0}"), expected))
        .collect();
    assert!(faults.is_empty(), "\n{}\n", faults.join("\n"));
}

#[test]
fn a_line_that_opens_with_punctuation_is_a_comment() {
    check(&[
        ("% a comment", Is(&[])),
        ("// a comment", Is(&[])),
        ("/* a comment */", Is(&[])),
        ("; a comment", Is(&[])),
        ("# a comment", Is(&[])),
        ("* a comment", Is(&[])),
        ("  % a comment", Is(&[])),
        ("  // a comment", Is(&[])),
        ("  /* a comment */", Is(&[])),
        ("  ; a comment", Is(&[])),
        ("  # a comment", Is(&[])),
        ("  * a comment", Is(&[])),
        ("; SET $1,5", Is(&[])),
        ("  ; SET $1,5", Is(&[])),
        ("  // a comment; SET $1,5", Is(&[])),
        ("  - a comment", Is(&[])),
    ]);
}

#[test]
fn the_rest_of_the_line_after_a_statement_is_a_comment() {
    check(&[
        (" SET $1,5 load five", Is(set1!(5))),
        ("Loop // top of loop\n SET $1,5", Is(set1!(5))),
        ("Loop -- top; SET $2,6\n SET $1,5", Is(set1!(5))),
        ("Loop: * top\n SET $1,5", Is(set1!(5))),
        ("Loop // top\n SET $1,Loop", Is(&[0xe3, 1, 1, 0])),
        ("Loop # top\n SET $1,5", Is(set1!(5))),
        ("Loop = top\n SET $1,5", Is(set1!(5))),
        ("Loop=top", Fails("unknown operation: Loop=top")),
        ("SETX $1,5", Fails("unknown operation: SETX $1,5")),
        ("BYTEX \"abc\"", Fails("unknown operation: BYTEX")),
        ("JMPX -5", Fails("unknown operation: JMPX -5")),
        ("JMPX -(5", Fails("syntax error")),
        ("BYTEX -\"abc\"", Fails("unknown operation: BYTEX")),
        ("IS // five", Fails("unknown operation: IS // five")),
        ("JMPX @", Fails("unknown operation: JMPX @")),
        ("JMPX #100", Fails("unknown operation: JMPX #100")),
        (
            "Loop (see below)",
            Fails("unknown operation: Loop (see below)"),
        ),
        ("2H * note\n SET $1,5", Is(set1!(5))),
        ("SETUP - note\n SET $1,5", Is(set1!(5))),
        ("SET:top // top\n SET $1,5", Is(set1!(5))),
        (" SET $1,5; Loop // top", Is(set1!(5))),
        ("Foo bar", Fails("unknown operation: Foo bar")),
        ("Loop 5 apples", Fails("unknown operation: Loop 5 apples")),
        (" Loop // top", Fails("unknown operation: Loop // top")),
        ("SET // load five", Fails("syntax error")),
        ("BYTE - five", Fails("unknown operation: BYTE - five")),
        ("WYDE - five", Fails("unknown operation: WYDE - five")),
        ("TETRA - five", Fails("unknown operation: TETRA - five")),
        ("OCTA - five", Fails("unknown operation: OCTA - five")),
        ("Loop OCTA - five", Fails("syntax error")),
        ("LOC // five", Fails("syntax error")),
        ("SAVE // five", Fails("syntax error")),
        ("SET $1,(5", Fails("unterminated group")),
        ("ADD (3,4", Fails("unterminated group")),
        (" SET $1,5 % load five", Is(set1!(5))),
        (" SET $1,5 // load five", Is(set1!(5))),
        (" SET $1,5 /* load five */", Is(set1!(5))),
        (" SET $1,5 # load five", Is(set1!(5))),
        (" SET $1,5 -- load five", Is(set1!(5))),
        (" SET $1,5 3 apples", Is(set1!(5))),
        (" SET $1,5 &Base", Is(set1!(5))),
        (" SET $1,5 *Base", Is(set1!(5))),
        (" SET $1,5 -and this & that", Is(set1!(5))),
        (" SET $1, Base", Is(set1!(100))),
        (" SET $1, Base are belong to us", Is(set1!(100))),
        (" SET $1,5 load five; SET $2,6", Is(set1!(5))),
        (" SET $1,5 % load five; SET $2,6", Is(set1!(5))),
        (" SET $1,5 // load five; SET $2,6", Is(set1!(5))),
        (" BYTE \"a;b % c // d\" text", Is(b"a;b % c // d")),
        (" MIX ; MMIX", Fails("unknown operation: MIX")),
        (" MIXX & MMIX", Fails("unknown operation: MIXX")),
        (" TRAP 0,Halt,0 2 apples", Is(&[0, 0, 0, 0])),
        (" SWYM 1 2", Is(&[0xfd, 0, 0, 1])),
        (
            " SET $1,5\"text\"",
            Fails("must be separated from the statement by a blank"),
        ),
    ]);
}

#[test]
fn a_semicolon_after_the_operands_starts_a_statement() {
    check(&[
        (" SET $1,5; SET $2,6", Is(SET_1_5_THEN_SET_2_6)),
        (" SET $1,5 ; SET $2,6", Is(SET_1_5_THEN_SET_2_6)),
        (" SET $1,5; SET $2,6 words", Is(SET_1_5_THEN_SET_2_6)),
        ("x SET $1,5;y SET $2,6", Is(SET_1_5_THEN_SET_2_6)),
        (" SET $1,5 ;; load five", Is(set1!(5))),
        (" SET $1,5 ;; SET $2,6", Is(set1!(5))),
        (" SET $1,5 ; % load five", Is(set1!(5))),
        (
            " SET $1,5 ; load five",
            Fails("unknown operation: load five"),
        ),
        (" SET $1,5; // load five", Is(set1!(5))),
        (" SET $1,5; # load five", Is(set1!(5))),
        (" SET $1,5;9foo", Fails("unknown operation: 9foo")),
        (" SET $1,5;:", Fails("unknown operation: :")),
    ]);
}

#[test]
fn an_operator_between_blanks_continues_the_expression() {
    check(&[
        (" SET $1,5*5", Is(set1!(25))),
        (" SET $1,5 * 5", Is(set1!(25))),
        (" SET $1,2 + 3 * 4", Is(set1!(14))),
        (" SET $1,20 - 5 - 3", Is(set1!(12))),
        (" SET $1, a - b", Is(set1!(7))),
        (" SET $1, 5 & Base", Is(set1!(4))),
        (" SET $1, 5 * Base", Is(&[0xe3, 1, 1, 0xf4])),
        (" SET $1, 5 * 5 / 5 & Base", Is(set1!(4))),
        (" SET $1, 5 & Base # a comment", Is(set1!(4))),
        (
            " SET $1, 5 & Base; SET $2,6",
            Is(&[0xe3, 1, 0, 4, 0xe3, 2, 0, 6]),
        ),
        (" BYTE 1 + 2, 7,0,0", Is(&[3, 7, 0, 0])),
        (" SET $1,5%3", Is(set1!(2))),
        (" SET $1,5 % 3", Is(set1!(5))),
        (" SET $1,5 // 3", Is(set1!(5))),
        (
            " SET $1, 5 * 5 + 100 / (2 & 38) - -100 * 3 and this is a comment & this too",
            Is(&[0xe3, 1, 1, 0x77]),
        ),
        (
            " SET $1, 5 * 5 + 100 / (2 & 38) - -100 * 3 -and this is a comment & this too",
            Is(&[0xe3, 1, 1, 0x77]),
        ),
        (
            " SET $1, (5 * 5 + 100 / (2 & 38) - -100 * 3) and this is a comment",
            Is(&[0xe3, 1, 1, 0x77]),
        ),
        (" SET $1, 5 * Bsae", Fails("Undefined symbol: Bsae")),
        (
            " SET $1, 5 * Bsae # a comment",
            Fails("Undefined symbol: Bsae"),
        ),
        (" SET $1,5 - 3 apples", Is(set1!(2))),
        (" SET $1,5 +", Warns(set1!(5), IN_COMMENT)),
        (" SET $1,5 +; SET $2,6", Warns(set1!(5), IN_COMMENT)),
        (" SET $1,5 + 'ab'", Warns(set1!(5), IN_COMMENT)),
        (" SET $1,5 + #xyz", Warns(set1!(5), IN_COMMENT)),
        (" SET $1,5 + - 3", Warns(set1!(5), IN_COMMENT)),
        (" SET $1,5 - \"see\"", Warns(set1!(5), IN_COMMENT)),
        (" BYTE 1 +", Warns(&[1], IN_COMMENT)),
        (" BYTE 1 + , 2", Warns(&[1], IN_COMMENT)),
        (" POP - 3", Warns(&[0xf8, 0, 0, 0], IN_COMMENT)),
        ("x GREG - 5\n SET $1,5", Warns(set1!(5), IN_COMMENT)),
        (" HALT - done", Is(&[0, 0, 0, 0])),
        (" SET $1,5 +\r", Warns(set1!(5), IN_COMMENT)),
        (" SET $1,5+ 3", Fails("syntax error")),
        (
            " SET $1,5 - see, later",
            Fails("must be separated from the statement by a blank"),
        ),
    ]);
}

#[test]
fn a_name_with_words_after_it_warns() {
    check(&[
        (
            " SET $1, 5 & Base are belong to us",
            Warns(set1!(4), IN_EXPRESSION),
        ),
        (
            " SET $1, 5 * b are belong to us",
            Warns(set1!(25), IN_EXPRESSION),
        ),
        (
            " SET $1, a - b then a comment",
            Warns(set1!(7), IN_EXPRESSION),
        ),
        (" SET $1, (a - b) then a comment", Is(set1!(7))),
        (
            " SET $1, 5 - -b are belong to us",
            Warns(set1!(10), "`- -b` is read as part of the expression"),
        ),
        (" SET $1, 5 & load five", Warns(set1!(5), IN_COMMENT)),
        (" SET $1,5 - (see below)", Warns(set1!(5), IN_COMMENT)),
        (" SET $1,5 - -(see below)", Warns(set1!(5), IN_COMMENT)),
        (" SET $1,5 - $(see below)", Warns(set1!(5), IN_COMMENT)),
        (" SET $1,5 & Base şöyle", Warns(set1!(4), IN_EXPRESSION)),
        (" SET $1,5 & load été", Warns(set1!(5), IN_COMMENT)),
        (" SET $1,5 + (3", Warns(set1!(5), IN_COMMENT)),
        (
            " SET $1,8 + 3 * (see below); SET $2,6",
            Warns(set1!(11), IN_COMMENT),
        ),
        (" TETRA 1 - (see below)", Warns(&[0, 0, 0, 1], IN_COMMENT)),
        (" SET $1,5 - (3) words", Is(set1!(2))),
        (" SET $1,5 - (see) words", Fails("Undefined symbol: see")),
        (" SET $1,5 // (see below)", Is(set1!(5))),
        (" SET $1,5+(3", Fails("syntax error")),
        (" SET $1,(3", Fails("unterminated group")),
        (" HALT - (see below)", Is(&[0, 0, 0, 0])),
        (" SET $1, 5 - load five", Warns(set1!(5), IN_COMMENT)),
        (
            " SET $1, 5 - load five; SET $2,6",
            Warns(set1!(5), IN_COMMENT),
        ),
        (" SET $1, 8 + 3 * load five", Warns(set1!(11), IN_COMMENT)),
        (" TETRA 1 & load five", Warns(&[0, 0, 0, 1], IN_COMMENT)),
        (
            " OCTA 1 + later words\nlater SWYM",
            Warns(&[0, 0, 0, 0, 0, 0, 1, 9, 0xfd, 0, 0, 0], IN_EXPRESSION),
        ),
        (
            "x IS 5 - later words\nlater SWYM",
            Fails("Undefined symbol: later"),
        ),
        ("x IS 5 - load five\n SET $1,x", Warns(set1!(5), IN_COMMENT)),
        (
            "x GREG 5 - later words\nlater SWYM",
            Fails("Undefined symbol: later"),
        ),
    ]);
}

#[test]
fn a_name_holds_letters_of_any_language_and_emoji() {
    check(&[
        ("döngü SET $1,5", Is(set1!(5))),
        ("şifre SET $1,5", Is(set1!(5))),
        ("循环 SET $1,5", Is(set1!(5))),
        ("🎉x SET $1,5", Is(set1!(5))),
        ("👩‍💻 SET $1,5", Is(set1!(5))),
        ("❤️ SET $1,5", Is(set1!(5))),
        ("می‌روم SET $1,5", Is(set1!(5))),
        ("ＳＥＴ SET $1,5", Is(set1!(5))),
        (" JMP 🎉x\n🎉x SWYM", Is(&[0xf0, 0, 0, 1, 0xfd, 0, 0, 0])),
        (" SET $1,5 şifre", Is(set1!(5))),
        ("2Hş SET $1,5", Fails("unknown operation: 2Hş SET $1,5")),
        (" döngü", Fails("unknown operation: döngü")),
        (
            "Loop été",
            Fails("<row>:5:6: syntax error: unknown operation: Loop été"),
        ),
        ("Loop 🎉", Fails("unknown operation: Loop 🎉")),
        ("Loop ❤ x\n SET $1,5", Is(set1!(5))),
        (" SET $1,5; été yük", Fails("unknown operation: été yük")),
        (" HALT 🎉", Is(&[0, 0, 0, 0])),
        (" TRAP şifre", Fails("Undefined symbol: şifre")),
    ]);
}

#[test]
fn rule_5_reads_a_name_in_any_script() {
    check(&[
        (
            " SET $1,5 + şifre",
            Fails("<row>:5:13: Undefined symbol: şifre"),
        ),
        (" SET $1,5 + 🎉", Fails("Undefined symbol: 🎉")),
        (
            " SET $1,5 - done 🎉",
            Warns(
                set1!(5),
                "`- done` is read as a comment: `done` is not defined",
            ),
        ),
        (" SET $1, a - b şifre", Warns(set1!(7), IN_EXPRESSION)),
        (" SET $1, a - b 🎉", Warns(set1!(7), IN_EXPRESSION)),
        (" SET $1,5 - done \u{3164}", Fails("Undefined symbol: done")),
        (" SET $1,5 - done \u{115f}", Fails("Undefined symbol: done")),
    ]);
}

#[test]
fn a_line_that_opens_with_another_visible_character_is_a_comment() {
    check(&[
        ("─────", Is(&[])),
        ("• note", Is(&[])),
        ("— note", Is(&[])),
        ("“quoted”", Is(&[])),
        ("… more", Is(&[])),
        ("→ next", Is(&[])),
        ("  → next", Is(&[])),
        ("✔ done", Is(&[])),
        ("❤ note", Is(&[])),
    ]);
}

#[test]
fn such_a_comment_warns_when_an_operation_follows_its_first_word() {
    check_no_break(&[
        ("→x SET $1,5", Warns(&[], lost!(1, "→x"))),
        ("∑ SET $1,5", Warns(&[], lost!(1, "∑"))),
        ("• SET $1,5", Warns(&[], lost!(1, "•"))),
        ("❤ SET $1,5", Warns(&[], lost!(1, "❤"))),
        ("─── HALT ───", Warns(&[], lost!(1, "───"))),
        ("  →x SET $1,5", Warns(&[], lost!(3, "→x"))),
        ("→x~SET $1,5", Warns(&[], lost!(1, "→x"))),
        ("→x INCLUDE lib.mms", Warns(&[], lost!(1, "→x"))),
        ("→x INCLUDED lib.mms", Is(&[])),
        ("~→x SET $1,5", Warns(&[], lost!(2, "→x"))),
        (" SET $1,5; →x SET $2,6", Warns(set1!(5), lost!(12, "→x"))),
        ("% → SET $1,5", Is(&[])),
        ("→x note SET $1,5", Is(&[])),
        (" SET $1,5;; →x SET $2,6", Is(set1!(5))),
        ("; →x SET $2,6", Is(&[])),
        (" SET $1,5 →x SET $2,6", Is(set1!(5))),
        ("Loop → top\n SET $1,5", Is(set1!(5))),
    ]);
    check(&[
        ("→x \u{200b}SET $1,5", Warns(&[], lost!(1, "→x"))),
        ("→x\u{a0}\u{200d} SET $1,5", Warns(&[], lost!(1, "→x"))),
        ("→x INCLUDE\u{200d} lib.mms", Warns(&[], lost!(1, "→x"))),
        ("→x INCLUDE; lib.mms", Warns(&[], lost!(1, "→x"))),
        ("→x\u{2800}SET $1,5", Warns(&[], lost!(1, "→x"))),
        ("→x\u{1}SET $1,5", Warns(&[], lost!(1, "→x"))),
        ("→x\u{2800} SET $1,5", Warns(&[], lost!(1, "→x"))),
    ]);
}

#[test]
fn an_invisible_character_in_front_of_a_statement_is_an_error() {
    check_no_break(&[
        ("~SET $1,5", Fails(before!(1))),
        ("  ~ SET $1,5", Fails(before!(3))),
        ("~döngü SWYM", Fails(before!(1))),
        ("~2H SWYM", Fails(before!(1))),
        ("~:x SWYM", Fails(before!(1))),
        ("~INCLUDE lib.mms", Fails(before!(1))),
        (" SET $1,5;~SET $2,6", Fails(before!(11))),
        (" SET $1,5 ;~ SET $2,6", Fails(before!(12))),
        ("Loop ~SET $1,5", Fails(before!(6))),
        ("Loop~SET $1,5", Fails(before!(5))),
        ("Loop ~note", Fails(before!(6))),
        ("~", Is(&[])),
        ("~% note", Is(&[])),
        ("~; SET $1,5", Is(&[])),
        ("~─────", Is(&[])),
    ]);
    check(&[
        ("\u{3000} \u{a0}", Is(&[])),
        ("\u{200b}", Is(&[])),
        (
            "\u{200b}SET $1,5",
            Fails("invisible character U+200B before"),
        ),
        (
            "\u{3000}SET $1,5",
            Fails("invisible character U+3000 before"),
        ),
        (
            "\u{feff}SET $1,5",
            Fails("invisible character U+FEFF before"),
        ),
        ("\u{c}", Is(&[])),
        ("\u{c}% note", Is(&[])),
        ("\u{c}SET $1,5", Fails("invisible character U+000C before")),
        (
            "Main \u{c}SET $1,5",
            Fails("<row>:5:6: syntax error: invisible character U+000C before the statement"),
        ),
        (
            "Main \u{b}SET $1,5",
            Fails("invisible character U+000B before"),
        ),
        (
            "Main \u{2800}SET $1,5",
            Fails("invisible character U+2800 before"),
        ),
        ("x\u{2800} SWYM", Fails("invisible character U+2800 before")),
        ("\u{2800}x SWYM", Fails("invisible character U+2800 before")),
    ]);
}

#[test]
fn an_invisible_character_that_hides_code_behind_a_statement_is_an_error() {
    check_no_break(&[
        ("TRAP ~0,1,2", Fails(hides!(6))),
        ("GREG ~5", Fails(hides!(6))),
        ("TRAP ~note", Fails(hides!(6))),
        ("BYTE 1 ~,2", Fails(hides!(8))),
        ("BYTE 1 , ~2", Fails(hides!(10))),
        ("TRAP 0 ,~1,2", Fails(hides!(9))),
        ("SET $1,5 ~+ 3", Fails(hides!(10))),
        ("SET $1,5 +~ 3", Fails(hides!(11))),
        ("SET $1,5 + ~3", Fails(hides!(12))),
        ("SET $1,5 ~; SET $2,6", Fails(hides!(10))),
        ("SET $1,5 ~; 7", Fails(hides!(10))),
        ("Loop ~(x)", Fails(hides!(6))),
        ("Loop ~$1", Fails(hides!(6))),
        ("Loop ~; SET $2,6", Fails(hides!(6))),
        ("SET $1,5 ~- done", Fails(hides!(10))),
        ("SET $1,5 ~+ a here", Fails(hides!(10))),
        ("x IS 5 ~- later words\nlater SWYM", Fails(hides!(8))),
        ("SET $1,5 ~- later words\nlater SWYM", Fails(hides!(10))),
        ("BSPEC ~5", Fails(hides!(7))),
        ("PREFIX ~foo:", Fails(hides!(8))),
        ("UNSAVE ~1,$2", Fails(hides!(8))),
        ("SAVE ~$1,0", Fails(hides!(6))),
        ("SET ~$1,5", Fails(hides!(5))),
        ("SET~$1,5", Fails(hides!(4))),
        ("SAVE~$1,0", Fails(hides!(5))),
        ("BSPEC~5", Fails(hides!(6))),
        ("PREFIX~foo:", Fails(hides!(7))),
        ("Loop~SET $1,5", Fails(before!(5))),
        ("SAVE ~% note", Fails("unknown operation: SAVE")),
    ]);
    check(&[
        (
            "TRAP \u{c}0,7,1",
            Fails("<row>:5:6: syntax error: invisible character U+000C hides the code after it"),
        ),
        (
            "SET $1,5 \u{c}; SET $2,6",
            Fails("<row>:5:10: syntax error: invisible character U+000C hides the code after it"),
        ),
        ("TRAP \u{b}0,7,1", Fails("invisible character U+000B hides")),
        (
            "TRAP \u{2800}0,7,1",
            Fails("invisible character U+2800 hides"),
        ),
        ("SET $1,2 +\r3", Fails("a carriage return within the line")),
        ("SET $1,2 +\t\u{c}3", Fails("U+000C hides")),
    ]);
}

#[test]
fn an_invisible_character_that_hides_no_code_opens_a_comment() {
    check_no_break(&[
        ("SET $1,5 ~- done here", Is(set1!(5))),
        ("SET $1,5 ~note", Is(set1!(5))),
        ("SET $1,5 ~, 6", Is(set1!(5))),
        ("SET $1,5 ~;", Is(set1!(5))),
        ("LOC 8 ~+8", Is(&[])),
        ("SET $1,5 note ~; SET $2,6", Is(set1!(5))),
        ("SET $1,5 % x ~; y", Is(set1!(5))),
        ("SET $1,5 ~❤️", Is(set1!(5))),
        ("TRAP ~", Is(&[0, 0, 0, 0])),
        ("TRAP ~% note", Is(&[0, 0, 0, 0])),
        ("TRAP ~// note", Is(&[0, 0, 0, 0])),
        ("HALT ~5", Is(&[0, 0, 0, 0])),
    ]);
    check(&[
        ("SET $1,5 \u{c}% note", Is(set1!(5))),
        ("SET $1,5 % x \u{c}; y", Is(set1!(5))),
        ("SET $1,5 \u{2800}note", Is(set1!(5))),
        (" BYTE \"\u{b}\u{c}\u{1}\u{7f}\"", Is(b"\x0b\x0c\x01\x7f")),
        (" WYDE \"\u{2800}\",'\u{c}'", Is(&[0x28, 0x00, 0x00, 0x0c])),
        (" SET $1,'\u{c}'", Is(set1!(12))),
    ]);
}

#[test]
fn an_invisible_character_that_touches_a_statement_keeps_its_message() {
    check_no_break(&[
        ("SET $1,~5", Fails("unknown operation: SET $1,")),
        (
            "SET $1,5~+ 3",
            Fails("must be separated from the statement by a blank"),
        ),
        (
            "TRAP~0,1,2",
            Fails("must be separated from the statement by a blank"),
        ),
    ]);
    check(&[
        (
            "HALT\u{200d}",
            Fails("must be separated from the statement by a blank"),
        ),
        (
            "HALT\u{200c} note",
            Fails("must be separated from the statement by a blank"),
        ),
    ]);
}

fn parse_with_warnings(mut assembler: MMixAssembler) -> (Result<(), String>, Vec<String>) {
    let parsed = assembler.parse();
    (parsed, assembler.warnings().to_vec())
}

/// Asserts that `source`, printed as the preprocessor reads it, parses to
/// `direct`.
fn assert_printed_source_agrees(source: String, direct: &(Result<(), String>, Vec<String>)) {
    let mut preprocessor = Preprocessor::new();
    preprocessor.add_source(source.clone(), "<row>");
    let mut printed = Vec::new();
    preprocessor.write_to(&mut printed).expect("write to a Vec");
    let printed = String::from_utf8(printed).expect("source is UTF-8");
    assert_eq!(
        &parse_with_warnings(MMixAssembler::new(&printed, "<row>")),
        direct,
        "{source:?}"
    );
}

#[test]
fn every_control_character_and_the_blank_braille_pattern_are_invisible() {
    let invisible = (0..=0x9f_u8)
        .map(char::from)
        .filter(|c| c.is_control() && !matches!(c, '\t' | '\n' | '\r'))
        .chain(['\u{2800}']);
    for character in invisible {
        let code = u32::from(character);
        let before = format!("invisible character U+{code:04X} before the statement");
        let hides = format!("invisible character U+{code:04X} hides the code after it");
        let [.., high, low] = code.to_be_bytes();
        for (line, bytes) in [
            (
                format!(" BYTE \"{character}\""),
                character.to_string().into_bytes(),
            ),
            (format!(" SET $1,'{character}'"), vec![0xe3, 1, high, low]),
            (format!("SET $1,5 {character}note"), vec![0xe3, 1, 0, 5]),
            (format!("SET $1,5 % x {character}; y"), vec![0xe3, 1, 0, 5]),
        ] {
            assert_eq!(
                assemble(&line),
                Ok((whole_tetras(&bytes), Vec::new())),
                "{line:?}"
            );
        }
        for (line, expected) in [
            (format!("Main {character}SET $1,5"), Some(&before)),
            (format!("x{character}y SWYM"), Some(&before)),
            (format!("TRAP {character}0,7,1"), Some(&hides)),
            (format!("SET $1,5 {character}; SET $2,6"), Some(&hides)),
            (format!("{character}"), None),
            (format!("{character}% note"), None),
            (format!("SET $1,5 {character}note"), None),
            (format!("SET $1,5 {character}% note"), None),
            (format!("SET $1,5 % x {character}; y"), None),
        ] {
            let source = format!("% top\n{line}\n");
            let direct = parse_with_warnings(MMixAssembler::new(&source, "<row>"));
            match expected {
                Some(message) => assert!(
                    matches!(&direct.0, Err(error) if error.contains(message.as_str())),
                    "{line:?}: {direct:?}"
                ),
                None => assert_eq!(direct, (Ok(()), Vec::new()), "{line:?}"),
            }
            assert_printed_source_agrees(source, &direct);
        }
    }
}
