use super::*;

#[test]
fn parses_valid_link() {
    let link =
        parse_nxm_url("nxm://payday3/mods/12/files/34?key=abc123&expires=1700000000").unwrap();
    assert_eq!(
        link,
        NxmLink {
            game_id: "pd3".to_string(),
            mod_id: 12,
            file_id: 34,
            key: "abc123".to_string(),
            expires: "1700000000".to_string(),
        }
    );
}

#[test]
fn domain_match_is_case_insensitive() {
    let link =
        parse_nxm_url("nxm://PAYDAY3/mods/12/files/34?key=abc123&expires=1700000000").unwrap();
    assert_eq!(link.game_id, "pd3");
}

#[test]
fn rejects_wrong_scheme() {
    assert!(parse_nxm_url("https://payday3/mods/12/files/34?key=a&expires=1").is_err());
}

#[test]
fn rejects_unknown_domain() {
    assert!(parse_nxm_url("nxm://skyrimspecialedition/mods/1/files/1?key=a&expires=1").is_err());
}

#[test]
fn rejects_missing_key() {
    assert!(parse_nxm_url("nxm://payday3/mods/12/files/34?expires=1").is_err());
}

#[test]
fn rejects_wrong_path_shape() {
    assert!(parse_nxm_url("nxm://payday3/mods/12?key=a&expires=1").is_err());
}

#[test]
fn file_from_uri_reads_real_filename() {
    assert_eq!(
        file_from_uri("https://cdn.nexusmods.com/path/SomeMod-12-1-0.zip?token=x"),
        Some(("SomeMod-12-1-0.zip".to_string(), "zip".to_string()))
    );
}

#[test]
fn file_from_uri_none_when_no_extension() {
    assert_eq!(
        file_from_uri("https://cdn.nexusmods.com/path/SomeMod?token=x"),
        None
    );
}

/// A loose Engine.ini is reviewed under this name, and only a file named Engine.ini is
/// accepted as a preset, so the encoded CDN segment has to come back as the real name.
#[test]
fn file_from_uri_decodes_a_loose_resource_name() {
    assert_eq!(
        file_from_uri("https://cdn.nexusmods.com/1/2/Engine.ini?md5=x"),
        Some(("Engine.ini".to_string(), "ini".to_string()))
    );
    assert_eq!(
        file_from_uri("https://cdn.nexusmods.com/1/2/Intro%20Movie.BK2?md5=x"),
        Some(("Intro Movie.BK2".to_string(), "BK2".to_string()))
    );
}

#[test]
fn named_file_keeps_only_the_last_component() {
    assert_eq!(
        named_file("../config/Engine.ini"),
        Some(("Engine.ini".to_string(), "ini".to_string()))
    );
    assert_eq!(
        named_file("C:\\Config\\Engine.ini"),
        Some(("Engine.ini".to_string(), "ini".to_string()))
    );
    assert_eq!(named_file("NoExtension"), None);
}

#[test]
fn download_uris_keeps_every_mirror_in_order() {
    let resolved = serde_json::json!([
        { "name": "Nexus CDN", "short_name": "Nexus CDN", "URI": "https://cf-files.example/a" },
        { "name": "Paris", "short_name": "Paris", "URI": "https://paris.example/a" },
        { "name": "Broken", "short_name": "Broken" },
    ]);
    assert_eq!(
        download_uris(&resolved),
        vec!["https://cf-files.example/a", "https://paris.example/a"]
    );
}

#[test]
fn download_uris_is_empty_for_a_response_without_mirrors() {
    assert!(download_uris(&serde_json::json!([])).is_empty());
    assert!(download_uris(&serde_json::json!({ "error": "x" })).is_empty());
}

#[tokio::test]
async fn mirrors_stop_at_the_first_success() {
    let mut attempted = Vec::new();
    let dest = download_from_mirrors(&["first", "second", "third"], |uri| {
        attempted.push(uri);
        std::future::ready(match uri {
            "first" => Err("download stalled".into()),
            _ => Ok(uri.into()),
        })
    })
    .await
    .unwrap();
    assert_eq!(attempted, ["first", "second"]);
    assert_eq!(dest, std::path::Path::new("second"));
}

#[tokio::test]
async fn exhausted_mirrors_report_the_last_error_with_the_link_identity() {
    let link = parse_nxm_url("nxm://payday3/mods/12/files/34?key=abc&expires=1").unwrap();
    let resolved = serde_json::json!([{"URI": "first"}, {"URI": "second"}]);
    let error = download_from_mirrors(&download_uris(&resolved), |uri| async move {
        Err(format!("{uri} failed"))
    })
    .await
    .unwrap_err();

    let mut early = EarlyFailures {
        renderer_listening: false,
        queued: Vec::new(),
    };
    let failure = handoff_failure(Some(&link.file()), false, error);
    assert!(early.queue_until_listening(failure).is_none());
    assert_eq!(
        serde_json::to_value(early.take()).unwrap(),
        serde_json::json!([{
            "gameId": "pd3", "modId": 12, "fileId": 34, "message": "second failed",
            "linkRejected": false
        }])
    );
    assert!(early.take().is_empty());
}

#[test]
fn malformed_links_report_immediately_after_the_renderer_listens() {
    let mut early = EarlyFailures {
        renderer_listening: false,
        queued: Vec::new(),
    };
    early.take();
    let error = parse_nxm_url("nxm://payday3/mods/12").unwrap_err();
    let failure = early
        .queue_until_listening(handoff_failure(None, true, error.clone()))
        .unwrap();
    assert_eq!(
        serde_json::to_value(failure).unwrap(),
        serde_json::json!({
            "gameId": null, "modId": null, "fileId": null, "message": error,
            "linkRejected": true
        })
    );
    assert!(early.take().is_empty());
}

#[test]
fn a_link_missing_its_key_still_names_its_file() {
    for url in [
        "nxm://payday3/mods/12/files/34?expires=1",
        "nxm://payday3/mods/12/files/34?key=abc",
    ] {
        let failure = serde_json::to_value(read_link(url).unwrap_err()).unwrap();
        assert_eq!(failure["gameId"], "pd3");
        assert_eq!(failure["modId"], 12);
        assert_eq!(failure["fileId"], 34);
        assert_eq!(failure["linkRejected"], true);
    }
    let failure = serde_json::to_value(read_link("nxm://payday3/mods/12").unwrap_err()).unwrap();
    assert_eq!(failure["gameId"], serde_json::Value::Null);
    assert_eq!(failure["linkRejected"], true);
    assert!(read_link("nxm://payday3/mods/12/files/34?key=abc&expires=1").is_ok());
}

#[test]
fn the_file_name_can_come_from_a_later_mirror() {
    let info = serde_json::json!({ "file_name": null });
    let uris = [
        "https://cdn.nexusmods.com/opaque/5f2a?md5=x",
        "https://mirror.nexusmods.com/1/2/SomeMod-12-1-0.zip?md5=x",
    ];
    assert_eq!(
        published_name(&info, &uris),
        Some(("SomeMod-12-1-0.zip".to_string(), "zip".to_string()))
    );
}

#[test]
fn the_published_file_name_wins_over_mirrors() {
    let info = serde_json::json!({ "file_name": "Engine.ini" });
    let uris = ["https://mirror.nexusmods.com/1/2/other.zip?md5=x"];
    assert_eq!(
        published_name(&info, &uris),
        Some(("Engine.ini".to_string(), "ini".to_string()))
    );
}

#[test]
fn reviews_staged_before_the_renderer_listens_wait_for_it() {
    let mut early = EarlyFailures {
        renderer_listening: false,
        queued: Vec::new(),
    };
    let review = || NxmResourceReview {
        game_id: "pd3".to_string(),
        mod_id: 12,
        file_id: 34,
        review_handle: "review-1".to_string(),
    };
    assert!(early.queue_until_listening(review()).is_none());
    assert_eq!(
        serde_json::to_value(early.take()).unwrap(),
        serde_json::json!([{
            "gameId": "pd3", "modId": 12, "fileId": 34, "reviewHandle": "review-1"
        }])
    );
    assert!(early.queue_until_listening(review()).is_some());
}

#[test]
fn one_install_of_a_nexus_file_runs_at_a_time() {
    let file = NexusFile {
        game_id: "running-test".into(),
        mod_id: 7,
        file_id: 9,
    };
    let other = NexusFile {
        file_id: 10,
        ..file.clone()
    };
    let first = RunningFile::claim(&file).expect("nothing runs yet");
    assert!(RunningFile::claim(&file).is_none());
    let _other = RunningFile::claim(&other).expect("another file of the mod is separate");
    drop(first);
    assert!(RunningFile::claim(&file).is_some());
}
