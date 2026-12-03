//! Tests for how a `BSPEC` block reaches the object file as a `lop_spec` record.

use super::*;
use crate::mmix::Stop;
use std::collections::BTreeMap;

const PREAMBLE: [u32; 2] = [0x9809_0101, 0];
const ADDU_1_2_3: u32 = 0x2301_0203;

fn lop_loc(addr: u64) -> [u32; 3] {
    [0x9801_0002, (addr >> 32) as u32, addr as u32]
}

fn postamble(entry: u64) -> [u32; 3] {
    [0x980A_00FF, (entry >> 32) as u32, entry as u32]
}

fn object_bytes(words: &[&[u32]]) -> Vec<u8> {
    words
        .iter()
        .flat_map(|run| run.iter())
        .flat_map(|word| word.to_be_bytes())
        .collect()
}

fn assemble(source: &str) -> MMixAssembler {
    let mut asm = MMixAssembler::new(source, "<test>");
    asm.parse()
        .unwrap_or_else(|e| panic!("failed to parse {source:?}: {e}"));
    asm
}

fn loaded(object: Vec<u8>) -> (u64, Vec<(u64, u8)>) {
    let mut mmix = MMix::new();
    let entry = MmoDecoder::new(object)
        .load(&mut mmix)
        .expect("the object file loads");
    (entry, mmix.occupied().collect())
}

const SPEC_PROGRAM: &str = "\tLOC #100\n\
    Main\tADDU $1,$2,3\n\
    \tLOC #200\n\
    \tBSPEC #1234\n\
    \tBYTE 1\n\
    \tWYDE #0203\n\
    \tBYTE 4\n\
    \tTETRA #05060708\n\
    \tBYTE 9\n\
    \tESPEC\n\
    \tLOC #300\n\
    \tTETRA #0A0B0C0D\n";

#[test]
fn test_bspec_block_is_written_as_one_lop_spec_record() {
    let object = assemble(SPEC_PROGRAM).generate_object_code();
    let expected = object_bytes(&[
        &PREAMBLE,
        &lop_loc(0x100),
        &[ADDU_1_2_3],
        &lop_loc(0x200),
        &[0x9808_1234],
        &[0x0100_0203, 0x0400_0000, 0x0506_0708, 0x0900_0000],
        &lop_loc(0x300),
        &[0x0A0B_0C0D],
        &postamble(0x100),
    ]);
    assert_eq!(object, expected);
}

#[test]
fn test_object_with_a_bspec_block_loads_as_the_program_without_it() {
    let with_block = assemble(SPEC_PROGRAM).generate_object_code();
    let without_block = assemble(
        "\tLOC #100\n\
         Main\tADDU $1,$2,3\n\
         \tLOC #300\n\
         \tTETRA #0A0B0C0D\n",
    )
    .generate_object_code();

    let (entry, memory) = loaded(with_block);
    let (expected_entry, expected_memory) = loaded(without_block);
    assert_eq!(entry, expected_entry);
    assert_eq!(memory, expected_memory);
    assert_eq!(entry, 0x100);
}

#[test]
fn test_bspec_payload_tetra_starting_with_the_escape_byte_is_quoted_and_skipped() {
    let source = "\tLOC #100\n\
        Main\tADDU $1,$2,3\n\
        \tBSPEC 5\n\
        \tTETRA #98112233\n\
        \tESPEC\n\
        \tLOC #200\n\
        \tTETRA #0A0B0C0D\n";
    let object = assemble(source).generate_object_code();
    let expected = object_bytes(&[
        &PREAMBLE,
        &lop_loc(0x100),
        &[ADDU_1_2_3],
        &[0x9808_0005],
        &[0x9800_0001, 0x9811_2233],
        &lop_loc(0x200),
        &[0x0A0B_0C0D],
        &postamble(0x100),
    ]);
    assert_eq!(object, expected);

    let (entry, memory) = loaded(object);
    assert_eq!(entry, 0x100);
    assert_eq!(
        memory.iter().filter(|(addr, _)| *addr >= 0x200).count(),
        4,
        "only the later data loads: {memory:?}"
    );
}

#[test]
fn test_bspec_blocks_sit_on_either_side_of_the_data_between_their_addresses() {
    let source = "\tLOC #300\n\
        \tBSPEC 2\n\
        \tBYTE 8\n\
        \tESPEC\n\
        \tLOC #100\n\
        \tBSPEC 1\n\
        \tBYTE 7\n\
        \tESPEC\n\
        \tLOC #200\n\
        Main\tTETRA #AAAAAAAA\n";
    let object = assemble(source).generate_object_code();
    let expected = object_bytes(&[
        &PREAMBLE,
        &lop_loc(0x100),
        &[0x9808_0001, 0x0700_0000],
        &lop_loc(0x200),
        &[0xAAAA_AAAA],
        &lop_loc(0x300),
        &[0x9808_0002, 0x0800_0000],
        &postamble(0x200),
    ]);
    assert_eq!(object, expected);
}

#[test]
fn test_bspec_blocks_at_one_address_keep_source_order_with_one_lop_loc() {
    let source = "\tLOC #100\n\
        \tBSPEC 2\n\
        \tBYTE 8\n\
        \tESPEC\n\
        \tBSPEC 1\n\
        \tBYTE 7\n\
        \tESPEC\n\
        Main\tTETRA #AAAAAAAA\n";
    let object = assemble(source).generate_object_code();
    let expected = object_bytes(&[
        &PREAMBLE,
        &lop_loc(0x100),
        &[0x9808_0002, 0x0800_0000],
        &[0x9808_0001, 0x0700_0000],
        &lop_loc(0x100),
        &[0xAAAA_AAAA],
        &postamble(0x100),
    ]);
    assert_eq!(object, expected);
}

#[test]
fn test_empty_bspec_block_is_a_lop_spec_with_no_payload() {
    let object = assemble("BSPEC 7\nESPEC\nMain ADDU $1,$2,3\n").generate_object_code();
    let expected = object_bytes(&[
        &PREAMBLE,
        &[0x9808_0007],
        &lop_loc(0),
        &[ADDU_1_2_3],
        &postamble(0),
    ]);
    assert_eq!(object, expected);

    let (entry, memory) = loaded(object);
    assert_eq!(entry, 0);
    assert_eq!(memory.len(), 4);
}

#[test]
fn test_bspec_block_inside_a_run_splits_it_and_resumes_behind_a_lop_loc() {
    let source = "\tLOC #100\n\
        Main\tBYTE 1\n\
        \tBSPEC 3\n\
        \tBYTE 9\n\
        \tESPEC\n\
        \tBYTE 2\n";
    let object = assemble(source).generate_object_code();
    let expected = object_bytes(&[
        &PREAMBLE,
        &lop_loc(0x100),
        &[0x0100_0000],
        &lop_loc(0x100),
        &[0x9808_0003, 0x0900_0000],
        &lop_loc(0x100),
        &[0x0002_0000],
        &postamble(0x100),
    ]);
    assert_eq!(object, expected);

    let (_, memory) = loaded(object);
    assert_eq!(
        memory.into_iter().collect::<BTreeMap<_, _>>(),
        BTreeMap::from([(0x100, 1), (0x101, 2)])
    );
}

#[test]
fn test_bspec_block_opened_past_the_end_follows_all_loaded_data() {
    let source = "\tLOC #FFFFFFFFFFFFFFFC\n\tSWYM\n\tBSPEC 0\n\tESPEC\n";
    let object = assemble(source).generate_object_code();
    let expected = object_bytes(&[
        &PREAMBLE,
        &lop_loc(0xFFFF_FFFF_FFFF_FFFC),
        &[0xFD00_0000],
        &[0x9808_0000],
        &postamble(0x100),
    ]);
    assert_eq!(object, expected);
    loaded(object);
}

#[test]
fn test_bspec_block_opened_past_the_end_follows_a_block_at_a_lower_address() {
    let source = "\tLOC #FFFFFFFFFFFFFFFC\n\tSWYM\n\tBSPEC 1\n\tBYTE 1\n\tESPEC\n\
        \tLOC #100\n\tBSPEC 2\n\tBYTE 2\n\tESPEC\n";
    let object = assemble(source).generate_object_code();
    let expected = object_bytes(&[
        &PREAMBLE,
        &lop_loc(0x100),
        &[0x9808_0002, 0x0200_0000],
        &lop_loc(0xFFFF_FFFF_FFFF_FFFC),
        &[0xFD00_0000],
        &[0x9808_0001, 0x0100_0000],
        &postamble(0x100),
    ]);
    assert_eq!(object, expected);
}

#[test]
fn test_object_with_a_4442_bspec_block_loads_and_runs_to_its_halt() {
    let source = "\tLOC #100\n\
        Main\tTRAP 0,Halt,0\n\
        \tLOC #200\n\
        \tBSPEC #4442\n\
        \tTETRA 3\n\
        \tBYTE \"abc\"\n\
        \tESPEC\n\
        \tLOC #300\n\
        \tTETRA #0A0B0C0D\n";
    let object = assemble(source).generate_object_code();

    let mut mmix = MMix::new();
    let decoder = MmoDecoder::new(object);
    let entry = decoder.load(&mut mmix).expect("the object file loads");
    assert_eq!(entry, 0x100);
    assert_eq!(mmix.read_tetra(0x300), 0x0A0B_0C0D);

    mmix.set_pc(entry);
    let (_, stop) = mmix.run_until(10, |_| false);
    assert_eq!(stop, Stop::Halted);
}

#[test]
fn test_bspec_block_data_is_evaluated_like_other_data() {
    assert!(assemble_err("BSPEC 1\nBYTE Undefined\nESPEC\nMain HALT\n").contains("Undefined"));
    assert!(assemble_err("BSPEC 1\nBYTE $1\nESPEC\nMain HALT\n").contains("register"));
}

#[test]
fn test_bspec_block_value_too_wide_for_its_unit_warns_and_keeps_the_low_byte() {
    let asm = assemble("BSPEC 1\nBYTE #1FF\nESPEC\nMain HALT\n");
    assert_eq!(asm.warnings().len(), 1, "{:?}", asm.warnings());
    assert!(asm.warnings()[0].contains("does not fit in a byte"));
    let object = asm.generate_object_code();
    assert_eq!(
        object[8..16],
        object_bytes(&[&[0x9808_0001, 0xFF00_0000]])[..]
    );
}

#[test]
fn test_bspec_block_data_use_of_a_predefined_name_forbids_redefining_it() {
    let err = assemble_err("BSPEC 1\nBYTE Fputs\nESPEC\nFputs IS 3\nMain HALT\n");
    assert!(
        err.contains("predefined symbol 'Fputs' redefined after its value was used"),
        "{err}"
    );
}
