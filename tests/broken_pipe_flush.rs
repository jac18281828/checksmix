#![cfg(all(feature = "cli", unix))]

//! The one test of `checksmix run`'s halt flush finding stdout's reader gone.
//! It lives in a test binary of its own: a sibling test thread's `fork` holds
//! a copy of the pipe's read end until its `exec`, and the guest's single
//! flush could land inside that window and succeed.

use std::io::{Read, Write};
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::thread;
use std::time::{Duration, Instant};

const BROKEN_PIPE_STATUS: i32 = 141;

#[test]
fn run_stops_at_the_halts_flush_when_the_reader_leaves_before_it() {
    let fixture = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests")
        .join("fixtures")
        .join("buffered_tail_stdout.mms");
    let mut child = Command::new(env!("CARGO_BIN_EXE_checksmix"))
        .arg("run")
        .arg(fixture)
        .env_remove("RUST_LOG")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let mut stderr_pipe = child.stderr.take().unwrap();
    let stderr_reader = thread::spawn(move || {
        let mut buf = Vec::new();
        stderr_pipe.read_to_end(&mut buf).unwrap();
        buf
    });
    let mut guest_input = child.stdin.take().unwrap();

    let mut stdout = child.stdout.take().unwrap();
    let mut seen = Vec::new();
    let mut chunk = [0u8; 4096];
    while !seen.windows(6).any(|w| w == b"first\n") {
        let n = stdout.read(&mut chunk).unwrap();
        assert_ne!(n, 0, "stdout ended before the guest's first line");
        seen.extend_from_slice(&chunk[..n]);
    }
    drop(stdout);
    guest_input.write_all(b"go\n").unwrap();

    let deadline = Instant::now() + Duration::from_secs(10);
    let status = loop {
        if let Some(status) = child.try_wait().unwrap() {
            break status;
        }
        if Instant::now() >= deadline {
            let _ = child.kill();
            let _ = child.wait();
            panic!("checksmix outlived its 10 s bound");
        }
        thread::sleep(Duration::from_millis(20));
    };
    let stderr = String::from_utf8_lossy(&stderr_reader.join().unwrap()).into_owned();
    assert_eq!(status.code(), Some(BROKEN_PIPE_STATUS), "stderr: {stderr}");
    assert!(
        stderr.is_empty(),
        "the program ran on after the reader left; stderr: {stderr}"
    );
}
