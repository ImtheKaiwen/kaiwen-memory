# ADR-0020: Local HTTP transport: tiny_http evaluated, replaced by a strict std::net transport

> **Status:** Accepted (supersedes the M1 use of `tiny_http`; M1 review condition, 2026-12-03) · Verification: transport and daemon tests

## Status

Accepted. The maintainer made retaining `tiny_http` conditional on it being able to give bounded header/body reads, connection limits, request deadlines and graceful shutdown. It cannot, so the transport was replaced. Domain, service, storage and protocol crates are untouched.

## Context

The M1 daemon used `tiny_http 0.12`. The M1 review asked whether it can safely support:

| Requirement | `tiny_http 0.12.0` (source read, not assumed) |
|---|---|
| Bounded header reads | no header-size limit is exposed by the public API |
| Request/socket read deadline | **none**: the crate never calls `set_read_timeout`; the only "timeout" in `client.rs` is a comment. `Server::recv_timeout` bounds how long OUR worker waits for a request to be handed over; it is **not** a network read timeout and does nothing about a client that stalls mid-request |
| Connection limit | **none**: a task pool spawns a new thread whenever all workers are busy (`MIN_THREADS = 4`, no upper bound), so a few hundred idle sockets mean a few hundred threads |
| Bounded body reads | only what the caller enforces after the fact; the body is read lazily by the handler thread with no deadline |
| Graceful shutdown | stopping the listener is possible, but the public API does not track or wait for in-flight connection threads |

A slow or half-open local connection could therefore pin a thread forever, and a flood of connections is unbounded. The impact is a local denial of service (loopback only, authenticated routes unaffected), but it breaks the "no unbounded resources" invariant of the project.

## Alternatives considered

1. **Keep `tiny_http` and wrap it.** Impossible without access to its sockets: `Server::from_listener` takes a listener, but the per-connection streams are created internally, so deadlines cannot be applied.
2. **Axum/Hyper on Tokio.** Mature, gives deadlines (`tower` timeouts, `hyper` header read timeout), limits and graceful shutdown. Costs: roughly 40-60 additional crates (tokio, hyper, tower, http, bytes, ...) in the supply chain and the dependency audit, an async runtime in a daemon whose core is deliberately synchronous (a dedicated blocking SQLite writer, blocking service calls), `spawn_blocking` plumbing at every route, and a new class of async-cancellation and runtime-lifetime failure modes around the writer thread. All of that to serve a loopback JSON API that needs HTTP/1.1, one request per connection, no TLS, no HTTP/2.
3. **A small, strict transport on `std::net`** (chosen). The API needs a tiny subset of HTTP/1.1; implementing exactly that subset gives full control of deadlines and limits with no dependency, and a much smaller attack surface than a general server.
4. Other sync servers (`rouille`, `astra`): `rouille` is built on `tiny_http` (same gaps); `astra` is hyper-based (same cost as option 2).

## Decision

Replace `tiny_http` with `memory-daemon/src/transport.rs` (about 350 lines with tests) and an accept loop in the daemon:

- **One request per connection**, `Connection: close`; no keep-alive, no pipelining, no upgrades. Trailing bytes after a request are rejected.
- **Real deadlines**: `SO_RCVTIMEO` is re-armed with the *remaining* time before every read, so a client dribbling one byte at a time cannot extend the deadline (tested: absolute, not per-read). Header deadline `min(request_timeout, 10 s)`, body deadline `request_timeout` (default 10 s), write timeout 5 s.
- **Hard limits**: header block 16 KiB, 64 headers, request line 2 KiB; body `daemon.max_body_bytes` checked against `Content-Length` **before** any body byte is read; concurrent connections `daemon.max_connections` (default 64): excess connections get an immediate `503 QUEUE_FULL` with `Retry-After` and no thread.
- **Smuggling surface removed**: `Transfer-Encoding`, `Expect`, `Upgrade`, duplicate or non-numeric `Content-Length`, absolute-form targets and non-`HTTP/1.x` versions are rejected with precise statuses (400/408/413/431/501).
- **Graceful shutdown**: the accept loop stops (the OS then refuses new connections), in-flight requests finish and are answered, then the store drains its write queue (`SqliteStore::close`) and the vault lock is released. API (`POST /v1/admin/shutdown`), `Daemon::request_stop`, a clonable `StopHandle` and Ctrl+C/SIGTERM (via the `ctrlc` crate in the foreground `serve` command) all use the same path.
- Failed-authentication throttling (tarpit + `429`) lives in the daemon, not the transport.

`tiny_http` is removed from the dependency tree. `ctrlc` (MIT/Apache-2.0, Windows and Unix) is added to `memory-cli` only, for foreground Ctrl+C; it uses `unsafe` internally, which the workspace lint does not cover because it is a third-party crate.

## Consequences

- No protocol features beyond what the local API needs. Keep-alive, TLS, HTTP/2, chunked bodies and WebSockets are **not** available; if a later milestone needs them (for example a streaming MCP transport) the right move is Hyper behind the same `route()` function, which is already isolated from the transport (`HttpRequest` in, status and JSON out).
- The parser is new code on a security boundary. It is covered by unit tests (malformed, smuggling-shaped, oversize, slow-drip) and daemon tests (slow header, slow body, oversized headers, connection cap, throttle, drain). It has **not** had fuzzing or an external review: tracked for M7.
- Slow clients still cost one thread each until their deadline (bounded by `max_connections`).
- Ctrl+C handling is exercised through the same `StopHandle` path in tests; the OS signal delivery itself is not automatically tested on Windows.

## M2 review outcome (2026-12-03)

The maintainer accepted this transport **conditionally**: it stays minimal (not a general HTTP framework), and fuzzing, an independent security review and cross-platform CI are mandatory pre-release validation ([ADR-0023](0023-m2-closure-conditions-and-credential-backup-policy.md)). The closure review added regression tests for fragmented requests, malformed request lines and headers, conflicting `Content-Length`, `Transfer-Encoding`, boundary body limits and a dribbling body; no transport defect was found.

## Reversal

If the transport needs keep-alive/TLS/HTTP-2, or if its maintenance cost exceeds a vetted dependency's, move to Hyper (option 2) behind `route()`; the limits above become the acceptance tests.
