//! The only `unsafe` of this crate (the workspace default is `unsafe_code = "deny"`): a read-only
//! memory map of an IMMUTABLE derived vector segment (ADR-0045).
//!
//! Soundness argument. `memmap2::Mmap::map` is unsafe because another process or thread could
//! modify or truncate the file while it is mapped, which is undefined behaviour for the slice we
//! expose. Here: (1) segment files are created by this process in a vault-private directory, are
//! written completely and fsynced before they are renamed to their final name, and are never
//! modified afterwards (a new generation is a new file); (2) the only deletion happens after the
//! last reader lease has dropped the mapping (`Segment` is held by `Arc`; the manager waits for
//! the strong count to reach zero before deleting), and on Windows deleting or truncating a mapped
//! file is refused by the operating system; (3) the bytes are verified (SHA-256 over the whole
//! body) before the segment is ever registered, and every offset is bounds-checked at open.
//! What remains is an external process truncating a vault-private file while it is mapped; the
//! vault directory is owner-only, and a truncation can at worst fault the process, not leak data.
#![allow(unsafe_code)]

use std::fs::File;
use std::io;
use std::path::Path;

pub(crate) struct Mapped(memmap2::Mmap);

impl Mapped {
    pub(crate) fn open(path: &Path) -> io::Result<Self> {
        let file = File::open(path)?;
        // SAFETY: see the module documentation.
        let map = unsafe { memmap2::Mmap::map(&file)? };
        Ok(Self(map))
    }

    pub(crate) fn bytes(&self) -> &[u8] {
        &self.0
    }
}
