# Retrieval evaluation (M5-A)

> **Status:** evaluation foundation; changes no retrieval default · **Date:** 2026-12-06

Criteria and gates: [GATES.md](GATES.md). Frozen files and their SHA-256: [data/manifest.json](data/manifest.json). Harness: `crates/memory-storage/tests/m5_eval/`. All data is synthetic and was written by the agent that wrote the harness.

| What | Command (repository root) |
|---|---|
| Frozen hashes, set consistency, metric math, disclosure matrix (also in CI) | `cargo test --release -p memory-storage --test m5_eval` |
| Quality baseline | `cargo test --release -p memory-storage --test m5_eval -- --ignored --nocapture baseline_report` |
| Scale, one size per run | the same with `scale_report` and `KAIWEN_EVAL_SIZES=1000` (`10000`, `100000`) |

Reports are written to `KAIWEN_EVAL_OUT` (relative to the repository root; default: the Cargo temporary directory). Committed reports are in `docs/reports/data/`. They contain data set identifiers only, never vault identifiers or the content of withheld records.

## Optional 1 000 000-record workload

`KAIWEN_EVAL_SIZES=1000000` is accepted by the same generator and seed. **It has not been run.** Do not run it without reviewing the estimate in the [M5-A report](../docs/reports/M5-A-EVALUATION-BASELINE.md#one-million-records).
