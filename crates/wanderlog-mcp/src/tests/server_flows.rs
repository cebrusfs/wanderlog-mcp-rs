use super::*;
use crate::test_support::{accept_request, fixture, login_server, response, websocket_server};
use tokio::io::AsyncWriteExt;
use tokio::net::{TcpListener, TcpStream};
use tokio::time::timeout;
fn ok(body: Value) -> String {
    response("200 OK", "", &body.to_string())
}
fn listing() -> Value {
    json!({"success":true,"ownTripPlans":[{"id":1,"key":"mock-trip-key","keyType":"edit","title":"Test trip","startDate":"2026-11-10","endDate":"2026-11-11","editedAt":"2026"}],"friendsTripPlans":[{"id":2,"key":"mock-view-key","title":"View"}]})
}
fn mock_server(base: String, ws: String, readonly: bool) -> WanderlogServer {
    WanderlogServer::with_transports(
        || Ok("synthetic-session".into()),
        readonly,
        TransportOptions {
            rest_base: base,
            websocket_base: ws,
            timeout: Duration::from_secs(1),
        },
    )
}
fn text(result: &CallToolResult) -> String {
    serde_json::to_string(&result.content).unwrap()
}
#[tokio::test]
async fn read_tools_execute_http_requests_cache_places_and_render_all_metadata() {
    let mut doc = fixture::doc();
    doc["overallVersion"] = json!(12);
    let payload = json!({"success":true,"tripPlan":doc,"resources":{"geo":{"latitude":35.0,"longitude":139.0,"bounds":[138.0,34.0,140.0,36.0]}}});
    let detail = json!({"place_id":"PX","name":"Test place","formatted_address":"Road","rating":4.5,"user_ratings_total":10,"types":["museum"],"business_status":"OPERATIONAL","opening_hours":{"weekday_text":["Monday: open",null]},"website":"https://example.test","international_phone_number":"000","url":"https://maps.example.test"});
    let(base,requests)=login_server(vec![ok(listing()),ok(payload),ok(json!({"success":true,"data":[{"place_id":"PX","structured_formatting":{"main_text":"Museum","secondary_text":"Tokyo"}},{"place_id":"PY","structured_formatting":{"main_text":"Main"}},{"place_id":"PZ","description":"Description"}]})),ok(json!({"success":true,"data":detail})),ok(json!({"success":true,"data":[{"generatedDescription":"Visit","minMinutesSpent":30,"maxMinutesSpent":60,"categories":["museum",null]}]})),ok(json!({"success":true,"data":[]})),ok(json!({"success":true,"user":{"id":7}})),ok(json!({"success":true,"ownTripPlans":[]}))]).await;
    let server = mock_server(base, "ws://127.0.0.1:1/".into(), true);
    assert!(text(&server.list_trips().await.unwrap()).contains("view-only"));
    assert!(
        text(
            &server
                .get_trip(Parameters(TripArgs {
                    trip_id: 1,
                    detail: Some(Detail::Full)
                }))
                .await
                .unwrap()
        )
        .contains("revision 12")
    );
    let result = server
        .search_places(Parameters(SearchArgs {
            query: " Museum ".into(),
            trip_id: Some(1),
        }))
        .await
        .unwrap();
    assert!(text(&result).contains("Tokyo"));
    let result = server
        .get_place(Parameters(PlaceArgs {
            place_id: "PX".into(),
            trip_id: Some(1),
        }))
        .await
        .unwrap();
    for expected in [
        "Road",
        "rating 4.5",
        "Monday",
        "website",
        "Visit",
        "30–60",
        "museum",
    ] {
        assert!(text(&result).contains(expected));
    }
    assert!(
        server
            .get_place_impl(PlaceArgs {
                place_id: "PX".into(),
                trip_id: None
            })
            .await
            .unwrap()
            .contains("Test place")
    );
    assert!(
        server
            .search_places_impl(SearchArgs {
                query: "x".into(),
                trip_id: None
            })
            .await
            .unwrap()
            .contains("No places")
    );
    assert_eq!(server.session().await.unwrap().user_id().await.unwrap(), 7);
    assert_eq!(server.session().await.unwrap().user_id().await.unwrap(), 7);
    assert!(server.list_trips_impl().await.unwrap().contains("No trips"));
    let requests = requests.await.unwrap();
    assert_eq!(requests.len(), 8);
}

async fn search_mock() -> (WanderlogServer, TcpListener) {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    (mock_server(base, String::new(), true), listener)
}

async fn send(mut stream: TcpStream, body: String) {
    stream.write_all(body.as_bytes()).await.unwrap();
}

// Hold every socket until the whole round arrives. Return them in query order regardless
// of TCP accept order so tests can deliberately complete them in reverse.
async fn round<const N: usize>(
    listener: &TcpListener,
    names: [&str; N],
    latitude: f64,
) -> [TcpStream; N] {
    let mut streams = HashMap::new();
    for _ in 0..N {
        let (stream, request) = accept_request(listener).await;
        let path = request.split_whitespace().nth(1).unwrap();
        let url = reqwest::Url::parse(&format!("http://localhost{path}")).unwrap();
        assert_eq!(url.path(), "/api/placesAPI/autocomplete/v2");
        let (_, raw) = url.query_pairs().find(|(k, _)| k == "request").unwrap();
        let args: Value = serde_json::from_str(&raw).unwrap();
        assert_eq!(args["location"]["latitude"], latitude);
        let name = args["input"].as_str().unwrap().to_owned();
        assert!(streams.insert(name, stream).is_none());
    }
    names.map(|q| streams.remove(q).unwrap())
}

#[tokio::test]
async fn batch_search_runs_in_pairs_shares_geo_and_preserves_order() {
    let (server, listener) = search_mock().await;
    seed(&server).await;
    let client = async {
        let result = server
            .search_places_batch(Parameters(SearchBatchArgs {
                queries: [" Park ", "Museum", "Cafe", "Tower", "Park"]
                    .map(String::from)
                    .to_vec(),
                trip_id: Some(1),
            }))
            .await
            .unwrap();
        let out = text(&result);
        assert!(!out.contains("mock-trip-key"));
        assert!(out.contains("<session> <trip-key> / ›Park"));
        let ids: Vec<_> = out
            .split("place_id ")
            .skip(1)
            .map(|s| s.split_whitespace().next().unwrap())
            .collect();
        assert_eq!(ids, ["PX", "PY", "PC", "PT", "PX"]);

        // An unbiased search cannot use a result for the same name near this trip.
        let other = server
            .search_places_impl(SearchArgs {
                query: "Park".into(),
                trip_id: None,
            })
            .await
            .unwrap();
        assert!(other.contains("PZ"));
    };
    let upstream = async {
        let geo = json!({"latitude":35.0,"longitude":139.0});
        let (trip, request) = accept_request(&listener).await;
        assert!(request.starts_with("GET /api/tripPlans/mock-trip-key?"));
        send(trip, ok(json!({"success":true,"resources":{"geo":geo}}))).await;
        let [park, museum] = round(&listener, ["Park", "Museum"], 35.0).await;
        send(
            museum,
            ok(json!({"success":true,"data":[{"place_id":"PY"}]})),
        )
        .await;

        // The second round must wait for Park. A concurrent get_trip must still complete,
        // and a single search for Park must reuse the in-flight result.
        let overlap = server.search_places_impl(SearchArgs {
            query: "Park".into(),
            trip_id: Some(1),
        });
        let finish = async {
            let read = server.get_trip_impl(TripArgs {
                trip_id: 1,
                detail: None,
            });
            let reply = async {
                let (trip, request) = accept_request(&listener).await;
                assert!(request.starts_with("GET /api/tripPlans/mock-trip-key?"));
                send(
                    trip,
                    ok(json!({"success":true,"tripPlan":fixture::doc(),"resources":{"geo":geo}})),
                )
                .await;
            };
            let (read, ()) = tokio::join!(read, reply);
            read.unwrap();
            assert!(
                timeout(Duration::from_millis(30), listener.accept())
                    .await
                    .is_err()
            );
            send(park, ok(json!({"success":true,"data":[{"place_id":"PX","description":"synthetic-session mock-trip-key\n»Park"}]}))).await;
            let [cafe, tower] = round(&listener, ["Cafe", "Tower"], 35.0).await;
            send(
                tower,
                ok(json!({"success":true,"data":[{"place_id":"PT"}]})),
            )
            .await;
            send(cafe, ok(json!({"success":true,"data":[{"place_id":"PC"}]}))).await;
        };
        let (hit, ()) = tokio::join!(overlap, finish);
        let found = hit.unwrap();
        assert!(found.contains("PX"));
        assert!(!found.contains("mock-trip-key"));
        assert!(!found.contains("synthetic-session"));
        let [global] = round(&listener, ["Park"], 0.0).await;
        send(
            global,
            ok(json!({"success":true,"data":[{"place_id":"PZ"}]})),
        )
        .await;
    };
    timeout(Duration::from_secs(5), async {
        tokio::join!(client, upstream)
    })
    .await
    .unwrap();
}

#[tokio::test]
async fn batch_search_validates_all_queries_before_loading_credentials() {
    let server = WanderlogServer::new(|| panic!("invalid batch must not load credentials"), true);
    for queries in [
        vec![],
        vec!["Park".into(), " ".into()],
        vec!["X".repeat(301)],
        vec!["Park".into(); 6],
    ] {
        let result = server
            .search_places_batch(Parameters(SearchBatchArgs {
                queries,
                trip_id: Some(1),
            }))
            .await
            .unwrap();
        assert_eq!(result.is_error, Some(true));
    }
}

#[tokio::test]
async fn failed_round_preserves_successes_and_stops_before_the_next_round() {
    for rate_limited in [true, false] {
        let (server, listener) = search_mock().await;
        let batch = server.search_places_batch(Parameters(SearchBatchArgs {
            queries: vec!["Museum".into(), "Park".into(), "Cafe".into()],
            trip_id: None,
        }));
        let upstream = async {
            let [museum, park] = round(&listener, ["Museum", "Park"], 0.0).await;
            let failure = if rate_limited {
                response("429 Too Many Requests", "Retry-After: 72\r\n", "")
            } else {
                response(
                    "503 Service Unavailable",
                    "",
                    r#"{"success":false,"error":"synthetic-session"}"#,
                )
            };
            send(museum, failure).await;
            send(park, ok(json!({"success":true,"data":[{"place_id":"PX"}]}))).await;
        };
        let (result, ()) = timeout(Duration::from_secs(5), async {
            tokio::join!(batch, upstream)
        })
        .await
        .unwrap();
        let result = result.unwrap();
        assert_eq!(result.is_error, Some(true));
        assert!(!text(&result).contains("synthetic-session"));
        if rate_limited {
            let status = result.structured_content.unwrap();
            assert_eq!(status["code"], "RATE_LIMITED");
            assert_eq!(status["retry_in_seconds"], 72);
            let error = server.list_trips_impl().await.unwrap_err();
            assert_eq!(
                error
                    .downcast_ref::<RateLimited>()
                    .unwrap()
                    .retry_after_seconds,
                Some(72)
            );
        }
        // Without any listener, even a single unexpected request would fail.
        drop(listener);
        let hit = server
            .search_places_impl(SearchArgs {
                query: "Park".into(),
                trip_id: None,
            })
            .await
            .unwrap();
        assert!(hit.contains("PX"));
    }
}

#[tokio::test]
async fn batch_reports_the_longer_of_two_concurrent_rate_limits() {
    let (server, listener) = search_mock().await;
    let batch = server.search_places_batch(Parameters(SearchBatchArgs {
        queries: vec!["Park".into(), "Museum".into()],
        trip_id: None,
    }));
    let upstream = async {
        let [park, museum] = round(&listener, ["Park", "Museum"], 0.0).await;
        send(
            museum,
            response("429 Too Many Requests", "Retry-After: 90\r\n", ""),
        )
        .await;
        send(
            park,
            response("429 Too Many Requests", "Retry-After: 5\r\n", ""),
        )
        .await;
    };
    let (result, ()) = timeout(Duration::from_secs(5), async {
        tokio::join!(batch, upstream)
    })
    .await
    .unwrap();
    assert_eq!(
        result.unwrap().structured_content.unwrap()["retry_in_seconds"],
        90
    );
    let error = server.list_trips_impl().await.unwrap_err();
    assert_eq!(
        error
            .downcast_ref::<RateLimited>()
            .unwrap()
            .retry_after_seconds,
        Some(90)
    );
}

#[tokio::test]
async fn batch_search_does_not_reuse_results_after_a_cookie_change() {
    let (base, requests) = login_server(vec![
        ok(json!({"success":true,"data":[{"place_id":"FIRST"}]})),
        ok(json!({"success":true,"data":[{"place_id":"SECOND"}]})),
    ])
    .await;
    let cookie = Arc::new(std::sync::Mutex::new("old-cookie".to_owned()));
    let shared = cookie.clone();
    let server = WanderlogServer::with_transports(
        move || Ok(shared.lock().unwrap().clone()),
        true,
        TransportOptions {
            rest_base: base,
            ..Default::default()
        },
    );
    for (login, place) in [("old-cookie", "FIRST"), ("new-cookie", "SECOND")] {
        *cookie.lock().unwrap() = login.into();
        let out = server
            .search_places_batch_impl(SearchBatchArgs {
                queries: vec!["park".into()],
                trip_id: None,
            })
            .await
            .unwrap();
        assert!(out.contains(place));
    }
    assert_eq!(requests.await.unwrap().len(), 2);
}

#[tokio::test]
async fn missing_fields_auth_and_validation_fail_without_writes() {
    let (base, requests) = login_server(vec![
        ok(json!({"success":true,"user":null})),
        ok(json!({"success":true,"user":{}})),
        ok(listing()),
        ok(json!({"success":true})),
        ok(listing()),
    ])
    .await;
    let server = mock_server(base, "ws://127.0.0.1:1/".into(), false);
    assert!(
        server
            .session()
            .await
            .unwrap()
            .user_id()
            .await
            .unwrap_err()
            .to_string()
            .contains("not logged in")
    );
    assert!(
        server
            .session()
            .await
            .unwrap()
            .user_id()
            .await
            .unwrap_err()
            .to_string()
            .contains("without id")
    );
    assert!(
        server
            .get_trip_impl(TripArgs {
                trip_id: 1,
                detail: None
            })
            .await
            .unwrap_err()
            .to_string()
            .contains("tripPlan")
    );
    let session = server.session().await.unwrap();
    assert!(session.editable_trip(2).await.is_err());
    session
        .search
        .lock()
        .await
        .remember_geo(999, (1.0, 2.0, 5000.0), session.now_ms());
    let error = server
        .search_places_impl(SearchArgs {
            query: "Park".into(),
            trip_id: Some(999),
        })
        .await
        .unwrap_err();
    assert!(error.to_string().contains("unknown trip id 999"));
    assert!(
        server
            .search_places_impl(SearchArgs {
                query: " ".into(),
                trip_id: None
            })
            .await
            .is_err()
    );
    assert!(
        server
            .get_place_impl(PlaceArgs {
                place_id: " ".into(),
                trip_id: None
            })
            .await
            .is_err()
    );
    requests.await.unwrap();
    let ro = WanderlogServer::new(|| panic!("read-only write must not load credentials"), true);
    let args = EditsArgs {
        trip_id: 1,
        edits: vec![],
        base_revision: None,
    };
    assert!(
        ro.apply_edits(Parameters(args))
            .await
            .unwrap()
            .is_error
            .unwrap()
    );
    assert!(
        ro.create_trip(Parameters(CreateTripArgs {
            destination: "X".into(),
            title: None,
            start_date: None,
            end_date: None
        }))
        .await
        .unwrap()
        .is_error
        .unwrap()
    );
}
async fn seed(server: &WanderlogServer) {
    let session = server.session().await.unwrap();
    session.user_id.set(7).unwrap();
    let t = TripSummary {
        id: 1,
        key: "mock-trip-key".into(),
        editable: true,
        title: "Test trip".into(),
        start_date: None,
        end_date: None,
        place_count: 0,
        edited_at: None,
        relation: "own",
    };
    session.trips.lock().await.insert(1, t);
}
fn edits(title: &str, revision: Option<u64>) -> EditsArgs {
    EditsArgs {
        trip_id: 1,
        edits: vec![serde_json::from_value(json!({"op":"rename_trip","title":title})).unwrap()],
        base_revision: revision,
    }
}
#[tokio::test]
async fn preview_atomic_apply_revision_conflict_noop_and_duplicate_guard() {
    let (ws, frames) = websocket_server(
        fixture::doc(),
        vec![
            (false, None),
            (false, None),
            (false, Some(json!({"a":"op","v":12}))),
            (false, None),
        ],
    )
    .await;
    let server = mock_server("http://127.0.0.1:1".into(), ws, false);
    seed(&server).await;
    let preview = server
        .preview_edits(Parameters(edits("New", None)))
        .await
        .unwrap();
    assert!(text(&preview).contains("nothing written"));
    let conflict = server
        .apply_edits(Parameters(edits("New", Some(11))))
        .await
        .unwrap();
    assert_eq!(
        conflict.structured_content.unwrap()["code"],
        "REVISION_CONFLICT"
    );
    let applied = server
        .apply_edits(Parameters(edits("New", Some(12))))
        .await
        .unwrap();
    assert!(text(&applied).contains("revision 13"));
    let duplicate = server
        .apply_edits(Parameters(edits("New", None)))
        .await
        .unwrap();
    assert!(text(&duplicate).contains("identical batch"));
    assert!(
        server
            .edits_impl(edits("Test trip", Some(12)), true)
            .await
            .unwrap()
            .contains("Nothing to change")
    );
    let ops = frames.await.unwrap();
    assert_eq!(ops.len(), 1);
    assert_eq!(ops[0]["op"].as_array().unwrap().len(), 1);
    assert_eq!(ops[0]["v"], 12);
}
#[tokio::test]
async fn unknown_write_blocks_new_batches_and_explicit_rejection_does_not() {
    let (ws, frames) = websocket_server(
        fixture::doc(),
        vec![
            (false, None),
            (false, Some(json!({"a":"op","error":"rejected"}))),
        ],
    )
    .await;
    let server = mock_server("http://127.0.0.1:1".into(), ws, false);
    seed(&server).await;
    let unknown = server
        .apply_edits(Parameters(edits("New", Some(12))))
        .await
        .unwrap();
    assert_eq!(
        unknown.structured_content.unwrap()["write_state"],
        "unknown"
    );
    assert!(
        server
            .edits_impl(edits("Different", None), true)
            .await
            .unwrap_err()
            .to_string()
            .contains("unknown outcome")
    );
    let rejected = server
        .edits_impl(edits("Different", Some(12)), true)
        .await
        .unwrap_err();
    assert!(rejected.downcast_ref::<OutcomeUnknown>().is_none());
    assert!(rejected.to_string().contains("nothing applied"));
    assert_eq!(frames.await.unwrap().len(), 2);
}
#[tokio::test]
async fn subscription_retries_once_before_any_op() {
    let (ws, frames) = websocket_server(fixture::doc(), vec![(true, None), (false, None)]).await;
    let server = mock_server("http://127.0.0.1:1".into(), ws, true);
    let (conn, snapshot) = server
        .connect("synthetic-session", "mock-trip-key")
        .await
        .unwrap();
    assert_eq!(snapshot.version, 12);
    conn.close().await;
    assert!(frames.await.unwrap().is_empty());
}
#[tokio::test]
async fn creation_with_followup_and_late_failure_names_existing_trip() {
    let (ws, frames) = websocket_server(
        fixture::doc(),
        vec![(false, Some(json!({"a":"op","v":12})))],
    )
    .await;
    let (base, requests) = login_server(vec![
        ok(json!({"success":true,"data":[{"id":5,"name":"Tokyo"}]})),
        ok(json!({"success":true,"data":{"id":1,"key":"mock-trip-key"}})),
        ok(listing()),
        ok(json!({"success":true,"user":{"id":7}})),
        ok(json!({"success":true,"tripPlan":fixture::doc()})),
    ])
    .await;
    let server = mock_server(base, ws, false);
    assert!(
        server
            .create_trip_impl(CreateTripArgs {
                destination: " Tokyo ".into(),
                title: Some("New title".into()),
                start_date: Some("2026-11-10".into()),
                end_date: Some("2026-11-11".into())
            })
            .await
            .unwrap()
            .contains("Created trip 1")
    );
    assert_eq!(frames.await.unwrap().len(), 1);
    let requests = requests.await.unwrap();
    assert!(requests[1].starts_with("POST /api/tripPlans "));
    assert!(requests[1].contains("\"privacy\":\"friends\""));
    let (base, requests) = login_server(vec![
        ok(json!({"success":true,"data":[{"id":5}]})),
        ok(json!({"success":true,"data":{"id":1,"key":"mock-trip-key"}})),
        response("503 Service Unavailable", "", r#"{"success":false}"#),
    ])
    .await;
    let server = mock_server(base, "ws://127.0.0.1:1/".into(), false);
    let err = server
        .create_trip_impl(CreateTripArgs {
            destination: "Tokyo".into(),
            title: None,
            start_date: None,
            end_date: None,
        })
        .await
        .unwrap_err();
    assert!(err.to_string().contains("trip 1 was created"));
    assert_eq!(requests.await.unwrap().len(), 3);
}
#[tokio::test]
async fn creation_invalid_destinations_geo_bounds_and_retry_expiry() {
    let (base, requests) = login_server(vec![
        ok(json!({"success":true,"data":[]})),
        ok(json!({"success":true,"data":[{}]})),
    ])
    .await;
    let server = mock_server(base, "ws://127.0.0.1:1/".into(), false);
    for destination in ["", "No match", "Missing id"] {
        assert!(
            server
                .create_trip_impl(CreateTripArgs {
                    destination: destination.into(),
                    title: None,
                    start_date: None,
                    end_date: None
                })
                .await
                .is_err()
        );
    }
    requests.await.unwrap();
    let session = server.session().await.unwrap();
    let mut cache = session.search.lock().await;
    session.remember_geo(
        &mut cache,
        1,
        &json!({"resources":{"geo":{"latitude":0,"longitude":0}}}),
    );
    assert_eq!(cache.geo(1, session.now_ms()).unwrap().2, 50_000.0);
    session.remember_geo(&mut cache, 2, &json!({"resources":{"geo":{"latitude":0}}}));
    assert!(cache.geo(2, session.now_ms()).is_none());
    session.remember_geo(
        &mut cache,
        1,
        &json!({"resources":{"geo":{"latitude":0,"longitude":0,"bounds":[0,0,0,0]}}}),
    );
    assert_eq!(cache.geo(1, session.now_ms()).unwrap().2, 5_000.0);
    let now = Instant::now();
    let mut log = ApplyLog::default();
    log.recent.insert((1, 42), (now, Some(8)));
    assert!(log.check_retry_at(1, 42, None, now).is_err());
    assert!(
        log.check_retry_at(1, 42, None, now + DUPLICATE_WINDOW)
            .is_ok()
    );
    log.uncertain.insert(1);
    assert!(
        log.check_retry_at(1, 43, None, now + DUPLICATE_WINDOW * 2)
            .is_err()
    );
    assert_eq!(encode_key("a/b?"), "a%2Fb%3F");
}

#[tokio::test]
async fn encoded_secrets_and_login_scoped_geo_are_redacted_or_cleared() {
    let secret = Arc::new(std::sync::Mutex::new("s%3Amock-session".to_owned()));
    let shared = secret.clone();
    let server = WanderlogServer::new(move || Ok(shared.lock().unwrap().clone()), true);
    let old = server.session().await.unwrap();
    assert_eq!(
        server
            .redact("s%3Amock-session s%253Amock-session s:mock-session".into())
            .await,
        "<session> <session> <session>"
    );
    *secret.lock().unwrap() = "other-session".into();
    let new = server.session().await.unwrap();
    assert!(!Arc::ptr_eq(&old.trips, &new.trips));
    old.search
        .lock()
        .await
        .remember_geo(1, (35.0, 139.0, 5000.0), old.now_ms());
    assert!(new.search.lock().await.geo(1, new.now_ms()).is_none());
}

#[tokio::test]
async fn cold_search_keeps_the_geo_written_by_an_overlapping_get_trip() {
    let (server, listener) = search_mock().await;
    seed(&server).await;
    let search = server.search_places_impl(SearchArgs {
        query: "Park".into(),
        trip_id: Some(1),
    });
    let upstream = async {
        let (older, _) = accept_request(&listener).await;
        let read = server.get_trip_impl(TripArgs {
            trip_id: 1,
            detail: None,
        });
        let reply = async {
            let (newer, _) = accept_request(&listener).await;
            let geo = json!({"latitude":55.0,"longitude":139.0});
            send(
                newer,
                ok(json!({"success":true,"tripPlan":fixture::doc(),"resources":{"geo":geo}})),
            )
            .await;
        };
        let (result, ()) = tokio::join!(read, reply);
        result.unwrap();
        let geo = json!({"latitude":35.0,"longitude":139.0});
        send(older, ok(json!({"success":true,"resources":{"geo":geo}}))).await;
        let [park] = round(&listener, ["Park"], 55.0).await;
        send(park, ok(json!({"success":true,"data":[]}))).await;
    };
    let (result, ()) = timeout(Duration::from_secs(5), async {
        tokio::join!(search, upstream)
    })
    .await
    .unwrap();
    result.unwrap();
    let session = server.session().await.unwrap();
    let near = session.search.lock().await.geo(1, session.now_ms());
    assert_eq!(near.unwrap().0, 55.0);
}

#[tokio::test]
async fn batch_reports_the_cooldown_remaining_after_a_slow_sibling() {
    use std::time::SystemTime;

    struct TestClock(std::sync::Mutex<Instant>);
    impl wanderlog_client::clock::Clock for TestClock {
        fn now(&self) -> Instant {
            *self.0.lock().unwrap()
        }
        fn system_time(&self) -> SystemTime {
            SystemTime::UNIX_EPOCH
        }
    }

    for (elapsed, remaining) in [(3, 2), (5, 0)] {
        let (server, listener) = search_mock().await;
        let clock = Arc::new(TestClock(std::sync::Mutex::new(Instant::now())));
        let session = server.session().await.unwrap();
        let rest = session.rest.with_clock(clock.clone());
        server.state.session.lock().await.as_mut().unwrap().rest = rest.clone();
        let batch = server.search_places_batch(Parameters(SearchBatchArgs {
            queries: vec!["Park".into(), "Museum".into()],
            trip_id: None,
        }));
        let upstream = async {
            let [park, museum] = round(&listener, ["Park", "Museum"], 0.0).await;
            send(
                museum,
                response("429 Too Many Requests", "Retry-After: 5\r\n", ""),
            )
            .await;
            while rest.active_rate_limit().is_none() {
                tokio::task::yield_now().await;
            }
            *clock.0.lock().unwrap() += Duration::from_secs(elapsed);
            send(park, ok(json!({"success":true,"data":[]}))).await;
        };
        let (result, ()) = timeout(Duration::from_secs(5), async {
            tokio::join!(batch, upstream)
        })
        .await
        .unwrap();
        let status = result.unwrap().structured_content.unwrap();
        assert_eq!(status["code"], "RATE_LIMITED");
        assert_eq!(status["retry_after_seconds"], 5);
        assert_eq!(status["retry_in_seconds"], remaining);
    }
}
