//! Paged guest memory, the write journal, and multi-byte read/write helpers.

use super::MMix;
use std::cell::Cell;
use std::collections::HashMap;

use recent::{Recent, Slot};

/// Bytes in one page of guest memory: 2^13, because the MMIX definition
/// requires every page to be at least 2^13 bytes ("virtual address
/// translation", section 45 of Knuth's MMIX definition). Every legal guest
/// page therefore covers whole storage pages.
pub(super) const PAGE_SIZE: usize = 8192;

const SLOTS: usize = 4;

const _: () = assert!(PAGE_SIZE.is_power_of_two() && PAGE_SIZE >= 8192);

mod recent {
    use super::SLOTS;

    /// A cached page: its number and its index into the page list.
    #[derive(Clone, Copy)]
    pub(super) struct Slot {
        pub(super) number: u64,
        pub(super) index: usize,
    }

    /// The most recently used pages, most recent first, at most `SLOTS` of
    /// them.
    #[derive(Clone, Copy)]
    pub(super) struct Recent {
        slots: [Slot; SLOTS],
        len: usize,
    }

    impl Recent {
        pub(super) const EMPTY: Recent = Recent {
            slots: [Slot {
                number: 0,
                index: 0,
            }; SLOTS],
            len: 0,
        };

        /// The cached pages, most recent first.
        pub(super) fn live(&self) -> &[Slot] {
            &self.slots[..self.len]
        }

        /// Put `slot` first, dropping the least recently used page when the
        /// list is full.
        pub(super) fn push_front(&mut self, slot: Slot) {
            self.slots.copy_within(0..SLOTS - 1, 1);
            self.slots[0] = slot;
            self.len = (self.len + 1).min(SLOTS);
        }

        /// Move the page at `position` in [`Recent::live`] to the front.
        pub(super) fn promote(&mut self, position: usize) {
            let hit = self.slots[position];
            self.slots.copy_within(0..position, 1);
            self.slots[0] = hit;
        }
    }
}

struct Page {
    number: u64,
    bytes: [u8; PAGE_SIZE],
}

/// Guest memory: 2^64 bytes, all zero at the start and allocated one page at
/// a time. An address's page number is `addr / PAGE_SIZE` and its offset in
/// the page is `addr % PAGE_SIZE`. At 8 KiB a page there are 2^51 pages, so a
/// page number leaves its top 13 bits unused.
///
/// The four most recently used pages are remembered by index, so an access to
/// one of them skips the page map. A page, once allocated, stays until the
/// memory is dropped.
pub(super) struct Memory {
    page_map: HashMap<u64, usize>,
    pages: Vec<Page>,
    recent: Cell<Recent>,
}

impl Memory {
    pub(super) fn new() -> Self {
        Self {
            page_map: HashMap::new(),
            pages: Vec::new(),
            recent: Cell::new(Recent::EMPTY),
        }
    }

    fn cache(&self, number: u64, index: usize) {
        let mut recent = self.recent.get();
        recent.push_front(Slot { number, index });
        self.recent.set(recent);
    }

    fn lookup(&self, number: u64) -> Option<usize> {
        let mut recent = self.recent.get();
        if let Some(position) = recent.live().iter().position(|slot| slot.number == number) {
            let index = recent.live()[position].index;
            if position != 0 {
                recent.promote(position);
                self.recent.set(recent);
            }
            return Some(index);
        }
        let index = *self.page_map.get(&number)?;
        self.cache(number, index);
        Some(index)
    }

    fn allocate(&mut self, number: u64) -> usize {
        if let Some(index) = self.lookup(number) {
            return index;
        }
        let index = self.pages.len();
        self.pages.push(Page {
            number,
            bytes: [0; PAGE_SIZE],
        });
        self.page_map.insert(number, index);
        self.cache(number, index);
        index
    }

    /// The `N` bytes at `addr`, a multiple of `N`, a power of two up to 8.
    pub(super) fn load<const N: usize>(&self, addr: u64) -> [u8; N] {
        let mut bytes = [0; N];
        if let Some(index) = self.lookup(addr / PAGE_SIZE as u64) {
            let offset = addr as usize % PAGE_SIZE;
            bytes.copy_from_slice(&self.pages[index].bytes[offset..offset + N]);
        }
        bytes
    }

    /// Store `N` bytes at `addr`, a multiple of `N`, a power of two up to 8.
    pub(super) fn store<const N: usize>(&mut self, addr: u64, bytes: [u8; N]) {
        let number = addr / PAGE_SIZE as u64;
        if bytes == [0; N] && self.lookup(number).is_none() {
            return;
        }
        let index = self.allocate(number);
        let offset = addr as usize % PAGE_SIZE;
        self.pages[index].bytes[offset..offset + N].copy_from_slice(&bytes);
    }

    /// Every nonzero byte with its address, in ascending address order.
    pub(super) fn occupied(&self) -> impl Iterator<Item = (u64, u8)> {
        let mut pages: Vec<&Page> = self.pages.iter().collect();
        pages.sort_unstable_by_key(|page| page.number);
        pages.into_iter().flat_map(|page| {
            let base = page.number * PAGE_SIZE as u64;
            page.bytes
                .iter()
                .enumerate()
                .filter(|&(_, &byte)| byte != 0)
                .map(move |(offset, &byte)| (base + offset as u64, byte))
        })
    }
}

impl MMix {
    fn journal_write(&mut self, addr: u64, len: u64) {
        if self.journal_enabled {
            for offset in 0..len {
                self.journal.insert(addr.wrapping_add(offset));
            }
        }
    }

    /// Read a byte from memory at the given address. All memory starts at
    /// zero, but a guest program should not depend on it.
    pub fn read_byte(&self, addr: u64) -> u8 {
        let [byte] = self.memory.load(addr);
        byte
    }

    /// Write a byte to memory at the given address.
    pub fn write_byte(&mut self, addr: u64, value: u8) {
        self.memory.store(addr, [value]);
        self.journal_write(addr, 1);
    }

    /// Every address with a nonzero byte, in ascending address order — the
    /// memory's contents for a caller that wants to display or diff them.
    pub fn occupied(&self) -> impl Iterator<Item = (u64, u8)> {
        self.memory.occupied()
    }

    /// Combine a loaded byte with whatever already sits at `addr` by XOR --
    /// MMIX's loader rule, so two assemblies of the same address combine
    /// rather than one silently overwriting the other -- and record `addr`
    /// into `loaded` regardless of the result. `write_image`'s and a `.mmo`
    /// load's per-byte loops call this in place of `write_byte` so that a
    /// zero byte the loaded program actually placed stays visible to
    /// [`MMix::loaded_extent`] though [`MMix::occupied`] omits it. Not for
    /// general writes: a running program's own stores (register-stack
    /// spills, `STO`, ...) must go through plain `write_byte`, or
    /// `loaded_extent` would degrade into the write journal's noise.
    pub(crate) fn write_loaded_byte(&mut self, addr: u64, value: u8) {
        let combined = self.read_byte(addr) ^ value;
        self.write_byte(addr, combined);
        self.loaded.insert(addr);
    }

    /// Every address `write_image` loaded, in ascending order, paired with
    /// its **current** byte value (a later overwrite during execution shows
    /// the new value here, same as [`MMix::occupied`] would if that value is
    /// nonzero).
    ///
    /// Unlike [`MMix::occupied`], this includes a byte that the loaded
    /// program set to zero. A zero byte is never listed by `occupied`, so it
    /// can't tell "loaded and zero" from "never written." This can, so it is
    /// what a caller wants for the real loaded extent instead of a set with
    /// silent holes.
    pub fn loaded_extent(&self) -> impl Iterator<Item = (u64, u8)> + '_ {
        self.loaded.iter().map(|&addr| (addr, self.read_byte(addr)))
    }

    /// Enable or disable the write journal. While enabled, every
    /// write accessor records each byte address it writes (including a
    /// zero byte, which removes the address from [`MMix::occupied`] — that
    /// removal is itself a state change worth journaling). Survives
    /// [`MMix::reset`]; the accumulated addresses do not.
    pub fn set_journal(&mut self, on: bool) {
        self.journal_enabled = on;
    }

    /// Drain the journal, returning every address written since the last
    /// call, deduplicated and in ascending order — matching
    /// [`MMix::occupied`]'s ordering.
    pub fn take_journal(&mut self) -> Vec<u64> {
        let mut addrs: Vec<u64> = self.journal.drain().collect();
        addrs.sort_unstable();
        addrs
    }

    /// Read a wyde (2 bytes) from memory at the address rounded down to a
    /// multiple of 2: `M_2[A] = M_2[2*floor(A/2)]`.
    /// Example: a wyde at #103 reads bytes #102..#103.
    pub fn read_wyde(&self, addr: u64) -> u16 {
        u16::from_be_bytes(self.memory.load(addr & !1))
    }

    /// Write a wyde (2 bytes) to memory at the address rounded down to a
    /// multiple of 2: `M_2[A] = M_2[2*floor(A/2)]`.
    pub fn write_wyde(&mut self, addr: u64, value: u16) {
        let addr = addr & !1;
        self.memory.store(addr, value.to_be_bytes());
        self.journal_write(addr, 2);
    }

    /// Read a tetra (4 bytes) from memory at the address rounded down to a
    /// multiple of 4: `M_4[A] = M_4[4*floor(A/4)]`.
    pub fn read_tetra(&self, addr: u64) -> u32 {
        u32::from_be_bytes(self.memory.load(addr & !3))
    }

    /// Write a tetra (4 bytes) to memory at the address rounded down to a
    /// multiple of 4: `M_4[A] = M_4[4*floor(A/4)]`.
    pub fn write_tetra(&mut self, addr: u64, value: u32) {
        let addr = addr & !3;
        self.memory.store(addr, value.to_be_bytes());
        self.journal_write(addr, 4);
    }

    /// Read an octa (8 bytes) from memory at the address rounded down to a
    /// multiple of 8: `M_8[A] = M_8[8*floor(A/8)]`.
    /// Example: any address in #100..#107 reads bytes #100..#107.
    pub fn read_octa(&self, addr: u64) -> u64 {
        u64::from_be_bytes(self.memory.load(addr & !7))
    }

    /// Write an octa (8 bytes) to memory at the address rounded down to a
    /// multiple of 8: `M_8[A] = M_8[8*floor(A/8)]`.
    pub fn write_octa(&mut self, addr: u64, value: u64) {
        let addr = addr & !7;
        self.memory.store(addr, value.to_be_bytes());
        self.journal_write(addr, 8);
    }

    /// Fetch the next instruction from memory and decode it.
    /// Returns (OP, X, Y, Z) where:
    /// - OP is the opcode
    /// - X, Y, Z are the operand bytes
    pub fn fetch_instruction(&self) -> (u8, u8, u8, u8) {
        let instruction = self.read_tetra(self.pc);
        let op = (instruction >> 24) as u8;
        let x = (instruction >> 16) as u8;
        let y = (instruction >> 8) as u8;
        let z = instruction as u8;
        (op, x, y, z)
    }
}
