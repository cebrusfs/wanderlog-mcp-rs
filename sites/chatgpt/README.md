# Wanderlog Integration for a private ChatGPT Site

**Installing?** Use the precompiled `-chatgpt-site.zip` and [安裝說明 / Installation](INSTALL.md).
Each owner supplies their own Site and credentials. No Rust, Bun or local server is required.

This directory contains the optional ChatGPT Sites app. The settings page and MCP endpoint
share a session for the authenticated Site user. The Worker handles Wanderlog HTTP requests,
ShareDB WebSockets and encrypted storage. It loads the [JavaScript bindings](../../crates/wanderlog-client/src/wasm.rs)
from `wanderlog-client` for search, place validation, trip rendering and JSON0 edits.
The native CLI and stdio MCP server use the same Rust logic.

## Batch searches and edits

Use `search_places_batch` with up to five queries and one optional trip ID.

```json
{"queries":["Tokyo Tower","Ueno Park"],"trip_id":123}
```

Each distinct cache miss needs one autocomplete request. Each batch runs up to two
requests at a time and preserves input order. A failed pair stops later requests
and keeps successful results in the cache. Rust rotates the autocomplete session
token on the first miss after 175 seconds. Before each round Rust checks the cache
again so a concurrent search can supply results. A Places HTTP 429 pauses new lookups
for that login in this worker for the `Retry-After` interval, defaulting to 60 seconds.
The worker never retries automatically.

For edits, pass confirmed IDs directly to `add_place`. Group up to 100 changes to
one trip, optionally preview the whole group, then apply it once with approval
and the current `base_revision`. Rust groups missing details into sequential requests
of up to ten IDs with a 2,000-byte encoded query budget. A single oversized ID
travels alone. Missing details, conflicting IDs and blank place names stop the
edit before writing. Read the trip again after a conflict or uncertain write.

One warm worker keeps up to four login caches. Each holds up to 64 searches, 32 trip
locations and 32 place details for five minutes. Active cooldowns survive result
cache eviction and expire independently. Both are local to one worker instance.
Keys include the authenticated owner and a random stamp rotated on login and permission
changes. The session database stores no search results. Each search checks the current
user and accessible trips. Edits always check write grants and the live trip revision.

## Build and test locally

Use stable Rust, Node 24, `zip`, `unzip` and the Bun version in [mise.toml](../../mise.toml). Match the
`wasm-bindgen-cli` version to `wasm-bindgen` in [Cargo.lock](../../Cargo.lock).
Run these commands from the repository root.

```sh
rustup target add wasm32-wasip1 wasm32-unknown-unknown
cargo install wasm-bindgen-cli --version 0.2.129 --locked
sh sites/chatgpt/check.sh
```

The check runs the native workspace tests and the portable Rust unit tests under Node's
WASI runner. It builds the client with `--features wasm` for `wasm32-unknown-unknown`
and tests the generated bindings in Node and the bundled Worker in Miniflare/workerd.
The fixtures use synthetic sessions, local D1, mock Wanderlog HTTP endpoints and a real
in-memory ShareDB server on loopback. They cover encrypted settings, account isolation,
all nine tools (including Site connection status), overlapping searches, cooldowns,
revision conflicts, dropped acknowledgements and concurrent edits.
Live Wanderlog access and a Site account are unnecessary for these tests.

For Site development alone, run these commands in this directory.

```sh
bun install --frozen-lockfile --ignore-scripts
bun run test    # rebuild the Wasm module and Worker, then run the JavaScript tests
bun run dev     # local UI preview and sample JSON0 only, rejects all POSTs
bun run build   # generate dist/server/index.js and dist/server/wanderlog_client_bg.wasm
bun run package # rebuild and verify a portable ZIP in a fresh temporary directory
```

The build compiles the workspace client directly. Generated glue and binaries stay in
`generated/` and `dist/`. Site dependencies and their lockfile are local to this directory.
Site builds require no crates.io publish or token. Both Rust packages retain the existing
[release process](../../docs/release.md).

## Distribution

Share only the ZIP produced by `bun run package`. The packager selects the Worker and Wasm,
reviewed migrations, placeholder manifest, installation guide, privacy notice and licenses.
It rejects a customized manifest example. Configured projects, `dist/` from older builds,
database exports and source-control metadata can contain private information.

For a private deployment follow [INSTALL.md](INSTALL.md). Keep the manifest and migrations
at the project root. The gateway supplies `oai-authenticated-user-id`. Use an owner-private
Site so callers cannot supply that header themselves. See [privacy](../../PRIVACY.md).

## Optional WebSocket probe

The diagnostic routes are disabled by default. Only for a disposable private test Site,
set `WANDERLOG_ENABLE_PROBE` to `1` and redeploy. Remove it and redeploy after the test.
The separate `/lab` page uses a one-time cookie outside the saved write grants. The local fixtures
cannot confirm production connectivity or account permissions.

1. Use the sample planner without a cookie to inspect both JSON0 changes.
2. In Wanderlog, create one disposable, unshared trip titled exactly `Wanderlog PoC`.
   Do not use a real itinerary. The probe checks ownership, edit rights and an exact,
   unique name. It cannot verify whether the trip is empty or shared.
3. Enter only the `connect.sid` value on your owner-only page. The read action checks
   the trip and subscribes over WebSocket. It returns a numeric ID and revision.
4. Check that ID before separately confirming the write. A fresh subscription must
   match both the expected title and version. The probe changes the title to
   `Wanderlog PoC · WebSocket`, waits for the matching ACK, reconnects to check the
   change, restores the title, then reconnects to verify it. Success adds two revisions.
   These are two separate writes, with no automatic rollback guarantee. No trip is deleted.
5. If interrupted or an ACK is missing, inspect Wanderlog before doing anything else.
   Restore the original title manually if needed. The probe never replays a failed op.
   Do not share cookies, trip keys, screenshots of credentials or share URLs.
