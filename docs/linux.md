# Linux and Codex Cloud

The Linux archive runs `wanderlog-mcp` as a headless stdio MCP server on `x86_64` with glibc
2.39 or newer and a system CA bundle (`ca-certificates` on Debian and Ubuntu). The executable
also works as a CLI. The archive includes the license and third-party notices.

## Install

Download the `wanderlog-mcp-<version>-linux-x86_64.tar.gz` for your release and its `SHA256SUMS`
into an empty directory. [GitHub Releases](https://github.com/cebrusfs/wanderlog-mcp-rs/releases)

```sh
sha256sum --check --ignore-missing SHA256SUMS &&
  tar -xzf wanderlog-mcp-*-linux-x86_64.tar.gz &&
  install -D -m 0755 wanderlog-mcp "$HOME/.local/bin/wanderlog-mcp" &&
  "$HOME/.local/bin/wanderlog-mcp" --version
```

To install a source checkout with Rust, run `cargo install --path crates/wanderlog-mcp --locked`.
The default Cargo install directory is `$HOME/.cargo/bin`.

## Provide a session

Wanderlog authenticates with its `connect.sid` session cookie. Sign in to Wanderlog in your own
browser and copy the value from the browser's site cookie storage for `https://wanderlog.com`.
Treat it like a password. Keep it in your secret manager and out of chat, command arguments, shell
history, repository files, and MCP configuration values. `auth login` and `auth set` save to
macOS Keychain. On Linux, a launcher or a secret manager supplies `WANDERLOG_COOKIE` each time
it starts the process. MCP uses stdin and stdout for its protocol.

In Codex Cloud, configure the `WANDERLOG_COOKIE` key in the environment and add your value in
**Settings → Codex Cloud → Personal vault**. With restricted internet access, allow
`wanderlog.com` in the environment. For a task you trust to handle the raw cookie, use a personal
environment variable scoped to this environment. Its value is available to task code. HTTP Secrets
instead give the process a placeholder and restrict substitution to allowed HTTPS destinations.
Use `wanderlog.com` as the destination and verify that the proxy substitutes the placeholder in
Wanderlog's `Cookie` header before relying on this mode. [Codex Cloud secret settings](https://learn.chatgpt.com/docs/environments/cloud-environments#configure-environment-variables-and-network-secrets)

Run `wanderlog-mcp auth status` with the same runtime bindings as the MCP server. Use the absolute
path to the binary if its directory is outside `PATH`. Check for `OK: logged in` in the output.
If you replace a direct environment cookie, restart the process with the updated value. For a
Cloud environment update, publish it and start a new task from the updated environment.

## Register the stdio server

When Codex CLI itself runs on Linux, add this to its `config.toml`. Use the absolute path to the
installed executable and start Codex in the environment that supplies the cookie.

```toml
[mcp_servers.wanderlog]
command = "/absolute/path/to/wanderlog-mcp"
args = ["serve", "--read-only"]
env_vars = ["WANDERLOG_COOKIE", "HTTPS_PROXY", "NO_PROXY", "SSL_CERT_FILE"]
```

If Codex launches the server on a configured remote executor, use its registered `environment_id`
and forward the secret and networking variables from that executor. This requires remote MCP
stdio in your client. Installing the executable in a Cloud environment makes it available there.
Tool discovery in the hosted client depends on its MCP configuration. [Codex MCP configuration](https://learn.chatgpt.com/docs/extend/mcp#configure-with-configtoml)

```toml
[mcp_servers.wanderlog]
environment_id = "registered-executor-id"
command = "/absolute/path/on/executor/wanderlog-mcp"
args = ["serve", "--read-only"]
env_vars = [
  { name = "WANDERLOG_COOKIE", source = "remote" },
  { name = "HTTPS_PROXY", source = "remote" },
  { name = "NO_PROXY", source = "remote" },
  { name = "SSL_CERT_FILE", source = "remote" },
]
```

In either configuration, use the proxy and CA variable names set where the server runs, such as
lowercase `https_proxy` or `ALL_PROXY`. Reload the MCP client and check that it discovers the
Wanderlog tools, then call `list_trips` to verify authenticated access.

Use `--read-only` on Codex Cloud with restricted egress. Reads use HTTPS and honor proxy settings.
`apply_edits` uses a direct ShareDB WebSocket and requires an environment where that connection
works. On a Linux host with that connectivity, omit `--read-only` to enable writes.
