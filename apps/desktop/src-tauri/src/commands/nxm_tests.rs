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

fn failure(message: &str) -> NxmInstallFailure {
    NxmInstallFailure {
        game_id: None,
        mod_id: None,
        file_id: None,
        message: message.to_string(),
    }
}

#[test]
fn failures_before_the_renderer_listens_wait_for_the_take() {
    let mut early = EarlyFailures {
        renderer_listening: false,
        queued: Vec::new(),
    };
    assert!(early
        .queue_until_listening(failure("startup link"))
        .is_none());
    let taken = early.take();
    assert_eq!(taken.len(), 1);
    assert_eq!(taken[0].message, "startup link");
    let later = early.queue_until_listening(failure("later link"));
    assert_eq!(later.map(|f| f.message), Some("later link".to_string()));
    assert!(early.take().is_empty());
}
