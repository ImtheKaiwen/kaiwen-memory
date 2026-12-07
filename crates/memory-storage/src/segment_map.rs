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
//!
//! Residual risk (not removed by any of the above). The guarantees (1) to (3) hold only against
//! this process. Another process running as the same operating-system user, or an administrator,
//! can still write to or truncate a segment file while it is mapped; no portable file lock
//! prevents it on Unix, and on Windows only deletion and truncation are refused, not writes to
//! the mapped range. Under Rust's rules that is undefined behaviour for the borrowed slice, not
//! merely a guaranteed fault: depending on the platform, a truncation can raise SIGBUS or an
//! access violation (the process dies), and a modification can change scores or offsets that were
//! verified at open (all reads go through bounds-checked slices and `from_le_bytes`, so the
//! realistic outcomes are a wrong answer, a panic or a crash; no read outside the mapping is
//! issued by this crate, and no data of another file is exposed). The same user can already read
//! and rewrite `vault.db` itself, so the incremental exposure is a crash or a wrong dense result,
//! not privilege escalation; the dense result of a request is never more trusted than the vault
//! directory's permissions. Mitigations in place: owner-only directory, immutable files, a full
//! checksum before registration, segments deleted at every open, and the SQLite scan as an
//! always-available fallback. Not done (would cost latency or portability): re-verifying the
//! checksum per request, `mlock`, or copying the segment into private memory.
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
