use super::*;
use serde_json::json;

fn check(files: serde_json::Value, updates: serde_json::Value) -> NexusFileUpdate {
    let listing = json!({ "files": files, "file_updates": updates });
    parse_nexus_file_checks(listing, &[1])
        .unwrap()
        .remove(0)
        .update
}

#[test]
fn installed_file_version_prefers_upload_mod_version() {
    assert_eq!(
        nexus_installed_file_version(&json!({"mod_version": "1.2", "version": "part-4"}), "2.0"),
        "1.2"
    );
    assert_eq!(
        nexus_installed_file_version(&json!({"mod_version": "", "version": "1.3"}), "2.0"),
        "1.3"
    );
    assert_eq!(
        nexus_installed_file_version(&json!({"mod_version": null, "version": ""}), "2.0"),
        "2.0"
    );
}

#[test]
fn linear_update_chain_reaches_newest_replacement() {
    assert_eq!(
        check(
            json!([
                {"file_id": 1, "category_id": 4},
                {"file_id": 2, "category_id": 4},
                {"file_id": 3, "category_id": 1, "mod_version": "3.0", "version": "part-3"}
            ]),
            json!([
                {"old_file_id": 1, "new_file_id": 2},
                {"old_file_id": 2, "new_file_id": 3}
            ])
        ),
        NexusFileUpdate::Replaced {
            file_id: 3,
            version: "3.0".into()
        }
    );
}

#[test]
fn archived_chain_tail_uses_last_available_replacement() {
    assert_eq!(
        check(
            json!([
                {"file_id": 2, "category_id": 4, "version": "2.0"},
                {"file_id": 3, "category_id": 7}
            ]),
            json!([
                {"old_file_id": 1, "new_file_id": 2},
                {"old_file_id": 2, "new_file_id": 3},
                {"old_file_id": 3, "new_file_id": 4}
            ])
        ),
        NexusFileUpdate::Replaced {
            file_id: 2,
            version: "2.0".into()
        }
    );
}

#[test]
fn sole_main_file_without_a_chain_is_unknown() {
    assert_eq!(
        check(
            json!([
                {"file_id": 1, "category_id": 4},
                {"file_id": 2, "category_id": 1, "version": "2.0"}
            ]),
            json!([])
        ),
        NexusFileUpdate::Unknown
    );
}

#[test]
fn multiple_main_files_without_a_chain_are_unknown() {
    assert_eq!(
        check(
            json!([
                {"file_id": 1, "category_id": 1},
                {"file_id": 2, "category_id": 1}
            ]),
            json!([])
        ),
        NexusFileUpdate::Unknown
    );
}

#[test]
fn archived_or_missing_installed_file_has_unknown_replacement() {
    for files in [json!([{"file_id": 1, "category_id": 7}]), json!([])] {
        assert_eq!(check(files, json!([])), NexusFileUpdate::Unknown);
    }
}

#[test]
fn unavailable_chain_tail_is_unknown() {
    assert_eq!(
        check(
            json!([
                {"file_id": 1, "category_id": 1},
                {"file_id": 2, "category_id": 6}
            ]),
            json!([{"old_file_id": 1, "new_file_id": 2}])
        ),
        NexusFileUpdate::Unknown
    );
}

#[test]
fn cyclic_update_chain_is_a_failure() {
    assert!(parse_nexus_file_checks(
        json!({
            "files": [],
            "file_updates": [
                {"old_file_id": 1, "new_file_id": 2},
                {"old_file_id": 2, "new_file_id": 1}
            ]
        }),
        &[1]
    )
    .unwrap_err()
    .contains("cyclic"));
}

#[test]
fn file_replaced_at_the_same_version_follows_the_chain() {
    let listing = json!({
        "files": [{"file_id": 1, "version":"1"}, {"file_id": 2, "version":"1"}],
        "file_updates": [{"old_file_id": 1, "new_file_id": 2}]
    });
    let checks = parse_nexus_file_checks(listing, &[1]).unwrap();
    assert_eq!(
        checks[0].update,
        NexusFileUpdate::Replaced {
            file_id: 2,
            version: "1".into()
        }
    );
}

#[test]
fn replacement_serializes_with_camel_case_fields() {
    assert_eq!(
        serde_json::to_value(NexusFileUpdate::Replaced {
            file_id: 2,
            version: "2.0".into()
        })
        .unwrap(),
        json!({"status": "replaced", "fileId": 2, "version": "2.0"})
    );
}

#[test]
fn nexus_changelog_keeps_release_order_and_breaks_lines() {
    let page = serde_json::json!({
        "data": [
            { "version": "0.3", "entries": ["Changed folder structure", "Second line\nwrapped"] },
            { "version": "0.2", "entries": ["Added files"] }
        ],
        "meta": { "page": 1, "page_size": 100, "total_count": 2 }
    });
    let text = parse_nexus_changelog(page).unwrap().unwrap();
    assert_eq!(
        text,
        "[b]0.3[/b]<br />Changed folder structure<br />Second line<br />wrapped<br /><br />[b]0.2[/b]<br />Added files"
    );
}

#[test]
fn nexus_changelog_without_releases_is_none() {
    let page = serde_json::json!({ "data": [], "meta": { "page": 1, "page_size": 100, "total_count": 0 } });
    assert_eq!(parse_nexus_changelog(page).unwrap(), None);
}

#[test]
fn a_listed_optional_file_without_a_successor_is_current() {
    for category in [2, 3, 5] {
        assert_eq!(
            check(
                json!([
                    {"file_id": 1, "category_id": category},
                    {"file_id": 2, "category_id": 1, "version": "2.0"}
                ]),
                json!([])
            ),
            NexusFileUpdate::Current
        );
    }
    // A successor Nexus does not list leaves the file unknown, not current.
    assert_eq!(
        check(
            json!([
                {"file_id": 1, "category_id": 3},
                {"file_id": 2, "category_id": 6}
            ]),
            json!([{"old_file_id": 1, "new_file_id": 2}])
        ),
        NexusFileUpdate::Unknown
    );
    assert_eq!(
        serde_json::to_value(NexusFileUpdate::Current).unwrap(),
        json!({"status": "current"})
    );
}
