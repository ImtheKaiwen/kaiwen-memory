# Authentic `dacc-5` receipt fixture

A small synthetic vault written by the **pre-PR-51 compiler** (`dacc-5`, schema 16) at
`831efe4dde64281f64604a9cb8735f3d093e2901`. `crates/memory-storage/tests/m5f_dacc5_legacy.rs`
opens a copy with the current code (migration 16 to 17) and replays its receipts. No real data,
no model, no secret: the owner token file of the synthetic vault was removed by the generator and
the tests build their principals from the ids in `fixture.json`.

Files: `vault.db` (WAL checkpointed into the main file), `config.json` (the vault configuration
`init_vault` wrote), `fixture.json` (record, principal, session and receipt ids, the query and the
exact text each receipt delivered).

Contents: an owner (local destination) and a restricted agent bound to a `trusted` provider; seven
records in one project (a pinned record, a dependency pair, a record later narrowed to
`local_only`, a record later redacted, a `local_only` record); one Task compilation per principal
with the same query; the owner's receipt is confirmed (a legacy baseline).

## Regenerating (reproducible recipe; ids and bytes differ per run)

```sh
git worktree add --detach <tmp>/wt-dacc5 831efe4dde64281f64604a9cb8735f3d093e2901
cp crates/memory-storage/tests/data/dacc5/generator.rs <tmp>/wt-dacc5/crates/memory-storage/tests/gen_dacc5.rs
cd <tmp>/wt-dacc5
KAIWEN_DACC5_OUT=<tmp>/dacc5-out cargo test --locked -p memory-storage --test gen_dacc5 -- --ignored
python -c "import sqlite3; c=sqlite3.connect('<tmp>/dacc5-out/vault.db'); c.execute('PRAGMA wal_checkpoint(TRUNCATE)'); c.close()"
cp <tmp>/dacc5-out/{vault.db,config.json,fixture.json} <repo>/crates/memory-storage/tests/data/dacc5/
git worktree remove <tmp>/wt-dacc5
```
