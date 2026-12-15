# Third-party components of the Python SDK

Status: experimental, unreleased (`0.1.0.dev0`). Identity and licence of every package were
checked on PyPI (https://pypi.org/pypi/<name>/json) on 2026-12-15; the versions below are the ones
the tests ran against (`constraints-dev.txt`). The official PyPI index only; nothing was
downloaded from anywhere else.

## Runtime dependencies (installed with the wheel)

| Package | Tested version | Licence | Why |
| --- | --- | --- | --- |
| `httpx2` | 2.18.1 | BSD-3-Clause | HTTP client. **The generated layer imports `httpx2`, not `httpx`** (openapi-python-client 0.30 emits it). `httpx2` is the Pydantic-stewarded continuation of HTTPX (github.com/pydantic/httpx2, author Tom Christie, first release 2026-05, `requires-python >=3.11`). |
| `httpcore2` | 2.18.1 | BSD-3-Clause | transitive of `httpx2` (pinned to the same version by it) |
| `anyio` | 4.16.0 | MIT | transitive of `httpx2` |
| `idna` | 3.22 | BSD-3-Clause | transitive of `httpx2` |
| `truststore` | 0.10.5 | MIT | transitive of `httpx2` (system trust store; unused for loopback HTTP) |
| `h11` | 0.16.0 | MIT | transitive of `httpcore2` |
| `attrs` | 26.1.0 | MIT | the generated models are `attrs` classes |
| `typing-extensions` | 4.16.0 | PSF-2.0 | the generated code imports `typing_extensions.Self`; `httpx2` only pulls it in on Python < 3.13, so it is declared explicitly |

Declared lower bounds (`pyproject.toml`): `httpx2>=2.18,<3`, `attrs>=23.1`, `typing-extensions>=4.5`; the transitive
packages above are constrained by `httpx2` 2.18.x itself (for example `anyio>=4.10`, `idna>=3.18`, `truststore>=0.10`,
`httpcore2==2.18.x`, `h11>=0.16`), and only the versions in the table were tested besides the dependency-floor run in the README.
The wheel carries `LICENSE` and `THIRD-PARTY.md` under `dist-info/licenses/` (`license-files`); the sdist includes them too (`MANIFEST.in`).

Not needed and therefore not depended on: `pydantic`, `python-dateutil` (timestamps stay strings),
`httpx`. No telemetry, no network access other than the configured loopback daemon.

## Development and test dependencies (never installed with the wheel)

`pytest` 9.2.0 (MIT), `build` 1.6.1 (MIT), `pluggy` 1.7.0 (MIT), `iniconfig` 2.3.1 (MIT),
`packaging` 26.4 (Apache-2.0 OR BSD-2-Clause), `pyproject_hooks` 1.3.3 (MIT), `colorama` 0.4.6
(BSD-3-Clause), `Pygments` 2.21.0 (BSD-2-Clause); build backend `setuptools>=77` (MIT) fetched by
`python -m build` in an isolated environment. Async tests use the `anyio` pytest plugin that
`anyio` already ships (no `pytest-asyncio`).

## Code generator (tool only, outside the repository)

`openapi-python-client` **0.30.0** (MIT), run from a throw-away virtual environment; its own
dependency set (pydantic, typer, jinja2, ruff, ...) is recorded in `generator.lock.txt` and is
not a dependency of the SDK. The exact generator version is also written to
`src/kaiwen_memory/_generated/GENERATION.json`. The generated files carry no licence of the
generator's templates beyond what the generator project states for its output (MIT project).

The SDK itself is Apache-2.0 (see `LICENSE`).
