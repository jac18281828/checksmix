//! Tests for the PREFIX and data-unit-warning directives.

use super::*;

// ---- PREFIX directive tests ----

#[test]
fn test_prefix_qualifies_unqualified_symbol() {
    let src = "\
            PREFIX Sub_\n\
            Bar IS 5\n";
    let mut asm = MMixAssembler::new(src, "<test>");
    asm.parse().unwrap();
    assert_eq!(
        asm.symbols.get("Sub_Bar").copied(),
        Some(SymbolType::Constant(5))
    );
    assert!(!asm.symbols.contains_key("Bar"));
}

#[test]
fn test_prefix_colon_opts_out() {
    let src = "\
            PREFIX Sub_\n\
            :Foo IS 9\n";
    let mut asm = MMixAssembler::new(src, "<test>");
    asm.parse().unwrap();
    // A leading ':' opts out of the active PREFIX and, at the root, is
    // stored without the colon.
    assert_eq!(
        asm.symbols.get("Foo").copied(),
        Some(SymbolType::Constant(9))
    );
    assert!(!asm.symbols.contains_key(":Foo"));
    assert!(!asm.symbols.contains_key("Sub_:Foo"));
    assert!(!asm.symbols.contains_key("Sub_Foo"));
}

#[test]
fn test_prefix_persists_across_files() {
    // PREFIX set in file A applies to definitions in file B.
    let a = "PREFIX P_\n";
    let b = "\
            LOC #100\n\
            Bar HALT\n";
    let mut asm = MMixAssembler::new(a, "a.mms");
    asm.add_source(b, "b.mms");
    asm.parse().unwrap();
    assert_eq!(asm.labels.get("P_Bar").copied(), Some(0x100));
    assert!(!asm.labels.contains_key("Bar"));
}

#[test]
fn test_prefix_reset_to_global() {
    // `PREFIX :` makes unqualified names resolve under the global root.
    let src = "\
            PREFIX P_\n\
            Bar IS 1\n\
            PREFIX :\n\
            Baz IS 2\n";
    let mut asm = MMixAssembler::new(src, "<test>");
    asm.parse().unwrap();
    assert_eq!(
        asm.symbols.get("P_Bar").copied(),
        Some(SymbolType::Constant(1))
    );
    assert_eq!(
        asm.symbols.get("Baz").copied(),
        Some(SymbolType::Constant(2))
    );
}

// ---- The data-unit warning channel ----------------------------------

#[test]
fn test_data_unit_overflow_warns_and_keeps_low_bytes() {
    let mut asm = MMixAssembler::new("BYTE 300", "<test>");
    asm.parse().unwrap();
    assert_eq!(asm.instructions[0].1, MMixInstruction::BYTE(0x2C));
    assert_eq!(
        asm.warnings(),
        ["<test>:1:6: warning: value 300 does not fit in a byte; \
              its low byte assembles"]
    );

    let mut asm = MMixAssembler::new("WYDE #12345", "<test>");
    asm.parse().unwrap();
    assert_eq!(asm.instructions[0].1, MMixInstruction::WYDE(0x2345));
    assert_eq!(
        asm.warnings(),
        ["<test>:1:6: warning: value 74565 does not fit in a wyde; \
              its low wyde assembles"]
    );

    let mut asm = MMixAssembler::new("TETRA #100000000", "<test>");
    asm.parse().unwrap();
    assert_eq!(asm.instructions[0].1, MMixInstruction::TETRA(0));
    assert_eq!(
        asm.warnings(),
        [
            "<test>:1:7: warning: value 4294967296 does not fit in a tetra; \
              its low tetra assembles"
        ]
    );

    let mut asm = MMixAssembler::new("BYTE -1", "<test>");
    asm.parse().unwrap();
    assert_eq!(
        asm.warnings(),
        ["<test>:1:6: warning: value -1 does not fit in a byte; \
              its low byte assembles"]
    );

    for src in ["BYTE 255", "OCTA -1"] {
        let mut asm = MMixAssembler::new(src, "<test>");
        asm.parse().unwrap();
        assert!(asm.warnings().is_empty(), "{src:?} should not warn");
    }
}

#[test]
fn test_data_unit_overflow_quotes_a_non_literal_operand_as_written() {
    let mut asm = MMixAssembler::new("BYTE 0-#100", "<test>");
    asm.parse().unwrap();
    assert_eq!(
        asm.warnings(),
        ["<test>:1:6: warning: value 0-#100 does not fit in a byte; \
              its low byte assembles"]
    );
}

#[test]
fn test_data_list_two_overflowing_items_warn_in_order_once_each() {
    let mut asm = MMixAssembler::new("BYTE 300,300", "<test>");
    asm.parse().unwrap();
    assert_eq!(
        asm.warnings(),
        [
            "<test>:1:6: warning: value 300 does not fit in a byte; \
                 its low byte assembles",
            "<test>:1:10: warning: value 300 does not fit in a byte; \
                 its low byte assembles",
        ]
    );
}

#[test]
fn test_warnings_reports_only_the_last_parse() {
    let mut asm = MMixAssembler::new("BYTE 300", "<test>");
    asm.parse().unwrap();
    asm.parse().unwrap();
    assert_eq!(asm.warnings().len(), 1);
}

#[test]
fn test_data_item_two_overflowing_values_warn_twice_at_its_column() {
    let mut asm = MMixAssembler::new(r#"BYTE 300+"ab"+300"#, "<test>");
    asm.parse().unwrap();
    assert_eq!(
        asm.warnings(),
        [
            "<test>:1:6: warning: value 397 does not fit in a byte; \
                 its low byte assembles",
            "<test>:1:6: warning: value 398 does not fit in a byte; \
                 its low byte assembles",
        ]
    );
}

#[test]
fn test_string_character_overflow_warns_at_its_opening_quote() {
    let mut asm = MMixAssembler::new(r#"BYTE "a"+300"#, "<test>");
    asm.parse().unwrap();
    assert_eq!(asm.instructions[0].1, MMixInstruction::BYTE(141));
    assert_eq!(
        asm.warnings(),
        ["<test>:1:6: warning: value 397 does not fit in a byte; \
              its low byte assembles"]
    );
}

#[test]
fn a_string_cannot_cross_a_line() {
    for ending in ["\n", "\r\n"] {
        for next_line in ["cd\"", "% cd\"", "\""] {
            let source = format!("Main BYTE \"ab{ending}{next_line}{ending}");
            assert_eq!(
                assemble_err(&source),
                "<test>:1:11: syntax error: expected data_value",
                "{source:?}"
            );
        }
    }
}

#[test]
fn test_string_character_above_ffff_warns_as_a_wyde_overflow() {
    let mut asm = MMixAssembler::new("WYDE \"😀\"", "<test>");
    asm.parse().unwrap();
    assert_eq!(asm.instructions.len(), 1);
    assert_eq!(asm.instructions[0].1, MMixInstruction::WYDE(0xF600));
    assert_eq!(
        asm.warnings(),
        ["<test>:1:6: warning: value 128512 does not fit in a wyde; \
              its low wyde assembles"]
    );
}

// ---- Data directives with no value ----

const DATA_DIRECTIVES: [(&str, u64); 4] = [("BYTE", 1), ("WYDE", 2), ("TETRA", 4), ("OCTA", 8)];

fn assert_same_code(bare: &str, explicit: &str) {
    let (bare_asm, explicit_asm) = (assembled(bare), assembled(explicit));
    assert_eq!(
        format!("{:?}", bare_asm.instructions),
        format!("{:?}", explicit_asm.instructions),
        "{bare:?}"
    );
    assert!(bare_asm.warnings().is_empty(), "{bare:?}");
}

#[test]
fn a_bare_data_directive_assembles_as_one_zero() {
    for (directive, _) in DATA_DIRECTIVES {
        for label in ["", "Here "] {
            for tail in ["", " ", "\n", "\r\n", " % note", "% 1,2\n"] {
                assert_same_code(
                    &format!("{label}{directive}{tail}"),
                    &format!("{label}{directive} 0\n"),
                );
            }
            for separator in [";", " ; "] {
                assert_same_code(
                    &format!("{label}{directive}{separator}BYTE 7"),
                    &format!("{label}{directive} 0;BYTE 7"),
                );
            }
        }
    }
}

/// The references come first, so they read the sizes pass 1 counted.
#[test]
fn labels_around_a_bare_data_directive_hold_their_aligned_addresses() {
    for (directive, width) in DATA_DIRECTIVES {
        let asm = assembled(&format!(
            " LOC #100\n BYTE Here-#100,Next-#100,0\nHere {directive}\nNext BYTE 7"
        ));
        let here = 3u64.next_multiple_of(width);
        let next = here + width;
        assert_eq!(asm.instructions[3].0, 0x100 + here, "{directive}");
        assert_eq!(asm.instructions[4].0, 0x100 + next, "{directive}");
        assert_eq!(
            format!("{:?}", &asm.instructions[..2]),
            format!(
                "{:?}",
                [
                    (0x100u64, MMixInstruction::BYTE(here as u8)),
                    (0x101u64, MMixInstruction::BYTE(next as u8)),
                ]
            ),
            "{directive}"
        );
    }
}

#[test]
fn a_data_directive_with_a_value_missing_from_its_list_is_an_error() {
    for (directive, _) in DATA_DIRECTIVES {
        for operands in [",1", "1,", "1,,2", ","] {
            let source = format!("Main {directive} {operands}\n");
            let error = assemble_err(&source);
            assert!(error.contains("syntax error"), "{source:?}: {error}");
        }
    }
}
