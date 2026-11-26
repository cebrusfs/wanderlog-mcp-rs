# Privacy

wanderlog-mcp runs locally as a stdio MCP server and CLI. This project operates no hosted
service and collects no telemetry or analytics.

**What leaves your machine.** When a tool runs, the server sends your Wanderlog session cookie
and the needed requests to Wanderlog, whose [privacy policy](https://wanderlog.com/privacy)
applies there. Tool results, including itinerary data and notes, go to your MCP client, which may
send them to its AI provider under that provider's policies.

**Credentials.** On macOS, `auth login` exchanges your email and password for a session cookie and
saves the cookie in Keychain. The email and password are discarded. The Claude Desktop extension
also offers its own secure cookie field. On Linux, the server consumes the injected
`WANDERLOG_COOKIE` at runtime and keeps no credential file. Other code running as the same user
may be able to read an environment variable carrying a raw cookie. See the
[Linux and Codex Cloud setup](docs/linux.md#provide-a-session). `auth clear` deletes the Keychain
entry. End the session on Wanderlog's side to invalidate the cookie itself.

**Local data.** Trip lists, place details, rate-limit state and retry guards are kept in memory
only and are discarded when the server exits; a new session also starts with empty trip and place
caches. The server writes no itinerary files. Trip keys and the cookie are removed from tool output and error messages; avoid enabling
request logging or pasting either into bug reports.
