//! Every `.mms` file under `examples/`, `tests/fixtures/` and `tests/golden/`
//! assembles the same from its preprocessed form as from the original, and
//! every source line is printed at its own position or is one that assembles
//! nothing.

use checksmix::{MMixAssembler, Preprocessor, read_source};
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

fn mms_files(directory: &Path, found: &mut Vec<PathBuf>) {
    for entry in fs::read_dir(directory).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            mms_files(&path, found);
        } else if path.extension().is_some_and(|ext| ext == "mms") {
            found.push(path);
        }
    }
}

/// `source`, read as `name`, expanded from the directory `name` is in.
fn preprocess(source: String, name: &Path) -> Option<Preprocessor> {
    let mut preprocessor = Preprocessor::new();
    let base = name.parent().unwrap();
    preprocessor
        .add_source_with_includes(source, name.to_str().unwrap(), base, &read_source)
        .ok()?
        .then_some(preprocessor)
}

/// A source line: its file, its line number and its text.
type Line = (PathBuf, usize, String);

/// The path an `INCLUDE` operand names: up to the closing quote, or else up to
/// the first blank or `%`.
fn included_name(operand: &str) -> &str {
    let operand = operand.trim_start();
    let name = match operand.strip_prefix('"') {
        Some(quoted) => quoted.split('"').next(),
        None => operand
            .split(|c: char| c.is_whitespace() || c == '%')
            .next(),
    };
    name.unwrap()
}

/// Whether `line` holds a statement or a fault: past blanks and byte order
/// marks, it opens with a letter or a digit of any script, an emoji, `:` or
/// `_`.
fn holds_statement(line: &str) -> bool {
    line.trim_start_matches(|c: char| c.is_whitespace() || c == '\u{FEFF}')
        .starts_with(|c: char| {
            c.is_alphanumeric() || matches!(c, ':' | '_') || pest::unicode::EMOJI_PRESENTATION(c)
        })
}

/// Every line of `path` that is no blank, comment or `INCLUDE`, with the lines
/// each `INCLUDE` names in its place.
fn statement_lines(path: &Path, read: &impl Fn(&Path) -> io::Result<String>) -> Vec<Line> {
    let source = read(path).unwrap();
    let text = source.strip_prefix('\u{FEFF}').unwrap_or(&source);
    let mut lines = Vec::new();
    for (index, line) in text.lines().enumerate() {
        let content = line.trim_start();
        if let Some(operand) = content.strip_prefix("INCLUDE ") {
            let included = path.with_file_name(included_name(operand));
            lines.extend(statement_lines(&included, read));
        } else if holds_statement(line) {
            lines.push((path.to_path_buf(), index + 1, line.to_string()));
        }
    }
    lines
}

/// Every statement line in preprocessed source, where its directives place it.
fn printed_lines(printed: &str) -> Vec<Line> {
    let mut lines = Vec::new();
    let mut file = PathBuf::new();
    let mut next = 0;
    for line in printed.lines() {
        if let Some(directive) = line.strip_prefix("# ") {
            let (number, name) = directive.split_once(' ').unwrap();
            file = PathBuf::from(name.trim_matches('"'));
            next = number.parse().unwrap();
            continue;
        }
        if !line.trim().is_empty() {
            lines.push((file.clone(), next, line.to_string()));
        }
        next += 1;
    }
    lines
}

fn print(source: &Preprocessor) -> String {
    let mut printed = Vec::new();
    source.write_to(&mut printed).unwrap();
    String::from_utf8(printed).unwrap()
}

/// The error, or the object bytes and warnings.
fn assemble(source: Preprocessor) -> Result<(Vec<u8>, Vec<String>), String> {
    let mut assembler = MMixAssembler::from_preprocessor(source);
    assembler.parse()?;
    Ok((
        assembler.generate_object_code(),
        assembler.warnings().to_vec(),
    ))
}

#[test]
fn preprocessed_files_assemble_as_the_originals() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let mut files = Vec::new();
    for directory in ["examples", "tests/fixtures", "tests/golden"] {
        mms_files(&root.join(directory), &mut files);
    }

    let mut compared = 0;
    for path in &files {
        let Some(original) = read_source(path)
            .ok()
            .and_then(|source| preprocess(source, path))
        else {
            continue;
        };
        let printed = print(&original);
        assert_eq!(
            printed_lines(&printed),
            statement_lines(path, &read_source),
            "{}",
            path.display()
        );
        let reread = preprocess(printed, path).expect("preprocessed source holds text");

        assert_eq!(assemble(original), assemble(reread), "{}", path.display());
        compared += 1;
    }

    assert!(
        compared >= 30,
        "only {compared} of {} compared",
        files.len()
    );
}

#[test]
fn every_mix_of_lines_keeps_each_statement_at_its_position() {
    const LINES: [&str; 6] = [
        " SWYM\n",
        "\n",
        "% comment\n",
        "  * indented comment\n",
        "INCLUDE lib.mms words\n",
        "\n\n\n\n\n\n\n\n",
    ];
    const LENGTH: u32 = 5;
    let kinds = LINES.len();
    let main = Path::new("main.mms");

    for mix in 0..kinds.pow(LENGTH) {
        let source: String = (0..LENGTH)
            .map(|place| LINES[mix / kinds.pow(place) % kinds])
            .collect();
        let read = |path: &Path| match path.to_str() {
            Some("main.mms") => Ok(source.clone()),
            Some("lib.mms") => Ok("% top\n SWYM 1\n\n% middle\n SWYM 2\n% end\n".to_string()),
            _ => Err(io::ErrorKind::NotFound.into()),
        };
        let mut preprocessor = Preprocessor::new();
        preprocessor
            .add_source_with_includes(source.clone(), "main.mms", Path::new(""), &read)
            .unwrap();

        assert_eq!(
            printed_lines(&print(&preprocessor)),
            statement_lines(main, &read),
            "{source:?}"
        );
    }
}
