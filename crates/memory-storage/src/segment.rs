//! M5-E (ADR-0045): rebuildable, memory-mapped FP32 vector segments, and the exact scan over them.
//!
//! SQLite stays canonical. A segment is a DERIVED, immutable file holding the current-revision
//! vectors of one (workspace, embedding space) at one durable generation (`vector_generations`,
//! advanced by triggers inside every transaction that changes a vector row). A reader may use a
//! segment only if its generation and epoch equal the ones read in the SAME snapshot as the
//! request; otherwise it falls back to the SQLite scan of M5-D, which remains the reference oracle.
//! Segments hold no authorization decision: eligibility is computed per request from the
//! canonical tables and applied as a mask.
//!
//! Segments are sensitive derived data. They live under `<vault>/derived/`, which backups and
//! exports never read; they are removed when the store opens, when a restore runs, and, before a
//! purge is acknowledged, when the purge touched the workspace they belong to.

use crate::segment_map::Mapped;
use memory_core::StoreError;
use memory_core::dense::{Candidate, QueryVector};
use rusqlite::{Connection, params};
use sha2::{Digest, Sha256};
use std::cmp::Ordering;
use std::collections::{HashMap, HashSet};
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering as AtOrd};
use std::sync::{Arc, Mutex, Weak};
use std::time::{Duration, Instant};

const MAGIC: &[u8; 8] = b"KWSEG\0\0\x01";
const FORMAT: u32 = 1;
const HEADER: usize = 128;
const ENTRY: usize = 48;
const ALIGN: usize = 64;
const TRAILER: usize = 32;
/// Largest record identifier handle table we are willing to index densely (see `Cur`).
const MAX_RID: i64 = 32 << 20;
/// The f32 pre-score is only used where its error can be bounded (see `margin`): the query and
/// every stored vector must have a Euclidean norm in `[2^-48, 2^48]`. Then every product is below
/// 2^96 (no overflow), the unnormalized dot is not lost to underflow relative to the norms
/// (absolute underflow error at most `dim * 2^-150` against norms whose product is at least
/// 2^-96), and the inverse norms are normal f32 numbers. A query outside the range is answered by
/// the scalar f64 kernel; a stored row outside it is scored with the f64 reference inside the
/// fast scan.
const FAST_NORM_LO: f64 = 1.0 / (1u64 << 48) as f64;
const FAST_NORM_HI: f64 = (1u64 << 48) as f64;

/// Margin of the f32 pre-score selection. The pre-score error of one row is below
/// `(dimension + 4) * 2^-24` for vectors in the range above (rounding of the 8-lane f32 dot, at
/// most `dimension / 8 + 8` additions deep, plus three roundings of the normalization); half of
/// `margin` must cover it twice (a record of the true top-K can look worse by that error and the
/// K-th approximate score better by it), so `margin = 2 * (dimension + 16) * 2^-23`, never below
/// 1e-3. Every memory within the margin of the K-th pre-score is rescored with the f64 reference.
fn margin(dim: usize) -> f32 {
    (((dim as f32) + 16.0) * 2.0 * 2f32.powi(-23)).max(1e-3)
}

fn align(n: usize) -> usize {
    n.div_ceil(ALIGN) * ALIGN
}

fn le32(b: &[u8], at: usize) -> u32 {
    u32::from_le_bytes(b[at..at + 4].try_into().unwrap())
}
fn le64(b: &[u8], at: usize) -> u64 {
    u64::from_le_bytes(b[at..at + 8].try_into().unwrap())
}

/// 64-bit FNV-1a of a memory identifier: a cheap binding of a segment row to the record whose
/// current-state row carries the same record handle.
pub(crate) fn id_hash(id: &[u8]) -> u64 {
    let mut h = 0xcbf2_9ce4_8422_2325u64;
    for b in id {
        h ^= u64::from(*b);
        h = h.wrapping_mul(0x0000_0100_0000_01b3);
    }
    h
}

// ---------------------------------------------------------------- purge obligations

// The purge-commit counter of a store (`SqliteStore::purges`) is advanced by its writer right
// after a transaction that recorded an obligation, before any caller is told the outcome; it
// only tells a sweep that it has something to look at (the obligations themselves are rows of
// `derived_purge_seq`).
thread_local! {
    static PENDING: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// Called by the code that deletes vectors because a record must not be retained (archive,
/// redaction, space clearing), inside the very transaction that deletes them: the obligation to
/// retire the workspace's segments commits or rolls back together with the deletion. An error
/// here fails that transaction (a purge that cannot record its obligation does not happen).
pub(crate) fn note_purge(c: &Connection, ws: &str) -> Result<(), StoreError> {
    c.prepare_cached(
        "INSERT INTO derived_purge_seq(workspace_id, seq) VALUES (?1, 1)          ON CONFLICT(workspace_id) DO UPDATE SET seq = seq + 1",
    )
    .and_then(|mut s| s.execute([ws]))
    .map_err(|e| StoreError::Internal(format!("cannot record a purge obligation: {e}")))?;
    PENDING.with(|p| p.set(true));
    Ok(())
}

/// The writer calls this after a group of transactions finished (committed or rolled back) and
/// before it replies: a rollback only causes a harmless extra look at the table.
pub(crate) fn publish_committed(counter: &AtomicU64) {
    if PENDING.with(|p| p.replace(false)) {
        counter.fetch_add(1, AtOrd::AcqRel);
    }
}

// ---------------------------------------------------------------- the segment

/// A verified, mapped segment. Read-only.
pub(crate) struct Segment {
    map: Mapped,
    pub(crate) workspace: String,
    pub(crate) space: String,
    pub(crate) epoch: String,
    pub(crate) generation: u64,
    pub(crate) dim: usize,
    pub(crate) rows: usize,
    pub(crate) memories: usize,
    off_vec: usize,
    off_norm: usize,
    off_ent: usize,
    off_str: usize,
    str_len: usize,
    pub(crate) path: PathBuf,
}

#[derive(Clone, Copy)]
pub(crate) struct Entry {
    pub rid: i64,
    pub revision: u64,
    pub id_hash: u64,
    pub id_off: u32,
    pub id_len: u32,
    pub row_start: u32,
    pub row_len: u32,
    pub chunk_count: u32,
}

impl Segment {
    fn bytes(&self) -> &[u8] {
        self.map.bytes()
    }

    pub(crate) fn entry(&self, m: usize) -> Entry {
        let b = &self.bytes()[self.off_ent + m * ENTRY..][..ENTRY];
        Entry {
            rid: le64(b, 0) as i64,
            revision: le64(b, 8),
            id_hash: le64(b, 16),
            id_off: le32(b, 24),
            id_len: le32(b, 28),
            row_start: le32(b, 32),
            row_len: le32(b, 36),
            chunk_count: le32(b, 40),
        }
    }

    pub(crate) fn id(&self, e: &Entry) -> &[u8] {
        &self.bytes()[self.off_str + e.id_off as usize..][..e.id_len as usize]
    }

    pub(crate) fn vector(&self, row: usize) -> &[u8] {
        let n = self.dim * 4;
        &self.bytes()[self.off_vec + row * n..][..n]
    }

    /// `1 / norm` of a stored vector, 0 when the vector is unusable (wrong size, not finite, zero).
    fn inv_norm(&self, row: usize) -> f32 {
        f32::from_le_bytes(
            self.bytes()[self.off_norm + row * 4..][..4]
                .try_into()
                .unwrap(),
        )
    }

    /// Open and VERIFY: magic, format, bounds, SHA-256 of the whole body, binding to the expected
    /// workspace and space. Anything wrong is a rejection (the caller falls back to SQLite).
    pub(crate) fn open(path: &Path, workspace: &str, space: &str) -> Result<Segment, String> {
        let map = Mapped::open(path).map_err(|e| format!("open: {e}"))?;
        let b = map.bytes();
        if b.len() < HEADER + TRAILER || &b[..8] != MAGIC {
            return Err("not a segment".into());
        }
        if le32(b, 8) != FORMAT {
            return Err("unknown segment format".into());
        }
        let body = le64(b, 80) as usize;
        if body + TRAILER != b.len() {
            return Err("incomplete segment (length)".into());
        }
        let digest = Sha256::digest(&b[..body]);
        if digest.as_slice() != &b[body..] {
            return Err("segment checksum mismatch".into());
        }
        let dim = le32(b, 12) as usize;
        let rows = le64(b, 16) as usize;
        let memories = le64(b, 24) as usize;
        let generation = le64(b, 32);
        let (off_vec, off_norm, off_ent, off_str) = (
            le64(b, 40) as usize,
            le64(b, 48) as usize,
            le64(b, 56) as usize,
            le64(b, 64) as usize,
        );
        let str_len = le64(b, 72) as usize;
        let meta_len = le32(b, 88) as usize;
        let ok = dim > 0
            && dim <= 4096
            && HEADER + meta_len <= off_vec
            && off_vec % ALIGN == 0
            && off_norm == off_vec + rows * dim * 4
            && off_ent >= off_norm + rows * 4
            && off_ent % ALIGN == 0
            && off_str == off_ent + memories * ENTRY
            && off_str + str_len == body;
        if !ok {
            return Err("segment layout out of bounds".into());
        }
        let meta: serde_json::Value = serde_json::from_slice(&b[HEADER..HEADER + meta_len])
            .map_err(|_| "segment metadata".to_string())?;
        let get = |k: &str| meta.get(k).and_then(|v| v.as_str()).map(str::to_string);
        let (Some(w), Some(s), Some(epoch)) = (get("workspace"), get("space"), get("epoch")) else {
            return Err("segment metadata".into());
        };
        if w != workspace || s != space {
            return Err("segment belongs to another workspace or space".into());
        }
        let seg = Segment {
            map,
            workspace: w,
            space: s,
            epoch,
            generation,
            dim,
            rows,
            memories,
            off_vec,
            off_norm,
            off_ent,
            off_str,
            str_len,
            path: path.to_path_buf(),
        };
        // every entry points inside the sections
        for m in 0..seg.memories {
            let e = seg.entry(m);
            let rows_ok = (e.row_start as usize)
                .checked_add(e.row_len as usize)
                .is_some_and(|end| end <= seg.rows);
            let id_ok = (e.id_off as usize)
                .checked_add(e.id_len as usize)
                .is_some_and(|end| end <= seg.str_len);
            if !rows_ok || !id_ok {
                return Err("segment entry out of bounds".into());
            }
        }
        Ok(seg)
    }
}

// ---------------------------------------------------------------- build

pub(crate) enum BuildError {
    /// the space has no vectors (nothing to build)
    Empty,
    Cancelled,
    Failed(String),
}

fn io_err(e: std::io::Error) -> BuildError {
    BuildError::Failed(format!("io: {e}"))
}

/// Build one segment from one read snapshot of `conn` and publish it under its final name. Never
/// touches the writer: it only reads. `cancel` is polled while streaming.
pub(crate) fn build(
    conn: &Connection,
    dir: &Path,
    ws: &str,
    space: &str,
    cancel: &AtomicBool,
    delay_us: &AtomicU64,
) -> Result<PathBuf, BuildError> {
    let tx = conn
        .unchecked_transaction()
        .map_err(|e| BuildError::Failed(e.to_string()))?;
    let (generation, epoch): (i64, String) = tx
        .query_row(
            "SELECT generation, epoch FROM vector_generations WHERE workspace_id = ?1 AND space_id = ?2",
            params![ws, space],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .map_err(|_| BuildError::Empty)?;
    let dim: i64 = tx
        .query_row(
            "SELECT dimension FROM embedding_spaces WHERE id = ?1",
            [space],
            |r| r.get(0),
        )
        .map_err(|e| BuildError::Failed(e.to_string()))?;
    let dim = dim as usize;
    std::fs::create_dir_all(dir).map_err(io_err)?;
    let nonce = format!("{:016x}", rand_u64());
    let tmp = dir.join(format!("tmp-{nonce}.part"));
    let result = (|| -> Result<PathBuf, BuildError> {
        let meta = serde_json::json!({"workspace": ws, "space": space, "epoch": epoch}).to_string();
        let off_vec = align(HEADER + meta.len());
        let mut f = std::fs::OpenOptions::new()
            .create_new(true)
            .write(true)
            .read(true)
            .open(&tmp)
            .map_err(io_err)?;
        let mut w = std::io::BufWriter::with_capacity(1 << 20, &mut f);
        w.write_all(&vec![0u8; off_vec]).map_err(io_err)?;
        let mut norms: Vec<f32> = Vec::new();
        let mut entries: Vec<[u8; ENTRY]> = Vec::new();
        let mut strings: Vec<u8> = Vec::new();
        {
            let mut st = tx
                .prepare(
                    "SELECT v.memory_id, v.chunk_count, v.revision, s.rid, v.vector
                     FROM memory_vectors v JOIN current_state s
                       ON s.workspace_id = v.workspace_id AND s.memory_id = v.memory_id AND s.rev = v.revision
                     WHERE v.workspace_id = ?1 AND v.space_id = ?2
                     ORDER BY v.memory_id, v.chunk",
                )
                .map_err(|e| BuildError::Failed(e.to_string()))?;
            let mut q = st
                .query(params![ws, space])
                .map_err(|e| BuildError::Failed(e.to_string()))?;
            let mut current: Option<(Vec<u8>, i64, u64, u32, u32)> = None; // id, rid, revision, chunk_count, start
            let mut rows = 0u32;
            let mut seen = 0u32;
            let finish = |cur: &mut Option<(Vec<u8>, i64, u64, u32, u32)>,
                          rows_now: u32,
                          strings: &mut Vec<u8>,
                          entries: &mut Vec<[u8; ENTRY]>| {
                if let Some((id, rid, revision, chunk_count, start)) = cur.take() {
                    let mut e = [0u8; ENTRY];
                    e[0..8].copy_from_slice(&(rid as u64).to_le_bytes());
                    e[8..16].copy_from_slice(&revision.to_le_bytes());
                    e[16..24].copy_from_slice(&id_hash(&id).to_le_bytes());
                    e[24..28].copy_from_slice(&(strings.len() as u32).to_le_bytes());
                    e[28..32].copy_from_slice(&(id.len() as u32).to_le_bytes());
                    e[32..36].copy_from_slice(&start.to_le_bytes());
                    e[36..40].copy_from_slice(&(rows_now - start).to_le_bytes());
                    e[40..44].copy_from_slice(&chunk_count.to_le_bytes());
                    strings.extend_from_slice(&id);
                    entries.push(e);
                }
            };
            while let Some(r) = q.next().map_err(|e| BuildError::Failed(e.to_string()))? {
                seen += 1;
                // test hook: a slow disk (a pause per row, and the cancel flag looked at per row)
                let pause = delay_us.load(AtOrd::Relaxed);
                if pause > 0 {
                    std::thread::sleep(Duration::from_micros(pause));
                }
                if (pause > 0 || seen.is_multiple_of(64)) && cancel.load(AtOrd::Relaxed) {
                    return Err(BuildError::Cancelled);
                }
                let id = r
                    .get_ref(0)
                    .and_then(|v| v.as_str().map_err(|e| e.into()))
                    .map_err(|e| BuildError::Failed(e.to_string()))?
                    .as_bytes()
                    .to_vec();
                if current.as_ref().is_none_or(|c| c.0 != id) {
                    finish(&mut current, rows, &mut strings, &mut entries);
                    let chunk_count: i64 =
                        r.get(1).map_err(|e| BuildError::Failed(e.to_string()))?;
                    let revision: i64 = r.get(2).map_err(|e| BuildError::Failed(e.to_string()))?;
                    let rid: i64 = r.get(3).map_err(|e| BuildError::Failed(e.to_string()))?;
                    current = Some((id, rid, revision as u64, chunk_count as u32, rows));
                }
                let blob = r
                    .get_ref(4)
                    .and_then(|v| v.as_blob().map_err(|e| e.into()))
                    .map_err(|e| BuildError::Failed(e.to_string()))?;
                // unusable vectors are stored as zeros with a zero inverse norm: the scan counts
                // them exactly as the SQLite scan counts them
                let mut inv = 0f32;
                let mut usable = blob.len() == dim * 4;
                if usable {
                    let mut sq = 0f64;
                    for c in blob.as_chunks::<4>().0 {
                        let v = f64::from(f32::from_le_bytes(*c));
                        sq += v * v;
                    }
                    let norm = sq.sqrt();
                    usable = norm.is_finite() && norm > 0.0;
                    if usable {
                        inv = (1.0 / norm) as f32;
                    }
                }
                if usable {
                    w.write_all(blob).map_err(io_err)?;
                } else {
                    w.write_all(&vec![0u8; dim * 4]).map_err(io_err)?;
                }
                norms.push(inv);
                rows += 1;
            }
            finish(&mut current, rows, &mut strings, &mut entries);
        }
        let rows = norms.len();
        let off_norm = off_vec + rows * dim * 4;
        let off_ent = align(off_norm + rows * 4);
        let off_str = off_ent + entries.len() * ENTRY;
        for n in &norms {
            w.write_all(&n.to_le_bytes()).map_err(io_err)?;
        }
        w.write_all(&vec![0u8; off_ent - (off_norm + rows * 4)])
            .map_err(io_err)?;
        for e in &entries {
            w.write_all(e).map_err(io_err)?;
        }
        w.write_all(&strings).map_err(io_err)?;
        w.flush().map_err(io_err)?;
        drop(w);
        let body = off_str + strings.len();
        // header
        let mut h = vec![0u8; off_vec];
        h[..8].copy_from_slice(MAGIC);
        h[8..12].copy_from_slice(&FORMAT.to_le_bytes());
        h[12..16].copy_from_slice(&(dim as u32).to_le_bytes());
        h[16..24].copy_from_slice(&(rows as u64).to_le_bytes());
        h[24..32].copy_from_slice(&(entries.len() as u64).to_le_bytes());
        h[32..40].copy_from_slice(&(generation as u64).to_le_bytes());
        h[40..48].copy_from_slice(&(off_vec as u64).to_le_bytes());
        h[48..56].copy_from_slice(&(off_norm as u64).to_le_bytes());
        h[56..64].copy_from_slice(&(off_ent as u64).to_le_bytes());
        h[64..72].copy_from_slice(&(off_str as u64).to_le_bytes());
        h[72..80].copy_from_slice(&(strings.len() as u64).to_le_bytes());
        h[80..88].copy_from_slice(&(body as u64).to_le_bytes());
        h[88..92].copy_from_slice(&(meta.len() as u32).to_le_bytes());
        h[HEADER..HEADER + meta.len()].copy_from_slice(meta.as_bytes());
        f.seek(SeekFrom::Start(0)).map_err(io_err)?;
        f.write_all(&h).map_err(io_err)?;
        // checksum of the whole body, then the trailer
        f.seek(SeekFrom::Start(0)).map_err(io_err)?;
        let mut hasher = Sha256::new();
        let mut buf = vec![0u8; 1 << 20];
        let mut left = body;
        while left > 0 {
            let n = left.min(buf.len());
            f.read_exact(&mut buf[..n]).map_err(io_err)?;
            hasher.update(&buf[..n]);
            left -= n;
        }
        f.seek(SeekFrom::Start(body as u64)).map_err(io_err)?;
        f.write_all(&hasher.finalize()).map_err(io_err)?;
        f.sync_all().map_err(io_err)?;
        drop(f);
        let name = format!("g{generation}-{}.seg", &epoch[..epoch.len().min(16)]);
        let final_path = dir.join(&name);
        std::fs::rename(&tmp, &final_path).map_err(io_err)?;
        Ok(final_path)
    })();
    if result.is_err() {
        let _ = std::fs::remove_file(&tmp);
    }
    result
}

fn rand_u64() -> u64 {
    let mut b = [0u8; 8];
    getrandom_fill(&mut b);
    u64::from_le_bytes(b)
}

fn getrandom_fill(b: &mut [u8; 8]) {
    // no new dependency: the clock and a process-wide counter are enough for a temporary name
    static N: AtomicU64 = AtomicU64::new(1);
    let t = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos() as u64);
    let v = t
        ^ N.fetch_add(0x9e37_79b9_7f4a_7c15, AtOrd::Relaxed)
            .rotate_left(17)
        ^ u64::from(std::process::id());
    b.copy_from_slice(&v.to_le_bytes());
}

// ---------------------------------------------------------------- the manager

#[derive(Default)]
pub struct SegmentStats {
    pub segment_scans: AtomicU64,
    pub sqlite_scans: AtomicU64,
    pub builds_started: AtomicU64,
    pub builds_published: AtomicU64,
    pub builds_failed: AtomicU64,
    pub builds_cancelled: AtomicU64,
    pub segments_deleted: AtomicU64,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SegmentCounters {
    pub segment_scans: u64,
    pub sqlite_scans: u64,
    pub builds_started: u64,
    pub builds_published: u64,
    pub builds_failed: u64,
    pub builds_cancelled: u64,
    pub segments_deleted: u64,
    pub segments_ready: u64,
}

type Key = (String, String);

#[derive(Default)]
struct State {
    ready: HashMap<Key, Arc<Segment>>,
    building: HashSet<Key>,
    /// segments no new reader may take (with their workspace); the file is deleted when the last
    /// lease is gone
    retiring: Vec<(Weak<Segment>, PathBuf, String)>,
    /// workspaces whose segments are being removed: nothing is built for them meanwhile
    purging: HashSet<String>,
}

pub(crate) struct Segments {
    root: PathBuf,
    db: PathBuf,
    busy: Duration,
    enabled: bool,
    state: Mutex<State>,
    cv: std::sync::Condvar,
    /// advanced by every retirement: a build that started before it must not publish
    purge_seq: AtomicU64,
    cancel: AtomicBool,
    pub(crate) stats: SegmentStats,
    /// one purge sweep at a time: a second caller waits for the first
    sweep: Mutex<()>,
    pub(crate) last_error: Mutex<Option<String>>,
    /// per workspace, the highest purge obligation (`derived_purge_seq`) whose segments are gone
    retired: Mutex<HashMap<String, u64>>,
    /// workspaces whose last sweep did not finish (a purge obligation is still open)
    pub(crate) unfinished: Mutex<std::collections::HashSet<String>>,
    /// number of sweeps that started (tests wait on it instead of sleeping)
    pub(crate) sweeps_started: AtomicU64,
    /// test fault: every file or directory removal fails while this is set
    pub(crate) fail_removals: AtomicBool,
    /// test fault: damage the next published file before it is verified (1 flip a byte, 2 truncate)
    pub(crate) corrupt_next: std::sync::atomic::AtomicU8,
    /// test fault: microseconds to wait per streamed row while building (a slow disk)
    pub(crate) build_delay_us: AtomicU64,
}

impl Segments {
    /// `root` is `<vault>/derived/segments`. Every file found there is a leftover of a previous
    /// process (possibly a crash, possibly a restored vault): it is derived data and is deleted.
    pub(crate) fn new(root: PathBuf, db: PathBuf, busy: Duration, enabled: bool) -> Arc<Self> {
        // nothing of an earlier process may survive (a crash, a restored or copied vault); if the
        // directory cannot be removed, segments stay off for this process and every purge
        // obligation stays open until the files can be removed
        let mut enabled = enabled;
        let mut first_error = None;
        if let Err(e) = std::fs::remove_dir_all(&root)
            && e.kind() != std::io::ErrorKind::NotFound
        {
            enabled = false;
            first_error = Some(format!("cannot remove leftover segments: {e}"));
        }
        Arc::new(Self {
            root,
            db,
            busy,
            enabled,
            state: Mutex::new(State::default()),
            cv: std::sync::Condvar::new(),
            purge_seq: AtomicU64::new(0),
            cancel: AtomicBool::new(false),
            stats: SegmentStats::default(),
            sweep: Mutex::new(()),
            last_error: Mutex::new(first_error),
            retired: Mutex::new(HashMap::new()),
            unfinished: Mutex::new(std::collections::HashSet::new()),
            sweeps_started: AtomicU64::new(0),
            fail_removals: AtomicBool::new(false),
            corrupt_next: std::sync::atomic::AtomicU8::new(0),
            build_delay_us: AtomicU64::new(0),
        })
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Every removal of a derived file or directory goes through here (fault injection in tests).
    fn rm_file(&self, path: &Path) -> std::io::Result<()> {
        if self.fail_removals.load(AtOrd::Acquire) {
            return Err(std::io::Error::new(
                std::io::ErrorKind::PermissionDenied,
                "injected removal failure",
            ));
        }
        std::fs::remove_file(path)
    }

    fn rm_dir(&self, path: &Path) -> std::io::Result<()> {
        if self.fail_removals.load(AtOrd::Acquire) {
            return Err(std::io::Error::new(
                std::io::ErrorKind::PermissionDenied,
                "injected removal failure",
            ));
        }
        std::fs::remove_dir_all(path)
    }

    /// The highest purge obligation of the workspace whose segments are known to be gone.
    pub(crate) fn retired_seq(&self, ws: &str) -> u64 {
        self.retired
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .get(ws)
            .copied()
            .unwrap_or(0)
    }

    pub(crate) fn mark_retired(&self, ws: &str, seq: u64) {
        let mut m = self.retired.lock().unwrap_or_else(|e| e.into_inner());
        let e = m.entry(ws.to_string()).or_insert(0);
        *e = (*e).max(seq);
    }

    /// A lease on the registered segment for exactly this generation and epoch, else None. Never
    /// opens or verifies anything: a query does not pay for that.
    pub(crate) fn lease(
        &self,
        ws: &str,
        space: &str,
        generation: u64,
        epoch: &str,
    ) -> Option<Arc<Segment>> {
        let mut st = self.lock();
        if !st.retiring.is_empty() {
            self.reap(&mut st);
        }
        let s = st.ready.get(&(ws.to_string(), space.to_string()))?;
        (s.generation == generation && s.epoch == epoch && s.workspace == ws && s.space == space)
            .then(|| s.clone())
    }

    /// Ask for a (re)build in the background; at most one build at a time, deduplicated.
    pub(crate) fn request_build(self: &Arc<Self>, ws: &str, space: &str) {
        if !self.enabled {
            return;
        }
        let key = (ws.to_string(), space.to_string());
        {
            let mut st = self.lock();
            if !st.building.is_empty() || st.building.contains(&key) || st.purging.contains(&key.0)
            {
                return;
            }
            st.building.insert(key.clone());
        }
        self.stats.builds_started.fetch_add(1, AtOrd::Relaxed);
        let me = self.clone();
        let seq = self.purge_seq.load(AtOrd::Acquire);
        let spawned = std::thread::Builder::new()
            .name("kaiwen-segment".into())
            .spawn(move || {
                me.run_build(&key, seq);
                me.lock().building.remove(&key);
                me.cv.notify_all();
            });
        if spawned.is_err() {
            // could not start a thread: nothing was built, the scan falls back
            let mut st = self.lock();
            st.building.clear();
            self.stats.builds_failed.fetch_add(1, AtOrd::Relaxed);
        }
    }

    /// Opens (and fully verifies) a freshly written file; the test fault, if armed, hits it first.
    fn open_published(&self, path: &Path, key: &Key) -> Result<Segment, String> {
        self.apply_test_fault(path);
        Segment::open(path, &key.0, &key.1)
    }

    fn run_build(&self, key: &Key, seq: u64) {
        let conn = match crate::vault::open_reader(&self.db, self.busy) {
            Ok(c) => c,
            Err(_) => {
                self.stats.builds_failed.fetch_add(1, AtOrd::Relaxed);
                return;
            }
        };
        let dir = self.root.join(safe_name(&key.0)).join(safe_name(&key.1));
        match build(
            &conn,
            &dir,
            &key.0,
            &key.1,
            &self.cancel,
            &self.build_delay_us,
        ) {
            Err(BuildError::Cancelled) => {
                self.stats.builds_cancelled.fetch_add(1, AtOrd::Relaxed);
            }
            Err(BuildError::Failed(why)) => {
                self.stats.builds_failed.fetch_add(1, AtOrd::Relaxed);
                *self.last_error.lock().unwrap_or_else(|e| e.into_inner()) = Some(why);
            }
            Err(BuildError::Empty) => {}
            Ok(path) => match self.open_published(&path, key) {
                Ok(seg) => {
                    let mut st = self.lock();
                    if self.purge_seq.load(AtOrd::Acquire) != seq {
                        // a purge happened while this was being built: it may hold purged data
                        drop(st);
                        self.stats.builds_cancelled.fetch_add(1, AtOrd::Relaxed);
                        // if this fails the file stays; the workspace's purge sweep removes the
                        // directory and does not report completion while anything is left
                        let _ = self.rm_file(&path);
                        return;
                    }
                    let seg = Arc::new(seg);
                    if let Some(old) = st.ready.insert(key.clone(), seg) {
                        st.retiring
                            .push((Arc::downgrade(&old), old.path.clone(), key.0.clone()));
                    }
                    self.stats.builds_published.fetch_add(1, AtOrd::Relaxed);
                    drop(st);
                    self.collect(None, Duration::ZERO);
                }
                Err(why) => {
                    *self.last_error.lock().unwrap_or_else(|e| e.into_inner()) = Some(why);
                    let _ = self.rm_file(&path);
                    self.stats.builds_failed.fetch_add(1, AtOrd::Relaxed);
                }
            },
        }
    }

    fn apply_test_fault(&self, path: &Path) {
        match self.corrupt_next.swap(0, AtOrd::AcqRel) {
            1 => {
                if let Ok(mut f) = std::fs::OpenOptions::new()
                    .read(true)
                    .write(true)
                    .open(path)
                {
                    let mut b = [0u8; 1];
                    let at = 200u64;
                    let _ = f.seek(SeekFrom::Start(at));
                    let _ = f.read_exact(&mut b);
                    b[0] ^= 0x55;
                    let _ = f.seek(SeekFrom::Start(at));
                    let _ = f.write_all(&b);
                }
            }
            2 => {
                if let Ok(f) = std::fs::OpenOptions::new().write(true).open(path)
                    && let Ok(len) = f.metadata().map(|m| m.len())
                {
                    let _ = f.set_len(len.saturating_sub(100));
                }
            }
            _ => {}
        }
    }

    /// A lease on whatever segment is registered for the workspace (tests).
    pub(crate) fn any_lease(&self, ws: &str) -> Option<Arc<Segment>> {
        self.lock()
            .ready
            .iter()
            .find(|(k, _)| k.0 == ws)
            .map(|(_, s)| s.clone())
    }

    /// Delete the files of retired segments whose last lease is gone (without waiting).
    fn reap(&self, st: &mut State) {
        st.retiring.retain(|(weak, path, _)| {
            if weak.strong_count() > 0 {
                return true;
            }
            match self.rm_file(path) {
                Ok(()) => {
                    self.stats.segments_deleted.fetch_add(1, AtOrd::Relaxed);
                    false
                }
                Err(e) => e.kind() != std::io::ErrorKind::NotFound,
            }
        });
    }

    /// Delete the files of retired segments (of `ws`, or of every workspace) whose last lease is
    /// gone; wait up to `wait` for the others. Returns how many retired segments of that scope
    /// still hold their file.
    fn collect(&self, ws: Option<&str>, wait: Duration) -> usize {
        let until = Instant::now() + wait;
        loop {
            let mut st = self.lock();
            st.retiring.retain(|(weak, path, w)| {
                if ws.is_some_and(|x| x != w) || weak.strong_count() > 0 {
                    return true;
                }
                // the mapping is gone; Windows may need a moment to release the handle
                for _ in 0..50 {
                    match self.rm_file(path) {
                        Ok(()) => {
                            self.stats.segments_deleted.fetch_add(1, AtOrd::Relaxed);
                            return false;
                        }
                        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return false,
                        Err(_) if self.fail_removals.load(AtOrd::Acquire) => return true,
                        Err(_) => std::thread::sleep(Duration::from_millis(2)),
                    }
                }
                true
            });
            let left = st
                .retiring
                .iter()
                .filter(|(_, _, w)| ws.is_none_or(|x| x == w))
                .count();
            drop(st);
            if left == 0 || Instant::now() >= until {
                return left;
            }
            std::thread::sleep(Duration::from_millis(2));
        }
    }

    /// Remove every segment file of the workspace: no new reader can take one and nothing is
    /// built meanwhile; wait (bounded) for the leases to end and for a build in flight to give
    /// up; then remove the workspace's whole segment directory (so a published file that nobody
    /// tracks, or a temporary file of a cancelled build, goes too) and check that nothing is
    /// left. `Err` means data of the workspace may still sit in a file or a mapping when this
    /// returned: the caller must NOT report the purge as complete.
    pub(crate) fn retire_workspace(&self, ws: &str, wait: Duration) -> Result<(), ()> {
        let until = Instant::now() + wait;
        self.purge_seq.fetch_add(1, AtOrd::AcqRel);
        {
            let mut st = self.lock();
            st.purging.insert(ws.to_string());
            let keys: Vec<Key> = st.ready.keys().filter(|k| k.0 == ws).cloned().collect();
            for k in keys {
                if let Some(s) = st.ready.remove(&k) {
                    st.retiring
                        .push((Arc::downgrade(&s), s.path.clone(), ws.to_string()));
                }
            }
        }
        let done = self.retire_inner(ws, until);
        self.lock().purging.remove(ws);
        done
    }

    fn retire_inner(&self, ws: &str, until: Instant) -> Result<(), ()> {
        // a build in flight for this workspace: ask it to stop, wait until it is gone
        self.cancel.store(true, AtOrd::Release);
        let mut st = self.lock();
        while st.building.iter().any(|k| k.0 == ws) {
            let left = until.saturating_duration_since(Instant::now());
            if left.is_zero() {
                self.cancel.store(false, AtOrd::Release);
                return Err(());
            }
            st = self
                .cv
                .wait_timeout(st, left.min(Duration::from_millis(20)))
                .unwrap_or_else(|e| e.into_inner())
                .0;
        }
        drop(st);
        self.cancel.store(false, AtOrd::Release);
        if self.collect(Some(ws), until.saturating_duration_since(Instant::now())) != 0 {
            return Err(());
        }
        let dir = self.root.join(safe_name(ws));
        if let Err(e) = self.rm_dir(&dir)
            && e.kind() != std::io::ErrorKind::NotFound
        {
            *self.last_error.lock().unwrap_or_else(|e| e.into_inner()) = Some(format!(
                "cannot remove the segments of a purged workspace: {e}"
            ));
            return Err(());
        }
        if dir.exists() { Err(()) } else { Ok(()) }
    }

    pub(crate) fn sweep_lock(&self) -> std::sync::MutexGuard<'_, ()> {
        self.sweep.lock().unwrap_or_else(|e| e.into_inner())
    }

    pub(crate) fn counters(&self) -> SegmentCounters {
        let s = &self.stats;
        SegmentCounters {
            segment_scans: s.segment_scans.load(AtOrd::Relaxed),
            sqlite_scans: s.sqlite_scans.load(AtOrd::Relaxed),
            builds_started: s.builds_started.load(AtOrd::Relaxed),
            builds_published: s.builds_published.load(AtOrd::Relaxed),
            builds_failed: s.builds_failed.load(AtOrd::Relaxed),
            builds_cancelled: s.builds_cancelled.load(AtOrd::Relaxed),
            segments_deleted: s.segments_deleted.load(AtOrd::Relaxed),
            segments_ready: self.lock().ready.len() as u64,
        }
    }

    /// Block until no build is running (tests and benchmarks).
    pub(crate) fn wait_idle(&self, wait: Duration) -> bool {
        let until = Instant::now() + wait;
        let mut st = self.lock();
        while !st.building.is_empty() {
            let left = until.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return false;
            }
            st = self
                .cv
                .wait_timeout(st, left)
                .unwrap_or_else(|e| e.into_inner())
                .0;
        }
        true
    }

    pub(crate) fn root(&self) -> &Path {
        &self.root
    }
}

/// Identifiers are ASCII in this codebase; anything else is replaced, never used as a path part.
fn safe_name(s: &str) -> String {
    s.chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '_' || c == '-' {
                c
            } else {
                '_'
            }
        })
        .collect()
}

/// Delete every derived segment under a vault directory (restore, offline).
pub(crate) fn wipe_derived_dir(vault_dir: &Path) -> Result<(), StoreError> {
    let dir = vault_dir.join("derived");
    let removed = if FAIL_RESTORE_WIPE.load(AtOrd::Acquire) {
        Err(std::io::Error::new(
            std::io::ErrorKind::PermissionDenied,
            "injected removal failure",
        ))
    } else {
        std::fs::remove_dir_all(&dir)
    };
    match removed {
        Ok(()) => {}
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
        Err(e) => {
            return Err(StoreError::Internal(format!(
                "the derived data directory could not be removed ({e}): it may still hold vectors of other database lineages or purged records, so the operation is not complete"
            )));
        }
    }
    // never report success while anything managed is still there
    if dir.exists() {
        return Err(StoreError::Internal(
            "the derived data directory still exists after its removal".into(),
        ));
    }
    Ok(())
}

static FAIL_RESTORE_WIPE: AtomicBool = AtomicBool::new(false);

/// Tests: make the restore-time removal of the derived directory fail.
#[doc(hidden)]
pub fn fault_fail_restore_wipe(on: bool) {
    FAIL_RESTORE_WIPE.store(on, AtOrd::Release);
}

// ---------------------------------------------------------------- the exact scan

/// What the store reads per request about the records it may score, from canonical tables.
#[derive(Clone, Copy, Default)]
pub(crate) struct Cur {
    pub rev: u64,
    pub commit: u64,
    pub hash: u64,
}

pub(crate) struct Mask {
    /// indexed by record handle (`rid`); `rev == 0` means "not eligible"
    pub cur: Vec<Cur>,
    /// how many records are eligible
    pub count: usize,
}

impl Mask {
    /// The per-request eligibility mask from the compact eligible set. `None` when the record
    /// handles are too sparse to index densely (the caller then uses the SQLite scan).
    pub(crate) fn from_compact(rows: Vec<crate::rank::EligibleMeta>) -> Option<Mask> {
        let max = rows.iter().map(|m| m.rid).max().unwrap_or(0);
        if !(0..=MAX_RID).contains(&max) {
            return None;
        }
        let mut cur = vec![Cur::default(); max as usize + 1];
        let count = rows.len();
        for m in rows {
            if m.rid < 0 || m.rev <= 0 {
                return None;
            }
            cur[m.rid as usize] = Cur {
                rev: m.rev as u64,
                commit: m.commit as u64,
                hash: m.hash,
            };
        }
        Some(Mask { cur, count })
    }

    pub(crate) fn eligible(&self, rid: i64) -> Option<Cur> {
        let c = *self.cur.get(usize::try_from(rid).ok()?)?;
        (c.rev != 0).then_some(c)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kernel {
    /// the M5-D arithmetic (f32 data, f64 accumulation, fixed lanes) on every row: bit-identical
    /// scores to the SQLite scan
    ScalarF64,
    /// an f32 pre-score of every row, then the f64 reference on every memory within `MARGIN` of
    /// the K-th: the same scores and the same order as the oracle for everything returned
    F32Rescore,
}

/// Where the time of one segment-engine request went (microseconds).
#[derive(Default, Clone, Debug, PartialEq, Eq)]
pub struct ScanTimes {
    /// the eligibility decision (canonical tables)
    pub eligible_us: u128,
    /// compact revision and identifier metadata of the eligible records
    pub mask_us: u128,
    /// scoring every eligible row
    pub scan_us: u128,
    /// selecting the candidates (f32 engine)
    pub select_us: u128,
    /// exact rescoring of the candidates (f32 engine)
    pub rescore_us: u128,
    /// loading the records of the returned page
    pub load_us: u128,
    pub rescored: usize,
    /// stored rows outside the f32 range that were scored with the f64 reference in the fast scan
    pub exact_rows: usize,
    /// the f32 kernel was asked for but the query is outside the range its error bound covers,
    /// so the scalar f64 kernel answered
    pub scalar_fallback: bool,
}

#[derive(Default)]
pub(crate) struct ScanOut {
    pub top: Vec<Candidate>,
    /// eligible records with at least one usable vector of the current revision
    pub covered: usize,
    /// eligible records whose chunks are not all present and usable
    pub damaged: usize,
    pub unusable: u64,
    pub times: ScanTimes,
}

struct Cand<'a> {
    score: f64,
    commit: u64,
    id: &'a [u8],
}
impl Ord for Cand<'_> {
    fn cmp(&self, o: &Self) -> Ordering {
        self.score
            .total_cmp(&o.score)
            .then_with(|| self.commit.cmp(&o.commit))
            .then_with(|| o.id.cmp(self.id))
    }
}
impl PartialOrd for Cand<'_> {
    fn partial_cmp(&self, o: &Self) -> Option<Ordering> {
        Some(self.cmp(o))
    }
}
impl PartialEq for Cand<'_> {
    fn eq(&self, o: &Self) -> bool {
        self.cmp(o) == Ordering::Equal
    }
}
impl Eq for Cand<'_> {}

struct Heap<'a> {
    k: usize,
    heap: std::collections::BinaryHeap<std::cmp::Reverse<Cand<'a>>>,
}
impl<'a> Heap<'a> {
    fn new(k: usize) -> Self {
        Self {
            k,
            heap: std::collections::BinaryHeap::new(),
        }
    }
    fn offer(&mut self, c: Cand<'a>) {
        if self.k == 0 {
            return;
        }
        if self.heap.len() < self.k {
            self.heap.push(std::cmp::Reverse(c));
        } else if self.heap.peek().is_some_and(|w| c > w.0) {
            self.heap.pop();
            self.heap.push(std::cmp::Reverse(c));
        }
    }
}

#[derive(Default)]
struct Part {
    covered: usize,
    damaged: usize,
    unusable: u64,
    exact_rows: usize,
    /// (memory index, approximate best score) for F32Rescore
    approx: Vec<(u32, f32)>,
}

fn dot_f32(q: &[f32], row: &[u8]) -> f32 {
    let (qs, qr) = q.as_chunks::<8>();
    let (bs, br) = row.as_chunks::<32>();
    let mut acc = [0f32; 8];
    for (qc, bc) in qs.iter().zip(bs) {
        for lane in 0..8 {
            let v = f32::from_le_bytes([
                bc[lane * 4],
                bc[lane * 4 + 1],
                bc[lane * 4 + 2],
                bc[lane * 4 + 3],
            ]);
            acc[lane] += qc[lane] * v;
        }
    }
    let tail: f32 = qr
        .iter()
        .zip(br.as_chunks::<4>().0)
        .map(|(a, b)| a * f32::from_le_bytes(*b))
        .sum();
    ((acc[0] + acc[1]) + (acc[2] + acc[3])) + ((acc[4] + acc[5]) + (acc[6] + acc[7])) + tail
}

/// Scan the memories `lo..hi`. `eligible` decides which records are scored at all.
fn scan_range<'a>(
    seg: &'a Segment,
    q: &QueryVector,
    mask: &Mask,
    kernel: Kernel,
    k: usize,
    lo: usize,
    hi: usize,
) -> (Part, Heap<'a>) {
    let mut part = Part::default();
    let mut heap = Heap::new(k);
    let inv_q = (1.0 / q.norm()) as f32;
    for m in lo..hi {
        let e = seg.entry(m);
        let Some(cur) = mask.eligible(e.rid) else {
            continue; // not eligible: not read, not scored, not counted
        };
        if cur.rev != e.revision || cur.hash != e.id_hash {
            continue; // an older revision, or another record under this handle: never stands in
        }
        let mut bad = e.row_len != e.chunk_count;
        let mut usable = 0u32;
        let mut best_exact = f64::NEG_INFINITY;
        let mut best_approx = f32::NEG_INFINITY;
        for row in e.row_start as usize..(e.row_start + e.row_len) as usize {
            match kernel {
                Kernel::ScalarF64 => match q.cosine_blob(seg.vector(row)) {
                    Some(s) => {
                        usable += 1;
                        if s > best_exact {
                            best_exact = s;
                        }
                    }
                    None => {
                        part.unusable += 1;
                        bad = true;
                    }
                },
                Kernel::F32Rescore => {
                    let inv = seg.inv_norm(row);
                    if inv == 0.0 {
                        part.unusable += 1;
                        bad = true;
                        continue;
                    }
                    usable += 1;
                    let norm = 1.0 / f64::from(inv);
                    let s = if (FAST_NORM_LO..=FAST_NORM_HI).contains(&norm) {
                        dot_f32(q.values(), seg.vector(row)) * inv * inv_q
                    } else {
                        // outside the range the f32 error bound covers: the reference decides
                        part.exact_rows += 1;
                        match q.cosine_blob(seg.vector(row)) {
                            Some(s) => s as f32,
                            None => {
                                usable -= 1;
                                part.unusable += 1;
                                bad = true;
                                continue;
                            }
                        }
                    };
                    if s > best_approx {
                        best_approx = s;
                    }
                }
            }
        }
        if bad {
            part.damaged += 1;
        }
        if usable == 0 {
            continue;
        }
        part.covered += 1;
        match kernel {
            Kernel::ScalarF64 => heap.offer(Cand {
                score: best_exact,
                commit: cur.commit,
                id: seg.id(&e),
            }),
            Kernel::F32Rescore => part.approx.push((m as u32, best_approx)),
        }
    }
    (part, heap)
}

/// The exact scan over one segment. Deterministic whatever `threads` is: parts are merged by a
/// total order (score, newer commit, identifier).
#[allow(clippy::too_many_arguments)]
pub(crate) fn scan(
    seg: &Segment,
    q: &QueryVector,
    mask: &Mask,
    kernel: Kernel,
    k: usize,
    pool: Option<&rayon::ThreadPool>,
) -> ScanOut {
    let t0 = Instant::now();
    let mut kernel = kernel;
    let mut scalar_fallback = false;
    if kernel == Kernel::F32Rescore && !(FAST_NORM_LO..=FAST_NORM_HI).contains(&q.norm()) {
        kernel = Kernel::ScalarF64;
        scalar_fallback = true;
    }
    let n = seg.memories;
    // contiguous ranges of about equal row counts
    let parts_wanted = pool.map_or(1, |p| p.current_num_threads()).max(1) * 4;
    let per = n.div_ceil(parts_wanted).max(1024);
    let ranges: Vec<(usize, usize)> = (0..n)
        .step_by(per)
        .map(|lo| (lo, (lo + per).min(n)))
        .collect();
    let run = |&(lo, hi): &(usize, usize)| scan_range(seg, q, mask, kernel, k, lo, hi);
    let results: Vec<(Part, Heap)> = match pool {
        Some(p) if ranges.len() > 1 => {
            use rayon::prelude::*;
            p.install(|| ranges.par_iter().map(run).collect())
        }
        _ => ranges.iter().map(run).collect(),
    };
    let mut out = ScanOut::default();
    out.times.scalar_fallback = scalar_fallback;
    out.times.scan_us = t0.elapsed().as_micros();
    let t1 = Instant::now();
    let mut approx: Vec<(u32, f32)> = Vec::new();
    let mut merged = Heap::new(k);
    for (part, heap) in results {
        out.covered += part.covered;
        out.damaged += part.damaged;
        out.unusable += part.unusable;
        out.times.exact_rows += part.exact_rows;
        approx.extend(part.approx);
        for c in heap.heap {
            merged.offer(c.0);
        }
    }
    match kernel {
        Kernel::ScalarF64 => {
            out.top = into_candidates(merged);
            out.times.select_us = t1.elapsed().as_micros();
        }
        Kernel::F32Rescore => {
            // threshold: the K-th best approximate score; keep everything within the margin
            let mut scores: Vec<f32> = approx.iter().map(|a| a.1).collect();
            let threshold = if k > 0 && scores.len() > k {
                let at = scores.len() - k;
                *scores.select_nth_unstable_by(at, |a, b| a.total_cmp(b)).1 - margin(seg.dim)
            } else {
                f32::NEG_INFINITY
            };
            out.times.select_us = t1.elapsed().as_micros();
            let t2 = Instant::now();
            let mut heap = Heap::new(k);
            for (m, a) in approx {
                if a < threshold {
                    continue;
                }
                let e = seg.entry(m as usize);
                let mut best = f64::NEG_INFINITY;
                for row in e.row_start as usize..(e.row_start + e.row_len) as usize {
                    if let Some(s) = q.cosine_blob(seg.vector(row))
                        && s > best
                    {
                        best = s;
                    }
                }
                out.times.rescored += 1;
                let cur = mask.cur[e.rid as usize]; // eligible: it was scored in the scan
                heap.offer(Cand {
                    score: best,
                    commit: cur.commit,
                    id: seg.id(&e),
                });
            }
            out.top = into_candidates(heap);
            out.times.rescore_us = t2.elapsed().as_micros();
        }
    }
    out
}

fn into_candidates(heap: Heap<'_>) -> Vec<Candidate> {
    let mut v: Vec<Cand> = heap.heap.into_iter().map(|r| r.0).collect();
    v.sort_by(|a, b| b.cmp(a));
    v.into_iter()
        .map(|c| Candidate {
            memory_id: String::from_utf8_lossy(c.id).into_owned(),
            commit_seq: c.commit,
            score: c.score,
        })
        .collect()
}
