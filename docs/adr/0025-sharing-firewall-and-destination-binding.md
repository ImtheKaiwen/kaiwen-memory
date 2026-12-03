# ADR-0025: Sharing firewall and server-side destination binding

- Status: Proposed (M3; needs maintainer review)
- Date: 2026-12-03

## Decision

Each memory has a sharing label: `local_only` (default), `trusted_agents`, `shareable`. The workspace owner registers providers as `trusted` or `external` and **binds each agent principal** to `local` or a provider. A user principal defaults to `local`. A request may narrow its destination, never widen it. An unbound agent or unknown provider fails closed (`SHARING_POLICY_UNKNOWN`). Only a user with the verify grant changes labels; only a user administrator changes providers and bindings. The policy is an append-only ledger with a revision number.

The firewall is applied to compile, delta, handoff, checkpoint reads, receipts and replay, before any other selection step; withheld records are not named.

## Alternatives

- Trust a destination declared by the client: an agent could declare `local`.
- Per-memory provider allow-lists: finer, but more configuration than evidence justifies now.

## Trade-offs and limits

- The binding is the owner's attestation. The daemon cannot observe where text goes.
- **Direct memory, search, history and diff APIs are not filtered by sharing labels.** An agent with a read grant can still read `local_only` records through them. The firewall governs context packaging, not access control. Closing this belongs to the M4 design of what an MCP client may call.
- New memories are `local_only`, so provider-bound context stays empty until labelled.

## Verification

`provider_bound_context_fails_closed_and_never_mentions_local_records`, `handoff_between_two_agents_respects_the_recipient`, the M3 end-to-end test.
