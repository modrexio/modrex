use super::*;
use std::assert_matches;

#[test]
fn uses_the_lower_nexus_quota() {
    let mut headers = HeaderMap::new();
    headers.insert("x-rl-hourly-remaining", "42".parse().unwrap());
    assert_eq!(parse_nexus_remaining(&headers), Some(42));
    headers.insert("x-rl-daily-remaining", "0".parse().unwrap());
    assert_eq!(parse_nexus_remaining(&headers), Some(0));
    headers.insert("x-rl-daily-remaining", "500".parse().unwrap());
    assert_eq!(parse_nexus_remaining(&headers), Some(42));
}

#[test]
fn daily_quota_works_without_a_valid_hourly_quota() {
    let mut headers = HeaderMap::new();
    headers.insert("x-rl-daily-remaining", "5".parse().unwrap());
    assert_eq!(parse_nexus_remaining(&headers), Some(5));
    for hourly in ["invalid", "-1"] {
        headers.insert("x-rl-hourly-remaining", hourly.parse().unwrap());
        assert_eq!(parse_nexus_remaining(&headers), Some(5));
    }
}

#[test]
fn returns_none_when_absent() {
    let headers = HeaderMap::new();
    assert_eq!(parse_nexus_remaining(&headers), None);
}

#[test]
fn returns_none_when_malformed() {
    let mut headers = HeaderMap::new();
    headers.insert("x-rl-hourly-remaining", "not-a-number".parse().unwrap());
    assert_eq!(parse_nexus_remaining(&headers), None);
}

#[test]
fn domain_maps_supported_games() {
    assert_eq!(nexus_domain("pd3").as_deref(), Ok("payday3"));
    assert_eq!(nexus_domain("pd2").as_deref(), Ok("payday2"));
    assert_eq!(nexus_domain("pdth").as_deref(), Ok("paydaytheheist"));
    assert_eq!(nexus_domain("cb").as_deref(), Ok("crimebossrockaycity"));
}

#[test]
fn domain_rejects_unsupported_games() {
    assert!(nexus_domain("raid").is_err());
    assert!(nexus_domain("made_up").is_err());
}

#[test]
fn sort_field_accepts_known_values() {
    for field in ["relevance", "downloads", "endorsements", "updatedAt"] {
        assert_eq!(validate_sort_field(field), Ok(field));
    }
}

#[test]
fn sort_field_rejects_unknown_values() {
    assert!(validate_sort_field("name").is_err());
    assert!(validate_sort_field("").is_err());
}

fn sample_hash_response() -> serde_json::Value {
    serde_json::json!({
        "data": {
            "fileHashes": [
                {
                    "md5": "abc123",
                    "fileName": "Welrod.pak",
                    "fileSize": "468",
                    "gameId": 648,
                    "modFileId": 111,
                    "modFile": {
                        "modId": 101,
                        "fileId": 222,
                        "name": "Welrod",
                        "version": "1.0"
                    }
                },
                {
                    "md5": "def456",
                    "fileName": "OtherGame.pak",
                    "fileSize": "999",
                    "gameId": 5717,
                    "modFileId": 333,
                    "modFile": {
                        "modId": 900,
                        "fileId": 901,
                        "name": "Wrong Game Mod",
                        "version": "2.0"
                    }
                }
            ]
        }
    })
}

#[test]
fn parse_hash_matches_keeps_only_the_requested_game() {
    let matches = parse_hash_matches(&sample_hash_response(), 648).unwrap();
    assert_eq!(matches.len(), 1);
    assert_eq!(matches[0].mod_id, 101);
    assert_eq!(matches[0].file_id, 222);
    assert_eq!(matches[0].name, "Welrod");
    assert_eq!(matches[0].version, "1.0");
    assert_eq!(matches[0].file_size, 468);
}

#[test]
fn parse_hash_matches_returns_empty_for_a_game_with_no_hits() {
    let matches = parse_hash_matches(&sample_hash_response(), 4339).unwrap();
    assert!(matches.is_empty());
}

#[test]
fn parse_hash_matches_surfaces_graphql_errors() {
    let value = serde_json::json!({ "errors": [{ "message": "boom" }] });
    let err = parse_hash_matches(&value, 648).unwrap_err();
    assert!(err.contains("boom"));
}

fn sample_match(mod_id: u32, file_size: i64) -> NexusHashMatch {
    NexusHashMatch {
        mod_id,
        file_id: mod_id + 1000,
        name: format!("mod-{mod_id}"),
        version: "1.0".to_string(),
        file_name: "Foo.pak".to_string(),
        file_size,
    }
}

#[test]
fn resolve_archive_identity_finds_nothing() {
    let result = resolve_archive_identity(vec![], 100);
    assert_matches!(result, NexusArchiveIdentity::NotFound);
}

#[test]
fn resolve_archive_identity_identifies_a_single_match() {
    let result = resolve_archive_identity(vec![sample_match(101, 468)], 468);
    match result {
        NexusArchiveIdentity::Identified(m) => assert_eq!(m.mod_id, 101),
        other => panic!("expected Identified, got {other:?}"),
    }
}

#[test]
fn resolve_archive_identity_disambiguates_by_local_file_size() {
    let matches = vec![sample_match(101, 468), sample_match(202, 900)];
    let result = resolve_archive_identity(matches, 468);
    match result {
        NexusArchiveIdentity::Identified(m) => assert_eq!(m.mod_id, 101),
        other => panic!("expected Identified, got {other:?}"),
    }
}

#[test]
fn resolve_archive_identity_stays_ambiguous_when_sizes_all_match_the_same_bytes() {
    // The realistic case: the same archive cross-posted to two different mods has
    // identical fileSize on both, so size cannot discriminate and a chooser is
    // the only correct outcome.
    let matches = vec![sample_match(101, 468), sample_match(202, 468)];
    let result = resolve_archive_identity(matches, 468);
    match result {
        NexusArchiveIdentity::Ambiguous(m) => assert_eq!(m.len(), 2),
        other => panic!("expected Ambiguous, got {other:?}"),
    }
}

#[test]
fn resolve_archive_identity_stays_ambiguous_when_size_matches_none() {
    let matches = vec![sample_match(101, 468), sample_match(202, 900)];
    let result = resolve_archive_identity(matches, 111);
    match result {
        NexusArchiveIdentity::Ambiguous(m) => assert_eq!(m.len(), 2),
        other => panic!("expected Ambiguous, got {other:?}"),
    }
}

#[test]
fn parse_hash_matches_drops_hashes_with_no_associated_mod_file() {
    let value = serde_json::json!({
        "data": {
            "fileHashes": [
                {
                    "md5": "abc123",
                    "fileName": "Unknown.pak",
                    "fileSize": "1",
                    "gameId": 648,
                    "modFileId": null,
                    "modFile": null
                }
            ]
        }
    });
    let matches = parse_hash_matches(&value, 648).unwrap();
    assert!(matches.is_empty());
}

#[test]
fn browse_and_search_exclude_adult_mods_unless_enabled() {
    for query in ["", "hud"] {
        let filter = search_filter("cyberpunk2077", query, false, &TagFilter::default());
        assert_eq!(filter["op"], "AND");
        assert_eq!(
            filter["adultContent"],
            serde_json::json!([{ "op": "EQUALS", "value": false }])
        );
        assert_eq!(filter.get("name").is_some(), !query.is_empty());
        let opted_in = search_filter("cyberpunk2077", query, true, &TagFilter::default());
        assert!(opted_in.get("adultContent").is_none());
    }
}

#[test]
fn search_requires_included_tags_and_rules_out_excluded_ones_by_name() {
    let names = |list: &[&str]| list.iter().map(|name| name.to_string()).collect::<Vec<_>>();
    let tags = TagFilter {
        include: names(&["Modder's Resource"]),
        exclude: names(&["AI Assisted", "Xbox"]),
    };
    let filter = search_filter("cyberpunk2077", "", true, &tags);
    assert_eq!(
        filter["tag"],
        serde_json::json!([
            { "op": "EQUALS", "value": "Modder's Resource" },
            { "op": "NOT_EQUALS", "value": "AI Assisted" },
            { "op": "NOT_EQUALS", "value": "Xbox" },
        ])
    );
    assert!(
        search_filter("cyberpunk2077", "", true, &TagFilter::default())
            .get("tag")
            .is_none()
    );
}

#[test]
fn nexus_mod_uid_packs_both_unsigned_ids_without_rounding() {
    assert_eq!(mod_uid(5717, 573), "24554328031805");
    for (game, id) in [(6944, 7), (u32::MAX, u32::MAX)] {
        let uid = mod_uid(game, id).parse::<u64>().unwrap();
        assert_eq!(uid >> 32, u64::from(game));
        assert_eq!(uid as u32, id);
    }
}

fn response(status: u16) -> reqwest::Response {
    tauri::http::Response::builder()
        .status(status)
        .header("Retry-After", "7")
        .header("X-RL-Hourly-Remaining", "9")
        .header("X-RL-Daily-Remaining", "3")
        .body("")
        .unwrap()
        .into()
}

#[test]
fn transient_statuses_honor_retry_after_and_exhaust_the_budget() {
    for status in [408, 429, 500, 503, 599] {
        let mut state = RetryState::default();
        let res = response(status);
        assert_eq!(parse_nexus_remaining(res.headers()), Some(3));
        for _ in 0..MAX_RETRIES {
            assert_eq!(
                state.next(Some(&res)),
                RequestAction::Retry(Duration::from_secs(7))
            );
        }
        assert_eq!(state.next(Some(&res)), RequestAction::Exhausted(status));
    }
}

#[test]
fn transport_errors_and_http_failures_share_the_budget() {
    let mut state = RetryState::default();
    let RequestAction::Retry(delay) = state.next(None) else {
        panic!("expected transport retry")
    };
    assert_eq!(delay.as_secs(), 1);
    assert_eq!(
        state.next(Some(&response(429))),
        RequestAction::Retry(Duration::from_secs(7))
    );
    assert_eq!(state.next(None), RequestAction::Return);
    assert_eq!(
        state.next(Some(&response(503))),
        RequestAction::Exhausted(503)
    );
}

#[test]
fn only_the_first_unauthorized_response_refreshes_even_at_the_retry_limit() {
    for before in 0..=MAX_RETRIES {
        let mut state = RetryState::default();
        for _ in 0..before {
            assert_matches!(state.next(None), RequestAction::Retry(_));
        }
        assert_eq!(state.next(Some(&response(401))), RequestAction::Refresh);
        for _ in before..MAX_RETRIES {
            assert_matches!(state.next(None), RequestAction::Retry(_));
        }
        assert_eq!(state.next(None), RequestAction::Return);
        assert_eq!(state.next(Some(&response(401))), RequestAction::Return);
        assert_eq!(state.next(Some(&response(200))), RequestAction::Return);
    }
}

#[test]
fn ordinary_responses_pass_through_without_a_retry() {
    for status in [200, 304, 400, 403, 404] {
        assert_eq!(
            RetryState::default().next(Some(&response(status))),
            RequestAction::Return
        );
    }
}

fn streamed(status: u16, chunks: Vec<std::io::Result<&'static str>>) -> reqwest::Response {
    let body = reqwest::Body::wrap_stream(futures::stream::iter(chunks));
    tauri::http::Response::builder()
        .status(status)
        .body(body)
        .unwrap()
        .into()
}

fn broken_body() -> reqwest::Response {
    streamed(
        200,
        vec![
            Ok("{\"a\":"),
            Err(std::io::Error::new(
                std::io::ErrorKind::ConnectionReset,
                "reset",
            )),
        ],
    )
}

// Runs the production send loop against canned responses and counts the sends.
async fn read_until_done(
    mut respond: impl FnMut(usize, &mut RetryState) -> reqwest::Response,
) -> (Result<Value, String>, usize) {
    let mut sent = 0;
    let result = json_with_retry("test", |mut state| {
        sent += 1;
        assert!(sent <= 5, "sends were not bounded by the retry budget");
        let response = respond(sent, &mut state);
        async move { (state, Ok(response)) }
    })
    .await;
    (result, sent)
}

#[tokio::test]
async fn an_interrupted_body_is_sent_again() {
    let (value, sent) = read_until_done(|sent, _| {
        if sent == 1 {
            return broken_body();
        }
        streamed(200, vec![Ok("{\"a\":1}")])
    })
    .await;
    assert_eq!(value.unwrap()["a"], 1);
    assert_eq!(sent, 2);
}

#[tokio::test]
async fn interrupted_bodies_stop_after_the_retry_budget() {
    let (error, sent) = read_until_done(|_, _| broken_body()).await;
    let error = error.unwrap_err();
    assert_eq!(sent as u64, MAX_RETRIES + 1);
    assert!(!error.contains("http"), "{error}");
}

#[tokio::test]
async fn body_retries_share_the_request_budget() {
    // Each send first spends a retry on a transient status while any are left, as the
    // request loop would.
    let (error, sent) = read_until_done(|_, state| {
        if state.retries < MAX_RETRIES {
            state.retries += 1;
        }
        broken_body()
    })
    .await;
    assert!(error.is_err());
    assert_eq!(sent as u64, MAX_RETRIES);
}

#[tokio::test]
async fn a_malformed_body_is_not_sent_again() {
    let (error, sent) = read_until_done(|_, _| streamed(200, vec![Ok("not json")])).await;
    let error = error.unwrap_err();
    assert_eq!(sent, 1);
    assert!(
        error.starts_with("nexus: malformed response for test"),
        "{error}"
    );
}

#[test]
fn an_installed_batch_with_errors_fails_whole() {
    let partial = serde_json::json!({
        "errors": [{ "message": "internal error" }],
        "data": { "modsByUid": { "nodes": [null] } },
    });
    let error = parse_installed_mods(partial, 2).unwrap_err();
    assert!(error.starts_with("nexus graphql error"), "{error}");

    let answered = serde_json::json!({ "data": { "modsByUid": { "nodes": [] } } });
    assert_eq!(parse_installed_mods(answered, 2).unwrap().len(), 0);
}

#[test]
fn several_mod_pages_in_a_row_do_not_wait_for_the_rate_limiter() {
    let requests_per_page = 4;
    let mut bucket = TokenBucket::new(RATE_BURST, RATE_PER_SEC);
    for _ in 0..5 * requests_per_page {
        assert_eq!(bucket.consume(), Duration::ZERO);
    }
    assert!(bucket.consume() > Duration::ZERO);
}

#[test]
fn mod_pages_load_in_time_after_update_checks_spent_the_burst() {
    let requests_per_page = 4;
    let mut bucket = TokenBucket::new(RATE_BURST, RATE_PER_SEC);
    for _ in 0..RATE_BURST as usize {
        bucket.consume();
    }
    for _ in 0..3 * requests_per_page {
        assert!(bucket.consume() < OPTIONAL_PART_DEADLINE);
    }
}

#[test]
fn content_search_asks_for_each_file_by_name_and_size() {
    let key = |names: &[&str], size| ContentKey {
        names: names.iter().map(|n| n.to_string()).collect(),
        size,
    };
    let body = content_search_body(5717, &[key(&["Foo.pak", "1_Foo.pak"], 10), key(&["a"], 2)]);
    let filter = &body["variables"]["f0"];
    assert_eq!(filter["gameId"][0]["value"], 5717);
    assert_eq!(filter["fileSize"][0]["value"], "10");
    assert_eq!(filter["filter"][0]["op"], "OR");
    assert_eq!(
        filter["filter"][0]["fileNameWildcard"],
        serde_json::json!([
            { "value": "Foo.pak", "op": "EQUALS" },
            { "value": "1_Foo.pak", "op": "EQUALS" }
        ])
    );
    let query = body["query"].as_str().unwrap();
    assert!(query.contains("f1: modFileContents(filter: $f1"));
}

#[test]
fn content_search_marks_a_partial_page_as_no_answer() {
    let node = serde_json::json!({ "modId": 1, "fileId": 10 });
    let value = serde_json::json!({ "data": {
        "f0": { "totalCount": 1, "nodes": [node] },
        "f1": { "totalCount": 81, "nodes": [node] },
        "f2": { "totalCount": 0, "nodes": [] },
    } });
    let hit = ContentHit {
        mod_id: 1,
        file_id: 10,
    };
    assert_eq!(
        parse_content_search(&value, 3).unwrap(),
        [Some(vec![hit]), None, Some(vec![])]
    );
    let failed = serde_json::json!({ "errors": [{ "message": "boom" }], "data": value["data"] });
    assert!(
        parse_content_search(&failed, 3)
            .unwrap_err()
            .contains("boom")
    );
}

#[test]
fn manifest_lists_the_archive_members_with_their_hashes() {
    let file = |path: &str| {
        serde_json::json!({
            "file_path": path, "file_size": 3, "file_hashes": { "MD5": "AB", "SHA1": "x" }
        })
    };
    let bytes = serde_json::to_vec(&serde_json::json!({
        "version": 1,
        "files": [file("Foo\\a.lua"), file("__MACOSX/Foo/._a.lua")]
    }))
    .unwrap();
    let files = parse_manifest(&bytes).unwrap();
    assert_eq!(files.len(), 1);
    assert_eq!(files[0].path, "Foo/a.lua");
    assert_eq!(files[0].name(), "a.lua");
    assert!(parse_manifest(b"<html>").is_err());
}

#[test]
fn manifest_urls_are_taken_only_for_uploads_that_have_one() {
    let value = serde_json::json!({ "data": { "versions": [
        { "id": mod_uid(5717, 11), "manifest_url": null },
        { "id": mod_uid(5717, 10), "manifest_url": "https://mod-file-manifests.nexusmods.com/x" },
    ] } });
    assert_eq!(
        parse_manifest_urls(&value, 5717, &[10, 11, 12]).unwrap(),
        [(10, "https://mod-file-manifests.nexusmods.com/x".to_string())]
    );
}

#[test]
fn manifests_are_read_only_from_nexus() {
    assert!(is_nexus_url("https://mod-file-manifests.nexusmods.com/a"));
    assert!(!is_nexus_url("http://mod-file-manifests.nexusmods.com/a"));
    assert!(!is_nexus_url("https://evilnexusmods.com/a"));
    assert!(!is_nexus_url("https://nexusmods.com.evil.test/a"));
}
