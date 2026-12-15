# ADR-0055: UI transport and authentication boundary (Desktop and local Web)

> **Status:** **Proposed** (WP-06C.4, 2026-12-15). Design only: nothing in this ADR is implemented. Implementation needs the maintainer's explicit acceptance of this ADR and the independent security review required for this project's risk class. It changes a trust boundary.

## Context

The daemon (ADR-0020, ADR-0023) listens on `127.0.0.1` only, requires a bearer token on every route but `GET /v1/health`, refuses any request carrying an `Origin` header or a foreign `Host`, and never emits CORS headers. That protects the agent-facing API from browsers and DNS rebinding. It also means that neither a browser page nor a Tauri webview (which sends an origin) can call the daemon (gap G1), and the only credential is a long-lived bearer token in a file (gap G2). The approved product direction (M6 plan §6) is one shared React application, a Tauri v2 Desktop shell and a local Web interface. The frontend is never the security authority.

## Decision (proposed)

**The agent-facing API stays exactly as it is.** No CORS, no `Origin` acceptance, no cookie authentication on `/v1/*`. The UI gets its own, narrower channel; the existing custom parser is not grown into a general HTTP framework.

### Desktop (Tauri v2) — first

* The webview never talks to the daemon and never sees a token. It calls a **closed set of typed Tauri commands** (one per UI use case: e.g. `list_memories`, `get_memory`, `update_memory`, `redaction_plan`, `redaction_confirm`), implemented in the Tauri Rust process, which calls the daemon over loopback with the existing client and token.
* **Credential custody:** a dedicated **UI principal** (kind `user`, not the owner token), created by an explicit owner action at onboarding, with only the grants the UI needs; its token is read by the Rust side from a restricted file (later: OS keychain) and kept in memory. Rotation and revocation use the existing principal endpoints; a revoked token ends the UI session (the UI shows *authorization changed* and drops caches, M6 plan §6.3).
* **Destructive commands** (redaction confirm, session purge, revert, grant changes) require a **native confirmation outside the webview** (a Tauri dialog from the Rust side showing the exact effect): script injected into the webview can request, never complete them. The UI principal holds only the grants its enabled features need; the verify grant (owner decisions) is a separate, explicit choice.
* **Owner-only operations** (restore, lineage, connect, token reset) are **not** commands of the webview; where offered at all they are separate, explicitly confirmed native actions that run the existing CLI code path with the daemon stopped (decision D-08), never a generic shell or command runner.
* **Capabilities:** Tauri v2 per-window capability files listing exactly these commands; remote/IPC access from non-bundled origins disabled; no shell plugin, no `fs` beyond user-chosen files through dialogs, no HTTP plugin, no remote URLs, no generic native HTTP proxy; strict CSP (`default-src 'self'`, no `unsafe-eval`, no remote origins); bundled assets only.
* **Daemon lifecycle:** connect to a running daemon; start one only after explicit consent; closing a window never stops a daemon it did not start.

### Local Web — after Desktop, only if separately accepted

A dedicated **UI listener in the daemon process, separate from the agent API**, built on a vetted HTTP server crate (a new dependency; acquisition and review are separate decisions) rather than on the custom parser:

* **Binding:** `127.0.0.1` on its own port; never another interface; refused if the port is not loopback-bound.
* **Pairing:** the owner runs `kaiwen-memory ui open`, which creates a **one-time pairing secret** (random, 256 bits, single use, valid ≤ 60 s, stored only as a hash in memory) and opens `http://127.0.0.1:<port>/ui/pair#<secret>`. The fragment never reaches logs or the server's access log; the page posts it once, removes it from the address bar and history at once (`history.replaceState`), and the server exchanges it for a session. Residual exposure: the launcher's command line and the browser's session restore may briefly hold the URL; the secret's single use and 60-second life bound that.
* **Session:** server-side session id in an `HttpOnly`, `SameSite=Strict`, `Path=/` cookie. Whether `Secure` (and with it the `__Host-` prefix, which requires `Secure`) is honoured on `http://127.0.0.1` depends on the browser (current Chromium and Firefox treat loopback as potentially trustworthy): verify per supported browser; without it, no `__Host-` prefix is used. **Cookies are not isolated by port:** every other local HTTP service on `127.0.0.1` receives the cookie, and `SameSite` treats other ports as same-site. Therefore the cookie alone never authorizes: every request (reads included) must also carry a per-session secret held only in the page's memory and sent in a header, so a leaked cookie is useless without it. Short idle timeout (e.g. 30 min) and absolute lifetime (e.g. 8 h); bound to the UI principal; revoked on logout, on UI-principal revocation, on vault replacement (`vault_id`/`lineage_id`/`instance_id` change) and on daemon restart.
* **Requests:** exact `Host` (`127.0.0.1:<port>`, against DNS rebinding) and exact `Origin` (`http://127.0.0.1:<port>`) on every state-changing request; the per-session header secret above on every request (it doubles as the CSRF token); JSON only; the same body, header, time and connection limits as the agent API; per-session rate and concurrency quotas.
* **Assets:** only the bundled, hashed static files of the release, served from an embedded allow-list (no filesystem path resolution, so no traversal); CSP as for Desktop; no third-party origins.
* **Browser storage:** no long-lived credential anywhere in the browser: the session id is an HttpOnly cookie, and the per-session header secret lives only in page memory (never in `localStorage`, `sessionStorage` or IndexedDB); drafts follow the M6 plan's session-only rule until a retention contract exists (D-15).
* **Multiple windows** share one session; each window obtains the header secret at load through a bootstrap request that needs the session cookie and passes the exact Host/Origin checks (the secret is never written to the URL or to storage); authorization changes and redactions invalidate cached data (M6 plan §6.3).

### Change notification, owner operations, discovery, graph (gaps G3–G5, G9)

Designed later, each behind this boundary: change notification starts as bounded polling with a sequence number (no streaming transport until the server choice is reviewed); onboarding discovery is a read-only, owner-confirmed CLI/native action; graph and impact views need bounded neighbourhood endpoints (WP-06J). None is exposed by this ADR.

## Alternatives considered

| Option | Why not (now) |
| --- | --- |
| Allow `Origin` + CORS on the existing API | Exposes the agent API to every local web page and to DNS rebinding; violates ADR-0020. Rejected. |
| Bearer token in the webview / `localStorage` | Any XSS exfiltrates a long-lived credential. Rejected. |
| Generic Tauri HTTP proxy to the daemon | Re-creates an unrestricted API inside the webview. Rejected. |
| Grow the custom HTTP parser for cookies, static files and sessions | ADR-0020/0023 forbid turning it into a framework; it is not fuzzed. Rejected. |
| Local Web through the Tauri process | Ties Web to Desktop; possible later, not needed first. Deferred. |

## Consequences and verification plan

Desktop first needs no daemon transport change (only a UI principal and the Tauri command layer). Local Web needs a new server dependency, a session store, pairing and CSRF; it is a trust-boundary change. Tests before acceptance: no `Origin`-bearing request reaches `/v1/*`; a request with a valid cookie but without the header secret is refused; destructive Desktop commands cannot complete without the native confirmation; webview cannot obtain the token (inspection of the command surface and memory); CSRF, Host, Origin, DNS-rebinding, replay of a used pairing secret, expired/revoked session, asset traversal, size limits and quota tests; fuzzing of the UI listener; independent security review. Reversal: the Web listener is a separate component that can be disabled without touching the agent API.
