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
    assert!(
        parse_nexus_file_checks(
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
        .contains("cyclic")
    );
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

// The answer Nexus gave for ArchiveXL (Cyberpunk 2077, game 3333), plus an external page,
// another game's mod and an avatar that is not https.
fn extras_answer(avatar: &str) -> serde_json::Value {
    serde_json::json!({"data":{"modsByUid":{"nodes":[{
        "tags":[{"id":"1075","name":"Modder's Resource"},{"id":"4902","name":"AI Assisted"}],
        "uploader":{"avatar":avatar},
        "modRequirements":{"nexusRequirements":{"nodes":[
            {"modId":"2380","modName":"RED4ext","url":"","notes":"","externalRequirement":false,"gameId":"3333"},
            {"modId":"0","modName":"Wiki","url":"https://wiki.example/x","notes":"Read first","externalRequirement":true,"gameId":"3333"},
            {"modId":"77","modName":"Other game","url":"","notes":null,"externalRequirement":false,"gameId":"1704"},
            {"modId":"0","modName":"Script","url":"javascript:alert(1)","notes":"","externalRequirement":true,"gameId":"3333"}
        ]}}
    }]}}})
}

#[test]
fn nexus_detail_extras_carry_tags_avatar_and_requirements() {
    let extras = parse_nexus_detail_extras(
        extras_answer("https://avatars.nexusmods.com/108159138/100"),
        3333,
    )
    .unwrap();
    assert_eq!(
        extras
            .tags
            .iter()
            .map(|t| (t.id, t.name.as_str(), t.color.as_str()))
            .collect::<Vec<_>>(),
        [(1075, "Modder's Resource", ""), (4902, "AI Assisted", "")]
    );
    assert_eq!(
        extras.avatar.as_deref(),
        Some("https://avatars.nexusmods.com/108159138/100")
    );
    let requirement =
        |mod_id, name: &str, url: Option<&str>, other_game, notes: Option<&str>| NexusRequirement {
            mod_id,
            name: name.into(),
            url: url.map(Into::into),
            other_game,
            notes: notes.map(Into::into),
        };
    assert_eq!(
        extras.requirements,
        [
            requirement(Some(2380), "RED4ext", None, false, None),
            requirement(
                None,
                "Wiki",
                Some("https://wiki.example/x"),
                false,
                Some("Read first")
            ),
            requirement(None, "Other game", None, true, None),
            requirement(None, "Script", None, false, None),
        ]
    );
}

#[test]
fn nexus_detail_extras_refuse_what_the_page_cannot_use() {
    let extras =
        parse_nexus_detail_extras(extras_answer("http://avatars.example/1"), 3333).unwrap();
    assert_eq!(extras.avatar, None);
    let extras = parse_nexus_detail_extras(extras_answer("https://"), 3333).unwrap();
    assert_eq!(extras.avatar, None);
    let mut answer = extras_answer("");
    requirement_node(&mut answer, 1)["url"] = serde_json::json!("https://");
    let extras = parse_nexus_detail_extras(answer, 3333).unwrap();
    assert_eq!(extras.requirements[1].url, None);
    let mut answer = extras_answer("");
    requirement_node(&mut answer, 0)["modId"] = serde_json::json!("-1");
    assert!(parse_nexus_detail_extras(answer, 3333).is_err());
    let mut answer = extras_answer("");
    requirement_node(&mut answer, 0)["modId"] = serde_json::json!("4294967296");
    assert!(parse_nexus_detail_extras(answer, 3333).is_err());
    // The URL parser takes a quote in a path, and shell_open_external refuses it.
    let mut answer = extras_answer("");
    requirement_node(&mut answer, 1)["url"] = serde_json::json!("https://wiki.example/a\"b");
    let extras = parse_nexus_detail_extras(answer, 3333).unwrap();
    assert_eq!(extras.requirements[1].url, None);
    let mut answer = extras_answer("");
    answer["errors"] = serde_json::json!([{"message":"boom"}]);
    assert!(parse_nexus_detail_extras(answer, 3333).is_err());
    let empty = serde_json::json!({"data":{"modsByUid":{"nodes":[]}}});
    assert!(parse_nexus_detail_extras(empty, 3333).is_err());
}

#[test]
fn nexus_tags_leave_out_group_headings_and_sort_by_name() {
    let answer = serde_json::json!({"data":{"legacyTags":[
        {"id":"1019","name":"Resources","parentId":null},
        {"id":"1080","name":"Utilities for Modders","parentId":"1019"},
        {"id":"1075","name":"Modder's Resource","parentId":"1019"},
        {"id":"4902","name":"AI Assisted","parentId":"4899"}
    ]}});
    let tags = parse_nexus_tags(answer).unwrap();
    assert_eq!(
        tags.iter()
            .map(|t| (t.id, t.name.as_str(), t.color.as_str()))
            .collect::<Vec<_>>(),
        [
            (4902, "AI Assisted", ""),
            (1075, "Modder's Resource", ""),
            (1080, "Utilities for Modders", "")
        ]
    );
    let failed = serde_json::json!({"errors":[{"message":"boom"}],"data":null});
    assert!(parse_nexus_tags(failed).is_err());
}

fn requirement_node(answer: &mut serde_json::Value, i: usize) -> &mut serde_json::Value {
    &mut answer["data"]["modsByUid"]["nodes"][0]["modRequirements"]["nexusRequirements"]["nodes"][i]
}
