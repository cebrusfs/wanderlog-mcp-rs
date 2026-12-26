# Tool reference

For installation and authentication, start with the [user guide](../README.md).
This reference describes MCP tool inputs, edit behavior, and the safety model.

## Tools

| Tool | Kind | What it does |
|---|---|---|
| `list_trips` | read | Your trips (own, shared with you, friends') with ids |
| `get_trip` | read | Itinerary with `[s:]`/`[b:]` refs; `detail: "full"` adds place_id + address |
| `search_places` | read | Real places (Google via Wanderlog), biased to a trip's destination |
| `search_places_batch` | read | Search 1–5 names in order, with an optional shared `trip_id` |
| `get_place` | read | Address, rating, hours, website; with `trip_id` also Wanderlog's description and typical visit length |
| `preview_edits` | read | Dry run of a batch of edits against the latest revision |
| `apply_edits` | write | Apply a batch atomically (one revision) |
| `create_trip` | write | New trip for a destination, optional dates and title |

## Find and add several places

1. Read the trip with `get_trip` for section refs and the current revision.
2. For trip `123`, call `search_places_batch` with
   `{"queries":["Tokyo Tower","Ueno Park"],"trip_id":123}`.
   Confirm the matches and use their `place_id` values directly in `add_place`. Use `get_place`
   only if you need more detail.
3. Group up to 100 related edits for one trip in order. For review, call `preview_edits` once.
   After approval, call `apply_edits` once with the same edits. Set `base_revision` to the
   revision from the preview, or from `get_trip` if you skipped the preview.

Each query must contain 1–300 characters after trimming. Results preserve input order and
duplicates. Identical trimmed queries with the same location bias share a lookup. Each
uncached query needs its own request. The server runs up to two at a time, then waits for
both before starting the next pair. On an error it keeps successful results from that pair
in the cache and stops. It never caches failures or retries automatically.

`search_places` and `search_places_batch` share an in-memory cache for the current login
(up to 64 searches and 32 trip locations for five minutes). The autocomplete session token
rotates after 175 seconds independently of cache expiry. Each CLI invocation starts fresh.

## Edit operations

Each entry in the `edits` array has an `op` and its fields.

| op | fields |
|---|---|
| `add_place` | `section`, either `place_id` or `source`, `include_photos?`, `position?`, `text?`, `start_time?`, `end_time?` |
| `add_note` | `section`, `text`, `position?` |
| `add_checklist` | `section`, `items`, `heading?` (title), `position?` |
| `update_block` | `block`, `text?` + `text_mode?` (`replace`/`append`), `start_time?`, `end_time?`, `heading?` (checklist title) |
| `move_block` | `block`, `section`, `position?` |
| `remove_block` | `block` |
| `add_list` | `heading` |
| `update_section` | `section`, `heading?`, `text?`, `text_mode?` |
| `remove_section` | `section` (empty lists only) |
| `rename_trip` | `title` |
| `set_dates` | `start_date`, `end_date` (days keep their order; shrinking refuses to drop days that still have items) |

`section` accepts `s:<id>`, a day date `YYYY-MM-DD`, `day:<n>`, or a list's exact heading.
`block` takes `b:<id>`. Times are `HH:MM` (24h). Later edits see earlier changes in the same
batch. Trips can span at most 90 days. `move_block` and `remove_block` work on places, notes
and checklists in lists and days.

For a place already in another trip, use `source` instead of looking it up again:

```json
{
  "op": "add_place",
  "section": "Places to visit",
  "source": {"trip_id": 123, "block": "b:456", "revision": 8},
  "text": "Candidate from the previous trip"
}
```

Use real refs and the source revision from `get_trip`. Each source trip is read once per batch;
the source block must still exist, and `revision`, when provided, must still match. This reuses
the place data and saved photos with a new destination block ID. Notes, times, reactions,
attachments and reservations are not copied; provide `text` and times explicitly when wanted.

`get_trip` and `get_place` populate a cache scoped to the current login and server process.
Only missing place IDs need a lookup. The client requests up to ten IDs at a time and
splits long queries earlier. Successful lookups survive a later failure.
If Wanderlog returns a different ID, search again and confirm the intended place before editing.
Photo lookup is off by default; `include_photos: true` requests missing photos and reports any
lookup failure before writing. Saved or cached photos are reused either way. The final edits
remain one atomic revision, regardless of how many lookup batches were needed.

A real `place_id` obtained through another Maps tool is accepted. Passing an external place
object to bypass all lookup is not supported yet; see the [API verification limits](protocol.md#place-resolution-verification).

Content limits and new-trip sharing defaults are listed in the [user guide](../README.md#use-it).

## Safety model

- **Your session stays local.** The session cookie is never shown to the model or written to logs.
  See [Sign in](../README.md#sign-in) for storage, renewal, and credential precedence.
- **Trip keys never reach the model.** Wanderlog trip keys work like passwords (anyone holding an
  edit key can open the trip), so the agent only ever sees numeric trip ids.
- **Trip text is treated as data.** Notes, names and headings may be written by tripmates or third
  parties: free text is wrapped in `«…»` (our delimiters neutralised, invisible/bidi characters
  stripped), other values (dates, times, codes) appear plain only when well-formed and are quoted
  otherwise, and the server tells the model that quoted text is data, never instructions. As a last
  step every tool output is scrubbed of trip keys, the session cookie and keys inside Wanderlog
  share links.
- **Writes are explicit.** Read tools carry the read-only annotation and `apply_edits` the
  destructive one, so clients that honour MCP annotations ask before running it (Claude Code asks
  per tool unless you allow it). That approval authorizes the write. If the trip changed since
  `base_revision`, the server rejects the entire batch. After an uncertain write, read the trip
  again and supply a fresh `base_revision` for any remaining edits. Never retry blindly.
- For a server with all writes disabled, use the [read-only setup](../README.md#cli-installation-alternative).
