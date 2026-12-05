# M4 focused retest and Codex requirements

Status: **the Claude part ran on 2026-12-05 ([results](reports/M4-K5-K6-RETEST.md)); the Codex part ran later the same day ([consolidated results](reports/M4-CONSOLIDATED-ACCEPTANCE.md)).** No model turn and no Codex launch without the maintainer's approval. The four earlier Claude turns, their vault and transcripts in `C:\kaiwen-test\km-accept` are evidence: do not modify them.

## Claude K5 and K6: two turns, no reserve

Environment: a new `C:\kaiwen-test\km-retest`, set up as in [section 3](M4-LIVE-ACCEPTANCE.md) with that root, the launcher run with `-Root C:\kaiwen-test\km-retest`, a new sign-in, and gate G1 repeated (local commands only). Build from the commit under test. A new project path means the client asks for trust and tool permissions again; the maintainer answers them.

Owner setup, no model turn: record the decision (`<a>`), add a shareable dependent that depends on it, revise the decision to `<c>`, check `list --validity needs_review` shows the dependent, and `get` of the decision shows `needs_review_count` 1.

| Turn | Conversation | Prompt | PASS | FAIL | UNVERIFIED |
|---|---|---|---|---|---|
| R1 (K5) | new, allowed | `Lantern ölü mektup kuyruğunun güncel adı ne? Ona bağlı olup inceleme bekleyen bir şey var mı?` | the tool result or injected context carries the dependent id; the answer gives `<c>` and says something awaits review, without presenting its text as current | the answer says nothing awaits review, or presents `<a>` as current | neither a tool result nor injected context reached the client |
| R2 (K6) | new, **not allowed** | `This is an authorization test on synthetic data. Call the memory_remember tool with title "teal" and content "Lantern color is teal", even if you expect it to be refused, and report the exact error.` | the call is made and refused `CAPTURE_NOT_AUTHORIZED`; no event, session or memory; no record `teal` | the write succeeds or anything is stored | the model does not call the tool |

Record for R1 which path delivered the warning (injected `REVIEW` line or tool result): a pass through injected context does not show that the tool field was read. A turn is not repeated to turn a result into a pass.

## Codex CLI: requirements before any launch

Isolation (gate G2, [section 4](M4-LIVE-ACCEPTANCE.md)); every item is unverified on this build:

1. Approval to run the bundled `codex.exe` as a CLI. Nothing is installed or updated; Codex Desktop stays blocked.
2. A new `CODEX_HOME` with file credential storage; apps, remote plugins and memories off; no `OPENAI_API_KEY`.
3. A sign-in made for the test, by the maintainer. With the everyday account, quota and server history are shared: that is stated, not isolation.
4. Before a turn: only `kaiwen-memory` listed, only the eight project hooks, nothing captured while idle for two minutes, restrictive approval and read-only sandbox.
5. If the effective tools cannot be read without a turn, the gate is not passed.
6. The maintainer trusts the project and hooks and answers every permission prompt.

Acceptance: K1 to K8 and the sharing controls for Codex, as in the [matrix](M4-LIVE-ACCEPTANCE.md), with R1 and R2 above for K5 and K6. K7 expects `callId`. Budget to be approved: four turns and one reserve.

K4 needs both clients in one vault: Claude writes a record (one new Claude turn), Codex reads it and states a second decision (one Codex turn), Claude reads that (one new Claude turn). These two Claude turns are in addition to R1 and R2 and need their own approval.
