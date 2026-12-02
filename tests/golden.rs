//! Whole-program golden suite. Each folder under `tests/golden/` holds one
//! MMIXAL program and what its run must produce; one test assembles and runs
//! every folder to completion under checksmix and checks the result. Adding a
//! program means adding a folder, never editing this file.
//!
//! ```text
//! tests/golden/<name>/
//!     program.mms   the program                          (required)
//!     EXPECT        the rules its run must satisfy       (required)
//!     INPUT         the program's stdin, byte for byte   (optional)
//!     snapshot      the recorded final machine           (optional)
//! ```
//!
//! Any other entry in a folder fails the run, naming it. Entries whose names
//! start with `.` are ignored. Folders run in sorted name order. A suite with
//! no folder fails, and so does a run whose program leaves the allowed traps
//! (`Halt`, `Debug`, `Fputs`/`Fputws`/`Fwrite`/`Fputc` on `StdOut`,
//! `Fgets`/`Fgetws`/`Fread` on `StdIn`), exhausts its instruction budget,
//! halts without the `Halt` trap or emits a diagnostic.
//!
//! # EXPECT
//!
//! One rule per line. A line that is empty or starts with `#` is ignored.
//! A rule is a keyword, one space and an argument taken verbatim to the end
//! of the line:
//!
//! ```text
//! exit N          the halt's exit code equals decimal N
//! contains TEXT   stdout contains TEXT
//! line TEXT       some line of stdout equals TEXT exactly
//! ```
//!
//! Any other line fails, naming the folder, `EXPECT` and the line number. An
//! `EXPECT` holding no rule fails. Without an `exit` rule the run must exit
//! 0. Rules that name every line of stdout pin each line; the snapshot pins
//! their order and exact bytes.
//!
//! # snapshot
//!
//! ```text
//! checksmix <version> <YYYY-MM-DD>
//! sha256 <64 lowercase hex digits>
//! exit <exit code, decimal>
//! instructions <count, decimal>
//! peak-stack-octas <depth, decimal>
//! stdout <byte count, decimal>
//! <the stdout bytes verbatim, then one newline>
//! state
//! <the final machine's Display rendering>
//! memory
//! <one line per octa-aligned address holding a nonzero byte, ascending>
//! ```
//!
//! Line 1 is provenance and plays no part in comparison, so a snapshot stays
//! valid across releases. Line 2 is the SHA-256 of every byte after it and
//! is checked against that body before the body is compared, so a
//! hand-edited snapshot fails even when the edit matches the run. A folder
//! without a snapshot passes on its rules alone.
//!
//! The rules prove an answer *correct*, because their source is independent
//! of checksmix. The snapshot proves a later run is *the same*, and catches
//! a change that leaves the printed answer alone but moves the machine
//! underneath it. A snapshot is compared or written only after every rule
//! passes, so a wrong answer never gets one.
//!
//! # Environment
//!
//! - `CHECKSMIX_GOLDEN=<name>` runs only the folder `<name>`. A name with no
//!   folder fails.
//! - `CHECKSMIX_REWRITE_GOLDEN` set writes the snapshot of each selected
//!   folder that passes its rules, in place of comparing:
//!   `CHECKSMIX_REWRITE_GOLDEN=1 cargo test --test golden`.
//!
//! The test fails once, after running every selected folder, and lists each
//! failing folder with its reason.

use checksmix::{
    Host, MMix, MMixAssembler, SpecialReg, TrapCode, entry_point, start_program, write_image,
};
use std::cell::RefCell;
use std::env::{temp_dir, var_os};
use std::fmt;
use std::fs;
use std::io::{self, Cursor, ErrorKind, Read, Write};
use std::path::{Path, PathBuf};
use std::process;
use std::rc::Rc;
use std::time::{SystemTime, UNIX_EPOCH};

const BUDGET: usize = 20_000_000;

const STDIN_HANDLE: u8 = 0;
const STDOUT_HANDLE: u8 = 1;

const PROGRAM_FILE: &str = "program.mms";
const EXPECT_FILE: &str = "EXPECT";
const INPUT_FILE: &str = "INPUT";
const SNAPSHOT_FILE: &str = "snapshot";
const FOLDER_FILES: [&str; 4] = [PROGRAM_FILE, EXPECT_FILE, INPUT_FILE, SNAPSHOT_FILE];

const SHA256_EMPTY_DIGEST: &str =
    "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855";
const SHA256_ABC_DIGEST: &str = "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad";
const SHA256_TWO_BLOCK_MESSAGE: &str = "abcdbcdecdefdefgefghfghighijhijkijkljklmklmnlmnomnopnopq";
const SHA256_TWO_BLOCK_DIGEST: &str =
    "248d6a61d20638b8e5c026930c3e6039a33ce45964ff2167f6ecedd419db06c1";

const SHA256_K: [u32; 64] = [
    0x428a2f98, 0x71374491, 0xb5c0fbcf, 0xe9b5dba5, 0x3956c25b, 0x59f111f1, 0x923f82a4, 0xab1c5ed5,
    0xd807aa98, 0x12835b01, 0x243185be, 0x550c7dc3, 0x72be5d74, 0x80deb1fe, 0x9bdc06a7, 0xc19bf174,
    0xe49b69c1, 0xefbe4786, 0x0fc19dc6, 0x240ca1cc, 0x2de92c6f, 0x4a7484aa, 0x5cb0a9dc, 0x76f988da,
    0x983e5152, 0xa831c66d, 0xb00327c8, 0xbf597fc7, 0xc6e00bf3, 0xd5a79147, 0x06ca6351, 0x14292967,
    0x27b70a85, 0x2e1b2138, 0x4d2c6dfc, 0x53380d13, 0x650a7354, 0x766a0abb, 0x81c2c92e, 0x92722c85,
    0xa2bfe8a1, 0xa81a664b, 0xc24b8b70, 0xc76c51a3, 0xd192e819, 0xd6990624, 0xf40e3585, 0x106aa070,
    0x19a4c116, 0x1e376c08, 0x2748774c, 0x34b0bcb5, 0x391c0cb3, 0x4ed8aa4a, 0x5b9cca4f, 0x682e6ff3,
    0x748f82ee, 0x78a5636f, 0x84c87814, 0x8cc70208, 0x90befffa, 0xa4506ceb, 0xbef9a3f7, 0xc67178f2,
];

const SHA256_H0: [u32; 8] = [
    0x6a09e667, 0xbb67ae85, 0x3c6ef372, 0xa54ff53a, 0x510e527f, 0x9b05688c, 0x1f83d9ab, 0x5be0cd19,
];

/// Expands one 64-byte block into the 64-word message schedule (FIPS
/// 180-4 6.2.2 step 1).
fn message_schedule(block: &[u8; 64]) -> [u32; 64] {
    let mut w = [0u32; 64];
    for (i, word) in w.iter_mut().take(16).enumerate() {
        *word = u32::from_be_bytes(block[i * 4..i * 4 + 4].try_into().unwrap());
    }
    for i in 16..64 {
        let s0 = w[i - 15].rotate_right(7) ^ w[i - 15].rotate_right(18) ^ (w[i - 15] >> 3);
        let s1 = w[i - 2].rotate_right(17) ^ w[i - 2].rotate_right(19) ^ (w[i - 2] >> 10);
        w[i] = w[i - 16]
            .wrapping_add(s0)
            .wrapping_add(w[i - 7])
            .wrapping_add(s1);
    }
    w
}

/// Runs the 64-round compression function over one block's schedule and
/// folds the result into `h` (FIPS 180-4 6.2.2 steps 2-4).
fn compress(h: &mut [u32; 8], w: &[u32; 64]) {
    let [mut a, mut b, mut c, mut d, mut e, mut f, mut g, mut hh] = *h;
    for i in 0..64 {
        let s1 = e.rotate_right(6) ^ e.rotate_right(11) ^ e.rotate_right(25);
        let ch = (e & f) ^ (!e & g);
        let t1 = hh
            .wrapping_add(s1)
            .wrapping_add(ch)
            .wrapping_add(SHA256_K[i])
            .wrapping_add(w[i]);
        let s0 = a.rotate_right(2) ^ a.rotate_right(13) ^ a.rotate_right(22);
        let maj = (a & b) ^ (a & c) ^ (b & c);
        let t2 = s0.wrapping_add(maj);

        hh = g;
        g = f;
        f = e;
        e = d.wrapping_add(t1);
        d = c;
        c = b;
        b = a;
        a = t1.wrapping_add(t2);
    }

    for (word, delta) in h.iter_mut().zip([a, b, c, d, e, f, g, hh]) {
        *word = word.wrapping_add(delta);
    }
}

fn sha256(data: &[u8]) -> [u8; 32] {
    let mut h = SHA256_H0;

    let bit_len = (data.len() as u64) * 8;
    let mut message = data.to_vec();
    message.push(0x80);
    while message.len() % 64 != 56 {
        message.push(0);
    }
    message.extend_from_slice(&bit_len.to_be_bytes());

    let (blocks, _) = message.as_chunks::<64>();
    for block in blocks {
        let w = message_schedule(block);
        compress(&mut h, &w);
    }

    let mut out = [0u8; 32];
    for (i, word) in h.iter().enumerate() {
        out[i * 4..i * 4 + 4].copy_from_slice(&word.to_be_bytes());
    }
    out
}

fn sha256_hex(data: &[u8]) -> String {
    sha256(data).iter().map(|b| format!("{b:02x}")).collect()
}

#[derive(Default)]
struct Capture {
    stdin: Cursor<Vec<u8>>,
    stdout: Vec<u8>,
    halted: bool,
    disallowed_trap: Option<String>,
    diagnostics: Vec<String>,
}

struct TestHost(Rc<RefCell<Capture>>);

impl Host for TestHost {
    fn write(&mut self, fd: u8, bytes: &[u8]) -> io::Result<()> {
        if fd == STDOUT_HANDLE {
            self.0.borrow_mut().stdout.extend_from_slice(bytes);
        }
        Ok(())
    }

    fn read(&mut self, fd: u8, buf: &mut [u8]) -> io::Result<usize> {
        if fd != STDIN_HANDLE {
            return Err(io::Error::from(ErrorKind::Unsupported));
        }
        self.0.borrow_mut().stdin.read(buf)
    }

    fn now_micros(&mut self) -> u64 {
        0
    }

    fn diagnostic(&mut self, msg: &str) {
        self.0.borrow_mut().diagnostics.push(msg.to_string());
    }

    fn trap(&mut self, code: TrapCode, arg: u8, _arg255: u64, _result255: u64) {
        let mut capture = self.0.borrow_mut();
        match code {
            TrapCode::Halt => {
                capture.halted = true;
                capture.diagnostics.pop();
            }
            TrapCode::Debug => {}
            TrapCode::Fputs | TrapCode::Fputws | TrapCode::Fwrite | TrapCode::Fputc
                if arg == STDOUT_HANDLE => {}
            TrapCode::Fgets | TrapCode::Fgetws | TrapCode::Fread if arg == STDIN_HANDLE => {}
            other => {
                if capture.disallowed_trap.is_none() {
                    capture.disallowed_trap = Some(format!("{other:?} (handle {arg})"));
                }
            }
        }
    }
}

struct RunOutcome {
    exit_code: u64,
    instructions: usize,
    peak_stack_octas: u64,
    stdout: Vec<u8>,
}

/// Appends every diagnostic collected so far to a failure `reason`, so a
/// harness error names the emulator's own account of what went wrong.
fn fail(program: &str, reason: &str, diagnostics: &[String]) -> String {
    if diagnostics.is_empty() {
        format!("{program}: {reason}")
    } else {
        format!(
            "{program}: {reason} -- diagnostics: {}",
            diagnostics.join("; ")
        )
    }
}

/// Assembles and runs `source` with `input` on its stdin, stopping at
/// `budget` instructions. Fails on a disallowed trap, on exhausting the
/// budget, on a halt that never went through the `Halt` trap, or on a clean
/// halt that still emitted a diagnostic along the way.
fn run_program(
    program: &str,
    source: &str,
    input: &[u8],
    budget: usize,
) -> Result<(MMix, RunOutcome), String> {
    let mut asm = MMixAssembler::new(source, program);
    asm.parse()
        .map_err(|err| format!("{program}: assemble error: {err}"))?;

    let capture = Rc::new(RefCell::new(Capture {
        stdin: Cursor::new(input.to_vec()),
        ..Capture::default()
    }));
    let mut mmix = MMix::with_host(TestHost(capture.clone()));
    write_image(&mut mmix, &asm);
    start_program(&mut mmix, entry_point(&asm));

    let ro0 = mmix.get_special(SpecialReg::RO);
    let mut peak_stack_octas = 0u64;
    let mut instructions = 0usize;

    let halted = loop {
        if instructions >= budget {
            let diagnostics = capture.borrow().diagnostics.clone();
            return Err(fail(
                program,
                &format!("budget {budget} exhausted at PC={:#018x}", mmix.get_pc()),
                &diagnostics,
            ));
        }
        let continued = mmix.execute_instruction();
        if let Some(trap) = capture.borrow().disallowed_trap.clone() {
            let diagnostics = capture.borrow().diagnostics.clone();
            return Err(fail(
                program,
                &format!("disallowed trap {trap}"),
                &diagnostics,
            ));
        }
        let depth = mmix.get_special(SpecialReg::RO).wrapping_sub(ro0) / 8;
        peak_stack_octas = peak_stack_octas.max(depth);
        instructions += 1;
        if !continued {
            break capture.borrow().halted;
        }
    };

    let diagnostics = capture.borrow().diagnostics.clone();
    if !halted {
        return Err(fail(program, "halted without a Halt trap", &diagnostics));
    }
    if !diagnostics.is_empty() {
        return Err(fail(program, "run emitted a diagnostic", &diagnostics));
    }

    let outcome = RunOutcome {
        exit_code: mmix.get_exit_code(),
        instructions,
        peak_stack_octas,
        stdout: capture.borrow().stdout.clone(),
    };
    Ok((mmix, outcome))
}

/// Every octa-aligned address holding a nonzero byte, ascending.
fn occupied_octas(mmix: &MMix) -> Vec<(u64, u64)> {
    let mut addrs: Vec<u64> = mmix.occupied().map(|(addr, _)| addr & !7).collect();
    addrs.sort_unstable();
    addrs.dedup();
    addrs
        .into_iter()
        .map(|addr| (addr, mmix.read_octa(addr)))
        .collect()
}

fn snapshot_body(mmix: &MMix, outcome: &RunOutcome) -> Vec<u8> {
    let mut body = Vec::new();
    writeln!(body, "exit {}", outcome.exit_code).unwrap();
    writeln!(body, "instructions {}", outcome.instructions).unwrap();
    writeln!(body, "peak-stack-octas {}", outcome.peak_stack_octas).unwrap();
    writeln!(body, "stdout {}", outcome.stdout.len()).unwrap();
    body.extend_from_slice(&outcome.stdout);
    body.push(b'\n');
    writeln!(body, "state").unwrap();
    write!(body, "{mmix}").unwrap();
    writeln!(body, "memory").unwrap();
    for (addr, octa) in occupied_octas(mmix) {
        writeln!(body, "#{addr:016x} #{octa:016x}").unwrap();
    }
    body
}

/// Days-since-epoch to a civil (year, month, day), Howard Hinnant's
/// `civil_from_days` (http://howardhinnant.github.io/date_algorithms.html),
/// so a snapshot's provenance line needs no date dependency.
fn civil_from_days(days_since_epoch: i64) -> (i64, u32, u32) {
    let z = days_since_epoch + 719468;
    let era = if z >= 0 { z } else { z - 146096 } / 146097;
    let doe = (z - era * 146097) as u64;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
    let y = yoe as i64 + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    let y = if m <= 2 { y + 1 } else { y };
    (y, m, d)
}

fn today_utc() -> String {
    let secs = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs();
    let (y, m, d) = civil_from_days((secs / 86_400) as i64);
    format!("{y:04}-{m:02}-{d:02}")
}

fn write_snapshot(folder: &str, path: &Path, body: &[u8]) -> Result<(), String> {
    let mut file = format!(
        "checksmix {} {}\nsha256 {}\n",
        env!("CARGO_PKG_VERSION"),
        today_utc(),
        sha256_hex(body)
    )
    .into_bytes();
    file.extend_from_slice(body);
    fs::write(path, file).map_err(|err| format!("{folder}: writing {SNAPSHOT_FILE}: {err}"))
}

/// Checks `actual_body` against a snapshot's raw `contents`: line 2 must be
/// `sha256 ` followed by the SHA-256 of everything after it, and that
/// everything must equal `actual_body` byte for byte. `folder` and the
/// rewrite variable name every failure.
fn check_snapshot_bytes(folder: &str, contents: &[u8], actual_body: &[u8]) -> Result<(), String> {
    let mut parts = contents.splitn(3, |&b| b == b'\n');
    let _provenance = parts.next().unwrap_or_default();
    let line2 = parts.next().unwrap_or_default();
    let recorded_body = parts.next().unwrap_or_default();

    let expected_line2 = format!("sha256 {}", sha256_hex(recorded_body));
    let recorded_line2 = String::from_utf8_lossy(line2);
    if recorded_line2 != expected_line2 {
        return Err(format!(
            "{folder}: {SNAPSHOT_FILE}'s line 2 ({recorded_line2}) is stale -- its body hashes \
             to {expected_line2}; set CHECKSMIX_REWRITE_GOLDEN to rewrite it"
        ));
    }

    if recorded_body != actual_body {
        let expected_lines: Vec<&[u8]> = recorded_body.split(|&b| b == b'\n').collect();
        let actual_lines: Vec<&[u8]> = actual_body.split(|&b| b == b'\n').collect();
        let mismatch = expected_lines
            .iter()
            .zip(actual_lines.iter())
            .enumerate()
            .find(|(_, (expected, actual))| expected != actual);
        let (line, expected, actual) = match mismatch {
            Some((i, (expected, actual))) => (
                i + 1,
                String::from_utf8_lossy(expected).into_owned(),
                String::from_utf8_lossy(actual).into_owned(),
            ),
            None => (
                expected_lines.len().min(actual_lines.len()) + 1,
                "<end of body>".to_string(),
                "<more lines than the snapshot>".to_string(),
            ),
        };
        return Err(format!(
            "{folder}: {SNAPSHOT_FILE} differs at body line {line}\n  expected: {expected}\n  \
             actual:   {actual}\nset CHECKSMIX_REWRITE_GOLDEN to rewrite it"
        ));
    }

    Ok(())
}

fn check_or_rewrite_snapshot(
    folder: &str,
    path: &Path,
    body: &[u8],
    rewrite: bool,
) -> Result<(), String> {
    if rewrite {
        return write_snapshot(folder, path, body);
    }
    match fs::read(path) {
        Ok(contents) => check_snapshot_bytes(folder, &contents, body),
        Err(err) if err.kind() == ErrorKind::NotFound => Ok(()),
        Err(err) => Err(format!("{folder}: reading {SNAPSHOT_FILE}: {err}")),
    }
}

#[derive(Debug, PartialEq, Eq)]
enum Rule {
    Exit(u64),
    Contains(String),
    Line(String),
}

impl fmt::Display for Rule {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Rule::Exit(code) => write!(f, "exit {code}"),
            Rule::Contains(text) => write!(f, "contains {text}"),
            Rule::Line(text) => write!(f, "line {text}"),
        }
    }
}

impl Rule {
    fn parse(line: &str) -> Option<Rule> {
        let (keyword, argument) = line.split_once(' ')?;
        match keyword {
            "exit" if !argument.is_empty() && argument.bytes().all(|b| b.is_ascii_digit()) => {
                argument.parse().ok().map(Rule::Exit)
            }
            "contains" => Some(Rule::Contains(argument.to_string())),
            "line" => Some(Rule::Line(argument.to_string())),
            _ => None,
        }
    }

    fn violation(&self, outcome: &RunOutcome) -> Option<String> {
        match self {
            Rule::Exit(code) if outcome.exit_code != *code => {
                Some(format!("the exit code is {}", outcome.exit_code))
            }
            Rule::Contains(text) if !contains_bytes(&outcome.stdout, text.as_bytes()) => {
                Some("stdout does not contain it".to_string())
            }
            Rule::Line(text) if !stdout_lines(&outcome.stdout).any(|l| l == text.as_bytes()) => {
                Some("no line of stdout equals it".to_string())
            }
            _ => None,
        }
    }
}

fn contains_bytes(haystack: &[u8], needle: &[u8]) -> bool {
    needle.is_empty()
        || haystack
            .windows(needle.len())
            .any(|window| window == needle)
}

fn stdout_lines(stdout: &[u8]) -> impl Iterator<Item = &[u8]> {
    stdout
        .split_inclusive(|&b| b == b'\n')
        .map(|line| line.strip_suffix(b"\n").unwrap_or(line))
}

fn parse_expect(folder: &str, text: &str) -> Result<Vec<Rule>, String> {
    let mut rules = Vec::new();
    for (index, raw) in text.split_inclusive('\n').enumerate() {
        let line = raw.strip_suffix('\n').unwrap_or(raw);
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let rule = Rule::parse(line).ok_or_else(|| {
            format!(
                "{folder}: {EXPECT_FILE} line {}: not a rule: {line}",
                index + 1
            )
        })?;
        rules.push(rule);
    }
    if rules.is_empty() {
        return Err(format!("{folder}: {EXPECT_FILE} holds no rule"));
    }
    Ok(rules)
}

fn check_rules(folder: &str, rules: &[Rule], outcome: &RunOutcome) -> Result<(), String> {
    let mut failures = Vec::new();
    let has_exit_rule = rules.iter().any(|rule| matches!(rule, Rule::Exit(_)));
    if !has_exit_rule && outcome.exit_code != 0 {
        failures.push(format!(
            "{folder}: the exit code is {}; without an `exit` rule a run must exit 0",
            outcome.exit_code
        ));
    }
    for rule in rules {
        if let Some(reason) = rule.violation(outcome) {
            failures.push(format!("{folder}: rule `{rule}` failed: {reason}"));
        }
    }
    if failures.is_empty() {
        Ok(())
    } else {
        Err(failures.join("\n"))
    }
}

struct Entry {
    name: String,
    is_dir: bool,
}

fn visible_entries(dir: &Path) -> Result<Vec<Entry>, String> {
    let reader = fs::read_dir(dir).map_err(|err| format!("{}: {err}", dir.display()))?;
    let mut entries = Vec::new();
    for entry in reader {
        let entry = entry.map_err(|err| format!("{}: {err}", dir.display()))?;
        let name = entry.file_name().to_string_lossy().into_owned();
        if name.starts_with('.') {
            continue;
        }
        entries.push(Entry {
            name,
            is_dir: entry.path().is_dir(),
        });
    }
    entries.sort_by(|a, b| a.name.cmp(&b.name));
    Ok(entries)
}

fn check_layout(folder: &str, dir: &Path) -> Result<(), String> {
    let entries = visible_entries(dir).map_err(|err| format!("{folder}: {err}"))?;
    let unexpected: Vec<&str> = entries
        .iter()
        .map(|entry| entry.name.as_str())
        .filter(|name| !FOLDER_FILES.contains(name))
        .collect();
    if !unexpected.is_empty() {
        return Err(format!(
            "{folder}: unexpected entry {}; a folder holds only {}",
            unexpected.join(", "),
            FOLDER_FILES.join(", ")
        ));
    }
    for required in [PROGRAM_FILE, EXPECT_FILE] {
        if !entries.iter().any(|entry| entry.name == required) {
            return Err(format!("{folder}: missing {required}"));
        }
    }
    Ok(())
}

fn read_text(folder: &str, dir: &Path, file: &str) -> Result<String, String> {
    let bytes =
        fs::read(dir.join(file)).map_err(|err| format!("{folder}: reading {file}: {err}"))?;
    String::from_utf8(bytes).map_err(|_| format!("{folder}: {file} is not UTF-8"))
}

fn read_input(folder: &str, dir: &Path) -> Result<Vec<u8>, String> {
    match fs::read(dir.join(INPUT_FILE)) {
        Ok(input) => Ok(input),
        Err(err) if err.kind() == ErrorKind::NotFound => Ok(Vec::new()),
        Err(err) => Err(format!("{folder}: reading {INPUT_FILE}: {err}")),
    }
}

fn run_folder(folder: &str, dir: &Path, rewrite: bool) -> Result<(), String> {
    check_layout(folder, dir)?;

    let rules = parse_expect(folder, &read_text(folder, dir, EXPECT_FILE)?)?;
    let source = read_text(folder, dir, PROGRAM_FILE)?;
    let input = read_input(folder, dir)?;

    let (mmix, outcome) = run_program(folder, &source, &input, BUDGET)?;
    check_rules(folder, &rules, &outcome)?;

    let body = snapshot_body(&mmix, &outcome);
    check_or_rewrite_snapshot(folder, &dir.join(SNAPSHOT_FILE), &body, rewrite)
}

fn run_suite(root: &Path, selection: Option<&str>, rewrite: bool) -> Result<(), String> {
    let entries = visible_entries(root)?;
    let mut failures: Vec<String> = entries
        .iter()
        .filter(|entry| !entry.is_dir)
        .map(|entry| {
            format!(
                "{}: not a folder; the suite root holds one folder per program",
                entry.name
            )
        })
        .collect();
    let folders: Vec<&str> = entries
        .iter()
        .filter(|entry| entry.is_dir)
        .map(|entry| entry.name.as_str())
        .collect();

    if folders.is_empty() {
        failures.push(format!("no golden folder under {}", root.display()));
    }
    if let Some(name) = selection
        && !folders.is_empty()
        && !folders.contains(&name)
    {
        failures.push(format!(
            "CHECKSMIX_GOLDEN={name} names no folder; the folders are {}",
            folders.join(", ")
        ));
    }

    for folder in folders
        .iter()
        .filter(|folder| selection.is_none_or(|name| name == **folder))
    {
        if let Err(reason) = run_folder(folder, &root.join(folder), rewrite) {
            failures.push(reason);
        }
    }

    if failures.is_empty() {
        Ok(())
    } else {
        Err(format!("golden suite failed:\n\n{}", failures.join("\n\n")))
    }
}

#[test]
fn golden_programs_meet_their_expectations() {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/golden");
    let selection = var_os("CHECKSMIX_GOLDEN").map(|name| name.to_string_lossy().into_owned());
    let rewrite = var_os("CHECKSMIX_REWRITE_GOLDEN").is_some();
    if let Err(failures) = run_suite(&root, selection.as_deref(), rewrite) {
        panic!("{failures}");
    }
}

#[test]
fn harness_sha256_matches_published_digests() {
    assert_eq!(sha256_hex(b""), SHA256_EMPTY_DIGEST);
    assert_eq!(sha256_hex(b"abc"), SHA256_ABC_DIGEST);
    assert_eq!(
        sha256_hex(SHA256_TWO_BLOCK_MESSAGE.as_bytes()),
        SHA256_TWO_BLOCK_DIGEST
    );
}

#[test]
fn golden_comparison_skips_provenance_but_checks_the_rest() {
    let body = b"alpha\nbeta\ngamma\n";
    let line2 = format!("sha256 {}", sha256_hex(body));

    let mut original = format!("checksmix 0.0.0 2000-01-01\n{line2}\n").into_bytes();
    original.extend_from_slice(body);
    assert!(check_snapshot_bytes("t", &original, body).is_ok());

    let mut different_provenance = format!("checksmix 9.9.9 2099-12-31\n{line2}\n").into_bytes();
    different_provenance.extend_from_slice(body);
    assert!(check_snapshot_bytes("t", &different_provenance, body).is_ok());

    let changed_body: &[u8] = b"alpha\nBETA\ngamma\n";
    let err = check_snapshot_bytes("t", &original, changed_body).unwrap_err();
    assert!(err.contains("body line 2"), "{err}");

    let mut stale = format!("checksmix 0.0.0 2000-01-01\nsha256 {}\n", "0".repeat(64)).into_bytes();
    stale.extend_from_slice(body);
    let err = check_snapshot_bytes("t", &stale, body).unwrap_err();
    assert!(err.contains("stale"), "{err}");
}

#[test]
fn a_trap_outside_the_allowed_set_fails_the_run() {
    let source = "\tLOC\t#100\nMain\tTRAP\t0,Time,0\n\tTRAP\t0,Halt,0\n";
    let err = match run_program("time-trap", source, b"", 1_000) {
        Ok(_) => panic!("expected a program calling Time to fail"),
        Err(err) => err,
    };
    assert!(err.contains("Time"), "{err}");
}

#[test]
fn a_write_to_standard_error_fails_the_run() {
    let source = "\tLOC\t#100\nMain\tSET\t$255,65\n\tTRAP\t0,Fputc,StdErr\n\tTRAP\t0,Halt,0\n";
    let err = match run_program("stderr-write", source, b"", 1_000) {
        Ok(_) => panic!("expected a write to StdErr to fail"),
        Err(err) => err,
    };
    assert!(err.contains("Fputc (handle 2)"), "{err}");
}

#[test]
fn a_program_that_never_halts_fails_on_budget() {
    let source = "\tLOC\t#100\nMain\tJMP\tMain\n";
    let err = match run_program("infinite-loop", source, b"", 1_000) {
        Ok(_) => panic!("expected a program that never halts to fail"),
        Err(err) => err,
    };
    assert!(err.contains("budget"), "{err}");
}

#[test]
fn a_run_that_never_reaches_a_halt_trap_fails_naming_it() {
    let source = "\tLOC\t#100\nMain\tTRAP\t1,2,3\n";
    let err = match run_program("register-trap", source, b"", 1_000) {
        Ok(_) => panic!("expected a run without a Halt trap to fail"),
        Err(err) => err,
    };
    assert!(err.contains("halted without a Halt trap"), "{err}");
    assert!(err.contains("unsimulated TRAP 1,2,3"), "{err}");
}

#[test]
fn a_diagnostic_before_a_clean_halt_still_fails_the_run() {
    let source = "\tLOC\t#100\nMain\tTRAP\t0,Debug,200\n\tTRAP\t0,Halt,0\n";
    let err = match run_program("debug-index-200", source, b"", 1_000) {
        Ok(_) => panic!("expected a run that emitted a diagnostic to fail"),
        Err(err) => err,
    };
    assert!(
        err.contains("debug: index 200 has no string in the table"),
        "{err}"
    );
    assert!(err.contains("run emitted a diagnostic"), "{err}");
}

fn says_hello(exit: u8) -> String {
    format!(
        "\tLOC\tData_Segment\n\tGREG\t@\nText\tBYTE\t\"hello\",10,0\n\tLOC\t#100\n\
         Main\tLDA\t$255,Text\n\tTRAP\t0,Fputs,StdOut\n\tSET\t$255,{exit}\n\
         \tTRAP\t0,Halt,0\n"
    )
}

const ECHOES_ONE_LINE: &str = "\tLOC\tData_Segment\n\tGREG\t@\nParams\tOCTA\tBuffer,64\nBuffer\tBYTE\t0\n\
                               \tLOC\t#100\nMain\tLDA\t$255,Params\n\tTRAP\t0,Fgets,StdIn\n\
                               \tLDA\t$255,Buffer\n\tTRAP\t0,Fputs,StdOut\n\tSET\t$255,0\n\
                               \tTRAP\t0,Halt,0\n";

const WRITES_WIDE_STRING: &str = "\tLOC\tData_Segment\n\tGREG\t@\nText\tWYDE\t#4849,#4A0A,0\n\
                                  \tLOC\t#100\nMain\tLDA\t$255,Text\n\tTRAP\t0,Fputws,StdOut\n\
                                  \tSET\t$255,0\n\tTRAP\t0,Halt,0\n";

const WRITES_A_BLOCK: &str = "\tLOC\tData_Segment\n\tGREG\t@\nParams\tOCTA\tBuffer,6\nBuffer\tBYTE\t\"block\",10\n\
                              \tLOC\t#100\nMain\tLDA\t$255,Params\n\tTRAP\t0,Fwrite,StdOut\n\
                              \tSET\t$255,0\n\tTRAP\t0,Halt,0\n";

const READS_WIDE_LINE_THEN_ECHOES: &str = "\tLOC\tData_Segment\n\tGREG\t@\nParams\tOCTA\tBuffer,64\nBuffer\tBYTE\t0\n\
                                           \tLOC\t#100\nMain\tLDA\t$255,Params\n\tTRAP\t0,Fgetws,StdIn\n\
                                           \tLDA\t$255,Buffer\n\tTRAP\t0,Fputs,StdOut\n\tSET\t$255,0\n\
                                           \tTRAP\t0,Halt,0\n";

const READS_A_BLOCK_THEN_ECHOES: &str = "\tLOC\tData_Segment\n\tGREG\t@\nParams\tOCTA\tBuffer,5\nBuffer\tBYTE\t0\n\
                                         \tLOC\t#100\nMain\tLDA\t$255,Params\n\tTRAP\t0,Fread,StdIn\n\
                                         \tLDA\t$255,Buffer\n\tTRAP\t0,Fputs,StdOut\n\tSET\t$255,0\n\
                                         \tTRAP\t0,Halt,0\n";

const WRITES_ONE_CHARACTER: &str = "\tLOC\t#100\nMain\tSET\t$255,65\n\
                                    \tTRAP\t0,Fputc,StdOut\n\tTRAP\t0,Halt,0\n";

struct TempSuite {
    root: PathBuf,
}

impl TempSuite {
    fn new(test: &str) -> Self {
        let root = temp_dir().join(format!("checksmix-golden-{}-{test}", process::id()));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(&root).unwrap();
        Self { root }
    }

    fn folder(&self, name: &str, files: &[(&str, &str)]) {
        let dir = self.root.join(name);
        fs::create_dir_all(&dir).unwrap();
        for (file, contents) in files {
            fs::write(dir.join(file), contents).unwrap();
        }
    }

    fn run(&self, selection: Option<&str>, rewrite: bool) -> Result<(), String> {
        run_suite(&self.root, selection, rewrite)
    }

    fn snapshot(&self, name: &str) -> PathBuf {
        self.root.join(name).join(SNAPSHOT_FILE)
    }
}

impl Drop for TempSuite {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.root);
    }
}

fn hello_suite(test: &str, expect: &str) -> TempSuite {
    let suite = TempSuite::new(test);
    suite.folder(
        "hello",
        &[(PROGRAM_FILE, &says_hello(0)), (EXPECT_FILE, expect)],
    );
    suite
}

#[test]
fn an_exit_rule_passes_on_the_exit_code_and_fails_on_another() {
    let suite = TempSuite::new("exit-rule");
    suite.folder(
        "three",
        &[(PROGRAM_FILE, &says_hello(3)), (EXPECT_FILE, "exit 3\n")],
    );
    assert_eq!(suite.run(None, false), Ok(()));

    suite.folder("three", &[(EXPECT_FILE, "exit 4\n")]);
    let err = suite.run(None, false).unwrap_err();
    assert!(err.contains("three"), "{err}");
    assert!(err.contains("exit 4"), "{err}");
}

#[test]
fn a_contains_rule_passes_on_a_substring_and_fails_on_an_absent_text() {
    let suite = hello_suite("contains-rule", "contains ell\n");
    assert_eq!(suite.run(None, false), Ok(()));

    suite.folder("hello", &[(EXPECT_FILE, "contains world\n")]);
    let err = suite.run(None, false).unwrap_err();
    assert!(err.contains("contains world"), "{err}");
}

#[test]
fn a_line_rule_passes_on_a_whole_line_and_fails_on_part_of_one() {
    let suite = hello_suite("line-rule", "line hello\n");
    assert_eq!(suite.run(None, false), Ok(()));

    suite.folder("hello", &[(EXPECT_FILE, "line hell\n")]);
    let err = suite.run(None, false).unwrap_err();
    assert!(err.contains("line hell"), "{err}");

    suite.folder("hello", &[(EXPECT_FILE, "line hello \n")]);
    assert!(suite.run(None, false).is_err());
}

#[test]
fn a_rule_argument_runs_verbatim_to_the_end_of_the_line() {
    let suite = hello_suite("verbatim-argument", "contains lo\nline hello\n");
    assert_eq!(suite.run(None, false), Ok(()));

    suite.folder("hello", &[(EXPECT_FILE, "line  hello\n")]);
    assert!(suite.run(None, false).is_err());
}

#[test]
fn a_nonzero_exit_without_an_exit_rule_fails() {
    let suite = TempSuite::new("implicit-exit");
    suite.folder(
        "three",
        &[
            (PROGRAM_FILE, &says_hello(3)),
            (EXPECT_FILE, "line hello\n"),
        ],
    );
    let err = suite.run(None, false).unwrap_err();
    assert!(err.contains("three"), "{err}");
    assert!(err.contains("must exit 0"), "{err}");
}

#[test]
fn an_unknown_rule_fails_naming_expect_and_its_line_number() {
    let suite = hello_suite("unknown-rule", "# comment\n\nline hello\nexpect hello\n");
    let err = suite.run(None, false).unwrap_err();
    assert!(err.contains("hello: EXPECT line 4"), "{err}");

    for malformed in ["exit\n", "exit x\n", "exit -1\n", "line\n", "Line hello\n"] {
        suite.folder("hello", &[(EXPECT_FILE, malformed)]);
        let err = suite.run(None, false).unwrap_err();
        assert!(err.contains("EXPECT line 1"), "{malformed}: {err}");
    }
}

#[test]
fn an_expect_with_only_comments_fails() {
    let suite = hello_suite("no-rule", "# nothing to check\n\n");
    let err = suite.run(None, false).unwrap_err();
    assert!(err.contains("hello"), "{err}");
    assert!(err.contains("no rule"), "{err}");
}

#[test]
fn a_stray_file_fails_naming_the_folder_and_the_file() {
    let suite = hello_suite("stray-file", "line hello\n");
    suite.folder("hello", &[("INPUT.txt", "")]);
    let err = suite.run(None, false).unwrap_err();
    assert!(err.contains("hello"), "{err}");
    assert!(err.contains("INPUT.txt"), "{err}");

    fs::remove_file(suite.root.join("hello/INPUT.txt")).unwrap();
    suite.folder("hello", &[("EXPECT.txt", "")]);
    let err = suite.run(None, false).unwrap_err();
    assert!(err.contains("hello: unexpected entry EXPECT.txt"), "{err}");
}

#[test]
fn a_missing_program_fails_naming_the_folder() {
    let suite = TempSuite::new("missing-program");
    suite.folder("hello", &[(EXPECT_FILE, "line hello\n")]);
    let err = suite.run(None, false).unwrap_err();
    assert!(err.contains("hello: missing program.mms"), "{err}");
}

#[test]
fn a_missing_expect_fails_naming_the_folder() {
    let suite = TempSuite::new("missing-expect");
    suite.folder("hello", &[(PROGRAM_FILE, &says_hello(0))]);
    let err = suite.run(None, false).unwrap_err();
    assert!(err.contains("hello: missing EXPECT"), "{err}");
}

#[test]
fn an_empty_suite_fails() {
    let suite = TempSuite::new("empty-suite");
    let err = suite.run(None, false).unwrap_err();
    assert!(err.contains("no golden folder"), "{err}");
}

#[test]
fn an_empty_suite_reports_a_file_in_its_root_too() {
    let suite = TempSuite::new("empty-suite-with-file");
    fs::write(suite.root.join("notes.txt"), "").unwrap();
    let err = suite.run(None, false).unwrap_err();
    assert!(err.contains("notes.txt"), "{err}");
    assert!(err.contains("no golden folder"), "{err}");
}

#[test]
fn a_file_in_the_suite_root_fails_naming_it() {
    let suite = hello_suite("root-file", "line hello\n");
    fs::write(suite.root.join("notes.txt"), "").unwrap();
    let err = suite.run(None, false).unwrap_err();
    assert!(err.contains("notes.txt"), "{err}");
}

#[test]
fn dot_named_entries_are_ignored_in_the_root_and_in_each_folder() {
    let suite = hello_suite("dot-entries", "line hello\n");
    fs::write(suite.root.join(".DS_Store"), "").unwrap();
    fs::create_dir_all(suite.root.join(".hidden")).unwrap();
    suite.folder("hello", &[(".DS_Store", "")]);
    assert_eq!(suite.run(None, false), Ok(()));
}

#[test]
fn input_reaches_the_program() {
    let suite = TempSuite::new("input");
    suite.folder(
        "echo",
        &[
            (PROGRAM_FILE, ECHOES_ONE_LINE),
            (INPUT_FILE, "ping\nignored\n"),
            (EXPECT_FILE, "line ping\n"),
        ],
    );
    assert_eq!(suite.run(None, false), Ok(()));
}

#[test]
fn without_input_stdin_reads_end_of_file() {
    let suite = TempSuite::new("no-input");
    suite.folder(
        "echo",
        &[
            (PROGRAM_FILE, ECHOES_ONE_LINE),
            (EXPECT_FILE, "exit 0\nline ping\n"),
        ],
    );
    let err = suite.run(None, false).unwrap_err();
    assert!(err.contains("echo"), "{err}");
    assert!(err.contains("line ping"), "{err}");

    suite.folder("echo", &[(EXPECT_FILE, "exit 0\n")]);
    assert_eq!(suite.run(None, false), Ok(()));
}

#[test]
fn a_write_to_standard_output_through_fputc_is_allowed() {
    let suite = TempSuite::new("fputc");
    suite.folder(
        "letter",
        &[
            (PROGRAM_FILE, WRITES_ONE_CHARACTER),
            (EXPECT_FILE, "line A\n"),
        ],
    );
    assert_eq!(suite.run(None, false), Ok(()));
}

#[test]
fn a_write_to_standard_output_through_fputws_is_allowed() {
    let suite = TempSuite::new("fputws");
    suite.folder(
        "wide",
        &[
            (PROGRAM_FILE, WRITES_WIDE_STRING),
            (EXPECT_FILE, "line HIJ\n"),
        ],
    );
    assert_eq!(suite.run(None, false), Ok(()));
}

#[test]
fn a_write_to_standard_output_through_fwrite_is_allowed() {
    let suite = TempSuite::new("fwrite");
    suite.folder(
        "block",
        &[
            (PROGRAM_FILE, WRITES_A_BLOCK),
            (EXPECT_FILE, "line block\n"),
        ],
    );
    assert_eq!(suite.run(None, false), Ok(()));
}

#[test]
fn a_read_from_standard_input_through_fgetws_is_allowed() {
    let suite = TempSuite::new("fgetws");
    suite.folder(
        "wide",
        &[
            (PROGRAM_FILE, READS_WIDE_LINE_THEN_ECHOES),
            (INPUT_FILE, "ABCD\0\nignored\n"),
            (EXPECT_FILE, "line ABCD\n"),
        ],
    );
    assert_eq!(suite.run(None, false), Ok(()));
}

#[test]
fn a_read_from_standard_input_through_fread_is_allowed() {
    let suite = TempSuite::new("fread");
    suite.folder(
        "block",
        &[
            (PROGRAM_FILE, READS_A_BLOCK_THEN_ECHOES),
            (INPUT_FILE, "ping\nignored\n"),
            (EXPECT_FILE, "line ping\n"),
        ],
    );
    assert_eq!(suite.run(None, false), Ok(()));
}

#[test]
fn every_failing_folder_is_named_in_sorted_order_in_one_failure() {
    let suite = TempSuite::new("two-failures");
    suite.folder(
        "zulu",
        &[(PROGRAM_FILE, &says_hello(0)), (EXPECT_FILE, "line zulu\n")],
    );
    suite.folder(
        "alpha",
        &[
            (PROGRAM_FILE, &says_hello(0)),
            (EXPECT_FILE, "line alpha\n"),
        ],
    );
    suite.folder(
        "mike",
        &[
            (PROGRAM_FILE, &says_hello(0)),
            (EXPECT_FILE, "line hello\n"),
        ],
    );
    let err = suite.run(None, false).unwrap_err();
    let alpha = err.find("alpha: rule").expect(&err);
    let zulu = err.find("zulu: rule").expect(&err);
    assert!(alpha < zulu, "{err}");
    assert!(!err.contains("mike"), "{err}");
}

#[test]
fn an_unknown_selection_fails() {
    let suite = hello_suite("unknown-selection", "line hello\n");
    let err = suite.run(Some("helo"), false).unwrap_err();
    assert!(err.contains("CHECKSMIX_GOLDEN=helo"), "{err}");
}

#[test]
fn an_unknown_selection_reports_a_file_in_its_root_too() {
    let suite = hello_suite("unknown-selection-with-file", "line hello\n");
    fs::write(suite.root.join("notes.txt"), "").unwrap();
    let err = suite.run(Some("helo"), false).unwrap_err();
    assert!(err.contains("notes.txt"), "{err}");
    assert!(err.contains("CHECKSMIX_GOLDEN=helo"), "{err}");
}

#[test]
fn a_selection_runs_only_its_folder() {
    let suite = hello_suite("selection", "line hello\n");
    suite.folder(
        "broken",
        &[
            (PROGRAM_FILE, &says_hello(0)),
            (EXPECT_FILE, "line nothing\n"),
        ],
    );
    assert_eq!(suite.run(Some("hello"), false), Ok(()));
    assert!(suite.run(None, false).is_err());
}

#[test]
fn rewrite_writes_no_snapshot_for_a_folder_failing_a_rule() {
    let suite = hello_suite("rewrite-failing", "line goodbye\n");
    assert!(suite.run(None, true).is_err());
    assert!(!suite.snapshot("hello").exists());
}

#[test]
fn a_folder_without_a_snapshot_passes_on_its_rules_alone() {
    let suite = hello_suite("no-snapshot", "line hello\n");
    assert_eq!(suite.run(None, false), Ok(()));
    assert!(!suite.snapshot("hello").exists());
}

#[test]
fn rewrite_gives_a_passing_folder_a_snapshot_that_the_next_run_checks() {
    let suite = hello_suite("rewrite-passing", "line hello\n");
    assert_eq!(suite.run(None, true), Ok(()));
    assert!(suite.snapshot("hello").exists());
    assert_eq!(suite.run(None, false), Ok(()));

    let mut contents = fs::read_to_string(suite.snapshot("hello")).unwrap();
    contents.push_str("tampered\n");
    fs::write(suite.snapshot("hello"), contents).unwrap();
    let err = suite.run(None, false).unwrap_err();
    assert!(err.contains("hello"), "{err}");
    assert!(err.contains("stale"), "{err}");
}
