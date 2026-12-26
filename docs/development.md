# Development

For installation and client setup, use the [README](../README.md#install).
Run development tasks from a source checkout. The pinned tools and canonical tasks live
in `mise.toml` at the repository root.

## Architecture

The repository is a Cargo workspace with two crates:

- `crates/wanderlog-client`: REST and ShareDB clients, trip models, rendering, JSON0 and edit
  planning. Callers supply the session; it has no MCP, CLI or credential-store dependency.
- `crates/wanderlog-mcp`: the stdio MCP server, the CLI and session loading from the environment
  or macOS Keychain. It is a binary only. Code that wants to talk to Wanderlog builds on
  `wanderlog-client`.

The optional [ChatGPT Site](../sites/chatgpt/README.md) builds the client's `wasm`
feature directly from this workspace. It shares the native search scheduler, cache
rules, rate limits, place validation, rendering and edit planner. The Worker supplies
HTTP, WebSockets, MCP and encrypted session storage. Native builds do not need the
Site toolchain.

The `auth` module selects the platform's `CredentialStore` and handles environment precedence,
cookie normalization, and error messages for CLI and MCP callers. Platform adapters implement
storage operations. The macOS adapter uses Keychain. On Linux, persistent storage is currently
unsupported, so the environment supplies the session.

- **Reads** use Wanderlog's REST endpoints (trip list, trip, place search/details).
- **Edits** go through ShareDB, the realtime engine behind Wanderlog's live collaboration: each
  `apply_edits` call becomes **one atomic revision**, built from a fresh snapshot. Tripmates see it
  live, exactly as if you had edited in the app.
- The agent sees a compact view of each trip with stable refs: `[s:<id>]` for sections (notes,
  lists, days) and `[b:<id>]` for items, plus 1-based positions used by the edit tools.

See the [tool reference](tools.md) for edit semantics and output safeguards, and the
[protocol reference](protocol.md) for the observed Wanderlog API and verification limits.

## Checks

```sh
mise run ci             # workflow lint + the project checks below; no live API tests
mise run check          # cargo fmt --check, clippy -D warnings, workspace tests and docs
mise run coverage       # unit/mock LCOV report; requires llvm-tools-preview
mise run min-rust-check # cargo check of every target on the minimum Rust; needs network
mise run package        # macOS packages + archive/stdio smoke checks; requires Bun and network
mise run package-linux  # native Linux x86_64 archive + extracted stdio smoke check
mise run package-site   # prebuilt ChatGPT Site ZIP with a placeholder manifest
sh sites/chatgpt/check.sh # optional native, WASI and local workerd tests (see the Site README)
```

Unit tests cover the json0 engine, the edit planner (component shapes mirror captured web-client
ops), rendering, and the tool schemas (flat JSON objects, no `$ref`/`oneOf`, for OpenAI clients).
HTTP and WebSocket tests use local mock servers, and a CLI test drives the built binary over stdio
with a synthetic cookie. The live tests are compiled only with the `live-tests` feature, so `check`
never builds them; the Keychain round trip (synthetic account) requires `native-keychain-tests`.
For optional live validation, authenticate locally and run `mise run e2e`; CI never runs it. It
uses the stored session (or `WANDERLOG_COOKIE`) and needs no trip: each writing test creates a
trip titled `wanderlog-mcp e2e <pid>`, edits it, then moves it to the trash and deletes it
permanently, also when the test fails. One test runs every edit op family through the client
library; another drives the server's tools over the MCP protocol in process (create, read, apply
with `base_revision`, a refused stale apply). A read-only test checks that `list_trips` shows every
trip in the account and renders the most recently edited one with `get_trip`. Both server tests
check that no trip key or the cookie reaches the MCP output. A panic or a killed run can leave a
test trip behind; delete it in the web app.

The [packaging guide](desktop.md#build-and-verify) describes artifact verification separately
from live account and desktop UI testing.

### Coverage

Install the active Rust toolchain's coverage component with
`mise exec -- rustup component add llvm-tools-preview`, then run `mise run coverage`.
Mise pins `cargo-llvm-cov`; the task runs the workspace's unit, mock and CLI tests (never the
live target) and reports production code only, excluding test files. Source paths are relative to
the repository so reports are portable between runners. It writes line coverage to
`$TMPDIR/wanderlog-mcp-lcov.info` and fails below 90% line coverage. Set `COVERAGE_FILE` to
override the report path.

### Timing

With `WANDERLOG_MCP_TIMING=1` in its environment, the server writes one line per tool call to
stderr, which MCP clients keep in their server logs, for example:

```text
wanderlog-mcp timing: apply_edits lookup=0ms places=0ms connect=640ms plan=1ms submit=180ms close=0ms total=822ms
```

`lookup` covers the cached trip list and session, `fetch` the REST trip read, `connect` opening
the edit channel and downloading the trip, `submit` waiting for Wanderlog's acknowledgement. Lines
contain no trip keys, cookies or trip content.

### GitHub Actions

**CI** (`.github/workflows/ci.yml`) runs on branch pushes, pull requests, and manual dispatches.
The macOS runner calls `mise run ci` and tests Keychain with a synthetic account. A separate
job on Linux and Windows checks `wanderlog-client` on its own and fails if MCP, CLI or credential
crates leak into its dependency tree. Packaging verifies extracted binaries over stdio without
calling the Wanderlog API. The package jobs upload artifacts and SHA256 checksums for seven
days. **desktop-macos-arm64** carries the Apple Silicon `.mcpb` and OpenAI `.zip`.
**linux-x86_64** carries the `.tar.gz` built on Ubuntu 24.04 after the Linux CLI/MCP checks pass.
**chatgpt-site** carries the prebuilt Worker, Wasm, empty schema and setup guide. The Site
job runs WASI and workerd tests, including a clean install from a ZIP built with synthetic
private files present. It uses no deployment credentials and never creates a Site.
See the [macOS setup](../README.md#desktop-packages-recommended), [Linux setup](linux.md)
and [private Site setup](../sites/chatgpt/INSTALL.md).

**Minimum Rust:** every CI job uses the latest stable Rust. `rust-version` in `Cargo.toml` is the
oldest Rust a release supports, and CI on a release tag also runs `mise run min-rust-check` with
it. Between releases, Clippy flags standard-library APIs newer than `rust-version`, and Cargo's
resolver keeps `cargo update` on dependency versions that support it. Raise it only when the code
or a needed dependency requires a newer Rust.

**Coverage** (`.github/workflows/coverage.yml`) runs `mise run coverage` on branch pushes, pull requests,
and manual dispatches, retaining **coverage-lcov** for seven days. Successful main-branch runs
upload that report to [Codecov](https://codecov.io/gh/cebrusfs/wanderlog-mcp-rs). Connect the public
repository in Codecov before the first upload; no `CODECOV_TOKEN` secret is needed because the
upload uses [GitHub OIDC](https://github.com/codecov/codecov-action#using-oidc). Only the main-branch
upload job receives `id-token: write`; test jobs use read access, and pull requests do not upload.
The README badge shows main-branch line coverage after Codecov processes the first report.
Upload failures fail the Coverage workflow; they do not block the separate CI/package workflow.

**Release** (`.github/workflows/release.yml`) runs on `v*` tags: it reuses CI, attests the
packages and drafts a GitHub Release; publishing the draft publishes the crates. See
[releasing](release.md). Only its release jobs receive write or OIDC permissions.
