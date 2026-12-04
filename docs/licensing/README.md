# Licensing preparation (not applied)

**No licence is applied to this project.** These files take effect only if the owner approves.

- [apache-2.0.txt](apache-2.0.txt): licence text to become `LICENSE`.
- [THIRD-PARTY.md](THIRD-PARTY.md): dependency attribution list.
- [Recommendation and comparison](../LICENSE-RECOMMENDATION.md).

Proposed `NOTICE` (holder to be confirmed by the owner):

```
Kaiwen Memory
Copyright 2026 Kaiwen
```

"Kaiwen" is the proposed holder. The owner has not yet confirmed that it names the legal copyright holder, so no licence, `NOTICE` or manifest metadata is applied.

## Compatibility

No incompatibility found: every dependency offers a permissive option (MIT, Apache-2.0, Unlicense, Zlib), plus Unicode-3.0 terms for Unicode data. For `r-efi`, choose MIT or Apache-2.0 rather than LGPL. Not reviewed: licence texts file by file; `cargo deny` was not run.

## To apply, after approval

1. Copy the licence to `LICENSE` and add `NOTICE`.
2. Add `license = "Apache-2.0"` to the workspace and crate manifests.
3. Update README, CONTRIBUTING (contribution terms: DCO or CLA) and the status documents.
4. Before the first binary release, generate the full third-party licence bundle.
