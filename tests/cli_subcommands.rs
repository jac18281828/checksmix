#![cfg(feature = "cli")]

use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, ExitStatus, Output, Stdio};
use std::thread;
use std::time::{Duration, Instant};

fn checksmix() -> Command {
    Command::new(env!("CARGO_BIN_EXE_checksmix"))
}

fn mmixasm() -> Command {
    Command::new(env!("CARGO_BIN_EXE_mmixasm"))
}

fn mmixdb() -> Command {
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_mmixdb"));
    // mmixdb assembles before opening its REPL; any invocation that
    // assembles successfully would otherwise block on readline.
    cmd.stdin(Stdio::null());
    cmd
}

fn fixture(name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests")
        .join("fixtures")
        .join(name)
}

/// Reads a pipe to completion on its own thread, so a child's stdout and
/// stderr drain concurrently with a `try_wait` poll instead of blocking on
/// each other.
fn drain<R: Read + Send + 'static>(mut pipe: R) -> thread::JoinHandle<Vec<u8>> {
    thread::spawn(move || {
        let mut buf = Vec::new();
        pipe.read_to_end(&mut buf).unwrap();
        buf
    })
}

/// Every `--max-steps` check runs with stdin null and `RUST_LOG` unset, so a
/// run's own tracing spans never leak into the assertions.
fn hermetic_output(cmd: &mut Command) -> Output {
    cmd.stdin(Stdio::null())
        .env_remove("RUST_LOG")
        .output()
        .unwrap()
}

/// The bound `output_with_stdin` gives a child: generous next to the work
/// under test, but finite, so a blocked read fails the test instead of
/// hanging the test binary.
const STDIN_TIMEOUT: Duration = Duration::from_secs(10);

/// Polls `child` to exit. Kills it and fails the test if it outlives
/// `limit`, rather than hanging the test binary on it.
fn wait_within(child: &mut Child, limit: Duration) -> ExitStatus {
    let deadline = Instant::now() + limit;
    loop {
        if let Some(status) = child.try_wait().unwrap() {
            return status;
        }
        if Instant::now() >= deadline {
            let _ = child.kill();
            let _ = child.wait();
            panic!("child exceeded {limit:?} wall clock");
        }
        thread::sleep(Duration::from_millis(20));
    }
}

/// Spawns `cmd` with `RUST_LOG` unset, feeding `stdin_input` if given and
/// closing the handle afterward (or leaving stdin closed, for a child that
/// reads none), then drains stdout/stderr on their own threads so a full
/// pipe never deadlocks the child. Kills the child and fails the test if it
/// outlives `limit`, rather than hanging the test binary on it.
fn spawn_and_wait_within(cmd: &mut Command, limit: Duration, stdin_input: Option<&[u8]>) -> Output {
    cmd.stdin(if stdin_input.is_some() {
        Stdio::piped()
    } else {
        Stdio::null()
    })
    .env_remove("RUST_LOG")
    .stdout(Stdio::piped())
    .stderr(Stdio::piped());
    let mut child = cmd.spawn().unwrap();
    if let Some(input) = stdin_input {
        child.stdin.take().unwrap().write_all(input).unwrap();
    }
    let stdout_reader = drain(child.stdout.take().unwrap());
    let stderr_reader = drain(child.stderr.take().unwrap());
    let status = wait_within(&mut child, limit);
    Output {
        status,
        stdout: stdout_reader.join().unwrap(),
        stderr: stderr_reader.join().unwrap(),
    }
}

/// Runs a child expected to be stopped by its own `--max-steps` budget, but
/// bounds its wall clock too: a budget that misses its path fails the test
/// instead of hanging the test binary on a looping child.
fn hermetic_output_within(cmd: &mut Command, limit: Duration) -> Output {
    spawn_and_wait_within(cmd, limit, None)
}

/// Pipes `input` to `cmd`'s stdin and waits for it to exit, bounded by
/// [`STDIN_TIMEOUT`].
fn output_with_stdin(cmd: &mut Command, input: &[u8]) -> Output {
    spawn_and_wait_within(cmd, STDIN_TIMEOUT, Some(input))
}

fn assert_exit_1_names_input(out: &Output, input: &str) {
    assert_eq!(
        out.status.code(),
        Some(1),
        "expected exit 1; stderr: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(
        stderr.contains(input),
        "stderr should name '{input}'; stderr: {stderr}"
    );
    assert!(
        stderr.contains("contributed no source"),
        "stderr should say 'contributed no source'; stderr: {stderr}"
    );
}

fn assert_exit_124_names_budget(out: &Output, line: &str) {
    assert_eq!(out.status.code(), Some(124));
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(stderr.lines().any(|l| l == line), "stderr: {stderr}");
}

// ── check: clean two-file program ────────────────────────────────────────────

#[test]
fn check_clean_two_file_program() {
    let out = checksmix()
        .args(["check"])
        .arg(fixture("multi_main.mms"))
        .arg(fixture("multi_lib.mms"))
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "check should succeed; stderr: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert!(
        out.stdout.is_empty(),
        "check should produce no stdout on success"
    );
}

// ── check: undefined symbol reference ────────────────────────────────────────

#[test]
fn check_undefined_symbol_exits_nonzero() {
    let out = checksmix()
        .args(["check"])
        .arg(fixture("undef_ref.mms"))
        .output()
        .unwrap();
    assert!(
        !out.status.success(),
        "check should fail on undefined symbol"
    );
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(
        stderr.contains("NoSuchLabel"),
        "error should name the undefined symbol; stderr: {stderr}"
    );
    // Verify file:line:col format appears in the message
    assert!(
        stderr.contains("undef_ref.mms:"),
        "error should contain the source file name; stderr: {stderr}"
    );
}

// ── check: duplicate :Global symbol across two files ─────────────────────────

#[test]
fn check_duplicate_global_names_both_files() {
    let out = checksmix()
        .args(["check"])
        .arg(fixture("dup_global_a.mms"))
        .arg(fixture("dup_global_b.mms"))
        .output()
        .unwrap();
    assert!(
        !out.status.success(),
        "check should fail on duplicate symbol"
    );
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(
        stderr.contains("dup_global_a.mms"),
        "error should mention first-definition file; stderr: {stderr}"
    );
    assert!(
        stderr.contains("dup_global_b.mms"),
        "error should mention redefinition file; stderr: {stderr}"
    );
}

// ── build: produces .mmo; round-trip run succeeds ────────────────────────────

#[test]
fn build_produces_mmo_and_run_succeeds() {
    let tmp_mmo = std::env::temp_dir().join("checksmix_test_hello.mmo");

    // build
    let build_out = checksmix()
        .args(["build", "-o"])
        .arg(&tmp_mmo)
        .arg(fixture("hello.mms"))
        .output()
        .unwrap();
    assert!(
        build_out.status.success(),
        "build should succeed; stderr: {}",
        String::from_utf8_lossy(&build_out.stderr)
    );
    let stdout = String::from_utf8_lossy(&build_out.stdout);
    let printed_path = stdout.trim();
    assert!(
        printed_path.ends_with("checksmix_test_hello.mmo"),
        "build should print the output path; got: {printed_path}"
    );
    assert!(tmp_mmo.exists(), "output .mmo file must exist");

    // run the .mmo via the explicit 'run' subcommand
    let run_status = checksmix().args(["run"]).arg(&tmp_mmo).status().unwrap();
    assert!(run_status.success(), "run of built .mmo should succeed");

    let _ = std::fs::remove_file(&tmp_mmo);
}

// ── run file.mmo: regression – MMO decode path unchanged ─────────────────────

#[test]
fn run_mmo_bare_invocation() {
    let tmp_mmo = std::env::temp_dir().join("checksmix_test_bare_run.mmo");

    // build first so we have a known-good .mmo
    let build_status = checksmix()
        .args(["build", "-o"])
        .arg(&tmp_mmo)
        .arg(fixture("hello.mms"))
        .status()
        .unwrap();
    assert!(build_status.success());

    // run without explicit subcommand
    let run_output = checksmix().arg(&tmp_mmo).output().unwrap();
    assert!(
        run_output.status.success(),
        "bare run of .mmo should succeed"
    );

    // The .mmo load path reports the program, never the loader's own probes.
    let stdout = String::from_utf8_lossy(&run_output.stdout);
    assert!(
        !stdout.contains("Debug:"),
        "loading a .mmo emitted debug output:\n{stdout}"
    );

    let _ = std::fs::remove_file(&tmp_mmo);
}

// ── run a.mms b.mms: multi-source assemble + execute ─────────────────────────

#[test]
fn run_multi_source_mms() {
    let status = checksmix()
        .args(["run"])
        .arg(fixture("multi_main.mms"))
        .arg(fixture("multi_lib.mms"))
        .status()
        .unwrap();
    assert!(status.success(), "run of multi-source .mms should succeed");
}

// ── run: a diagnostic halt exits 1; a Halt trap keeps its own status ────────

#[test]
fn run_illegal_instruction_exits_1() {
    let status = checksmix()
        .args(["run"])
        .arg(fixture("put_rc_halts.mms"))
        .status()
        .unwrap();
    assert_eq!(status.code(), Some(1), "a diagnostic halt (PUT rC) exits 1");
}

#[test]
fn run_halt_trap_exits_with_its_own_255_value() {
    let status = checksmix()
        .args(["run"])
        .arg(fixture("halt_with_255.mms"))
        .status()
        .unwrap();
    assert_eq!(
        status.code(),
        Some(255),
        "TRAP 0,Halt,0 exits with $255, not 1"
    );
}

#[test]
fn run_places_a_byte_order_mark_prefixed_source_at_its_loc() {
    // `bom_loc.mms` opens with a UTF-8 byte order mark on its `LOC #124`
    // line, and exits with the low byte of the address `Main` assembled to.
    let status = checksmix()
        .args(["run"])
        .arg(fixture("bom_loc.mms"))
        .status()
        .unwrap();
    assert_eq!(status.code(), Some(0x24), "Main must assemble at #124");
}

#[test]
fn run_rejects_a_second_byte_order_mark() {
    let out = checksmix()
        .args(["run"])
        .arg(fixture("bom_bom_loc.mms"))
        .output()
        .unwrap();
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert_eq!(out.status.code(), Some(1), "stderr: {stderr}");
    assert!(
        stderr.contains(
            "bom_bom_loc.mms:1:1: syntax error: invisible character U+FEFF before the statement"
        ),
        "stderr: {stderr}"
    );
}

// ── run all_instructions_test.mms: no leftover debug noise on stderr ─────────

#[test]
fn run_all_instructions_test_has_no_debug_write_byte_noise() {
    let example = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("examples")
        .join("all_instructions_test.mms");
    let out = checksmix().arg(&example).output().unwrap();
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(
        !stderr.contains("DBG write_byte"),
        "stderr should not contain leftover debug output from write_byte; stderr: {}",
        stderr
    );
}

// ── run: an unrecognized extension names what runs ──────────────────────────

#[test]
fn run_unknown_extension_exits_1_and_lists_supported_extensions() {
    let out = checksmix().arg("program.txt").output().unwrap();
    assert_eq!(out.status.code(), Some(1), "unknown extension exits 1");
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(
        stderr
            .lines()
            .any(|line| line == "Supported extensions: .mms, .mmo"),
        "stderr should list the supported extensions; stderr: {stderr}"
    );
}

// ── build/mmixasm: a program with a GREG carries it in the postamble ────────

fn find_lop_post(mmo_data: &[u8]) -> usize {
    mmo_data
        .windows(2)
        .position(|w| w[0] == 0x98 && w[1] == 0x0A)
        .expect("built .mmo must have a lop_post record")
}

/// `checksmix build` and `mmixasm` share one object-code path; each must
/// carry a program's `GREG` value through its postamble.
#[test]
fn each_binarys_build_of_a_program_with_a_greg_carries_it_in_the_postamble() {
    let cases: [(Command, &[&str], &str); 2] = [
        (
            checksmix(),
            &["build", "-o"],
            "checksmix_test_greg_build.mmo",
        ),
        (mmixasm(), &["-o"], "checksmix_test_greg_mmixasm.mmo"),
    ];

    for (mut cmd, args, tmp_name) in cases {
        let tmp_mmo = std::env::temp_dir().join(tmp_name);

        let build_out = cmd
            .args(args)
            .arg(&tmp_mmo)
            .arg(fixture("greg_postamble.mms"))
            .output()
            .unwrap();
        assert!(
            build_out.status.success(),
            "build should succeed; stderr: {}",
            String::from_utf8_lossy(&build_out.stderr)
        );

        let mmo_data = std::fs::read(&tmp_mmo).unwrap();
        let post = find_lop_post(&mmo_data);
        assert_eq!(mmo_data[post + 3], 254, "G must be 254 for one GREG");
        let reg254 = u64::from_be_bytes(mmo_data[post + 4..post + 12].try_into().unwrap());
        assert_eq!(reg254, 1000, "$254 must carry the GREG's value");

        let _ = std::fs::remove_file(&tmp_mmo);
    }
}

// ── run greg_base_address.mms: the two-operand base-address form ─────────────
//
// The one operand form AGENTS.md's corpus rule excuses from
// examples/all_instructions_test.mms (see its "Intentional coverage
// exceptions" block): it needs a GREG holding a base address, which that
// file's harness cannot admit without a register-numbering rework. The
// fixture halts only through `TRAP 0,Halt,X`, whose exit status is `$255`'s
// own value rather than the 1 every other halt exits with, so checking it
// alongside the printed message confirms the run reached the fixture's own
// Pass or Fail branch rather than some other halt.

#[test]
fn run_greg_base_address_fixture_passes() {
    let out = checksmix()
        .args(["run"])
        .arg(fixture("greg_base_address.mms"))
        .output()
        .unwrap();
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(
        stdout.contains("All tests passed!"),
        "stdout should report success; stdout: {stdout}"
    );
    assert_eq!(out.status.code(), Some(0), "the fixture halts with $255=0");
}

// ── an input contributing no source: diagnostic, not a panic ─────────────────
//
// An input that holds only blanks, and includes only blanks, contributes no
// source.

#[test]
fn check_empty_file_exits_one() {
    let out = checksmix()
        .args(["check"])
        .arg(fixture("empty.mms"))
        .output()
        .unwrap();
    assert_exit_1_names_input(&out, "empty.mms");
}

#[test]
fn mmixasm_empty_file_exits_one() {
    let out = mmixasm().arg(fixture("empty.mms")).output().unwrap();
    assert_exit_1_names_input(&out, "empty.mms");
}

#[test]
fn mmixdb_empty_file_exits_one() {
    let out = mmixdb().arg(fixture("empty.mms")).output().unwrap();
    assert_exit_1_names_input(&out, "empty.mms");
}

#[test]
fn check_whitespace_only_file_exits_one() {
    let out = checksmix()
        .args(["check"])
        .arg(fixture("whitespace_only.mms"))
        .output()
        .unwrap();
    assert_exit_1_names_input(&out, "whitespace_only.mms");
}

#[test]
fn mmixasm_whitespace_only_file_exits_one() {
    let out = mmixasm()
        .arg(fixture("whitespace_only.mms"))
        .output()
        .unwrap();
    assert_exit_1_names_input(&out, "whitespace_only.mms");
}

#[test]
fn mmixdb_whitespace_only_file_exits_one() {
    let out = mmixdb()
        .arg(fixture("whitespace_only.mms"))
        .output()
        .unwrap();
    assert_exit_1_names_input(&out, "whitespace_only.mms");
}

#[test]
fn check_include_of_empty_file_exits_one() {
    let out = checksmix()
        .args(["check"])
        .arg(fixture("include_empty.mms"))
        .output()
        .unwrap();
    assert_exit_1_names_input(&out, "include_empty.mms");
}

#[test]
fn mmixasm_include_of_empty_file_exits_one() {
    let out = mmixasm()
        .arg(fixture("include_empty.mms"))
        .output()
        .unwrap();
    assert_exit_1_names_input(&out, "include_empty.mms");
}

#[test]
fn mmixdb_include_of_empty_file_exits_one() {
    let out = mmixdb().arg(fixture("include_empty.mms")).output().unwrap();
    assert_exit_1_names_input(&out, "include_empty.mms");
}

// ── checksmix run/build on an empty input ─────────────────────────────────────

#[test]
fn run_empty_file_exits_one_without_doubled_prefix() {
    let out = checksmix()
        .args(["run"])
        .arg(fixture("empty.mms"))
        .output()
        .unwrap();
    assert_exit_1_names_input(&out, "empty.mms");
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert_eq!(
        stderr.matches("Error: ").count(),
        1,
        "run_mms prefixes the error itself; embedding a second prefix in the \
         guard would double it; stderr: {stderr}"
    );
}

#[test]
fn build_empty_file_exits_one() {
    let out = checksmix()
        .args(["build"])
        .arg(fixture("empty.mms"))
        .output()
        .unwrap();
    assert_exit_1_names_input(&out, "empty.mms");
}

// ── one empty input among others: per-path, not aggregate ────────────────────
//
// hello.mms alone is a valid, self-contained program (multi_main.mms is not:
// it references :Lib, defined only in multi_lib.mms, so checking it alone
// fails on an undefined symbol and would mask what this case tests).

#[test]
fn check_empty_file_among_others_still_exits_one() {
    let out = checksmix()
        .args(["check"])
        .arg(fixture("empty.mms"))
        .arg(fixture("hello.mms"))
        .output()
        .unwrap();
    assert_exit_1_names_input(&out, "empty.mms");
}

#[test]
fn mmixasm_empty_file_among_others_exits_one_without_banner() {
    let out = mmixasm()
        .arg(fixture("empty.mms"))
        .arg(fixture("hello.mms"))
        .output()
        .unwrap();
    assert_exit_1_names_input(&out, "empty.mms");
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(
        !stdout.contains("Assembling 0 inputs:"),
        "the per-path guard fires before the input-count banner; stdout: {stdout}"
    );
}

#[test]
fn mmixdb_empty_file_among_others_still_exits_one() {
    let out = mmixdb()
        .arg(fixture("empty.mms"))
        .arg(fixture("hello.mms"))
        .output()
        .unwrap();
    assert_exit_1_names_input(&out, "empty.mms");
}

// ── regression: legitimate zero-instruction inputs stay unaffected ───────────
//
// The guard keys off the source an input contributes, never instruction
// count: a comment-only file and a definitions-only module both contribute
// source and must keep exiting 0 on `check`.

#[test]
fn check_comment_only_file_exits_zero() {
    let status = checksmix()
        .args(["check"])
        .arg(fixture("comment_only.mms"))
        .status()
        .unwrap();
    assert!(status.success(), "a comment-only file is a valid program");
}

#[test]
fn check_defs_only_file_exits_zero() {
    let status = checksmix()
        .args(["check"])
        .arg(fixture("defs_only.mms"))
        .status()
        .unwrap();
    assert!(
        status.success(),
        "a definitions-only module has zero instructions and is still valid"
    );
}

fn scratch_object(name: &str) -> PathBuf {
    std::env::temp_dir().join(format!("checksmix_{}_{}.mmo", name, std::process::id()))
}

#[test]
fn build_source_with_no_instructions_writes_an_object() {
    for fixture_name in ["comment_only.mms", "defs_only.mms"] {
        let object = scratch_object(&format!("build_{fixture_name}"));
        let out = checksmix()
            .args(["build", "-o"])
            .arg(&object)
            .arg(fixture(fixture_name))
            .output()
            .unwrap();
        let written = object.exists();
        let _ = std::fs::remove_file(&object);
        let stderr = String::from_utf8_lossy(&out.stderr);
        assert_eq!(out.status.code(), Some(0), "{fixture_name}: {stderr}");
        assert!(
            !stderr.contains("contributed no source"),
            "{fixture_name} contributes source; stderr: {stderr}"
        );
        assert!(written, "{fixture_name}: no object written");
    }
}

#[test]
fn mmixasm_source_with_no_instructions_writes_an_object() {
    for fixture_name in ["comment_only.mms", "defs_only.mms"] {
        let object = scratch_object(&format!("mmixasm_{fixture_name}"));
        let out = mmixasm()
            .arg("-o")
            .arg(&object)
            .arg(fixture(fixture_name))
            .output()
            .unwrap();
        let written = object.exists();
        let _ = std::fs::remove_file(&object);
        let stderr = String::from_utf8_lossy(&out.stderr);
        assert_eq!(out.status.code(), Some(0), "{fixture_name}: {stderr}");
        assert!(
            !stderr.contains("contributed no source"),
            "{fixture_name} contributes source; stderr: {stderr}"
        );
        assert!(written, "{fixture_name}: no object written");
    }
}

#[test]
fn object_built_from_a_source_with_no_instructions_runs_to_the_source_halt() {
    let object = scratch_object("run_empty");
    let built = checksmix()
        .args(["build", "-o"])
        .arg(&object)
        .arg(fixture("comment_only.mms"))
        .output()
        .unwrap();
    assert_eq!(built.status.code(), Some(0));
    let from_object = checksmix().arg("run").arg(&object).output().unwrap();
    let _ = std::fs::remove_file(&object);
    let from_source = checksmix()
        .arg("run")
        .arg(fixture("comment_only.mms"))
        .output()
        .unwrap();
    let halt = "HALT trap at PC=0x0000000000000100, exit code=256";
    for out in [&from_object, &from_source] {
        assert_eq!(out.status.code(), Some(0));
        let stderr = String::from_utf8_lossy(&out.stderr);
        assert!(stderr.contains(halt), "stderr: {stderr}");
    }
}

// ── run --max-steps: stop a program that has not halted ─────────────────────

#[test]
fn run_max_steps_stops_a_looping_mms_program() {
    let mut cmd = checksmix();
    cmd.args(["run", "--max-steps", "1000"])
        .arg(fixture("loop_forever.mms"));
    let out = hermetic_output_within(&mut cmd, Duration::from_secs(10));

    assert_exit_124_names_budget(
        &out,
        "program did not halt within 1000 instructions; @ = #100",
    );
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(
        stdout.contains("Executed 1000 instructions"),
        "stdout: {stdout}"
    );
    assert!(
        !stdout.contains("Execution completed."),
        "an exhausted budget must not print the completion line; stdout: {stdout}"
    );
}

#[test]
fn max_steps_without_a_subcommand_stops_the_default_run() {
    let mut cmd = checksmix();
    cmd.args(["--max-steps", "1000"])
        .arg(fixture("loop_forever.mms"));
    let out = hermetic_output_within(&mut cmd, Duration::from_secs(10));

    assert_exit_124_names_budget(
        &out,
        "program did not halt within 1000 instructions; @ = #100",
    );
}

#[test]
fn run_max_steps_stops_a_looping_mmo_program() {
    let tmp_mmo = std::env::temp_dir().join("checksmix_test_loop_forever.mmo");
    let build_status = checksmix()
        .args(["build", "-o"])
        .arg(&tmp_mmo)
        .arg(fixture("loop_forever.mms"))
        .status()
        .unwrap();
    assert!(build_status.success());

    let mut cmd = checksmix();
    cmd.args(["run", "--max-steps", "1000"]).arg(&tmp_mmo);
    let out = hermetic_output_within(&mut cmd, Duration::from_secs(10));

    let _ = std::fs::remove_file(&tmp_mmo);

    assert_exit_124_names_budget(
        &out,
        "program did not halt within 1000 instructions; @ = #100",
    );
}

#[test]
fn run_max_steps_one_stops_after_the_first_instruction_across_files() {
    let mut cmd = checksmix();
    cmd.args(["run", "--max-steps", "1"])
        .arg(fixture("multi_main.mms"))
        .arg(fixture("multi_lib.mms"));
    let out = hermetic_output(&mut cmd);

    assert_exit_124_names_budget(&out, "program did not halt within 1 instruction; @ = #200");
}

#[test]
fn run_halt_with_255_is_unchanged_by_a_budget_it_does_not_need() {
    let unflagged = hermetic_output(checksmix().args(["run"]).arg(fixture("halt_with_255.mms")));
    assert_eq!(unflagged.status.code(), Some(255));
    let stderr = String::from_utf8_lossy(&unflagged.stderr);
    let lines: Vec<&str> = stderr.lines().collect();
    assert_eq!(
        lines,
        vec!["HALT trap at PC=0x0000000000000104, exit code=255"]
    );
    let stdout = String::from_utf8_lossy(&unflagged.stdout);
    assert!(
        stdout.trim_end().ends_with("Execution completed."),
        "stdout: {stdout}"
    );

    let flagged = hermetic_output(
        checksmix()
            .args(["run", "--max-steps", "2"])
            .arg(fixture("halt_with_255.mms")),
    );
    assert_eq!(
        flagged.stdout, unflagged.stdout,
        "stdout must match exactly"
    );
    assert_eq!(
        flagged.stderr, unflagged.stderr,
        "stderr must match exactly"
    );
    assert_eq!(flagged.status.code(), unflagged.status.code());
}

#[test]
fn run_max_steps_equal_to_the_printed_count_lets_the_program_halt() {
    let program = fixture("halt_with_255.mms");
    let unbounded = hermetic_output(checksmix().args(["run"]).arg(&program));
    let stdout = String::from_utf8_lossy(&unbounded.stdout);
    let count: usize = stdout
        .lines()
        .find_map(|l| l.strip_prefix("Executed ")?.strip_suffix(" instructions"))
        .expect("an Executed line")
        .parse()
        .expect("a decimal count");
    assert!(count > 1, "the program must run past one instruction");

    let exact = hermetic_output(
        checksmix()
            .args(["run", "--max-steps", &count.to_string()])
            .arg(&program),
    );
    assert_eq!(exact.stdout, unbounded.stdout);
    assert_eq!(exact.stderr, unbounded.stderr);
    assert_eq!(exact.status.code(), unbounded.status.code());

    let short = hermetic_output(
        checksmix()
            .args(["run", "--max-steps", &(count - 1).to_string()])
            .arg(&program),
    );
    assert_eq!(short.status.code(), Some(124));
}

#[test]
fn run_max_steps_one_stops_before_the_halt_trap_executes() {
    let out = hermetic_output(
        checksmix()
            .args(["run", "--max-steps", "1"])
            .arg(fixture("halt_with_255.mms")),
    );

    assert_exit_124_names_budget(&out, "program did not halt within 1 instruction; @ = #104");
}

#[test]
fn run_max_steps_rejects_zero_and_non_numeric_values() {
    for bad in ["0", "ten"] {
        let out = hermetic_output(
            checksmix()
                .args(["run", "--max-steps", bad])
                .arg(fixture("hello.mms")),
        );

        assert_eq!(out.status.code(), Some(2), "bad value: {bad}");
        assert!(out.stdout.is_empty(), "bad value: {bad}");
        let stderr = String::from_utf8_lossy(&out.stderr);
        assert!(
            stderr.contains(&format!("invalid value '{bad}'")) && stderr.contains("--max-steps"),
            "stderr should name the rejected value and --max-steps; bad value: {bad}; \
             stderr: {stderr}"
        );
        assert!(
            !stderr.contains("unexpected argument"),
            "bad value: {bad}; stderr: {stderr}"
        );
    }
}

// ── An overflowing data value warns to stderr and still exits 0 ──────────────

fn overflow_warning() -> String {
    format!(
        "{}:5:17: warning: value 300 does not fit in a byte; its low byte assembles",
        fixture("overflowing_byte.mms").display()
    )
}

#[test]
fn check_overflowing_byte_warns_and_exits_zero() {
    let out = checksmix()
        .args(["check"])
        .arg(fixture("overflowing_byte.mms"))
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "an overflowing data value warns, it does not fail; stderr: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(
        stderr.contains(&overflow_warning()),
        "check should print the overflow warning; stderr: {stderr}"
    );
}

#[test]
fn mmixasm_overflowing_byte_warns_and_exits_zero() {
    let tmp_mmo = std::env::temp_dir().join("checksmix_test_overflowing_byte.mmo");
    let out = mmixasm()
        .args(["-o"])
        .arg(&tmp_mmo)
        .arg(fixture("overflowing_byte.mms"))
        .output()
        .unwrap();
    let _ = std::fs::remove_file(&tmp_mmo);
    assert!(
        out.status.success(),
        "an overflowing data value warns, it does not fail; stderr: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(
        stderr.contains(&overflow_warning()),
        "mmixasm should print the overflow warning; stderr: {stderr}"
    );
}

#[test]
fn mmixdb_overflowing_byte_warns_and_exits_zero() {
    let out = mmixdb()
        .arg(fixture("overflowing_byte.mms"))
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "an overflowing data value warns, it does not fail; stderr: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(
        stderr.contains(&overflow_warning()),
        "mmixdb should print the overflow warning; stderr: {stderr}"
    );
}

#[test]
fn run_overflowing_byte_warns_and_halts_cleanly() {
    let out = checksmix()
        .args(["run"])
        .arg(fixture("overflowing_byte.mms"))
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "an overflowing data value warns, it does not stop the run; stderr: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(
        stderr.contains(&overflow_warning()),
        "run should print the overflow warning; stderr: {stderr}"
    );
}

// ── mmixasm: a clean build writes nothing to stderr ──────────────────────

#[test]
fn mmixasm_clean_build_writes_nothing_to_stderr() {
    let tmp_mmo = std::env::temp_dir().join("checksmix_test_mmixasm_clean_build.mmo");
    let mut cmd = mmixasm();
    cmd.args(["-o"]).arg(&tmp_mmo).arg(fixture("hello.mms"));
    let out = hermetic_output(&mut cmd);
    let _ = std::fs::remove_file(&tmp_mmo);
    assert!(
        out.status.success(),
        "a clean build should succeed; stderr: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert!(
        out.stderr.is_empty(),
        "mmixasm should write nothing to stderr on a clean build; stderr: {}",
        String::from_utf8_lossy(&out.stderr)
    );
}

// ── StdIn reads: `checksmix run` from the shell, `mmixdb --stdin` from a
// file, rewound before every run ────────────────────────────────────────
//
// echo.mms reads one line with Fgets and echoes it; a failed read prints
// "no input" instead, so a test can tell the two cases apart in stdout
// alone.

#[test]
fn run_echo_fixture_prints_a_piped_stdin_line() {
    let mut cmd = checksmix();
    cmd.args(["run"]).arg(fixture("echo.mms"));
    let out = output_with_stdin(&mut cmd, b"hello\n");
    assert!(
        out.status.success(),
        "the echo fixture halts with $255=0; stderr: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(
        stdout.contains("hello"),
        "stdout should echo the piped line; stdout: {stdout}"
    );
}

#[test]
fn mmixdb_stdin_option_rewinds_between_two_run_commands() {
    let mut cmd = mmixdb();
    cmd.arg(fixture("echo.mms"))
        .arg("--stdin")
        .arg(fixture("echo_input.txt"));
    let out = output_with_stdin(&mut cmd, b"run\nrun\nquit\n");
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert_eq!(
        stdout.matches("world").count(),
        2,
        "run, run must echo the file's line twice; stdout: {stdout}"
    );
}

#[test]
fn mmixdb_stdin_option_rewinds_on_a_blank_line_repeating_run() {
    let mut cmd = mmixdb();
    cmd.arg(fixture("echo.mms"))
        .arg("--stdin")
        .arg(fixture("echo_input.txt"));
    let out = output_with_stdin(&mut cmd, b"run\n\nquit\n");
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert_eq!(
        stdout.matches("world").count(),
        2,
        "run, <blank> must echo the file's line twice; stdout: {stdout}"
    );
}

#[test]
fn mmixdb_blank_line_repeating_continue_does_not_rewind() {
    let mut cmd = mmixdb();
    cmd.arg(fixture("echo_loop.mms"))
        .arg("--stdin")
        .arg(fixture("echo_loop_input.txt"));
    let out = output_with_stdin(&mut cmd, b"break Main\nrun\ncontinue\n\nquit\n");
    let stdout = String::from_utf8_lossy(&out.stdout);
    let first = stdout.find("first-line");
    let second = stdout.find("second-line");
    assert_eq!(
        stdout.matches("first-line").count(),
        1,
        "the first line must be echoed once, not replayed; stdout: {stdout}"
    );
    assert_eq!(
        stdout.matches("second-line").count(),
        1,
        "continue's blank-line repeat must read the next line, not rewind; \
         stdout: {stdout}"
    );
    assert!(
        first < second,
        "first-line must precede second-line; stdout: {stdout}"
    );
}

#[test]
fn mmixdb_without_stdin_option_fails_the_guest_read_and_keeps_its_own_quit() {
    let mut cmd = mmixdb();
    cmd.arg(fixture("echo.mms"));
    let out = output_with_stdin(&mut cmd, b"run\nquit\n");
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(
        stdout.contains("no input"),
        "the guest's Fgets must fail without --stdin; stdout: {stdout}"
    );
    assert!(
        stdout.contains("Quit"),
        "mmixdb's own quit must still run -- the guest never sees it; stdout: {stdout}"
    );
}

#[test]
fn mmixdb_stdin_option_missing_file_exits_one() {
    let missing = fixture("no_such_stdin_input.txt");
    let out = mmixdb()
        .arg(fixture("echo.mms"))
        .arg("--stdin")
        .arg(&missing)
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(1));
    let stderr = String::from_utf8_lossy(&out.stderr);
    let expected = format!("mmixdb: error reading '{}': ", missing.display());
    assert!(
        stderr.contains(&expected),
        "stderr should name the missing file; stderr: {stderr}"
    );
}

// ── preprocess ───────────────────────────────────────────────────────────────

fn scratch_directory(name: &str) -> PathBuf {
    let directory = std::env::temp_dir().join(format!("checksmix_{}_{}", name, std::process::id()));
    std::fs::create_dir_all(&directory).unwrap();
    directory
}

/// What `preprocess` prints for `include_main.mms`.
fn preprocessed_include_main() -> String {
    let main = fixture("include_main.mms");
    let lib = fixture("include_lib.mms");
    format!(
        "# 2 \"{main}\"\n        LOC     #100\n\
         # 2 \"{lib}\"\n:LibHalt        TRAP    0,Halt,0\n\
         # 4 \"{main}\"\nMain    PUSHJ   $0,:LibHalt\n",
        main = main.display(),
        lib = lib.display(),
    )
}

#[test]
fn preprocess_prints_the_documented_example() {
    let directory = scratch_directory("preprocess_example");
    let host = "% header\nMain    SET     $1,1\nINCLUDE lib.mms\n        TRAP    0,Halt,0\n";
    std::fs::write(directory.join("a.mms"), host).unwrap();
    std::fs::write(directory.join("lib.mms"), "Inc     ADD     $1,$1,1\n").unwrap();

    let out = checksmix()
        .args(["preprocess", "a.mms"])
        .current_dir(&directory)
        .output()
        .unwrap();

    assert_eq!(
        String::from_utf8_lossy(&out.stdout),
        "# 2 \"a.mms\"\nMain    SET     $1,1\n# 1 \"lib.mms\"\nInc     ADD     $1,$1,1\n\
         # 4 \"a.mms\"\n        TRAP    0,Halt,0\n"
    );
    std::fs::remove_dir_all(&directory).unwrap();
}

#[test]
fn preprocess_prints_several_files_with_includes_expanded() {
    let second = fixture("hello.mms");
    let alone = checksmix().arg("preprocess").arg(&second).output().unwrap();
    let out = checksmix()
        .arg("preprocess")
        .arg(fixture("include_main.mms"))
        .arg(&second)
        .output()
        .unwrap();

    assert_eq!(out.status.code(), Some(0));
    assert!(out.stderr.is_empty());
    assert_eq!(
        String::from_utf8(out.stdout).unwrap(),
        preprocessed_include_main() + &String::from_utf8(alone.stdout).unwrap()
    );
}

#[test]
fn preprocess_writes_the_output_file_it_is_given() {
    let directory = scratch_directory("preprocess_output");
    for flag in ["-o", "--output"] {
        let output = directory.join("out.mms");
        let out = checksmix()
            .args(["preprocess", flag])
            .arg(&output)
            .arg(fixture("include_main.mms"))
            .output()
            .unwrap();
        assert_eq!(out.status.code(), Some(0), "{flag}");
        assert!(out.stdout.is_empty(), "{flag}");
        assert_eq!(
            std::fs::read_to_string(&output).unwrap(),
            preprocessed_include_main(),
            "{flag}"
        );
        std::fs::remove_file(&output).unwrap();
    }

    let out = checksmix()
        .args(["preprocess", "-o"])
        .arg(directory.join("absent").join("out.mms"))
        .arg(fixture("hello.mms"))
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(1));
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(stderr.starts_with("error writing '"), "stderr: {stderr}");
    std::fs::remove_dir_all(&directory).unwrap();
}

#[test]
fn preprocess_reports_loading_errors_as_check_does() {
    let directory = scratch_directory("preprocess_errors");
    let broken_include = directory.join("broken_include.mms");
    std::fs::write(&broken_include, "INCLUDE gone.mms\n").unwrap();
    let inputs = [
        directory.join("absent.mms"),
        broken_include,
        fixture("empty.mms"),
    ];

    for input in &inputs {
        let run = |command: &str| checksmix().arg(command).arg(input).output().unwrap();
        let checked = run("check");
        let preprocessed = run("preprocess");
        assert_eq!(preprocessed.status.code(), Some(1), "{}", input.display());
        assert!(preprocessed.stdout.is_empty(), "{}", input.display());
        assert_eq!(
            String::from_utf8_lossy(&preprocessed.stderr),
            String::from_utf8_lossy(&checked.stderr)
        );
    }
    std::fs::remove_dir_all(&directory).unwrap();
}

#[test]
fn preprocess_passes_a_syntax_error_through() {
    let out = checksmix()
        .arg("preprocess")
        .arg(fixture("include_bad_lib.mms"))
        .output()
        .unwrap();

    assert_eq!(out.status.code(), Some(0));
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(
        stdout.contains("THIS_IS_NOT_A_REAL_MNEMONIC $0,$1,$2"),
        "stdout: {stdout}"
    );
}

#[cfg(unix)]
#[test]
fn preprocess_refuses_a_file_name_holding_a_double_quote() {
    let directory = scratch_directory("preprocess_quote");
    let input = directory.join("say\"so.mms");
    std::fs::write(&input, "Main    TRAP    0,Halt,0\n").unwrap();
    let output = directory.join("out.mms");

    let printable = fixture("hello.mms");
    let to_stdout = checksmix()
        .arg("preprocess")
        .arg(&printable)
        .arg(&input)
        .output()
        .unwrap();
    let to_file = checksmix()
        .args(["preprocess", "-o"])
        .arg(&output)
        .arg(&printable)
        .arg(&input)
        .output()
        .unwrap();

    for out in [to_stdout, to_file] {
        assert_eq!(out.status.code(), Some(1));
        assert!(out.stdout.is_empty(), "nothing prints before a refusal");
        let stderr = String::from_utf8_lossy(&out.stderr);
        assert!(
            stderr.starts_with("cannot write a line directive for '"),
            "stderr: {stderr}"
        );
        assert!(stderr.contains("say\"so.mms"), "stderr: {stderr}");
        assert!(stderr.contains("double quote"), "stderr: {stderr}");
    }
    assert!(!output.exists(), "a refused output leaves no file");
    std::fs::remove_dir_all(&directory).unwrap();
}

#[test]
fn run_reads_an_include_two_directories_up() {
    let directory = scratch_directory("include_two_up");
    let inner = directory.join("a").join("b");
    std::fs::create_dir_all(&inner).unwrap();
    let exits_with = |status| format!("Main    SET     $255,{status}\n        TRAP    0,Halt,0\n");
    std::fs::write(directory.join("x.mms"), exits_with(11)).unwrap();
    std::fs::write(inner.join("x.mms"), exits_with(22)).unwrap();
    std::fs::write(inner.join("m.mms"), "        INCLUDE ../../x.mms\n").unwrap();

    let out = hermetic_output(checksmix().args(["run", "m.mms"]).current_dir(&inner));

    assert_eq!(
        out.status.code(),
        Some(11),
        "stderr: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    std::fs::remove_dir_all(&directory).unwrap();
}

// ── an output that is an input ───────────────────────────────────────────────

const ROOT_SOURCE: &str = "% my notes\n        INCLUDE i.mms\nMain    TRAP    0,Halt,0\n";
const INCLUDED_SOURCE: &str = "X       IS      1\n";

/// Every command that writes a file, ready to take the output path.
fn writing_commands() -> [(&'static str, Command); 3] {
    let mut preprocess = checksmix();
    preprocess.args(["preprocess", "-o"]);
    let mut build = checksmix();
    build.args(["build", "-o"]);
    let mut assemble = mmixasm();
    assemble.arg("-o");
    [
        ("preprocess", preprocess),
        ("build", build),
        ("mmixasm", assemble),
    ]
}

/// A directory holding `m.mms`, which includes `i.mms`.
fn program_with_an_include(name: &str) -> PathBuf {
    let directory = scratch_directory(name);
    std::fs::write(directory.join("m.mms"), ROOT_SOURCE).unwrap();
    std::fs::write(directory.join("i.mms"), INCLUDED_SOURCE).unwrap();
    directory
}

fn assert_refuses_output(out: &Output, output: &str, context: &str) {
    assert_eq!(out.status.code(), Some(1), "{context}");
    assert_eq!(
        String::from_utf8_lossy(&out.stderr),
        format!("output '{output}' is also an input\n"),
        "{context}"
    );
}

fn assert_sources_unchanged(directory: &Path, context: &str) {
    for (file, text) in [("m.mms", ROOT_SOURCE), ("i.mms", INCLUDED_SOURCE)] {
        assert_eq!(
            std::fs::read_to_string(directory.join(file)).unwrap(),
            text,
            "{context}: {file}"
        );
    }
}

#[test]
fn an_output_that_is_an_input_is_refused() {
    let directory = program_with_an_include("output_is_input");
    let mut outputs = vec!["m.mms", "./m.mms", "i.mms"];
    #[cfg(unix)]
    {
        std::os::unix::fs::symlink("m.mms", directory.join("link.mms")).unwrap();
        outputs.push("link.mms");
    }

    for output in outputs {
        for (name, mut cmd) in writing_commands() {
            let context = format!("{name} -o {output}");

            let out = hermetic_output(cmd.args([output, "m.mms"]).current_dir(&directory));

            assert_refuses_output(&out, output, &context);
            assert_sources_unchanged(&directory, &context);
        }
    }
    std::fs::remove_dir_all(&directory).unwrap();
}

#[test]
fn a_default_output_that_is_an_input_is_refused() {
    let directory = scratch_directory("default_output_is_input");
    let program = "Main    TRAP    0,Halt,0\n";
    std::fs::write(directory.join("s.mmo"), program).unwrap();
    let includer = format!("        INCLUDE t.mmo\n{program}");
    std::fs::write(directory.join("t.mms"), includer).unwrap();
    std::fs::write(directory.join("t.mmo"), INCLUDED_SOURCE).unwrap();

    for (input, output, text) in [
        ("s.mmo", "s.mmo", program),
        ("t.mms", "t.mmo", INCLUDED_SOURCE),
    ] {
        let mut build = checksmix();
        build.arg("build");
        for (name, mut cmd) in [("build", build), ("mmixasm", mmixasm())] {
            let context = format!("{name} {input}");

            let out = hermetic_output(cmd.arg(input).current_dir(&directory));

            assert_refuses_output(&out, output, &context);
            assert_eq!(
                std::fs::read_to_string(directory.join(output)).unwrap(),
                text,
                "{context}"
            );
        }
    }
    std::fs::remove_dir_all(&directory).unwrap();
}

#[test]
fn an_output_that_is_another_file_is_replaced() {
    let directory = program_with_an_include("output_is_another");

    for (name, mut cmd) in writing_commands() {
        std::fs::write(directory.join("old.out"), "stale").unwrap();

        let out = hermetic_output(cmd.args(["old.out", "m.mms"]).current_dir(&directory));

        assert_eq!(out.status.code(), Some(0), "{name}");
        assert_ne!(
            std::fs::read(directory.join("old.out")).unwrap(),
            b"stale",
            "{name}"
        );
        assert_sources_unchanged(&directory, name);
    }
    std::fs::remove_dir_all(&directory).unwrap();
}

#[test]
fn a_program_that_fails_to_assemble_reports_its_own_error_over_its_output() {
    let directory = scratch_directory("output_is_broken_input");
    let broken = "Main    NOSUCH  $1\n";
    std::fs::write(directory.join("bad.mms"), broken).unwrap();

    for (name, mut cmd) in writing_commands() {
        if name == "preprocess" {
            continue;
        }

        let out = hermetic_output(cmd.args(["bad.mms", "bad.mms"]).current_dir(&directory));

        assert_eq!(out.status.code(), Some(1), "{name}");
        let stderr = String::from_utf8_lossy(&out.stderr);
        assert!(stderr.contains("NOSUCH"), "{name}: {stderr}");
        assert!(!stderr.contains("also an input"), "{name}: {stderr}");
        assert_eq!(
            std::fs::read_to_string(directory.join("bad.mms")).unwrap(),
            broken,
            "{name}"
        );
    }
    std::fs::remove_dir_all(&directory).unwrap();
}

#[test]
fn mmixasm_lists_the_files_named_on_the_command_line() {
    let directory = scratch_directory("mmixasm_listing");
    let main = fixture("include_main.mms");
    let out = mmixasm()
        .arg("-o")
        .arg(directory.join("out.mmo"))
        .arg(&main)
        .output()
        .unwrap();

    assert_eq!(out.status.code(), Some(0));
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(
        stdout.starts_with(&format!("Assembling: {}\n", main.display())),
        "stdout: {stdout}"
    );
    assert!(!stdout.contains("include_lib.mms"), "stdout: {stdout}");
    std::fs::remove_dir_all(&directory).unwrap();
}

#[test]
fn mmixdb_shows_source_text_after_an_include_and_from_preprocessed_source() {
    let directory = scratch_directory("mmixdb_preprocessed");
    let main = fixture("include_main.mms");
    let preprocessed = directory.join("preprocessed.mms");
    let written = checksmix()
        .args(["preprocess", "-o"])
        .arg(&preprocessed)
        .arg(&main)
        .status()
        .unwrap();
    assert!(written.success());
    let current_line = format!("{}:4\tMain    PUSHJ   $0,:LibHalt\n", main.display());

    for input in [&main, &preprocessed] {
        let out = output_with_stdin(mmixdb().arg(input), b"quit\n");
        let stdout = String::from_utf8_lossy(&out.stdout);
        assert!(stdout.contains(&current_line), "stdout: {stdout}");
    }
    std::fs::remove_dir_all(&directory).unwrap();
}

// ── a closed stdout: exit 141 with no panic ──────────────────────────────────

#[cfg(unix)]
mod broken_pipe {
    use super::*;
    use std::io;

    const BROKEN_PIPE_STATUS: i32 = 141;

    fn assert_quiet_broken_pipe_exit(status: ExitStatus, stderr: &[u8]) {
        let stderr = String::from_utf8_lossy(stderr);
        assert_eq!(
            status.code(),
            Some(BROKEN_PIPE_STATUS),
            "expected exit 141 with no signal death; stderr: {stderr}"
        );
        assert!(!stderr.contains("panicked"), "stderr: {stderr}");
        assert!(!stderr.contains("failed printing"), "stderr: {stderr}");
    }

    fn assert_stopped_in_silence(status: ExitStatus, stderr: &[u8]) {
        assert_quiet_broken_pipe_exit(status, stderr);
        assert!(
            stderr.is_empty(),
            "the program ran on after the reader left; stderr: {}",
            String::from_utf8_lossy(stderr)
        );
    }

    fn leave_after_first_line(child: &mut Child) {
        let mut stdout = child.stdout.take().unwrap();
        let mut seen = Vec::new();
        let mut chunk = [0u8; 4096];
        while !seen.windows(6).any(|w| w == b"first\n") {
            let n = stdout.read(&mut chunk).unwrap();
            assert_ne!(n, 0, "stdout ended before the guest's first line");
            seen.extend_from_slice(&chunk[..n]);
        }
    }

    fn assert_flood_stops_when_the_reader_leaves(mut child: Child) {
        let stderr_reader = drain(child.stderr.take().unwrap());
        leave_after_first_line(&mut child);

        let status = wait_within(&mut child, STDIN_TIMEOUT);
        assert_stopped_in_silence(status, &stderr_reader.join().unwrap());
    }

    #[test]
    fn run_stops_the_program_when_the_reader_leaves_mid_output() {
        let child = checksmix()
            .args(["run"])
            .arg(fixture("flood_stdout.mms"))
            .env_remove("RUST_LOG")
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        assert_flood_stops_when_the_reader_leaves(child);
    }

    #[test]
    fn mmixdb_stops_the_program_when_the_reader_leaves_mid_output() {
        let mut child = mmixdb()
            .arg(fixture("flood_stdout.mms"))
            .env_remove("RUST_LOG")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        let mut commands = child.stdin.take().unwrap();
        commands.write_all(b"run\n").unwrap();
        assert_flood_stops_when_the_reader_leaves(child);
    }

    #[test]
    fn run_stops_a_mmo_program_when_the_reader_leaves_mid_output() {
        let tmp_mmo = std::env::temp_dir().join(format!(
            "checksmix_test_flood_stdout_{}.mmo",
            std::process::id()
        ));
        let build_status = checksmix()
            .args(["build", "-o"])
            .arg(&tmp_mmo)
            .arg(fixture("flood_stdout.mms"))
            .stdout(Stdio::null())
            .status()
            .unwrap();
        assert!(build_status.success());

        let child = checksmix()
            .args(["run"])
            .arg(&tmp_mmo)
            .env_remove("RUST_LOG")
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        assert_flood_stops_when_the_reader_leaves(child);

        let _ = std::fs::remove_file(&tmp_mmo);
    }

    #[test]
    fn preprocess_exits_141_when_the_reader_is_gone() {
        let (reader, writer) = io::pipe().unwrap();
        drop(reader);
        let mut child = checksmix()
            .args(["preprocess"])
            .arg(fixture("hello.mms"))
            .env_remove("RUST_LOG")
            .stdin(Stdio::null())
            .stdout(writer)
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        let stderr_reader = drain(child.stderr.take().unwrap());

        let status = wait_within(&mut child, STDIN_TIMEOUT);
        assert_stopped_in_silence(status, &stderr_reader.join().unwrap());
    }

    #[test]
    fn run_exits_141_when_the_reader_is_gone_before_the_banner() {
        let (reader, writer) = io::pipe().unwrap();
        drop(reader);
        let mut child = checksmix()
            .args(["run"])
            .arg(fixture("hello.mms"))
            .env_remove("RUST_LOG")
            .stdin(Stdio::null())
            .stdout(writer)
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        let stderr_reader = drain(child.stderr.take().unwrap());

        let status = wait_within(&mut child, STDIN_TIMEOUT);
        assert_quiet_broken_pipe_exit(status, &stderr_reader.join().unwrap());
    }
}

// ── a failing stdout other than a closed pipe: the error, exit 1 ─────────────

#[cfg(target_os = "linux")]
#[test]
fn run_exits_1_with_the_error_when_stdout_is_full() {
    let full = std::fs::OpenOptions::new()
        .write(true)
        .open("/dev/full")
        .unwrap();
    let mut child = checksmix()
        .args(["run"])
        .arg(fixture("hello.mms"))
        .env_remove("RUST_LOG")
        .stdin(Stdio::null())
        .stdout(full)
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let stderr_reader = drain(child.stderr.take().unwrap());

    let status = wait_within(&mut child, STDIN_TIMEOUT);
    let stderr = String::from_utf8_lossy(&stderr_reader.join().unwrap()).into_owned();
    assert_eq!(status.code(), Some(1), "stderr: {stderr}");
    assert!(
        stderr.contains("error writing to stdout"),
        "stderr: {stderr}"
    );
}
