# Licence recommendation

> **Status:** Historical. Apache-2.0 was approved and applied on 2026-12-04 ([licensing](licensing/README.md)). Not legal advice.

| | Apache-2.0 | MIT | AGPL-3.0 |
|---|---|---|---|
| Type | permissive | permissive | strong copyleft, including network use |
| Patent grant | explicit, ends on patent suits | none stated | explicit |
| Obligations | keep licence and NOTICE, mark changes | keep licence and copyright | share corresponding source, also with network users of a modified version |
| Adoption by companies and tools | easy | easiest | often restricted by policy |
| Closed forks | allowed | allowed | not allowed |
| SDK and plugin embedding | easy | easy | constrains the embedding program |

**Recommendation: Apache-2.0** (the preferred candidate): patent protection with low friction, suited to a local tool that others integrate. Choose AGPL-3.0 only if preventing closed hosted forks matters more than adoption. MIT is simpler but gives no explicit patent grant.

## Dependency compatibility

All third-party crates in `Cargo.lock` declare permissive terms: MIT, Apache-2.0 (some with LLVM exception), Unlicense, Zlib, Unicode-3.0. `r-efi` also offers LGPL as one alternative; MIT or Apache-2.0 is chosen. All are usable under any of the three candidates. SQLite (bundled) is public domain. Method: crate manifests for most, the crates.io API for three uncached platform crates; licence texts were not reviewed file by file and `cargo deny` was not run.

Prepared material: [licensing preparation](licensing/README.md).

## Before applying

Maintainer approval and copyright holder name; `LICENSE`, `NOTICE` and third-party notices for binary releases; `license` keys in the manifests; contribution terms (DCO or CLA); private vulnerability reporting on GitHub. Until then a public repository grants no reuse rights beyond GitHub's terms. Model packages carry their own licences ([M5 architecture](M5-ARCHITECTURE.md)).
