//! JavaScript bindings for search, place resolution and trip planning. The host supplies I/O.

use std::{
    cell::RefCell,
    collections::{BTreeMap, HashMap, VecDeque},
    time::{Duration, SystemTime},
};

use serde_json::{Value, json};
use wasm_bindgen::prelude::*;

use crate::{
    dates,
    edit::{self, Edit, EditOp, PlaceInfo, PlaceKey, PlanContext},
    rate::{Cooldown, RateLimited},
    render::{self, Options},
    search::{self, SearchCache},
};

fn document(args: &Value) -> Result<&Value, JsError> {
    args.get("doc")
        .filter(|doc| doc.is_object())
        .ok_or_else(|| JsError::new("missing trip document"))
}

/// Render a JSON payload containing a numeric `id` and a trip `doc`.
#[wasm_bindgen]
pub fn render_trip(payload: &str, full: bool) -> Result<String, JsError> {
    let args: Value = serde_json::from_str(payload)?;
    let id = args["id"].as_u64().ok_or_else(|| JsError::new("trip id"))?;
    let doc = document(&args)?;
    Ok(render::trip(
        doc,
        id,
        doc["overallVersion"].as_u64(),
        Options { full },
    ))
}

/// Return the same batch-search and guarded-edit instructions as the native MCP server.
#[wasm_bindgen]
pub fn batch_guidance() -> String {
    render::BATCH_GUIDANCE.to_owned()
}

/// Quote untrusted trip or place text using the default rendering limits.
#[wasm_bindgen]
pub fn quote_data(text: &str) -> String {
    render::quote(text, Options::default())
}

/// Check an inclusive YYYY-MM-DD range against the planner's trip length limit.
#[wasm_bindgen]
pub fn valid_dates(start: &str, end: &str) -> bool {
    match (dates::parse(start), dates::parse(end)) {
        (Ok(a), Ok(b)) => (0..edit::MAX_TRIP_DAYS).contains(&(b - a)),
        _ => false,
    }
}

/// Plan a JSON batch with `doc`, `user_id`, `edits` and optional prefetched
/// `places`, `photos` and `sources`. Return a JSON object with `op` and `summary`.
#[wasm_bindgen]
pub fn plan_edits(payload: &str) -> Result<String, JsError> {
    let mut args: Value = serde_json::from_str(payload)?;
    let batch = args
        .get_mut("edits")
        .ok_or_else(|| JsError::new("missing edits"))?;
    let edits: Vec<Edit> = serde_json::from_value(batch.take())?;
    edit::check_batch(&edits).map_err(|_| JsError::new("invalid batch"))?;
    let mut places = HashMap::new();
    for item in edits.iter().filter(|item| item.op == EditOp::AddPlace) {
        let key = item
            .place_key()
            .map_err(|_| JsError::new("invalid place"))?;
        let info = match &key {
            PlaceKey::Id(id) => {
                let p = &args["places"][id];
                if !edit::valid_place(id, p) {
                    return Err(JsError::new("missing place"));
                }
                let photos = args["photos"].get(id);
                PlaceInfo {
                    details: p.clone(),
                    image_keys: photos
                        .map(|v| serde_json::from_value(v.clone()))
                        .transpose()?
                        .unwrap_or_default(),
                    photos_loaded: photos.is_some(),
                }
            }
            PlaceKey::Source(src) => {
                edit::source_place(&args["sources"][src.trip_id.to_string()], src)
                    .map_err(|_| JsError::new("invalid source"))?
            }
        };
        places.insert(key, info);
    }
    let ctx = PlanContext {
        user_id: args["user_id"]
            .as_u64()
            .ok_or_else(|| JsError::new("user id"))?,
        places: &places,
    };
    let plan =
        edit::plan(document(&args)?, &edits, &ctx).map_err(|_| JsError::new("invalid edit"))?;
    Ok(json!({"op": plan.components, "summary": plan.summary}).to_string())
}

/// Return just the JSON0 components for a title change.
#[wasm_bindgen]
pub fn rename(before: &str, after: &str) -> Result<String, JsError> {
    let plan = plan_edits(
        &json!({"user_id":0, "doc":{"title":before},
        "edits":[{"op":"rename_trip","title":after}]})
        .to_string(),
    )?;
    Ok(serde_json::from_str::<Value>(&plan)?["op"].to_string())
}

// Keep one small result cache per recent login. Active 429s live independently
// until expiry. Normal requests never allocate entries in the cooldown table.
thread_local! {
    static CACHES: RefCell<VecDeque<(String, SearchCache)>> = const { RefCell::new(VecDeque::new()) };
    static COOLDOWNS: RefCell<BTreeMap<String, Cooldown<Duration>>> = const { RefCell::new(BTreeMap::new()) };
}

fn with_cache<T>(scope: &str, f: impl FnOnce(&mut SearchCache) -> T) -> T {
    CACHES.with_borrow_mut(|caches| {
        let mut entry = caches
            .iter()
            .position(|(id, _)| id == scope)
            .and_then(|pos| caches.remove(pos))
            .unwrap_or_else(|| (scope.to_owned(), SearchCache::default()));
        let result = f(&mut entry.1);
        caches.push_front(entry);
        caches.truncate(4);
        result
    })
}

/// Read the remaining delay in seconds or record a 429 with its Retry-After header.
#[wasm_bindgen]
pub fn places_cooldown(scope: &str, now: f64, retry_after: Option<String>) -> f64 {
    let tick = Duration::from_millis(now as u64);
    COOLDOWNS.with_borrow_mut(|limits| {
        if let Some(value) = retry_after {
            let limit = RateLimited::from_header(Some(&value), SystemTime::UNIX_EPOCH + tick);
            limits
                .entry(scope.to_owned())
                .or_default()
                .record(tick, limit);
        }
        limits.retain(|_, state| state.remaining(tick).is_some());
        limits
            .get_mut(scope)
            .and_then(|state| state.remaining(tick))
            .map_or(0., |active| active.retry_in_seconds as f64)
    })
}

/// Validate and trim all queries before the worker performs any I/O.
#[wasm_bindgen]
pub fn search_inputs(raw: &str) -> Result<String, JsError> {
    let raw: Vec<String> = serde_json::from_str(raw)?;
    let queries = search::queries(&raw).map_err(|_| JsError::new("invalid queries"))?;
    Ok(serde_json::to_string(&queries)?)
}

/// One call owns its plan, never a reference to the login cache across a fetch.
#[wasm_bindgen]
pub struct WorkerSearch {
    scope: String,
    queries: Vec<String>,
    plan: search::SearchPlan,
}

/// Prepare a per-call search for one login scope with optional location bias.
#[wasm_bindgen]
pub fn search_plan(scope: String, inputs: &str, near: &str) -> Result<WorkerSearch, JsError> {
    let queries: Vec<String> = serde_json::from_str(inputs)?;
    let queries = search::queries(&queries).map_err(|_| JsError::new("invalid queries"))?;
    let plan = search::SearchPlan::new(&queries, serde_json::from_str(near)?);
    Ok(WorkerSearch {
        scope,
        queries,
        plan,
    })
}

#[wasm_bindgen]
impl WorkerSearch {
    /// Return the next requests after checking the current cache and token age.
    pub fn next_round(&mut self, now: f64) -> Result<String, JsError> {
        let round = with_cache(&self.scope, |cache| self.plan.next_round(cache, now as u64))
            .map_err(|_| JsError::new("unfinished round"))?;
        Ok(serde_json::to_string(&round)?)
    }

    /// Record a successful redacted result by index, in any completion order.
    pub fn record(
        &mut self,
        index: usize,
        text: String,
        cacheable: bool,
        now: f64,
    ) -> Result<(), JsError> {
        with_cache(&self.scope, |cache| {
            self.plan
                .record(index, text, cacheable.then_some(cache), now as u64)
        })
        .map_err(|_| JsError::new("invalid search result"))
    }

    /// Consume this plan and return ordered results, including repeated inputs.
    pub fn finish(self, batch: bool) -> Result<String, JsError> {
        let answers = self
            .plan
            .into_answers()
            .map_err(|_| JsError::new("incomplete search"))?;
        if batch {
            Ok(search::render_batch(&self.queries, &answers))
        } else {
            answers
                .into_iter()
                .next()
                .ok_or_else(|| JsError::new("missing answer"))
        }
    }
}

/// Render actionable results from an autocomplete response.
#[wasm_bindgen]
pub fn search_hits(raw: &str) -> Result<String, JsError> {
    let hits: Vec<Value> = serde_json::from_str(raw)?;
    Ok(search::render_hits(&hits))
}

/// Return a cached destination bias for an accessible trip, if available.
#[wasm_bindgen]
pub fn cached_geo(scope: &str, trip: f64, now: f64) -> Option<String> {
    with_cache(scope, |c| c.geo(trip as u64, now as u64)).map(|near| json!(near).to_string())
}

/// Refresh a trip location on explicit reads or fill a missing location on search.
#[wasm_bindgen]
pub fn seed_geo(
    scope: &str,
    trip: f64,
    now: f64,
    raw: &str,
    refresh: bool,
) -> Result<String, JsError> {
    let geo = serde_json::from_str(raw)?;
    let near = with_cache(scope, |cache| {
        if !refresh {
            return cache.fill_geo(trip as u64, &geo, now as u64);
        }
        let near = search::bias(&geo)?;
        cache.remember_geo(trip as u64, near, now as u64);
        Some(near)
    });
    Ok(json!(near).to_string())
}

/// Read a previously validated place in the given login scope.
#[wasm_bindgen]
pub fn cached_place(scope: &str, id: &str, now: f64) -> Option<String> {
    with_cache(scope, |c| c.place(id, now as u64))
}

/// Validate a returned place against the requested ID and cache it only when permitted.
#[wasm_bindgen]
pub fn accept_place(
    scope: &str,
    id: &str,
    now: f64,
    raw: &str,
    cacheable: bool,
) -> Result<bool, JsError> {
    let data = serde_json::from_str(raw)?;
    if !edit::valid_place(id, &data) {
        return Ok(false);
    }
    if cacheable {
        with_cache(scope, |c| c.remember_place(id, &data, now as u64));
    }
    Ok(true)
}

/// The worker only fetches the source trips, batches and photos specified here.
/// Snapshot cached entries before HTTP so later insertions cannot evict required data.
#[wasm_bindgen]
pub fn place_plan(scope: &str, raw: &str, now: f64) -> Result<String, JsError> {
    let edits: Vec<Edit> = serde_json::from_str(raw)?;
    let needs = edit::place_needs(&edits).map_err(|_| JsError::new("invalid edits"))?;
    let mut places = HashMap::<&str, Value>::new();
    with_cache(scope, |cache| {
        for id in &needs.ids {
            if let Some(data) = cache.place(id, now as u64) {
                places.insert(id, serde_json::from_str(&data)?);
            }
        }
        Ok::<_, serde_json::Error>(())
    })?;
    let batches = edit::place_batches(&needs.ids, |id| places.contains_key(id));
    Ok(json!({"needs":needs,"places":places,"batches":batches}).to_string())
}

/// Keep valid successes from partial upstream responses. The caller checks completeness.
#[wasm_bindgen]
pub fn place_results(ids: &str, raw: &str) -> Result<String, JsError> {
    let ids: Vec<String> = serde_json::from_str(ids)?;
    let mut rows: Vec<Value> = serde_json::from_str(raw)?;
    rows.retain(|p| edit::valid_place_id(&ids, p).is_some());
    Ok(serde_json::to_string(&rows)?)
}
