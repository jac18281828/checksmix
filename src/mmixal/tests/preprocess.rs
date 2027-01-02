//! Tests for the [`Preprocessor`]: `INCLUDE`, line directives, dropped lines,
//! the printed form and the pieces the assembler parses.

use super::*;
use std::cell::RefCell;
use std::io;
use std::path::{Path, PathBuf};
use std::thread;

/// `root`, read as `name`, with every `INCLUDE` expanded from `files`.
fn expanded(name: &str, root: &str, files: Vec<(&str, &str)>) -> Preprocessor {
    let mut source = Preprocessor::new();
    source
        .add_source_with_includes(root, name, Path::new(""), &fixture_reader(files))
        .unwrap();
    source
}

fn written(source: &Preprocessor) -> String {
    let mut out = Vec::new();
    source.write_to(&mut out).unwrap();
    String::from_utf8(out).unwrap()
}

fn assembled(source: Preprocessor) -> MMixAssembler {
    let mut asm = MMixAssembler::from_preprocessor(source);
    asm.parse().unwrap();
    asm
}

fn error_of(source: Preprocessor) -> String {
    MMixAssembler::from_preprocessor(source)
        .parse()
        .expect_err("the source must be rejected")
}

/// Everything an assembly reports.
#[derive(Debug, PartialEq)]
struct Outcome {
    error: Option<String>,
    warnings: Vec<String>,
    object: Vec<u8>,
    locations: Vec<(u64, SourceLoc)>,
}

fn outcome(source: Preprocessor, piece_size: usize) -> Outcome {
    let mut asm = MMixAssembler::from_preprocessor(source);
    asm.piece_size = piece_size;
    let error = asm.parse().err();
    let locations = asm
        .instructions
        .iter()
        .filter_map(|(addr, _)| asm.source_loc(*addr).map(|loc| (*addr, loc.clone())))
        .collect();
    Outcome {
        error,
        warnings: asm.warnings().to_vec(),
        object: asm.generate_object_code(),
        locations,
    }
}

// --- INCLUDE ---

#[test]
fn an_include_places_the_included_lines_before_the_later_host_lines() {
    let source = expanded(
        "root.mms",
        "INCLUDE lib.mms\nOCTA 2\n",
        vec![("lib.mms", "OCTA 1\n")],
    );

    assert_eq!(
        written(&source),
        "# 1 \"lib.mms\"\nOCTA 1\n# 2 \"root.mms\"\nOCTA 2\n"
    );
}

#[test]
fn included_lines_carry_the_included_files_own_name() {
    let asm = assembled(expanded(
        "root.mms",
        "INCLUDE lib.mms\nOCTA 2\n",
        vec![("lib.mms", "OCTA 1\n")],
    ));

    assert_eq!(&*asm.source_loc(0).unwrap().file, "lib.mms");
    assert_eq!(&*asm.source_loc(8).unwrap().file, "root.mms");
}

#[test]
fn host_line_numbers_stay_absolute_after_an_include() {
    let asm = assembled(expanded(
        "root.mms",
        "% a\nINCLUDE lib.mms\nBYTE 0\n",
        vec![("lib.mms", "OCTA 1\n")],
    ));

    assert_eq!(asm.addr_for_line("root.mms", 3), Some(8));
}

#[test]
fn a_source_of_include_lines_holds_what_they_include() {
    let reader = fixture_reader(vec![("lib.mms", "SWYM\n")]);

    let contributed = Preprocessor::new().add_source_with_includes(
        "INCLUDE lib.mms\n",
        "root.mms",
        Path::new(""),
        &reader,
    );

    assert_eq!(contributed, Ok(true));
}

#[test]
fn a_file_included_twice_expands_twice() {
    let source = expanded(
        "root.mms",
        "INCLUDE lib.mms\nINCLUDE lib.mms\n",
        vec![("lib.mms", "SWYM\n")],
    );

    assert_eq!(
        written(&source),
        "# 1 \"lib.mms\"\nSWYM\n# 1 \"lib.mms\"\nSWYM\n"
    );
}

#[test]
fn a_file_without_a_final_newline_keeps_its_last_line_apart() {
    let asm = assembled(expanded(
        "root.mms",
        "INCLUDE lib.mms\nY SWYM\n",
        vec![("lib.mms", "X SWYM")],
    ));

    for (label, address, file, line) in [("X", 0, "lib.mms", 1), ("Y", 4, "root.mms", 2)] {
        assert_eq!(asm.labels[label], address, "{label}");
        let loc = asm.source_loc(address).unwrap();
        assert_eq!((&*loc.file, loc.line), (file, line), "{label}");
    }
}

#[test]
fn a_nested_include_resolves_against_the_including_files_directory() {
    let mut source = Preprocessor::new();
    let reader = fixture_reader(vec![
        ("a/sub/b.mms", "INCLUDE c.mms\nOCTA 2\n"),
        ("a/sub/c.mms", "OCTA 3\n"),
    ]);
    source
        .add_source_with_includes(
            "INCLUDE sub/b.mms\nOCTA 1\n",
            "a/root.mms",
            Path::new("a"),
            &reader,
        )
        .unwrap();

    let c = Path::new("a").join("sub").join("c.mms");
    assert!(written(&source).starts_with(&format!("# 1 \"{}\"\nOCTA 3\n", c.display())));
}

#[test]
fn an_include_cycle_is_an_error() {
    let reader = fixture_reader(vec![
        ("a.mms", "INCLUDE b.mms\n"),
        ("b.mms", "INCLUDE a.mms\n"),
    ]);
    let err = Preprocessor::new()
        .add_source_with_includes("INCLUDE a.mms\n", "driver.mms", Path::new(""), &reader)
        .unwrap_err();

    assert!(err.contains("cycle"));
    assert!(err.contains("a.mms"));
    assert!(err.contains("b.mms"));
}

#[test]
fn dot_dot_cancels_only_a_name() {
    for (base, operand, expected) in [
        ("", "../../x.mms", "../../x.mms"),
        ("", "a/b/../../x.mms", "x.mms"),
        ("", "a/../../x.mms", "../x.mms"),
        ("", "../a/./../x.mms", "../x.mms"),
        ("", "/../x.mms", "/x.mms"),
        ("..", "../x.mms", "../../x.mms"),
    ] {
        let asked = RefCell::new(Vec::new());
        let reader = |path: &Path| {
            asked.borrow_mut().push(path.to_path_buf());
            Ok("SWYM\n".to_string())
        };

        Preprocessor::new()
            .add_source_with_includes(
                format!("INCLUDE {operand}\n"),
                "root.mms",
                Path::new(base),
                &reader,
            )
            .unwrap();

        assert_eq!(
            asked.into_inner(),
            [PathBuf::from(expected)],
            "{operand} from '{base}'"
        );
    }
}

#[test]
fn a_cycle_through_dot_dot_is_still_a_cycle() {
    let reader = fixture_reader(vec![
        ("../p.mms", "INCLUDE q.mms\n"),
        ("../q.mms", "INCLUDE x/../p.mms\n"),
    ]);

    let err = Preprocessor::new()
        .add_source_with_includes("INCLUDE ../p.mms\n", "root.mms", Path::new(""), &reader)
        .unwrap_err();

    let p = Path::new("..").join("p.mms");
    let q = Path::new("..").join("q.mms");
    assert_eq!(
        err,
        format!(
            "{}:1:1: include cycle detected: {} -> {} -> {}",
            q.display(),
            p.display(),
            q.display(),
            p.display(),
        )
    );
}

/// Expands a root that starts a chain of `depth` nested includes, the files
/// named `1` to `depth` and the last holding `last`, on a thread with the 1 MB
/// stack a WebAssembly build has.
fn include_chain(depth: usize, last: &'static str) -> Result<bool, String> {
    let expand = move || {
        let reader = |path: &Path| {
            let at: usize = path.to_str().unwrap().parse().unwrap();
            Ok(if at < depth {
                format!("INCLUDE {}\n", at + 1)
            } else {
                last.to_string()
            })
        };
        Preprocessor::new().add_source_with_includes(
            "INCLUDE 1\n",
            "root.mms",
            Path::new(""),
            &reader,
        )
    };
    thread::Builder::new()
        .stack_size(1 << 20)
        .spawn(expand)
        .unwrap()
        .join()
        .unwrap()
}

#[test]
fn includes_nest_two_hundred_files_deep() {
    assert_eq!(include_chain(200, "SWYM\n"), Ok(true));
}

#[test]
fn an_include_nested_more_than_two_hundred_files_deep_is_an_error() {
    assert_eq!(
        include_chain(201, "SWYM\n"),
        Err("200:1:1: INCLUDE nested more than 200 files deep".to_string())
    );
}

#[test]
fn a_cycle_of_two_hundred_files_is_still_a_cycle() {
    let err = include_chain(200, "INCLUDE 1\n").unwrap_err();

    assert!(
        err.starts_with("200:1:1: include cycle detected: 1 -> 2 -> "),
        "{err}"
    );
}

#[test]
fn a_file_included_many_times_at_one_level_is_not_nested() {
    let root = "INCLUDE lib.mms\n".repeat(201);

    let source = expanded("root.mms", &root, vec![("lib.mms", "SWYM\n")]);

    assert_eq!(written(&source).matches("SWYM").count(), 201);
}

#[test]
fn a_missing_include_is_an_error_not_a_panic() {
    let err = Preprocessor::new()
        .add_source_with_includes(
            "INCLUDE missing.mms\n",
            "root.mms",
            Path::new(""),
            &fixture_reader(vec![]),
        )
        .unwrap_err();

    assert!(err.contains("missing.mms"));
}

#[test]
fn a_failed_include_leaves_the_preprocessor_unchanged() {
    let mut source = Preprocessor::new();
    source.add_source("SWYM\n", "first.mms");
    let before = written(&source);

    let reader = fixture_reader(vec![("lib.mms", "HALT\n")]);
    source
        .add_source_with_includes(
            "HALT\nINCLUDE lib.mms\nINCLUDE gone.mms\n",
            "root.mms",
            Path::new(""),
            &reader,
        )
        .unwrap_err();

    assert_eq!(written(&source), before);
    assert_eq!(source.source_text("lib.mms", 1), None);
    assert_eq!(source.source_text("root.mms", 1), None);
    let mut alone = MMixAssembler::new("SWYM\n", "first.mms");
    alone.parse().unwrap();
    assert_eq!(assembled(source).instructions, alone.instructions);
}

#[test]
fn source_with_no_include_prints_as_written() {
    let source = expanded("root.mms", "OCTA 1\nOCTA 2", vec![]);

    assert_eq!(written(&source), "# 1 \"root.mms\"\nOCTA 1\nOCTA 2\n");
}

#[test]
fn include_is_recognized_in_upper_case_only() {
    let files = vec![("lib.mms", "OCTA 1\n")];
    let lower = expanded("root.mms", "include lib.mms  % pull it in\n", files.clone());
    let quoted = expanded("root.mms", "INCLUDE \"lib.mms\"\n", files);

    assert_eq!(
        written(&lower),
        "# 1 \"root.mms\"\ninclude lib.mms  % pull it in\n"
    );
    assert_eq!(written(&quoted), "# 1 \"lib.mms\"\nOCTA 1\n");
}

#[test]
fn add_source_leaves_an_include_line_for_the_assembler_to_reject() {
    let mut asm = MMixAssembler::new("INCLUDE lib.mms\n", "root.mms");

    let err = asm.parse().unwrap_err();

    assert!(err.contains("unknown operation: INCLUDE lib.mms"), "{err}");
}

#[test]
fn an_include_resolves_against_the_real_file_not_the_directives() {
    let reader = fixture_reader(vec![("lib.mms", "HALT\n")]);
    let mut source = Preprocessor::new();
    source
        .add_source_with_includes(
            "# 1 \"sub/other.mms\"\nINCLUDE lib.mms\n",
            "root.mms",
            Path::new(""),
            &reader,
        )
        .unwrap();

    assert_eq!(&*assembled(source).source_loc(0).unwrap().file, "lib.mms");
}

#[test]
fn an_include_error_reports_the_position_a_directive_gives() {
    let err = Preprocessor::new()
        .add_source_with_includes(
            "# 5:3 \"x.mms\"\n INCLUDE missing.mms\n",
            "root.mms",
            Path::new(""),
            &fixture_reader(vec![]),
        )
        .unwrap_err();

    assert_eq!(
        err,
        "x.mms:5:4: cannot read included file 'missing.mms': no such fixture file"
    );
}

#[test]
fn an_include_path_ends_before_the_rest_of_its_line() {
    let files = vec![("lib.mms", "OCTA 1\n"), ("my lib.mms", "OCTA 1\n")];

    for (line, included) in [
        ("INCLUDE lib.mms words after it", "lib.mms"),
        ("INCLUDE lib.mms // note", "lib.mms"),
        ("INCLUDE lib.mms%note", "lib.mms"),
        ("INCLUDE \"my lib.mms\" // note", "my lib.mms"),
    ] {
        let source = expanded("root.mms", line, files.clone());
        assert_eq!(
            written(&source),
            format!("# 1 \"{included}\"\nOCTA 1\n"),
            "{line:?}"
        );
    }
}

#[test]
fn a_semicolon_after_an_include_path_fails_as_an_unreadable_file() {
    for line in [
        "INCLUDE lib.mms;",
        "INCLUDE lib.mms ; HALT",
        "INCLUDE \"lib.mms\" ; HALT",
        "INCLUDE lib.mms \u{200B}; HALT",
        "INCLUDE lib.mms \u{A0}\u{200D} ; HALT",
        "INCLUDE \"lib.mms\"\u{200B}; HALT",
    ] {
        let err = Preprocessor::new()
            .add_source_with_includes(
                line,
                "root.mms",
                Path::new(""),
                &fixture_reader(vec![("lib.mms", "SWYM\n")]),
            )
            .unwrap_err();
        assert!(err.contains("cannot read included file"), "{line:?}: {err}");
    }
}

// --- leading byte order mark ---

const BOM: &str = "\u{FEFF}";

/// `root.mms` with `lib.mms` holding `lib` and `inner.mms` holding `OCTA 2`.
fn expand(root: &str, lib: &str) -> Preprocessor {
    expanded(
        "root.mms",
        root,
        vec![("lib.mms", lib), ("inner.mms", "OCTA 2\n")],
    )
}

#[test]
fn a_leading_byte_order_mark_leaves_the_first_line_in_force() {
    let plain = "LOC #100\nMain SETL $1,5\n";
    let mut with_mark = MMixAssembler::new(&format!("{BOM}{plain}"), "<test>");
    with_mark.parse().unwrap();
    let mut without_mark = MMixAssembler::new(plain, "<test>");
    without_mark.parse().unwrap();

    assert_eq!(with_mark.instructions, without_mark.instructions);
    assert_eq!(with_mark.instructions[0].0, 0x100);
    assert_eq!(with_mark.labels.get("Main"), Some(&0x100));
}

#[test]
fn a_first_line_error_names_the_same_column_with_or_without_a_byte_order_mark() {
    let plain = "SET $1,-010\n";
    let with_mark = assemble_err(&format!("{BOM}{plain}"));

    assert_eq!(with_mark, assemble_err(plain));
    assert!(with_mark.starts_with("<test>:1:8:"), "err: {with_mark}");
}

#[test]
fn source_text_carries_no_byte_order_mark() {
    let mut asm = MMixAssembler::new(&format!("{BOM}LOC #100\nSWYM\n"), "<test>");
    asm.add_source(&format!("{BOM}SWYM\n"), "second");
    asm.parse().unwrap();

    assert_eq!(asm.source_text("<test>", 1), Some("LOC #100"));
    assert_eq!(asm.source_text("second", 1), Some("SWYM"));
}

#[test]
fn only_the_leading_mark_is_dropped() {
    let mut asm = MMixAssembler::new(&format!("{BOM}SWYM\nBYTE \"{BOM}\"\n"), "<test>");
    asm.parse().unwrap();

    assert_eq!(
        asm.source_text("<test>", 2),
        Some(&format!("BYTE \"{BOM}\"")[..])
    );
}

#[test]
fn a_byte_order_mark_on_an_add_source_unit_is_dropped() {
    let mut with_mark = MMixAssembler::new("SWYM\n", "first");
    with_mark.add_source(&format!("{BOM}LOC #200\nSWYM\n"), "second");
    with_mark.parse().unwrap();

    assert_eq!(with_mark.addr_for_line("second", 2), Some(0x200));
}

#[test]
fn an_included_file_with_a_byte_order_mark_and_an_include_on_line_one_expands() {
    let lib = "INCLUDE inner.mms\nOCTA 1\n";
    let root = "INCLUDE lib.mms\nOCTA 3\n";
    let with_mark = expand(root, &format!("{BOM}{lib}"));
    let without_mark = expand(root, lib);

    assert_eq!(written(&with_mark), written(&without_mark));
    assert_eq!(assembled(with_mark).instructions.len(), 3);
}

#[test]
fn a_root_file_with_a_byte_order_mark_and_an_include_on_line_one_expands() {
    let root = "INCLUDE lib.mms\nOCTA 3\n";
    let with_mark = expand(&format!("{BOM}{root}"), "OCTA 1\n");

    assert_eq!(written(&with_mark), written(&expand(root, "OCTA 1\n")));
    assert_eq!(
        &*assembled(with_mark).source_loc(0).unwrap().file,
        "lib.mms"
    );
}

#[test]
fn an_included_unit_reaches_the_assembler_without_a_byte_order_mark() {
    let with_mark = expand("INCLUDE lib.mms\n", &format!("{BOM}LOC #300\nOCTA 1\n"));

    assert_eq!(
        assembled(with_mark).addr_for_line("lib.mms", 2),
        Some(0x300)
    );
}

#[test]
fn a_second_byte_order_mark_is_an_error_on_every_path() {
    let source = format!("{BOM}{BOM}LOC #100\nMain SETL $1,5\n");

    let direct = MMixAssembler::new(&source, "root.mms").parse();
    let through_includes = MMixAssembler::from_preprocessor(expand(&source, "")).parse();

    assert_eq!(
        direct,
        Err(
            "root.mms:1:1: syntax error: invisible character U+FEFF before the statement; \
             delete it or type a space"
                .to_string()
        )
    );
    assert_eq!(through_includes, direct);
}

#[test]
fn a_source_holds_more_than_blanks_only_past_its_byte_order_mark() {
    let contributes = |root: &str| {
        Preprocessor::new()
            .add_source_with_includes(root, "root.mms", Path::new(""), &fixture_reader(vec![]))
            .unwrap()
    };

    assert!(!contributes(BOM));
    assert!(contributes(&format!("{BOM}{BOM}")));
    assert!(!contributes(" \t\r\n\n"));
}

#[test]
fn a_byte_order_mark_alone_on_a_later_line_is_not_blank() {
    let contributes = |root: &str| {
        Preprocessor::new()
            .add_source_with_includes(
                root,
                "root.mms",
                Path::new(""),
                &fixture_reader(vec![("lib.mms", "")]),
            )
            .unwrap()
    };

    assert!(contributes(&format!("INCLUDE lib.mms\n{BOM}\n")));
    assert!(!contributes("INCLUDE lib.mms\n\n"));
}

// --- the printed form ---

#[test]
fn the_documented_example_prints_exactly() {
    let root = "% header\nMain    SET     $1,1\nINCLUDE lib.mms\n        TRAP    0,Halt,0\n";
    let source = expanded(
        "a.mms",
        root,
        vec![("lib.mms", "Inc     ADD     $1,$1,1\n")],
    );

    assert_eq!(
        written(&source),
        "# 2 \"a.mms\"\nMain    SET     $1,1\n# 1 \"lib.mms\"\nInc     ADD     $1,$1,1\n\
         # 4 \"a.mms\"\n        TRAP    0,Halt,0\n"
    );
}

#[test]
fn a_dropped_comment_prints_a_directive() {
    let mut source = Preprocessor::new();
    source.add_source(
        "Main SWYM\n% one comment\n SWYM\n\n% ====\n% Test 1\n% ====\n\n SWYM\n",
        "a.mms",
    );

    assert_eq!(
        written(&source),
        "# 1 \"a.mms\"\nMain SWYM\n# 3 \"a.mms\"\n SWYM\n# 9 \"a.mms\"\n SWYM\n"
    );
}

#[test]
fn a_dropped_include_prints_a_directive() {
    let source = expanded(
        "t.mms",
        "Main SWYM\nINCLUDE none.mms\n SWYM\n",
        vec![("none.mms", "% c\n")],
    );

    assert_eq!(
        written(&source),
        "# 1 \"t.mms\"\nMain SWYM\n# 3 \"t.mms\"\n SWYM\n"
    );
}

#[test]
fn up_to_seven_blank_lines_stay_and_eight_print_a_directive() {
    let printed = |blanks: usize| {
        let mut source = Preprocessor::new();
        source.add_source(
            format!("Main SWYM\n{}SWYM\n", " \n".repeat(blanks)),
            "a.mms",
        );
        written(&source)
    };

    assert_eq!(
        printed(7),
        format!("# 1 \"a.mms\"\nMain SWYM\n{}SWYM\n", "\n".repeat(7))
    );
    assert_eq!(
        printed(8),
        "# 1 \"a.mms\"\nMain SWYM\n# 10 \"a.mms\"\nSWYM\n"
    );
}

#[test]
fn printed_source_prints_the_same_again() {
    let mut source = Preprocessor::new();
    source.add_source("% top\nMain SWYM\n% note\n SWYM\n\n SWYM\n", "a.mms");
    let printed = written(&source);

    let mut again = Preprocessor::new();
    again.add_source(printed.clone(), "printed.mms");

    assert_eq!(written(&again), printed);
}

#[test]
fn a_source_of_comments_prints_a_directive_and_still_counts_as_source() {
    let mut source = Preprocessor::new();
    source.add_source("% one\n% two\n", "c.mms");

    let printed = written(&source);

    assert_eq!(printed, "# 1 \"c.mms\"\n");
    assert!(
        Preprocessor::new()
            .add_source_with_includes(
                printed,
                "printed.mms",
                Path::new(""),
                &fixture_reader(vec![])
            )
            .unwrap()
    );
}

#[test]
fn a_blank_source_prints_nothing() {
    let mut source = Preprocessor::new();
    source.add_source("\n \t\n", "blank.mms");

    assert_eq!(written(&source), "");
}

#[test]
fn each_source_prints_its_own_directive() {
    let mut source = Preprocessor::new();
    source.add_source("SWYM\n", "a.mms");
    source.add_source("\nSWYM\n", "a.mms");

    assert_eq!(
        written(&source),
        "# 1 \"a.mms\"\nSWYM\n# 2 \"a.mms\"\nSWYM\n"
    );
}

#[test]
fn a_column_prints_only_when_a_directive_gave_one() {
    let mut source = Preprocessor::new();
    source.add_source("# 3:5 \"b.mms\"\nSWYM\nSWYM\n", "a.mms");

    assert_eq!(written(&source), "# 3:5 \"b.mms\"\nSWYM\nSWYM\n");
}

#[test]
fn write_to_refuses_a_directive_that_would_not_read_as_one() {
    let refusal = |text: &str, name: &str| {
        let mut source = Preprocessor::new();
        source.add_source(text, name);
        source.write_to(Vec::new()).unwrap_err()
    };

    for (text, name, shown) in [
        ("SWYM\n", "", "''"),
        ("SWYM\n", "a\"b.mms", "a\"b.mms"),
        ("SWYM\n", "a\nb.mms", "a\nb.mms"),
        ("# 999999999 \"long.mms\"\n%\nSWYM\n", "a.mms", "long.mms"),
    ] {
        let err = refusal(text, name);
        assert_eq!(err.kind(), io::ErrorKind::InvalidInput, "{name:?}");
        assert!(err.to_string().contains(shown), "{err}");
    }
}

#[test]
fn write_to_reports_a_failed_write() {
    struct Full;
    impl io::Write for Full {
        fn write(&mut self, _: &[u8]) -> io::Result<usize> {
            Err(io::Error::from(io::ErrorKind::StorageFull))
        }
        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }
    let mut source = Preprocessor::new();
    source.add_source("SWYM\n", "a.mms");

    let err = source.write_to(Full).unwrap_err();

    assert_eq!(err.kind(), io::ErrorKind::StorageFull);
}

#[test]
fn write_to_drops_an_indented_comment_line() {
    let mut source = Preprocessor::new();
    source.add_source(
        "Main SWYM\n  * note\n\t; HALT\n  // note; HALT\nSWYM\n",
        "a.mms",
    );

    assert_eq!(
        written(&source),
        "# 1 \"a.mms\"\nMain SWYM\n# 5 \"a.mms\"\nSWYM\n"
    );
}

// --- reading directives ---

#[test]
fn every_directive_form_is_read() {
    for (directive, site) in [
        ("# 13 \"foo.mms\"", "foo.mms:13:8:"),
        ("#13\"foo.mms\"", "foo.mms:13:8:"),
        ("#\t 13:5 \t\"foo.mms\" trailing text", "foo.mms:13:12:"),
        ("# 013 \"foo.mms\"\r", "foo.mms:13:8:"),
        ("# 999999999 \"foo.mms\"", "foo.mms:999999999:8:"),
        ("# 13:1 \"a b.mms\"", "a b.mms:13:8:"),
    ] {
        let err = assemble_err(&format!("{directive}\nSET $1,oops\n"));
        assert!(err.starts_with(site), "{directive:?}: {err}");
    }
}

#[test]
fn every_near_miss_is_a_comment() {
    for directive in [
        "# \"foo.mms\"",
        "# 0 \"foo.mms\"",
        "# 1234567890 \"foo.mms\"",
        "# 13:0 \"foo.mms\"",
        "# 13:1234567890 \"foo.mms\"",
        "# 13: \"foo.mms\"",
        "# 13 :5 \"foo.mms\"",
        "# +13 \"foo.mms\"",
        "# 13 \"\"",
        "# 13 \"foo.mms",
        "# 13 foo.mms",
    ] {
        let err = assemble_err(&format!("{directive}\nSET $1,oops\n"));
        assert!(err.starts_with("<test>:2:8:"), "{directive:?}: {err}");
    }
}

#[test]
fn a_directive_out_of_column_one_is_ordinary_text() {
    let err = assemble_err("  # 13 \"foo.mms\"\nSET $1,oops\n");

    assert!(err.starts_with("<test>:2:8:"), "{err}");
}

#[test]
fn a_column_applies_to_one_line() {
    assert_eq!(
        assemble_err("# 3:5 \"a.mms\"\nSET $1,oops\n"),
        "a.mms:3:12: Undefined symbol: oops"
    );
    assert_eq!(
        assemble_err("# 3:5 \"a.mms\"\nSET $1,0\nSET $1,oops\n"),
        "a.mms:4:8: Undefined symbol: oops"
    );
    assert_eq!(
        assemble_err("# 3:5 \"a.mms\"\n% note\nSET $1,oops\n"),
        "a.mms:4:8: Undefined symbol: oops"
    );
}

#[test]
fn a_column_offsets_a_diagnostic_read_from_a_remark() {
    assert_eq!(
        assemble_err("# 9:4 \"a.mms\"\nMain BYTE \"ab\n"),
        "a.mms:9:14: syntax error: expected data_value"
    );
}

#[test]
fn a_directive_in_an_included_file_ends_with_that_file() {
    let err = error_of(expanded(
        "root.mms",
        "INCLUDE lib.mms\nSET $1,oops\n",
        vec![("lib.mms", "# 100 \"z.mms\"\nSWYM\n")],
    ));

    assert_eq!(err, "root.mms:2:8: Undefined symbol: oops");
}

/// Both directive forms, a jump forward and back in the line numbers, a
/// dropped line after a column directive and a directive in an included file.
const DIRECTED_ROOT: &str = r#"# 100 "x.mms"
Start   JMP     Ahead
        BYTE    300
# 3 "y.mms"
Back    SWYM
# 40:7 "x.mms"
% dropped right after a column directive
Ahead   JMP     Back
# 7:5 "z.mms"
        BYTE    1+255+1
INCLUDE lib.mms
        JMP     Start
"#;

const DIRECTED_LIB: &str = "# 900 \"deep.mms\"\nLib     BYTE    1000\n";

#[test]
fn printed_directed_source_assembles_as_the_original() {
    let root_with_fault = format!("{DIRECTED_ROOT}        SET     $1,nowhere\n");

    for (root, expect_error) in [(DIRECTED_ROOT, false), (&root_with_fault, true)] {
        let original = expanded("root.mms", root, vec![("lib.mms", DIRECTED_LIB)]);
        let printed = written(&original);
        let reread = expanded("printed.mms", &printed, vec![]);

        let first = outcome(original, PIECE_SIZE);
        assert_eq!(first.error.is_some(), expect_error, "{first:?}");
        assert_eq!(first, outcome(reread, PIECE_SIZE), "{printed}");
    }

    let warnings = outcome(
        expanded("root.mms", DIRECTED_ROOT, vec![("lib.mms", DIRECTED_LIB)]),
        PIECE_SIZE,
    )
    .warnings;
    let sites: Vec<&str> = warnings
        .iter()
        .map(|warning| warning.split(" warning:").next().unwrap())
        .collect();
    assert_eq!(sites, ["x.mms:101:17:", "z.mms:7:21:", "deep.mms:900:17:"]);
}

// --- pieces ---

const FILLER_LINE: &str = "        ADDU    $1,$1,1     count one more\n";

#[test]
fn the_piece_size_never_changes_a_result() {
    let filler = FILLER_LINE.repeat(600);
    let lib = "Lib     BYTE    300\n";
    let root = format!(
        "Main    SET     $1,0\nINCLUDE lib.mms\n{filler}# 50:3 \"other.mms\"\n        \
         BYTE    1;BYTE 999\n% note\n{filler}"
    );
    let faulty = format!("{root}        SET     $1,nowhere\n");

    for (root, faulty) in [(&root, false), (&faulty, true)] {
        let run = |piece_size| {
            outcome(
                expanded("root.mms", root, vec![("lib.mms", lib)]),
                piece_size,
            )
        };
        let whole = run(usize::MAX);

        assert_eq!(whole.warnings.len(), 2);
        assert_eq!(whole.error.is_some(), faulty);
        assert_eq!(run(1), whole);
        assert_eq!(run(PIECE_SIZE), whole);
    }
}

#[test]
fn positions_past_the_first_piece_are_right() {
    let filler = format!("% note\n{FILLER_LINE}").repeat(600);
    let cases = [("", 0), ("INCLUDE lib.mms\n", 1)];

    for (opening, offset) in cases {
        let root = format!("{opening}{filler}        BYTE    300\nMark    SWYM\n");
        let asm = assembled(expanded("root.mms", &root, vec![("lib.mms", "SWYM\n")]));

        let warning = &asm.warnings()[0];
        assert!(
            warning.starts_with(&format!("root.mms:{}:17:", 1201 + offset)),
            "{warning}"
        );
        let mark = asm.source_loc(asm.labels["Mark"]).unwrap();
        assert_eq!((&*mark.file, mark.line), ("root.mms", 1202 + offset));

        let faulty = format!("{root}        SET     $1,nowhere\n");
        let err = error_of(expanded("root.mms", &faulty, vec![("lib.mms", "SWYM\n")]));
        assert_eq!(
            err,
            format!("root.mms:{}:20: Undefined symbol: nowhere", 1203 + offset)
        );
    }
}

#[test]
fn a_name_defined_past_the_first_piece_is_part_of_the_expression() {
    let filler = FILLER_LINE.repeat(600);
    assert!(filler.len() > PIECE_SIZE);

    for (name, value, warning) in [
        (
            "Later",
            4,
            "`& Later` is read as part of the expression, not a comment",
        ),
        (
            "Nowhere",
            5,
            "`& Nowhere` is read as a comment: `Nowhere` is not defined",
        ),
    ] {
        let root = format!("Main SET $1,5 & {name} words here\n{filler}Later SWYM\n");
        let plain = format!("Main SET $1,{value}\n{filler}Later SWYM\n");
        let run = |piece_size| outcome(expanded("root.mms", &root, vec![]), piece_size);

        let whole = run(usize::MAX);

        assert_eq!(
            whole.warnings,
            [format!("root.mms:1:15: warning: {warning}")]
        );
        assert_eq!(
            whole.object,
            outcome(expanded("root.mms", &plain, vec![]), usize::MAX).object
        );
        assert_eq!(run(1), whole);
        assert_eq!(run(PIECE_SIZE), whole);
    }
}

// --- source text and locations ---

#[test]
fn source_text_returns_any_line_of_a_read_file_after_an_include() {
    let asm = assembled(expanded(
        "root.mms",
        "% top\nMain SWYM\nINCLUDE lib.mms\nBack SWYM\n",
        vec![("lib.mms", "% lib\nSWYM\n")],
    ));

    assert_eq!(asm.source_text("root.mms", 1), Some("% top"));
    assert_eq!(asm.source_text("root.mms", 4), Some("Back SWYM"));
    assert_eq!(asm.source_text("lib.mms", 1), Some("% lib"));
    assert_eq!(asm.source_text("lib.mms", 3), None);
    assert_eq!(asm.source_text("root.mms", 0), None);
    assert_eq!(asm.source_text("other.mms", 1), None);
}

#[test]
fn source_text_prefers_a_line_a_directive_placed() {
    let mut source = Preprocessor::new();
    source.add_source(
        "% first\n# 1 \"copy.mms\"\nSWYM\r\n# 5 \"gone.mms\"\nHALT\n",
        "copy.mms",
    );

    assert_eq!(source.source_text("copy.mms", 1), Some("SWYM"));
    assert_eq!(source.source_text("copy.mms", 3), Some("SWYM"));
    assert_eq!(source.source_text("gone.mms", 5), Some("HALT"));
    assert_eq!(source.source_text("gone.mms", 6), None);
}

#[test]
fn the_first_of_two_sources_with_one_name_wins_source_text() {
    let mut source = Preprocessor::new();
    source.add_source("SWYM\n", "a.mms");
    source.add_source("HALT\n", "a.mms");

    assert_eq!(source.source_text("a.mms", 1), Some("SWYM"));
}

#[test]
fn source_loc_covers_the_first_item_at_an_address_with_the_latest_location() {
    let mut asm = MMixAssembler::new("LOC #0\nOCTA 1\nLOC #0\nBYTE 2\n", "<test>");
    asm.parse().unwrap();

    assert_eq!(asm.source_loc(7).map(|loc| loc.line), Some(4));
    assert_eq!(asm.source_loc(8), None);
}

// --- carriage returns ---

const STRAY_RETURN: &str =
    "syntax error: a carriage return within the line; use LF or CRLF line endings";

#[test]
fn a_carriage_return_within_a_line_is_an_error_at_its_column() {
    for (text, site) in [
        (" SET $1,5\r SET $2,6\n", "a.mms:1:10"),
        ("\r SET $1,5\n", "a.mms:1:1"),
        (" SWYM\n\r SET $1,5\n", "a.mms:2:1"),
        ("% note\r SET $1,5\n", "a.mms:1:7"),
        (" SET $1,5 % note\r SET $2,6\n", "a.mms:1:17"),
        (" BYTE \"é\rb\"\n", "a.mms:1:9"),
        (" BYTE '\r'\n", "a.mms:1:8"),
        (" SWYM\n \r \n", "a.mms:2:2"),
        ("# 13:5 \"foo.mms\"\n%\r SET $1,5\n", "foo.mms:13:6"),
        ("# 13 \"foo\r.mms\"\n", "a.mms:1:10"),
        (" SET $1,oops\n% a\rb\n% c\rd\n", "a.mms:2:4"),
    ] {
        assert_eq!(
            assemble_err_as(text, "a.mms"),
            format!("{site}: {STRAY_RETURN}"),
            "{text:?}"
        );
    }
}

fn assemble_err_as(text: &str, name: &str) -> String {
    MMixAssembler::new(text, name)
        .parse()
        .expect_err(&format!("{text:?} must be rejected"))
}

#[test]
fn a_carriage_return_within_a_line_of_an_included_file_is_an_error() {
    for (included, site) in [
        (" SWYM\n% note\r SET $1,5\n", "lib.mms:2:7"),
        ("Main SET $1,1\r SET $2,2\r", "lib.mms:1:14"),
    ] {
        let source = expanded(
            "root.mms",
            " INCLUDE lib.mms\n",
            vec![("lib.mms", included)],
        );

        assert_eq!(error_of(source), format!("{site}: {STRAY_RETURN}"));
    }
}

#[test]
fn a_carriage_return_within_a_line_prints_nothing() {
    let mut source = Preprocessor::new();
    source.add_source("% note\r SET $1,5\n SWYM\n", "a.mms");
    let mut printed = Vec::new();

    let error = source.write_to(&mut printed).unwrap_err();

    assert_eq!(error.kind(), io::ErrorKind::InvalidInput);
    assert_eq!(error.to_string(), format!("a.mms:1:7: {STRAY_RETURN}"));
    assert!(printed.is_empty());
}

#[test]
fn a_failed_include_keeps_no_carriage_return_error() {
    let mut source = Preprocessor::new();
    source
        .add_source_with_includes(
            "%\r x\nINCLUDE gone.mms\n",
            "root.mms",
            Path::new(""),
            &fixture_reader(vec![]),
        )
        .unwrap_err();
    source.add_source(" SWYM\n", "a.mms");

    assembled(source);
}

#[test]
fn carriage_returns_that_end_a_line_assemble_as_line_feeds_do() {
    let object = |text: &str| {
        let mut asm = MMixAssembler::new(text, "a.mms");
        asm.parse().unwrap_or_else(|e| panic!("{text:?}: {e}"));
        asm.generate_object_code()
    };
    let expected = object("% note\n\nMain SET $1,5\n SET $2,6\n");
    for text in [
        "% note\r\n\r\nMain SET $1,5\r\n SET $2,6\r\n",
        "% note\r\r\n\r\r\nMain SET $1,5\r\r\n SET $2,6\r\r\n",
        "% note\n\nMain SET $1,5\n SET $2,6\r",
    ] {
        assert_eq!(object(text), expected, "{text:?}");
    }
}
