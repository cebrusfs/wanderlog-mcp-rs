# Privacy

The `wanderlog-mcp` stdio server and CLI run locally and collect no telemetry or analytics.
The optional ChatGPT Site has a separate storage model described below.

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

**Local data.** The server keeps trip lists, place details, search queries and results, trip
locations, rate-limit state and retry guards in memory only. It sends a random session
identifier with autocomplete requests, reusing it for up to 175 seconds within a login.
It keeps this identifier in memory and discards all of this state on exit.
A new login starts with empty trip, place and search caches. The server writes no itinerary
files. Your shell may save CLI search terms in its history. Trip keys and the cookie are
removed from tool output and error messages. Avoid enabling request logging or pasting
either into bug reports.

**Optional ChatGPT Site.** The downloadable template contains no configured project, vault
key, login or itinerary. Each owner deploys it to a separate private Site. The Site receives your
session through its settings page. Its Worker verifies the session with Wanderlog and stores
the cookie and Wanderlog user ID encrypted in D1, using a separate Site secret. D1 also holds
the authenticated Site user ID, permissions and write guards. The Worker decrypts the session
to call Wanderlog. MCP responses can include trip data. Disconnecting removes the stored row.
To revoke the session itself, sign out at Wanderlog. Never put a cookie in chat or tool arguments.

The Site keeps search results, trip locations and place details in Worker memory for
up to five minutes. They are scoped to the Site user and a random identifier that
changes when the login or permissions change. The Worker reuses an autocomplete
session identifier for up to 175 seconds. D1 stores no search results or trip documents.
An active rate limit can outlast result cache eviction in the same Worker.
The diagnostic WebSocket probe is disabled by default. If an owner explicitly enables it,
the probe uses a one-time cookie to read or rename a disposable test trip outside the saved
write permissions. It does not save that cookie to D1.
