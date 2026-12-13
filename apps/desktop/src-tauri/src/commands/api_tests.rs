use super::*;

#[test]
fn waiting_requests_reserve_separate_rate_limit_tokens() {
    let mut bucket = TokenBucket::new(RATE_BURST, RATE_PER_SEC);
    let start = Instant::now();
    for _ in 0..4 {
        assert_eq!(bucket.consume(), Duration::ZERO);
    }
    let mut wait = Duration::ZERO;
    for _ in 4..51 {
        wait = bucket.consume();
    }
    assert!(wait + start.elapsed() >= Duration::from_secs(36));
    assert!(wait <= Duration::from_secs(37));
}

#[test]
fn version_requests_are_bounded_and_deduplicated() {
    assert!(version_batches(vec![]).unwrap().is_empty());
    assert_eq!(version_batches(vec![2, 1, 2]).unwrap(), vec![vec![1, 2]]);
    assert_eq!(version_batches((1..=100).collect()).unwrap().len(), 1);
    let batches = version_batches((1..=101).collect()).unwrap();
    assert_eq!(
        batches.iter().map(Vec::len).collect::<Vec<_>>(),
        vec![100, 1]
    );
    assert!(version_batches(vec![0]).is_err());
}

#[test]
fn version_contract_preserves_empty_missing_and_opaque_values() {
    let results =
        parse_versions(serde_json::json!({"2": "", "1": "not semver"}), &[1, 2, 3]).unwrap();
    assert!(
        matches!(&results[0], ModVersionResult::Known { version, .. } if version == "not semver")
    );
    assert!(matches!(
        results[1],
        ModVersionResult::Unversioned { id: 2 }
    ));
    assert!(matches!(results[2], ModVersionResult::Missing { id: 3 }));
    assert!(matches!(
        parse_versions(serde_json::json!([]), &[1]).unwrap()[0],
        ModVersionResult::Missing { id: 1 }
    ));
    for invalid in [
        serde_json::json!(null),
        serde_json::json!([1]),
        serde_json::json!({"1": null}),
        serde_json::json!({"2":"x"}),
    ] {
        assert!(parse_versions(invalid, &[1]).is_err());
    }
}

#[test]
fn retries_only_transient_http_statuses() {
    for status in [
        StatusCode::REQUEST_TIMEOUT,
        StatusCode::TOO_MANY_REQUESTS,
        StatusCode::INTERNAL_SERVER_ERROR,
        StatusCode::SERVICE_UNAVAILABLE,
    ] {
        assert!(retryable_status(status));
    }
    for status in [
        StatusCode::BAD_REQUEST,
        StatusCode::NOT_FOUND,
        StatusCode::UNAUTHORIZED,
    ] {
        assert!(!retryable_status(status));
    }
}

#[test]
fn retry_after_overrides_backoff_up_to_one_minute() {
    let mut headers = HeaderMap::new();
    for (value, seconds) in [("0", 0), ("12", 12), ("120", 60)] {
        headers.insert("retry-after", value.parse().unwrap());
        assert_eq!(retry_delay(&headers, 1), Duration::from_secs(seconds));
    }
}

#[test]
fn missing_or_invalid_retry_after_uses_jittered_backoff() {
    let mut headers = HeaderMap::new();
    assert!((1000..2000).contains(&retry_delay(&headers, 0).as_millis()));
    headers.insert("retry-after", "invalid".parse().unwrap());
    assert!((2000..3000).contains(&retry_delay(&headers, 1).as_millis()));
}

#[test]
fn parses_present_header() {
    let mut headers = HeaderMap::new();
    headers.insert("x-ratelimit-remaining", "5".parse().unwrap());
    assert_eq!(parse_rate_limit_remaining(&headers), Some(5));
}

#[test]
fn parses_zero() {
    let mut headers = HeaderMap::new();
    headers.insert("x-ratelimit-remaining", "0".parse().unwrap());
    assert_eq!(parse_rate_limit_remaining(&headers), Some(0));
}

#[test]
fn returns_none_when_absent() {
    let headers = HeaderMap::new();
    assert_eq!(parse_rate_limit_remaining(&headers), None);
}

#[test]
fn returns_none_when_malformed() {
    let mut headers = HeaderMap::new();
    headers.insert("x-ratelimit-remaining", "not-a-number".parse().unwrap());
    assert_eq!(parse_rate_limit_remaining(&headers), None);
}
