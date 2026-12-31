use super::*;
use std::path::Path;
use std::time::{Duration, Instant};

const NAMES: [&str; 9] = [
    "döngü",
    "şifre",
    "循环",
    "🎉x",
    "👩‍💻",
    "❤️",
    "🤷🏽‍♀️",
    "🇹🇷",
    "می‌روم",
];

const NBSP: char = '\u{A0}';

const INVISIBLE_IN_NAMES: [char; 9] = [
    '\u{200C}',
    '\u{200D}',
    '\u{FE0F}',
    '\u{34F}',
    '\u{180B}',
    '\u{115F}',
    '\u{3164}',
    '\u{E0061}',
    '\u{E0100}',
];

fn warnings(source: &str) -> Vec<String> {
    assembled(source).warnings().to_vec()
}

fn printed(source: &str) -> String {
    let mut preprocessor = Preprocessor::new();
    preprocessor.add_source(source, "<test>");
    let mut out = Vec::new();
    preprocessor.write_to(&mut out).unwrap();
    String::from_utf8(out).unwrap()
}

fn is_name(text: &str) -> bool {
    let mut asm = MMixAssembler::new(&format!("{text}\tSWYM\n"), "<test>");
    asm.parse().is_ok() && asm.labels.contains_key(text)
}

#[test]
fn a_name_in_any_script_labels_and_is_used_before_and_after() {
    let program = |name: &str| format!("\tJMP\t{name}\n{name}\tSWYM\n\tJMP\t{name}\n");
    let ascii = assembled(&program("loop"));

    for name in NAMES {
        let asm = assembled(&program(name));

        assert_eq!(asm.instructions, ascii.instructions, "{name}");
        assert_eq!(asm.labels.get(name), Some(&4), "{name}");
    }
}

#[test]
fn a_name_in_any_script_names_a_value_and_a_register() {
    let program = |value: &str, base: &str, register: &str| {
        format!(
            "{value}\tIS\t7\n{register}\tIS\t$3\n{base}\tGREG\t{value}\n\
             \tSET\t{register},{value}\n\tADDU\t{register},{base},{value}\n"
        )
    };
    let ascii = assembled(&program("value", "base", "r"));

    for name in NAMES {
        let asm = assembled(&program(
            &format!("{name}a"),
            &format!("{name}b"),
            &format!("{name}c"),
        ));

        assert_eq!(asm.instructions, ascii.instructions, "{name}");
        assert_eq!(asm.greg_inits, ascii.greg_inits, "{name}");
    }
}

#[test]
fn a_prefix_and_a_colon_name_take_any_script() {
    for name in NAMES {
        let source = format!(
            "\tPREFIX\t{name}:\n{name}\tSWYM\n:{name}:kök\tSWYM\n\tPREFIX\t:\n\
             \tJMP\t{name}:{name}\n\tJMP\t:{name}:kök\n"
        );
        let asm = assembled(&source);

        assert_eq!(asm.labels.get(&format!("{name}:{name}")), Some(&0));
        assert_eq!(asm.labels.get(&format!("{name}:kök")), Some(&4));
        assert_eq!(asm.instructions.len(), 4, "{name}");
    }
}

#[test]
fn a_name_that_opens_with_a_mnemonic_is_a_label() {
    for name in ["HALTı", "SET🎉", "ADDé\u{200C}x", "LOC循", "ISé"] {
        let source = format!("{name}\tSET\t$1,5\n");
        assert_eq!(assembled(&source).labels.get(name), Some(&0), "{name}");
    }
}

#[test]
fn a_local_label_followed_by_a_letter_is_an_error() {
    assert_eq!(
        assemble_err("2Hş\tSWYM\n"),
        "<test>:1:1: syntax error: unknown operation: 2Hş\tSWYM"
    );
}

#[test]
fn a_column_after_a_name_counts_characters() {
    assert_eq!(
        assemble_err("👩‍💻x\tSET\t$1,yok\n"),
        "<test>:1:13: Undefined symbol: yok"
    );
    assert_eq!(
        assemble_err("döngü\tSET\t$1,yok\n"),
        "<test>:1:14: Undefined symbol: yok"
    );
}

#[test]
fn a_picture_is_a_name_and_a_text_symbol_is_none() {
    for name in [
        "❤️",
        "©️",
        "☝🏽",
        "🏽",
        "🏴\u{E0067}\u{E0062}\u{E007F}",
        "é\u{200D}❤",
        "x1️⃣",
        "x1\u{FE0F}\u{20E3}\u{200D}",
        "x1\u{20E3}\u{200D}",
        "☝️\u{20E3}",
        "ℹ",
    ] {
        assert!(is_name(name), "{name:?}");
    }
    for text in ["❤", "©", "✔", "→", "─", "■", "∑", "x❤"] {
        assert!(!is_name(text), "{text:?}");
    }
}

#[test]
fn marks_joiners_and_digits_continue_a_name_and_start_none() {
    for part in ["\u{301}", "٣", "७", "7"] {
        assert!(is_name(&format!("x{part}")), "{part:?}");
    }
    for part in ["\u{301}", "٣", "७"] {
        let source = format!("{part}x\tSET\t$1,5\n");
        assert!(assembled(&source).instructions.is_empty(), "{part:?}");
    }
}

#[test]
fn an_invisible_character_belongs_to_a_name_only_behind_a_visible_one_outside_ascii() {
    for invisible in INVISIBLE_IN_NAMES {
        for name in ["é", "循", "🎉"] {
            assert!(is_name(&format!("{name}{invisible}")), "{invisible:?}");
        }
        for word in ["HALT", "TRAP", "SET", "Loop", "éa"] {
            let mut asm = MMixAssembler::new(&format!("{word}{invisible}\n"), "<test>");
            assert!(asm.parse().is_err(), "{word}{invisible:?}");
        }
        assert_eq!(
            assemble_err(&format!("{invisible}x\tSET\t$1,5\n")),
            format!(
                "<test>:1:1: syntax error: invisible character U+{:04X} before the statement; \
                 delete it or type a space",
                u32::from(invisible)
            )
        );
    }
}

#[test]
fn a_long_line_with_invisible_characters_takes_linear_time() {
    let start = Instant::now();
    for line in [
        format!("\tSET\t$1,5 {}", format!("note{NBSP}").repeat(4_000)),
        format!("\tSET\t$1,5 {}{NBSP}", "x, ".repeat(4_000)),
        format!("{}SET\t$1,5", NBSP.to_string().repeat(4_000)),
    ] {
        let mut asm = MMixAssembler::new(&line, "<test>");
        assert_eq!(asm.parse().is_err(), line.starts_with(NBSP));
        assert!(start.elapsed() < Duration::from_secs(2), "{line:.40}");
    }
}

#[test]
fn names_compare_character_by_character() {
    for (defined, used) in [("\u{E9}", "e\u{301}"), ("a", "\u{430}"), ("şifre", "Şifre")] {
        assert_eq!(
            assemble_err(&format!("{defined}\tSWYM\n\tJMP\t{used}\n")),
            format!("<test>:2:6: Undefined symbol: {used}")
        );
    }
    assert_eq!(assembled("ＳＥＴ\tSWYM\n").labels.get("ＳＥＴ"), Some(&0));
}

#[test]
fn every_operation_after_a_stray_first_word_warns() {
    let mut operations = 0;
    for line in include_str!("../../mmixal.pest").lines() {
        if !line.starts_with("mnemonic_") && !line.starts_with("directive_") {
            continue;
        }
        let Some(operation) = line.split('"').nth(1) else {
            continue;
        };
        let source = format!("→x {operation}\n");

        assert_eq!(
            warnings(&source),
            ["<test>:1:1: warning: `→x` cannot be a label, so the rest of the line is a comment"],
            "{operation}"
        );
        assert_eq!(printed(&source), format!("# 1 \"<test>\"\n{source}"));
        operations += 1;
    }
    assert!(operations > 200, "{operations}");
}

#[test]
fn write_to_keeps_lines_that_warn_or_fail_and_drops_the_rest() {
    let source = format!(
        "─────\n• note\n→x SET $1,5\n{NBSP}% note\n{NBSP}SET $1,5\n\
         {NBSP}→y SET $1,5\n% → SET $1,5\ndöngü SWYM\n🎉 SWYM\n"
    );

    assert_eq!(
        printed(&source),
        format!(
            "# 3 \"<test>\"\n→x SET $1,5\n# 5 \"<test>\"\n{NBSP}SET $1,5\n\
             {NBSP}→y SET $1,5\n# 8 \"<test>\"\ndöngü SWYM\n🎉 SWYM\n"
        )
    );
}

#[test]
fn printed_source_gives_the_messages_the_source_gives() {
    for source in [
        "% top\n─────\n\t→x SET $1,5\n SET $1,5; ∑ SET $2,6\n".to_string(),
        format!("% top\n─────\n{NBSP}SET $1,5\n"),
        format!("% top\n SET $1,5 {NBSP}; SET $2,6\n"),
    ] {
        let original = MMixAssembler::new(&source, "<test>");
        let reread = MMixAssembler::new(&printed(&source), "<test>");
        let outcome = |mut asm: MMixAssembler| {
            let parsed = asm.parse();
            (parsed, asm.warnings().to_vec())
        };

        let expected = outcome(original);
        assert!(expected.0.is_err() || !expected.1.is_empty(), "{source:?}");
        assert_eq!(outcome(reread), expected, "{source:?}");
    }
}

#[test]
fn an_include_behind_an_invisible_character_includes_nothing() {
    for before in [
        '\u{1}', '\u{C}', '\u{80}', '\u{A0}', '\u{2800}', '\u{3000}', '\u{200B}', '\u{FEFF}',
    ] {
        let mut preprocessor = Preprocessor::new();
        preprocessor
            .add_source_with_includes(
                format!("SWYM\n{before}INCLUDE lib.mms\n"),
                "root.mms",
                Path::new(""),
                &fixture_reader(vec![]),
            )
            .unwrap();
        let mut asm = MMixAssembler::from_preprocessor(preprocessor);

        assert_eq!(
            asm.parse(),
            Err(format!(
                "root.mms:2:1: syntax error: invisible character U+{:04X} before the \
                 statement; delete it or type a space",
                u32::from(before)
            ))
        );
    }
}

#[test]
fn a_hidden_name_that_a_later_line_defines_is_hidden_code() {
    let line = format!("\tSET\t$1,5 {NBSP}- later words\n");
    let hidden = "<test>:1:11: syntax error: invisible character U+00A0 hides the code after it; \
                  delete it or type a space";

    assert_eq!(assemble_err(&format!("{line}later\tSWYM\n")), hidden);
    assert!(warnings(&line).is_empty());
}
