use super::*;

#[test]
fn validates_then_deduplicates_without_changing_meaning_or_order() {
    let q = queries(&[" 台北 ".into(), "A".into(), "台北".into(), "a".into()]).unwrap();
    assert_eq!(unique_queries(&q), ["台北", "A", "a"]);
    assert_eq!(
        render_batch(&q, &["1".into(), "2".into(), "3".into()]),
        "[1] «台北»\n1\n\n[2] «A»\n2\n\n[3] «台北»\n1\n\n[4] «a»\n3"
    );
    assert!(queries(&["旅".repeat(300); 1]).is_ok());
    assert!(queries(&vec!["A".into(); 5]).is_ok());
    for bad in [
        vec![],
        vec!["A".into(); 6],
        vec!["A".into(), "  ".into()],
        vec!["旅".repeat(301)],
    ] {
        assert!(queries(&bad).is_err());
    }
}

#[test]
fn render_keeps_only_place_ids_and_escapes_questions_and_hits() {
    let hits = render_hits(&[
        json!({"description":"text suggestion"}),
        json!({"place_id":"bad id\ninject"}),
        json!({"place_id":"abc_123-X","structured_formatting":{"main_text":"A»\nB","secondary_text":"«C"}}),
        json!({"place_id":"D","structured_formatting":{"main_text":"Name"}}),
        json!({"place_id":"E","description":"Description"}),
    ]);
    assert_eq!(
        hits,
        "place_id abc_123-X · «A› / B» — «‹C»\nplace_id D · «Name»\nplace_id E · «Description»"
    );
    assert!(render_batch(&["»\nA".into()], &[hits]).starts_with("[1] «› / A»\n"));
    assert!(render_hits(&[]).starts_with("No places"));
    let oversized = render_hits(&vec![
        json!({"place_id":"P","description":"旅".repeat(600)});
        20
    ]);
    assert!(oversized.len() < 11_000 && oversized.ends_with("more matches."));
    assert_eq!(
        render_hits(&vec![json!({"place_id":"Id"}); 21])
            .lines()
            .count(),
        20
    );
}

#[test]
fn bias_uses_bounds_or_falls_back_to_a_global_query() {
    assert_eq!(bias(&Value::Null), None);
    let mut geo = json!({"latitude":0,"longitude":10});
    for (bounds, expected) in [
        (json!(null), 50_000.),
        (json!([0, 0, 1, "?"]), 50_000.),
        (json!([0, 0, 0, 0]), 5_000.),
        (json!([0, 0, 1, 0]), 55_500.),
        (json!([0, 0, 1, 10]), 300_000.),
    ] {
        geo["bounds"] = bounds;
        assert_eq!(bias(&geo), Some((0., 10., expected)));
    }
    let q: Value = serde_json::from_str(&request("A", None, "token")).unwrap();
    assert_eq!(
        q,
        json!({"input":"A","sessiontoken":"token","location":{"latitude":0.0,"longitude":0.0},"radius":50000.0,"language":"en"})
    );
}

#[test]
fn location_and_text_must_match_and_reads_never_extend_ttl() {
    let mut c = SearchCache::default();
    let near = (10., 11., 5000.);
    c.remember_geo(1, near, 10);
    c.put("X", Some(near), "hit".into(), 10);
    c.remember_place("P", &json!({"place_id":"P","name":"Park"}), 10);
    let now = TTL_MS + 9;
    assert_eq!(c.geo(1, now), Some(near));
    assert_eq!(c.geo(2, now), None);
    assert_eq!(c.get("X", Some(near), now).as_deref(), Some("hit"));
    assert!(c.place("P", now).unwrap().contains("Park"));
    assert!(c.get("x", Some(near), now).is_none());
    assert!(c.get("X", None, now).is_none());
    assert!(c.get("X", Some((10., 11., 5001.)), now).is_none());
    for stale in [9, now + 1] {
        assert!(c.geo(1, stale).is_none());
        assert!(c.get("X", Some(near), stale).is_none());
        assert!(c.place("P", stale).is_none());
    }
    assert!(!format!("{c:?}").contains("Park"));
}

#[test]
fn bounded_cache_replaces_existing_keys_and_skips_oversized_or_invalid_places() {
    let mut c = SearchCache::default();
    for i in 0..65 {
        c.put(&i.to_string(), None, "result".into(), i);
        c.remember_geo(i, (0., 0., 0.), i);
    }
    assert!(c.get("0", None, 65).is_none());
    assert!(c.geo(32, 65).is_none());
    c.put("64", None, "new".into(), 65);
    assert!(c.get("1", None, 65).is_some());
    assert_eq!(c.get("64", None, 65).as_deref(), Some("new"));
    c.put("large", None, "a".repeat(MAX_BYTES + 1), 66);
    assert!(c.get("large", None, 66).is_none());
    for p in [
        json!({"place_id":"P","name":" "}),
        json!({"place_id":"Q","name":"Other"}),
        json!({"place_id":"P","name":"X".repeat(MAX_BYTES)}),
    ] {
        c.remember_place("P", &p, 0);
        assert!(c.place("P", 0).is_none());
    }
    c.put("test", None, "result".into(), TTL_MS + 66);
    assert_eq!(c.hits.0.len(), 1);
}

fn input_of(job: &Lookup) -> Value {
    serde_json::from_str(&job.request).unwrap()
}

#[test]
fn plan_schedules_only_misses_and_preserves_slots_for_duplicates_and_hits() {
    let queries = queries(&[" A ".into(), "B".into(), "C".into(), "B".into(), "D".into()]).unwrap();
    let mut cache = SearchCache::default();
    let near = Some((1., 2., 10000.));
    cache.put("C", near, "cached".into(), 0);
    let mut plan = SearchPlan::new(&queries, near);
    for expected in [vec![0, 1], vec![3], vec![]] {
        let round = plan.next_round(&mut cache, 500).unwrap();
        assert_eq!(round.iter().map(|j| j.index).collect::<Vec<_>>(), expected);
        for job in round.iter().rev() {
            let wire = input_of(job);
            assert_eq!(wire["input"], job.query);
            assert_eq!(wire["radius"], 10000.0);
            plan.record(job.index, job.query.to_lowercase(), None, 500)
                .unwrap();
        }
    }
    let answers = plan.into_answers().unwrap();
    assert_eq!(answers, ["a", "b", "cached", "d"]);
    assert!(render_batch(&queries, &answers).contains("[4] «B»\nb"));
    assert!(cache.get("A", near, 500).is_none());
    assert!(SearchPlan::new(&queries, None).into_answers().is_err());
}

#[test]
fn failed_round_keeps_successes_but_never_dispatches_more_work() {
    let mut cache = SearchCache::default();
    let mut plan = SearchPlan::new(&["A".into(), "B".into(), "C".into()], None);
    assert_eq!(plan.next_round(&mut cache, 0).unwrap().len(), 2);
    plan.record(1, "ok".into(), Some(&mut cache), 1).unwrap();
    assert!(plan.record(1, "again".into(), Some(&mut cache), 1).is_err());
    assert!(plan.record(2, "early".into(), None, 1).is_err());
    assert!(plan.next_round(&mut cache, 1).is_err());
    assert!(plan.into_answers().is_err());
    assert_eq!(cache.get("B", None, 1).as_deref(), Some("ok"));
}

#[test]
fn next_round_uses_new_hits_and_refreshes_only_expired_misses() {
    let mut cache = SearchCache::default();
    let mut plan = SearchPlan::new(&["A".into(), "B".into(), "C".into(), "D".into()], None);
    cache.put("D", None, "stale".into(), 0);
    let first = plan.next_round(&mut cache, TTL_MS - 1).unwrap();
    assert_eq!(first.len(), 2);
    cache.put("C", None, "peer".into(), TTL_MS);
    for job in first {
        plan.record(job.index, job.query, None, TTL_MS).unwrap();
    }
    let second = plan.next_round(&mut cache, TTL_MS).unwrap();
    assert_eq!(second.len(), 1);
    assert_eq!(second[0].query, "D");
    plan.record(3, "fresh".into(), None, TTL_MS).unwrap();
    assert_eq!(plan.into_answers().unwrap(), ["A", "B", "peer", "fresh"]);
}

#[test]
fn token_age_is_checked_when_each_round_is_dispatched() {
    let mut cache = SearchCache::default();
    cache.put("A", None, "hit".into(), 0);
    let mut hit = SearchPlan::new(&["A".into()], None);
    assert!(hit.next_round(&mut cache, 0).unwrap().is_empty());
    assert!(cache.autocomplete_token.is_none());
    let q = ["B".into(), "C".into(), "D".into(), "E".into(), "F".into()];
    let mut plan = SearchPlan::new(&q, None);
    let mut tokens = Vec::new();
    for (time, size) in [(100, 2), (100 + TOKEN_TTL_MS, 2), (101 + TOKEN_TTL_MS, 1)] {
        let round = plan.next_round(&mut cache, time).unwrap();
        assert_eq!(round.len(), size);
        for job in round {
            tokens.push(input_of(&job)["sessiontoken"].clone());
            plan.record(job.index, job.query, None, time).unwrap();
        }
    }
    assert_eq!(tokens[0].as_str().unwrap().len(), 36);
    assert!(tokens[..4].iter().all(|t| t == &tokens[0]));
    assert_ne!(tokens[4], tokens[0]);
    let at = |c: &mut SearchCache, t| {
        input_of(&SearchPlan::new(&q, None).next_round(c, t).unwrap()[0])["sessiontoken"].clone()
    };
    assert_ne!(at(&mut SearchCache::default(), 100), tokens[0]);
    assert_ne!(at(&mut cache, 10), tokens[4]);
    assert!(!format!("{cache:?}").contains(tokens[0].as_str().unwrap()));
}
