//! Pure place lookup planning shared by the native and Wasm transports.

use std::collections::HashSet;

use anyhow::Result;
use serde::Serialize;
use serde_json::Value;

use super::{Edit, EditOp, check_batch};
use crate::trip::str_of;

/// Distinct inputs for resolving a batch of edits, in first-request order.
#[derive(Debug, Default, Serialize)]
pub struct PlaceNeeds {
    /// IDs supplied directly to add_place.
    pub ids: Vec<String>,
    /// Direct IDs for which at least one edit requests photos.
    pub photo_ids: Vec<String>,
    /// Trips containing source blocks. Resolve each block against its source revision.
    pub source_trip_ids: Vec<u64>,
}

/// Validate the edits and collect place lookups before doing any I/O.
pub fn place_needs(edits: &[Edit]) -> Result<PlaceNeeds> {
    check_batch(edits)?;
    let mut needs = PlaceNeeds::default();
    let mut ids = HashSet::new();
    let mut photos = HashSet::new();
    let mut trips = HashSet::new();
    for edit in edits.iter().filter(|e| e.op == EditOp::AddPlace) {
        if let Some(id) = edit.place_id.as_deref().map(str::trim) {
            if ids.insert(id) {
                needs.ids.push(id.to_owned());
            }
            if edit.include_photos == Some(true) && photos.insert(id) {
                needs.photo_ids.push(id.to_owned());
            }
        } else if let Some(source) = &edit.source
            && trips.insert(source.trip_id)
        {
            needs.source_trip_ids.push(source.trip_id);
        }
    }
    Ok(needs)
}

// Both URLSearchParams and the REST client use application/x-www-form-urlencoded.
// Spaces become '+', while escaped UTF-8 bytes consume three ASCII characters each.
fn parameter_bytes(id: &str) -> usize {
    "&placeIds%5B%5D=".len()
        + id.bytes()
            .map(|b| match b {
                b' ' | b'*' | b'-' | b'.' | b'_' => 1,
                b if b.is_ascii_alphanumeric() => 1,
                _ => 3,
            })
            .sum::<usize>()
}

/// Group distinct cache misses into sequential getMultiplePlaceDetails requests.
/// These are local limits: at most ten IDs and 2,000 encoded query bytes per batch.
/// A single ID exceeding the byte budget is returned in a batch of its own.
pub fn place_batches(ids: &[String], cached: impl Fn(&str) -> bool) -> Vec<Vec<String>> {
    const MAX_IDS: usize = 10;
    const MAX_BYTES: usize = 2_000;
    const FIXED_BYTES: usize = "language=en".len();
    let mut batches = Vec::new();
    let mut batch = Vec::new();
    let mut bytes = FIXED_BYTES;
    let mut seen = HashSet::new();
    for id in ids {
        if !seen.insert(id) || cached(id) {
            continue;
        }
        let size = parameter_bytes(id);
        if batch.len() == MAX_IDS || (!batch.is_empty() && bytes + size > MAX_BYTES) {
            batches.push(std::mem::take(&mut batch));
            bytes = FIXED_BYTES;
        }
        batch.push(id.clone());
        bytes += size;
    }
    if !batch.is_empty() {
        batches.push(batch);
    }
    batches
}

/// Saved trip blocks also use placeId. Reject conflicting IDs before copying a place verbatim.
pub(super) fn named_place_id(details: &Value) -> Option<&str> {
    let id = match (details.get("place_id"), details.get("placeId")) {
        (Some(id), Some(alias)) if id != alias => return None,
        (Some(id), _) | (_, Some(id)) => id.as_str()?,
        _ => return None,
    };
    let name = str_of(details, "name")?;
    (!id.trim().is_empty() && !name.trim().is_empty()).then_some(id)
}

/// Places API responses must use place_id and name the requested place.
pub fn valid_place(id: &str, details: &Value) -> bool {
    details.get("place_id").is_some() && named_place_id(details) == Some(id)
}

/// Accept only named entries whose place_id matches an ID in this request.
pub fn valid_place_id<'a>(batch: &[String], details: &'a Value) -> Option<&'a str> {
    let id = str_of(details, "place_id")?;
    (valid_place(id, details) && batch.iter().any(|wanted| wanted == id)).then_some(id)
}
