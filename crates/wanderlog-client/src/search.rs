//! Place search shared by native and Wasm hosts. Hosts own authentication and HTTP.
//! Keep one cache per login and pass timestamps in milliseconds from the same clock.

use std::collections::VecDeque;

use anyhow::{Result, ensure};
use serde::Serialize;
use serde_json::{Value, json};

use crate::render::{Options, quote};

/// Latitude, longitude and radius in metres.
pub type Near = (f64, f64, f64);

/// Validate the entire request before doing any I/O. Keep case, order and repeats.
pub fn queries(raw: &[String]) -> Result<Vec<String>> {
    ensure!((1..=5).contains(&raw.len()), "provide 1 to 5 queries");
    raw.iter()
        .map(|q| {
            let q = q.trim();
            ensure!(!q.is_empty(), "query must not be empty");
            ensure!(q.chars().count() <= 300, "query exceeds 300 characters");
            Ok(q.to_owned())
        })
        .collect()
}

/// Upstream request order. Do not depend on the cache for deduplication within a batch.
pub fn unique_queries(queries: &[String]) -> Vec<String> {
    let mut unique = Vec::new();
    for query in queries {
        if !unique.contains(query) {
            unique.push(query.clone());
        }
    }
    unique
}

/// Convert a trip's resources.geo into an autocomplete bias. Bounds are west/south/east/north.
pub fn bias(geo: &Value) -> Option<Near> {
    let lat = geo["latitude"].as_f64()?;
    let lng = geo["longitude"].as_f64()?;
    let radius = match geo["bounds"].as_array().map(Vec::as_slice) {
        Some([w, s, e, n]) if [w, s, e, n].iter().all(|v| v.is_number()) => {
            let dy = n.as_f64()? - s.as_f64()?;
            let dx = (e.as_f64()? - w.as_f64()?) * lat.to_radians().cos();
            (55_500.0 * dx.hypot(dy)).clamp(5_000.0, 300_000.0)
        }
        _ => 50_000.0,
    };
    Some((lat, lng, radius))
}

/// Random RFC 4122 v4 UUID (the autocomplete session token format the web client uses).
pub(crate) fn uuid_v4() -> String {
    let mut b: [u8; 16] = rand::random();
    b[6] = (b[6] & 0x0f) | 0x40;
    b[8] = (b[8] & 0x3f) | 0x80;
    let hex: String = b.iter().map(|x| format!("{x:02x}")).collect();
    format!(
        "{}-{}-{}-{}-{}",
        &hex[0..8],
        &hex[8..12],
        &hex[12..16],
        &hex[16..20],
        &hex[20..32]
    )
}

/// Bound upstream pressure while allowing a pair of independent queries to overlap.
pub const ROUND_SIZE: usize = 2;

// The web client refreshes the Places autocomplete token after 175 seconds.
// This UUID is unrelated to the account's login cookie.
const TOKEN_TTL_MS: u64 = 175_000;

/// One miss. The index identifies the answer slot regardless of completion order.
/// Requests contain a session token and are intended only for the HTTP transport.
#[derive(Serialize)]
pub struct Lookup {
    /// Position in the list of distinct, trimmed inputs.
    pub index: usize,
    /// Exact text for the cache key.
    pub query: String,
    /// JSON for the upstream request parameter, before URL encoding.
    pub request: String,
}

/// Ordered work for a single batch. No account state or cache lock survives a round.
pub struct SearchPlan {
    queries: Vec<String>,
    near: Option<Near>,
    // One slot per visited query. An empty slot is a request still in flight.
    answers: Vec<Option<String>>,
}

impl SearchPlan {
    /// Plan validated, trimmed [`queries`]. Delay cache reads and tokens until dispatch.
    pub fn new(queries: &[String], near: Option<Near>) -> Self {
        Self {
            queries: unique_queries(queries),
            near,
            answers: Vec::new(),
        }
    }

    /// Read current hits and prepare at most one pair of misses. An empty round
    /// means the batch is complete. Never start another round after a failure.
    pub fn next_round(&mut self, cache: &mut SearchCache, now_ms: u64) -> Result<Vec<Lookup>> {
        ensure!(
            self.answers.iter().all(Option::is_some),
            "unfinished search round"
        );
        let mut round = Vec::with_capacity(ROUND_SIZE);
        while round.len() < ROUND_SIZE && self.answers.len() < self.queries.len() {
            let index = self.answers.len();
            let query = &self.queries[index];
            let hit = cache.get(query, self.near, now_ms);
            if hit.is_none() {
                round.push(Lookup {
                    index,
                    query: query.clone(),
                    request: request(query, self.near, cache.token(now_ms)),
                });
            }
            self.answers.push(hit);
        }
        Ok(round)
    }

    /// Record one redacted success, even if its peer failed. Pass no cache when
    /// the host detected a secret in the query.
    pub fn record(
        &mut self,
        index: usize,
        answer: String,
        cache: Option<&mut SearchCache>,
        now_ms: u64,
    ) -> Result<()> {
        ensure!(
            matches!(self.answers.get(index), Some(None)),
            "unexpected search result"
        );
        if let Some(cache) = cache {
            cache.put(&self.queries[index], self.near, answer.clone(), now_ms);
        }
        self.answers[index] = Some(answer);
        Ok(())
    }

    /// Return complete answers in the order expected by [`render_batch`].
    pub fn into_answers(self) -> Result<Vec<String>> {
        ensure!(
            self.answers.len() == self.queries.len(),
            "unstarted search round"
        );
        self.answers
            .into_iter()
            .collect::<Option<_>>()
            .ok_or_else(|| anyhow::anyhow!("incomplete search results"))
    }
}

/// Build the same request on both hosts. The API requires a location even for global search.
pub fn request(input: &str, near: Option<Near>, token: &str) -> String {
    let (latitude, longitude, radius) = near.unwrap_or((0.0, 0.0, 50_000.0));
    json!({
        "input":input, "sessiontoken":token, "language":"en",
        "location":{"longitude":longitude,"latitude":latitude}, "radius":radius,
    })
    .to_string()
}

/// Render only actionable place IDs, never the free-text suggestions mixed in by autocomplete.
pub fn render_hits(results: &[Value]) -> String {
    let opts = Options::default();
    let lines = results
        .iter()
        .filter_map(|hit| {
            let id = hit["place_id"].as_str()?;
            if !(1..=300).contains(&id.len())
                || !id
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b"_-".contains(&b))
            {
                return None;
            }
            let fields = &hit["structured_formatting"];
            let line = match (
                fields["main_text"].as_str(),
                fields["secondary_text"].as_str(),
            ) {
                (Some(m), Some(s)) => format!("{} — {}", quote(m, opts), quote(s, opts)),
                (Some(m), None) => quote(m, opts),
                _ => quote(hit["description"].as_str().unwrap_or_default(), opts),
            };
            Some(format!("place_id {id} · {line}"))
        })
        .take(20);
    // Leave room for all five groups even when an upstream result has very long labels.
    let mut out = String::new();
    for line in lines {
        if out.len() + line.len() > 10_000 {
            out.push_str("\n… Narrow the query for more matches.");
            break;
        }
        if !out.is_empty() {
            out.push('\n');
        }
        out.push_str(&line);
    }
    if out.is_empty() {
        out.push_str("No places found; try a different name or add the city.");
    }
    out
}

/// Restore the original order, including repeats. Answers follow [`unique_queries`] order.
pub fn render_batch(queries: &[String], answers: &[String]) -> String {
    let unique = unique_queries(queries);
    queries
        .iter()
        .enumerate()
        .map(|(i, q)| {
            let answer = unique
                .iter()
                .position(|item| item == q)
                .and_then(|index| answers.get(index))
                .map_or("No result available.", String::as_str);
            format!("[{}] {}\n{answer}", i + 1, quote(q, Options::default()))
        })
        .collect::<Vec<_>>()
        .join("\n\n")
}

const TTL_MS: u64 = 5 * 60 * 1000;
const MAX_BYTES: usize = 64 * 1024;

// With at most 64 entries, an insertion-ordered queue keeps expiry and eviction simple.
// Reads do not extend freshness. Reject backwards clock jumps as well as expired entries.
struct Entries<K, V, const CAP: usize>(VecDeque<(u64, K, V)>);

impl<K, V, const CAP: usize> Default for Entries<K, V, CAP> {
    fn default() -> Self {
        Self(VecDeque::new())
    }
}

fn fresh(now: u64, then: u64) -> bool {
    now.checked_sub(then).is_some_and(|age| age < TTL_MS)
}

impl<K: PartialEq, V: Clone, const CAP: usize> Entries<K, V, CAP> {
    fn get(&self, key: &K, now: u64) -> Option<V> {
        self.0
            .iter()
            .find(|(at, k, _)| k == key && fresh(now, *at))
            .map(|(_, _, v)| v.clone())
    }
    fn put(&mut self, key: K, value: V, now: u64) {
        self.0.retain(|(at, k, _)| k != &key && fresh(now, *at));
        if self.0.len() >= CAP {
            self.0.pop_front();
        }
        self.0.push_back((now, key, value));
    }
}

/// Bounded, in-memory search data for one login. Never store credentials, trip keys,
/// access decisions, revisions or whole trip documents here.
#[derive(Default)]
pub struct SearchCache {
    autocomplete_token: Option<(u64, String)>,
    geo: Entries<u64, Near, 32>,
    hits: Entries<(String, Option<Near>), String, 64>,
    details: Entries<String, String, 32>,
}

impl std::fmt::Debug for SearchCache {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SearchCache").finish_non_exhaustive()
    }
}

impl SearchCache {
    fn token(&mut self, now_ms: u64) -> &str {
        let token = self
            .autocomplete_token
            .get_or_insert_with(|| (now_ms, uuid_v4()));
        if now_ms
            .checked_sub(token.0)
            .is_none_or(|age| age > TOKEN_TTL_MS)
        {
            *token = (now_ms, uuid_v4());
        }
        &token.1
    }

    /// Last known destination of a trip the caller is authorized to access.
    pub fn geo(&self, trip_id: u64, now_ms: u64) -> Option<Near> {
        self.geo.get(&trip_id, now_ms)
    }

    /// Seed the destination from a fresh trip response.
    pub fn remember_geo(&mut self, trip_id: u64, near: Near, now_ms: u64) {
        self.geo.put(trip_id, near, now_ms);
    }

    /// A search's delayed location fetch must not replace a concurrent get_trip refresh.
    pub fn fill_geo(&mut self, trip_id: u64, geo: &Value, now_ms: u64) -> Option<Near> {
        if let Some(current) = self.geo(trip_id, now_ms) {
            return Some(current);
        }
        let near = bias(geo)?;
        self.remember_geo(trip_id, near, now_ms);
        Some(near)
    }

    /// Find a previous successful search with the same text and location bias.
    pub fn get(&self, query: &str, near: Option<Near>, now_ms: u64) -> Option<String> {
        self.hits.get(&(query.to_owned(), near), now_ms)
    }

    /// Save successful, rendered autocomplete results only.
    pub fn put(&mut self, query: &str, near: Option<Near>, text: String, now_ms: u64) {
        if text.len() <= MAX_BYTES && query.chars().count() <= 300 {
            self.hits.put((query.to_owned(), near), text, now_ms);
        }
    }

    /// Optional cache for hosts without a native place store. Excludes trip metadata.
    pub fn place(&self, id: &str, now_ms: u64) -> Option<String> {
        self.details.get(&id.to_owned(), now_ms)
    }

    /// Only accept a named place returned for the requested ID.
    pub fn remember_place(&mut self, id: &str, place: &Value, now_ms: u64) {
        if id.len() > 300 || !crate::edit::valid_place(id, place) {
            return;
        }
        let data = place.to_string();
        if data.len() <= MAX_BYTES {
            self.details.put(id.to_owned(), data, now_ms);
        }
    }
}

#[cfg(test)]
#[path = "tests/search.rs"]
mod tests;
