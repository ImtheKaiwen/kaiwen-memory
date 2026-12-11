//! M5-B (ADR-0042): the derived vector index. Embedding spaces, durable indexing jobs, a
//! deterministic fake embedder and the worker that runs between them. Canonical text never depends
//! on any of this, a memory commit never waits for an embedder, and every read of vectors goes
//! through the same eligibility rule as ranking (ADR-0041).
//!
//! There is no real model here. The only embedder is [`FakeEmbedder`]; runtime and packages are M5-C.

use crate::StoreError;
use crate::ids::sha256_hex;
use crate::search::Eligibility;
use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};

/// Largest vector dimension a space may declare.
pub const MAX_DIMENSION: u32 = 4096;
/// Most chunks stored for one revision; text beyond them is not embedded.
pub const MAX_CHUNKS: usize = 16;
/// Characters per chunk of `chars-1000-v1`.
pub const CHUNK_CHARS: usize = 1000;
/// Failed attempts after which a job stops being retried until an administrator retries it.
pub const MAX_ATTEMPTS: u32 = 5;
/// How the stored vectors are encoded. Part of every space identity.
pub const VECTOR_ENCODING: &str = "f32le";

/// Everything that makes vectors comparable. Vectors of different spaces are never compared.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SpaceSpec {
    pub model: String,
    pub model_sha256: String,
    /// Weight precision of the model that produced the vectors (not the stored encoding).
    pub precision: String,
    pub dimension: u32,
    pub pooling: String,
    pub prompt_template: String,
    pub chunking_version: String,
    pub normalization: String,
}

impl SpaceSpec {
    /// Immutable identity: equal parameters, equal identifier.
    pub fn id(&self) -> String {
        let fields = [
            self.model.as_str(),
            &self.model_sha256,
            &self.precision,
            &self.dimension.to_string(),
            &self.pooling,
            &self.prompt_template,
            &self.chunking_version,
            &self.normalization,
            VECTOR_ENCODING,
        ];
        let joined: Vec<String> = fields.iter().map(|f| format!("{}:{f}", f.len())).collect();
        format!("spc_{}", &sha256_hex(joined.join("\n").as_bytes())[..32])
    }

    pub fn validate(&self) -> Result<(), StoreError> {
        let text = [
            ("model", &self.model),
            ("model_sha256", &self.model_sha256),
            ("precision", &self.precision),
            ("pooling", &self.pooling),
            ("prompt_template", &self.prompt_template),
            ("chunking_version", &self.chunking_version),
            ("normalization", &self.normalization),
        ];
        for (name, value) in text {
            if value.is_empty() || value.len() > 256 || value.chars().any(char::is_control) {
                return Err(StoreError::Invalid(format!(
                    "embedding space: {name} must be 1 to 256 printable characters"
                )));
            }
        }
        if self.dimension == 0 || self.dimension > MAX_DIMENSION {
            return Err(StoreError::Invalid(format!(
                "embedding space: dimension must be 1 to {MAX_DIMENSION}"
            )));
        }
        if self.chunking_version != CHUNKING_VERSION {
            return Err(StoreError::Invalid(format!(
                "embedding space: the only chunking version is {CHUNKING_VERSION}"
            )));
        }
        Ok(())
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SpaceState {
    /// Being filled; never answers reads.
    Building,
    Active,
    /// Kept until the owner discards it.
    Retired,
}

impl SpaceState {
    pub fn as_str(self) -> &'static str {
        match self {
            SpaceState::Building => "building",
            SpaceState::Active => "active",
            SpaceState::Retired => "retired",
        }
    }
    pub fn parse(s: &str) -> Option<Self> {
        Some(match s {
            "building" => SpaceState::Building,
            "active" => SpaceState::Active,
            "retired" => SpaceState::Retired,
            _ => return None,
        })
    }
}

/// State of one space in one workspace. Counts never include records the caller may not see: the
/// whole structure is for administrators.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SpaceStatus {
    pub space_id: String,
    pub state: SpaceState,
    pub dimension: u32,
    /// Current, active, indexable records of the workspace.
    pub expected: u64,
    /// Of those, the ones that have vectors for their current revision.
    pub indexed: u64,
    pub pending: u64,
    pub leased: u64,
    /// Jobs that failed too often and wait for an administrator.
    pub dead: u64,
    /// `indexed == expected`: lexical retrieval must cover the gap otherwise.
    pub complete: bool,
}

/// A claimed job with the text of its revision, read from immutable history.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct IndexJob {
    pub workspace_id: String,
    pub memory_id: String,
    pub revision: u64,
    pub space_id: String,
    pub title: String,
    pub content: String,
    /// Fencing token: completing with an older attempt is refused.
    pub attempt: u32,
    pub worker: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Completion {
    Stored {
        chunks: usize,
    },
    /// The revision is no longer current, was archived or redacted: nothing was stored.
    Obsolete,
    /// The lease expired and another attempt took over: nothing was stored.
    LeaseLost,
    /// The vectors do not fit the space (count, size or a non-finite value): nothing was stored.
    Rejected,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ReconcileReport {
    /// Jobs created for current revisions that had neither vectors nor a job.
    pub enqueued: u64,
    /// Vector rows and jobs removed because their revision is not current or not indexable.
    pub removed: u64,
}

/// One stored vector of a current revision that the request may receive.
#[derive(Clone, Debug, PartialEq)]
pub struct StoredVector {
    pub memory_id: String,
    pub revision: u64,
    pub chunk: u32,
    pub vector: Vec<f32>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct EligibleVectors {
    pub space_id: String,
    /// False while the space does not cover every current record: results must say so.
    pub complete: bool,
    pub vectors: Vec<StoredVector>,
}

/// Storage of the derived vector index. Reads take an [`Eligibility`]: there is no way to read a
/// vector without one.
pub trait IndexStore: Send + Sync + 'static {
    /// Declare a space in a workspace (state `building`) and queue every current record.
    fn create_space(
        &self,
        workspace_id: &str,
        spec: &SpaceSpec,
        now_us: i64,
    ) -> Result<SpaceStatus, StoreError>;
    fn space_statuses(&self, workspace_id: &str) -> Result<Vec<SpaceStatus>, StoreError>;
    /// Make a complete space the active one, atomically retiring the previous. Refused while any
    /// current record lacks vectors.
    fn activate_space(
        &self,
        workspace_id: &str,
        space_id: &str,
        now_us: i64,
    ) -> Result<(), StoreError>;
    /// Remove a space that is not active, with all its vectors and jobs.
    fn discard_space(&self, workspace_id: &str, space_id: &str) -> Result<(), StoreError>;
    /// Drop every vector and job of a space in a workspace and queue all current records again.
    fn rebuild_space(&self, workspace_id: &str, space_id: &str) -> Result<(), StoreError>;
    /// Requeue jobs that failed too often.
    fn retry_dead_jobs(&self, workspace_id: &str, space_id: &str) -> Result<u64, StoreError>;
    /// Compare current revisions with what is indexed; queue what is missing, remove what is not
    /// current.
    fn reconcile(&self, workspace_id: &str) -> Result<ReconcileReport, StoreError>;
    /// Lease up to `max` due jobs of one space, in all workspaces.
    fn claim_jobs(
        &self,
        space_id: &str,
        worker: &str,
        now_us: i64,
        lease_us: i64,
        max: usize,
    ) -> Result<Vec<IndexJob>, StoreError>;
    /// Store the vectors of a claimed job (one per chunk, in order) and finish it, in one
    /// transaction.
    /// Store the results of several jobs in ONE bounded writer transaction. Each item is decided
    /// on its own (stored, obsolete, lease lost, rejected); a store failure rolls back the batch
    /// and leaves every job leased, to be taken over after its lease. Runs behind canonical
    /// writes.
    fn complete_jobs(
        &self,
        items: &[(IndexJob, Vec<Vec<f32>>)],
    ) -> Result<Vec<Completion>, StoreError>;
    fn complete_job(&self, job: &IndexJob, vectors: &[Vec<f32>]) -> Result<Completion, StoreError> {
        let mut done = self.complete_jobs(&[(job.clone(), vectors.to_vec())])?;
        done.pop()
            .ok_or_else(|| StoreError::Internal("empty completion".into()))
    }
    /// Record a failure by code only; the job is retried later or, after [`MAX_ATTEMPTS`], parked.
    fn fail_job(&self, job: &IndexJob, error_code: &str, now_us: i64) -> Result<(), StoreError>;
    /// Vectors of the current revision of every record this request may receive. The workspace's
    /// active space unless `space_id` names another that exists in it.
    fn eligible_vectors(
        &self,
        workspace_id: &str,
        space_id: Option<&str>,
        eligibility: &Eligibility,
    ) -> Result<EligibleVectors, StoreError>;
    /// Exact dense retrieval (M5-D, ADR-0044) in ONE read snapshot: the eligibility decides which
    /// records are scored before any vector is read; vectors are streamed and scored in the
    /// store and never returned. `expected_space` must be the workspace's active space. Also
    /// returns the sharing-policy revision of the snapshot.
    fn dense_search(
        &self,
        workspace_id: &str,
        expected_space: &str,
        query: &crate::dense::QueryVector,
        eligibility: &Eligibility,
        limit: usize,
        offset: usize,
    ) -> Result<(crate::dense::DenseRead, u64), StoreError>;

    /// M5-F: the best `depth` records of both channels from ONE read transaction, with one
    /// eligibility, plus the sharing-policy revision of that snapshot.
    fn hybrid_search(
        &self,
        workspace_id: &str,
        clauses: &[crate::search::Clause],
        expected_space: &str,
        query: &crate::dense::QueryVector,
        eligibility: &Eligibility,
        depth: usize,
    ) -> Result<(crate::dense::HybridRead, u64), StoreError>;
}

/// Writes of the index layer. Each runs as one transaction on the store's writer.
#[derive(Clone, Debug, PartialEq)]
pub enum IndexCommand {
    CreateSpace {
        workspace_id: String,
        spec: SpaceSpec,
        now_us: i64,
    },
    Activate {
        workspace_id: String,
        space_id: String,
        now_us: i64,
    },
    Discard {
        workspace_id: String,
        space_id: String,
    },
    Rebuild {
        workspace_id: String,
        space_id: String,
    },
    RetryDead {
        workspace_id: String,
        space_id: String,
    },
    Reconcile {
        workspace_id: String,
    },
    Claim {
        space_id: String,
        worker: String,
        now_us: i64,
        lease_us: i64,
        max: usize,
    },
    CompleteBatch {
        items: Vec<(IndexJob, Vec<Vec<f32>>)>,
    },
    Fail {
        job: IndexJob,
        error_code: String,
        now_us: i64,
    },
}

impl IndexCommand {
    /// The workspace the command names, if it names exactly one.
    pub fn workspace_hint(&self) -> Option<&str> {
        match self {
            IndexCommand::CreateSpace { workspace_id, .. }
            | IndexCommand::Activate { workspace_id, .. }
            | IndexCommand::Discard { workspace_id, .. }
            | IndexCommand::Rebuild { workspace_id, .. }
            | IndexCommand::RetryDead { workspace_id, .. }
            | IndexCommand::Reconcile { workspace_id, .. } => Some(workspace_id),
            _ => None,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum IndexOutcome {
    Status(SpaceStatus),
    Done,
    Count(u64),
    Report(ReconcileReport),
    Jobs(Vec<IndexJob>),
    Completions(Vec<Completion>),
}

// ------------------------------------------------------------------------------------ chunking

pub const CHUNKING_VERSION: &str = "chars-1000-v1";

/// Text of a revision as the chunks that are embedded: title and content, cut every
/// [`CHUNK_CHARS`] characters, at most [`MAX_CHUNKS`].
pub fn chunk_text(title: &str, content: &str) -> Vec<String> {
    let text = format!("{title}\n{content}");
    let chars: Vec<char> = text.chars().collect();
    chars
        .chunks(CHUNK_CHARS)
        .take(MAX_CHUNKS)
        .map(|c| c.iter().collect())
        .collect()
}

// ------------------------------------------------------------------------------------ embedders

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EmbedError {
    /// Stable code, never text of the input.
    pub code: &'static str,
    pub retryable: bool,
}

/// Produces vectors for one embedding space. Implementations must be deterministic for the space.
pub trait Embedder: Send + Sync {
    fn space(&self) -> &SpaceSpec;
    fn embed(&self, texts: &[String]) -> Result<Vec<Vec<f32>>, EmbedError>;
}

/// A deterministic stand-in for a model: tokens are hashed into a fixed-size vector, which is
/// normalised. Equal texts give equal vectors on every machine. It has no linguistic meaning.
pub struct FakeEmbedder {
    spec: SpaceSpec,
    calls: AtomicUsize,
    fail_first: AtomicUsize,
    fail_containing: Mutex<Option<String>>,
    gate: Mutex<Option<std::sync::mpsc::Receiver<()>>>,
}

impl FakeEmbedder {
    pub fn new(dimension: u32) -> Self {
        Self {
            spec: SpaceSpec {
                model: "fake-hash-embedder".into(),
                model_sha256: sha256_hex(b"fake-hash-embedder-v1"),
                precision: "f32".into(),
                dimension,
                pooling: "token-hash-sum".into(),
                prompt_template: "{text}".into(),
                chunking_version: CHUNKING_VERSION.into(),
                normalization: "l2".into(),
            },
            calls: AtomicUsize::new(0),
            fail_first: AtomicUsize::new(0),
            fail_containing: Mutex::new(None),
            gate: Mutex::new(None),
        }
    }

    /// The first `n` calls fail with a retryable error.
    pub fn fail_first(&self, n: usize) {
        self.fail_first.store(n, Ordering::SeqCst);
    }

    /// Any batch containing this text fails with a permanent error.
    pub fn fail_containing(&self, text: Option<&str>) {
        *self
            .fail_containing
            .lock()
            .unwrap_or_else(|e| e.into_inner()) = text.map(String::from);
    }

    /// Every call waits for one message on the returned sender before it answers: a model that is
    /// busy for as long as the test wants.
    pub fn gated(&self) -> std::sync::mpsc::Sender<()> {
        let (tx, rx) = std::sync::mpsc::channel();
        *self.gate.lock().unwrap_or_else(|e| e.into_inner()) = Some(rx);
        tx
    }

    pub fn calls(&self) -> usize {
        self.calls.load(Ordering::SeqCst)
    }

    fn one(&self, text: &str) -> Vec<f32> {
        let dim = self.spec.dimension as usize;
        let mut v = vec![0f32; dim];
        let lower = text.to_lowercase();
        for token in lower
            .split(|c: char| !c.is_alphanumeric())
            .filter(|t| !t.is_empty())
        {
            let digest = sha256_hex(token.as_bytes());
            let n = u64::from_str_radix(&digest[..16], 16).unwrap_or(0);
            let slot = (n % dim as u64) as usize;
            let sign = if (n >> 40) & 1 == 0 { 1.0 } else { -1.0 };
            v[slot] += sign;
        }
        let norm = v.iter().map(|x| x * x).sum::<f32>().sqrt();
        if norm == 0.0 {
            v[0] = 1.0;
        } else {
            v.iter_mut().for_each(|x| *x /= norm);
        }
        v
    }
}

impl Embedder for FakeEmbedder {
    fn space(&self) -> &SpaceSpec {
        &self.spec
    }

    fn embed(&self, texts: &[String]) -> Result<Vec<Vec<f32>>, EmbedError> {
        self.calls.fetch_add(1, Ordering::SeqCst);
        if let Some(rx) = self.gate.lock().unwrap_or_else(|e| e.into_inner()).as_ref() {
            let _ = rx.recv();
        }
        let mut left = self.fail_first.load(Ordering::SeqCst);
        let mut failing = false;
        while left > 0 {
            match self.fail_first.compare_exchange(
                left,
                left - 1,
                Ordering::SeqCst,
                Ordering::SeqCst,
            ) {
                Ok(_) => {
                    failing = true;
                    break;
                }
                Err(now) => left = now,
            }
        }
        if failing {
            return Err(EmbedError {
                code: "fake_transient",
                retryable: true,
            });
        }
        let bad = self
            .fail_containing
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone();
        if let Some(bad) = bad
            && texts.iter().any(|t| t.contains(&bad))
        {
            return Err(EmbedError {
                code: "fake_permanent",
                retryable: false,
            });
        }
        Ok(texts.iter().map(|t| self.one(t)).collect())
    }
}

// ------------------------------------------------------------------------------------ worker

#[derive(Clone, Copy, Debug)]
pub struct WorkerConfig {
    pub lease_us: i64,
    pub batch: usize,
    /// Pause after each non-empty batch in `run_until_idle`: bounds how much of the single
    /// writer the worker uses while canonical commits are waiting.
    pub pause_us: u64,
}

impl Default for WorkerConfig {
    fn default() -> Self {
        Self {
            lease_us: 60_000_000,
            batch: 16,
            pause_us: 0,
        }
    }
}

/// Decides, before EVERY batch, how fast the indexing worker may run (M5-G). It only ever slows or
/// pauses the worker; it never speeds it up beyond its configuration, and it never changes the
/// embedding space. Canonical writes do not consult it and never wait for inference.
pub trait Governor: Send + Sync {
    fn pace(&self) -> crate::resources::Schedule;
}

/// The smallest batch of a worker whose governor says `Shrink`: a quarter of the configured one.
pub fn shrunk_batch(batch: usize) -> usize {
    (batch / 4).max(1)
}

/// The least pause between batches while shrunk (microseconds).
pub const SHRUNK_PAUSE_US: u64 = 100_000;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Progress {
    /// The governor said `Pause` for the last batch: nothing was claimed and every job stays
    /// queued. Not an error and not a failure of any job.
    pub paused: bool,
    /// The last batch ran at the shrunk size.
    pub shrunk: bool,
    pub claimed: usize,
    pub stored: usize,
    pub obsolete: usize,
    pub failed: usize,
    pub lease_lost: usize,
}

/// Runs the jobs of one space. Embedding happens between claim and completion, outside every
/// store call: the writer is never held while a model runs.
pub struct IndexWorker<S: IndexStore, E: Embedder + ?Sized> {
    store: std::sync::Arc<S>,
    embedder: std::sync::Arc<E>,
    name: String,
    config: WorkerConfig,
    governor: Option<std::sync::Arc<dyn Governor>>,
}

impl<S: IndexStore, E: Embedder + ?Sized> IndexWorker<S, E> {
    pub fn new(
        store: std::sync::Arc<S>,
        embedder: std::sync::Arc<E>,
        name: &str,
        config: WorkerConfig,
    ) -> Self {
        Self {
            store,
            embedder,
            name: name.into(),
            config,
            governor: None,
        }
    }

    /// Consult `governor` before every batch (M5-G resource pressure).
    pub fn with_governor(mut self, governor: std::sync::Arc<dyn Governor>) -> Self {
        self.governor = Some(governor);
        self
    }

    /// Claim and run one batch.
    pub fn run_once(&self) -> Result<Progress, StoreError> {
        use crate::resources::Pace;
        let pace = self.governor.as_ref().map_or(Pace::Run, |g| g.pace().pace);
        if pace == Pace::Pause {
            // nothing is claimed, so no lease is taken and no job is touched
            return Ok(Progress {
                paused: true,
                ..Progress::default()
            });
        }
        let batch = if pace == Pace::Shrink {
            shrunk_batch(self.config.batch)
        } else {
            self.config.batch
        };
        let mut progress = self.run_batch(batch)?;
        progress.shrunk = pace == Pace::Shrink;
        Ok(progress)
    }

    /// Claim and run ONE batch of at most `batch` jobs, without consulting any governor: the
    /// caller owns the pacing (the scheduler of [`crate::index_scheduler`] does).
    pub fn run_batch(&self, batch: usize) -> Result<Progress, StoreError> {
        let space = self.embedder.space();
        let now = crate::time::now_us();
        let jobs =
            self.store
                .claim_jobs(&space.id(), &self.name, now, self.config.lease_us, batch)?;
        let mut progress = Progress {
            claimed: jobs.len(),
            ..Progress::default()
        };
        let mut done: Vec<(IndexJob, Vec<Vec<f32>>)> = Vec::with_capacity(jobs.len());
        for job in jobs {
            let chunks = chunk_text(&job.title, &job.content);
            let vectors = match self.embedder.embed(&chunks) {
                Ok(v) if v.len() == chunks.len() && v.iter().all(|x| valid(x, space)) => v,
                Ok(_) => {
                    self.store
                        .fail_job(&job, "bad_output", crate::time::now_us())?;
                    progress.failed += 1;
                    continue;
                }
                Err(e) => {
                    self.store.fail_job(&job, e.code, crate::time::now_us())?;
                    progress.failed += 1;
                    continue;
                }
            };
            done.push((job, vectors));
        }
        // inference is over for the batch: one short writer transaction stores all results
        if !done.is_empty() {
            for outcome in self.store.complete_jobs(&done)? {
                match outcome {
                    Completion::Stored { .. } => progress.stored += 1,
                    Completion::Obsolete => progress.obsolete += 1,
                    Completion::LeaseLost => progress.lease_lost += 1,
                    Completion::Rejected => progress.failed += 1,
                }
            }
        }
        Ok(progress)
    }

    /// Run batches until nothing was claimed. Retries wait for their time, so a failing job does
    /// not keep this loop busy.
    pub fn run_until_idle(&self) -> Result<Progress, StoreError> {
        let mut total = Progress::default();
        loop {
            let p = self.run_once()?;
            total.paused = p.paused;
            total.shrunk = p.shrunk;
            if p.paused {
                // the work stays queued; the caller decides when to ask again
                return Ok(total);
            }
            total.claimed += p.claimed;
            total.stored += p.stored;
            total.obsolete += p.obsolete;
            total.failed += p.failed;
            total.lease_lost += p.lease_lost;
            if p.claimed == 0 {
                return Ok(total);
            }
            let pause = if p.shrunk {
                self.config.pause_us.max(SHRUNK_PAUSE_US)
            } else {
                self.config.pause_us
            };
            if pause > 0 {
                std::thread::sleep(std::time::Duration::from_micros(pause));
            }
        }
    }

    /// What a daemon does at start: bring the queue in line with the current revisions.
    pub fn reconcile_all(&self, workspaces: &[String]) -> Result<ReconcileReport, StoreError> {
        let mut sum = ReconcileReport::default();
        for ws in workspaces {
            let r = self.store.reconcile(ws)?;
            sum.enqueued += r.enqueued;
            sum.removed += r.removed;
        }
        Ok(sum)
    }
}

fn valid(v: &[f32], space: &SpaceSpec) -> bool {
    v.len() == space.dimension as usize && v.iter().all(|x| x.is_finite())
}

/// Little-endian bytes of a vector, the stored encoding.
pub fn encode_vector(v: &[f32]) -> Vec<u8> {
    v.iter().flat_map(|x| x.to_le_bytes()).collect()
}

pub fn decode_vector(b: &[u8]) -> Option<Vec<f32>> {
    if b.len() & 3 != 0 {
        return None;
    }
    let mut out = Vec::with_capacity(b.len() / 4);
    for i in (0..b.len()).step_by(4) {
        out.push(f32::from_le_bytes([b[i], b[i + 1], b[i + 2], b[i + 3]]));
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_space_identity_changes_with_every_parameter() {
        let base = FakeEmbedder::new(8).spec.clone();
        let mut seen = std::collections::BTreeSet::from([base.id()]);
        for change in 0..7 {
            let mut s = base.clone();
            match change {
                0 => s.model.push('x'),
                1 => s.model_sha256.push('x'),
                2 => s.precision = "int8".into(),
                3 => s.dimension = 9,
                4 => s.pooling.push('x'),
                5 => s.prompt_template.push('x'),
                _ => s.normalization = "none".into(),
            }
            assert!(
                seen.insert(s.id()),
                "parameter {change} is not part of the id"
            );
        }
        assert_eq!(base.id(), FakeEmbedder::new(8).spec.id());
    }

    #[test]
    fn the_fake_embedder_is_deterministic_normalised_and_checked() {
        let e = FakeEmbedder::new(16);
        let a = e.embed(&["Lantern oil".into()]).unwrap();
        assert_eq!(a, e.embed(&["lantern OIL".into()]).unwrap());
        let norm: f32 = a[0].iter().map(|x| x * x).sum();
        assert!((norm - 1.0).abs() < 1e-5);
        assert_ne!(a, e.embed(&["harbour".into()]).unwrap());
        e.fail_first(1);
        assert!(e.embed(&["x".into()]).unwrap_err().retryable);
        assert!(e.embed(&["x".into()]).is_ok());
        let spec = SpaceSpec {
            dimension: 0,
            ..e.spec.clone()
        };
        assert!(spec.validate().is_err());
        assert_eq!(decode_vector(&encode_vector(&a[0])).unwrap(), a[0]);
    }

    #[test]
    fn chunking_is_bounded_and_keeps_every_early_character() {
        assert_eq!(chunk_text("t", "c"), ["t\nc"]);
        let long = "é".repeat(CHUNK_CHARS * 3 + 5);
        let chunks = chunk_text("t", &long);
        assert_eq!(chunks.len(), 4);
        assert_eq!(chunks.concat(), format!("t\n{long}"));
        let huge = "x".repeat(CHUNK_CHARS * 40);
        assert_eq!(chunk_text("t", &huge).len(), MAX_CHUNKS);
    }
}
