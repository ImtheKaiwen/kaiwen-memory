# Proposed required status checks

> **Status: PROPOSAL (2026-12-16), drafted in WP-06F.** No GitHub ruleset, branch protection or repository setting was changed by this document or by the branch that carries it. Ruleset `29521262` currently requires only the four existing checks below. Adding anything here needs the Founder's explicit authorisation after the workflows are on `main` (see [migration order](#ruleset-migration-order)).

## Check manifest

A required check is identified by the exact job name as GitHub reports it. The names below are copied from the workflow files on the candidate branches; a rename in a workflow silently detaches the check from the ruleset.

| Check name (exact) | Workflow file | State | Applicable to the ruleset when |
|---|---|---|---|
| `rust (ubuntu-latest)` | `.github/workflows/ci.yml` | existing, required today | already |
| `rust (windows-latest)` | `.github/workflows/ci.yml` | existing, required today | already |
| `rust (macos-latest)` | `.github/workflows/ci.yml` | existing, required today | already |
| `docs links` | `.github/workflows/ci.yml` | existing, required today | already |
| `sdk typescript (ubuntu-latest)` | `.github/workflows/sdk-typescript.yml` | proposed | after the workflow is on `main` and has passed there (the job also needs a Rust toolchain to build the daemon for conformance) |
| `sdk python <version> (ubuntu-latest)`, one per interpreter in the final `sdk-python` matrix | `.github/workflows/sdk-python.yml` | proposed | after the workflow is on `main` and has passed there |
| `frontend (ubuntu-latest)` | `.github/workflows/frontend.yml` | proposed | after the workflow is on `main` and has passed there |

Python rows (to be completed from the final matrix of `sdk-python.yml`; the job name is `sdk python ${{ matrix.python }} (ubuntu-latest)`). The matrix on the candidate branch at the time of writing was `3.11` and `3.13`, but it is being finalised elsewhere, so the list below is deliberately left open:

| Interpreter | Exact check name | Confirmed against the final workflow? |
|---|---|---|
| (fill in) | `sdk python <version> (ubuntu-latest)` | no |
| (fill in) | `sdk python <version> (ubuntu-latest)` | no |
| (add rows as needed) | | |

**Open item before these checks can be required:** at the time of writing `sdk-typescript.yml` and `sdk-python.yml` still carry a workflow-level `pull_request.paths` filter. They must lose it (same reasoning as below) before they are added to the ruleset; `frontend.yml` already lost it in this branch.

## Action and toolchain sources

The repository allow-list admits only `actions/checkout`. No `setup-*` action is used.

| Component | Source |
|---|---|
| Checkout | `actions/checkout@3d3c42e5aac5ba805825da76410c181273ba90b1` (v7.0.1) with `persist-credentials: false`; no other action |
| Node.js 22 (`frontend`, `sdk typescript`) | the runner's preinstalled tool cache (`/opt/hostedtoolcache/node/22.*`); the job fails if it is absent |
| pnpm | Node's bundled Corepack; the exact tarball is verified against the sha512 pinned in the root `package.json` (`packageManager`); `pnpm install --frozen-lockfile`; lifecycle scripts disabled by `.npmrc` |
| Python (`sdk python`) | the runner's preinstalled tool cache (`/opt/hostedtoolcache/Python/<version>.*`); the job fails if absent |
| Rust (`rust`, and the daemon build for SDK conformance) | as in `ci.yml` |
| Permissions | `contents: read` only; no secrets; nothing is published or uploaded |

## Why the workflow-level path filters were removed

A required status check that the workflow never reports because a `paths` filter skipped the whole workflow stays at "Expected, waiting for status" and blocks the merge of every pull request that does not touch those paths (a docs-only PR would wait forever). The alternatives:

* A path filter plus an aggregate "always runs" job that reports success when the real jobs were skipped risks reporting a skipped check as success, and adds a second place where the logic can drift.
* **Recommendation (adopted for `frontend.yml`; to be applied to the SDK workflows): no path filters; the jobs always run.** The cost is a few minutes of runner time on documentation-only pull requests, and `concurrency` already cancels superseded runs. If cost ever matters, filter inside the job (steps skipped, job still reports) rather than at workflow level, and review that design first.

## Ruleset migration order

1. Merge the workflow-bearing pull requests (#72 to #77) in the stacked order the maintainer decides.
2. Verify, on `main` after each merge, that the new workflow ran and is green (for `frontend`, `sdk typescript` and every `sdk python` interpreter). A check that has never run on `main` cannot be selected reliably.
3. The Founder authorises adding the proposed contexts to ruleset `29521262`, each with `integration_id` `15368` (GitHub Actions), so a status posted by another app cannot satisfy it.
4. Open a no-op documentation pull request (for example a whitespace change in a Markdown file) and verify that every required check, old and new, reports and passes, and that none stays "Expected".
5. Only then rely on the new checks for merging.

## Verification

* Compare the manifest names with the workflows: `grep -n "name:" .github/workflows/*.yml`, and with a recent run: `gh run view <id> --json jobs --jq '.jobs[].name'`.
* After the ruleset change, `gh api repos/kaiwen-technologies/kaiwen-memory/rulesets/29521262` lists exactly the intended contexts and integration id.
* The no-op documentation pull request in step 4 is the acceptance test.

## Rollback

Remove only the added contexts from ruleset `29521262` (an edit of the required-status-checks rule). Never disable the ruleset and never remove the existing four checks. The workflows themselves stay; they only stop being required. If a check name changes, add the new name and verify it before removing the old one.
