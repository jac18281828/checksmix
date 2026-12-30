//! A whole MMIXAL program writes a file, reads it back and compares the bytes.

use checksmix::{MMix, MMixAssembler, Stop, entry_point, start_program, write_image};
use std::path::{Path, PathBuf};
use std::{env, fs, process};

const PAYLOAD: [u8; 20] = *b"\x00\x01\r\n\x1A\x7F\x80\xFE\xFFchecksmix!\n";
const STEP_LIMIT: usize = 1_000;
const CALL_FAILED: u64 = 1;
const BYTES_DIFFER: u64 = 2;

struct TempFile(PathBuf);

impl TempFile {
    fn new(label: &str) -> Self {
        Self(env::temp_dir().join(format!("checksmix_round_trip_{}_{label}", process::id())))
    }
}

impl Drop for TempFile {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.0);
    }
}

fn byte_list(bytes: &[u8]) -> String {
    let bytes: Vec<String> = bytes.iter().map(|b| format!("#{b:02X}")).collect();
    bytes.join(",")
}

/// A program that writes `PAYLOAD` to `path`, reads it back and compares the
/// bytes read with `expected`. It exits 0 when they match, `BYTES_DIFFER` when
/// they differ, and `CALL_FAILED` when a file call fails or a second `Fclose`
/// returns other than -1.
fn round_trip_program(path: &Path, expected: &[u8; PAYLOAD.len()]) -> String {
    let name = byte_list(path.to_str().unwrap().as_bytes());
    let payload = byte_list(&PAYLOAD);
    let expected = byte_list(expected);
    let unread = byte_list(&[0xAA; PAYLOAD.len()]);
    let len = PAYLOAD.len();
    format!(
        "
Handle  IS      3
Len     IS      {len}

        LOC     Data_Segment
        GREG    @
Writing OCTA    Name,BinaryWrite
Reading OCTA    Name,BinaryRead
Source  OCTA    Payload,Len
Target  OCTA    ReadBuf,Len
Payload BYTE    {payload}
Expect  BYTE    {expected}
ReadBuf BYTE    {unread}
Name    BYTE    {name},0

        LOC     #100
Main    LDA     $255,Writing
        TRAP    0,Fopen,Handle
        BNZ     $255,Failed
        LDA     $255,Source
        TRAP    0,Fwrite,Handle
        BNZ     $255,Failed
        TRAP    0,Fclose,Handle
        BNZ     $255,Failed
        LDA     $255,Reading
        TRAP    0,Fopen,Handle
        BNZ     $255,Failed
        LDA     $255,Target
        TRAP    0,Fread,Handle
        BNZ     $255,Failed
        TRAP    0,Fclose,Handle
        BNZ     $255,Failed
        TRAP    0,Fclose,Handle
        ADD     $255,$255,1
        BNZ     $255,Failed

        LDA     $1,Expect
        LDA     $2,ReadBuf
        SET     $3,0
Loop    LDBU    $4,$1,$3
        LDBU    $5,$2,$3
        CMP     $6,$4,$5
        BNZ     $6,Differ
        ADD     $3,$3,1
        CMP     $6,$3,Len
        BNZ     $6,Loop
        SET     $255,0
        TRAP    0,Halt,0

Failed  SET     $255,{CALL_FAILED}
        TRAP    0,Halt,0
Differ  SET     $255,{BYTES_DIFFER}
        TRAP    0,Halt,0
"
    )
}

fn exit_code(source: &str) -> u64 {
    let mut assembler = MMixAssembler::new(source, "round_trip.mms");
    assembler.parse().unwrap();
    let mut mmix = MMix::new();
    write_image(&mut mmix, &assembler);
    start_program(&mut mmix, entry_point(&assembler));
    let (_, stop) = mmix.run_until(STEP_LIMIT, |_| false);
    assert_eq!(stop, Stop::Halted, "within {STEP_LIMIT} instructions");
    mmix.get_exit_code()
}

#[test]
fn a_program_reads_back_the_bytes_it_wrote() {
    let file = TempFile::new("same");
    assert_eq!(exit_code(&round_trip_program(&file.0, &PAYLOAD)), 0);
    assert_eq!(fs::read(&file.0).unwrap(), PAYLOAD);
}

#[test]
fn the_same_program_notices_one_wrong_byte() {
    let file = TempFile::new("differ");
    let mut expected = PAYLOAD;
    expected[PAYLOAD.len() - 1] ^= 1;
    let program = round_trip_program(&file.0, &expected);
    assert_eq!(exit_code(&program), BYTES_DIFFER);
}
