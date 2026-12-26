# wanderlog-mcp

Local stdio MCP server and CLI that let AI agents read and edit your Wanderlog trips, built on
[`wanderlog-client`](https://crates.io/crates/wanderlog-client).

```sh
cargo install wanderlog-mcp --locked
wanderlog-mcp serve            # or: serve --read-only
wanderlog-mcp search-batch --trip-id 123 "Tokyo Tower" "Ueno Park"
```

Use `search_places_batch` for up to five names in one MCP call. Repeated searches can reuse results
for five minutes in the same server session. The CLI starts with an empty cache on each invocation.

On macOS, `wanderlog-mcp auth login` stores the session in Keychain. On Linux, supply the session
through `WANDERLOG_COOKIE` from your runtime's secret manager. Use `wanderlog-mcp auth status`
to check it. Edits are atomic per call, checked against the trip revision, and guarded against
blind retries.

Setup for Claude, ChatGPT and Codex, the tool reference and the safety model are in the
[project README](https://github.com/cebrusfs/wanderlog-mcp-rs#readme). This project is not
affiliated with Wanderlog.
