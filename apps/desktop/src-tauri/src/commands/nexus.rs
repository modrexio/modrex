// REST v1's listing endpoints (updated/latest_added/trending) have no
// free-text search; real search goes through the GraphQL v2 mods query
// instead (api.nexusmods.com/v2/graphql, verified live via introspection).

use reqwest::header::HeaderMap;
use serde_json::Value;
use std::sync::atomic::{AtomicI64, Ordering};
use std::sync::{Mutex, OnceLock};
use std::time::Duration;
use tauri::AppHandle;

use crate::commands::api::{
    describe_request_error, http_client, parse_remaining_header, retry_delay, retryable_status,
    user_agent, TokenBucket, MAX_RETRIES,
};
use crate::commands::nexus_oauth;
use crate::commands::sources;

const BASE: &str = "https://api.nexusmods.com/v1";
const GRAPHQL_BASE: &str = "https://api.nexusmods.com/v2/graphql";
const V3_BASE: &str = "https://api.nexusmods.com/v3";

// Nexus reports both daily and hourly quotas. Either can run low even
// when requests stay within the local token bucket.
// A mod page sends four requests at once, and update checks of installed mods can have
// spent the burst before it opens. Both numbers must let several pages through in a row,
// or their optional parts wait here past OPTIONAL_PART_DEADLINE and go missing.
const RATE_BURST: f64 = 20.0;
const RATE_PER_SEC: f64 = 2.0;

static RATE_REMAINING: AtomicI64 = AtomicI64::new(-1);
const LOW_REMAINING_THRESHOLD: i64 = 5;
const LOW_REMAINING_PAUSE: Duration = Duration::from_secs(5);

fn parse_nexus_remaining(headers: &HeaderMap) -> Option<i64> {
    ["x-rl-hourly-remaining", "x-rl-daily-remaining"]
        .into_iter()
        .filter_map(|name| parse_remaining_header(headers, name))
        .filter(|&remaining| remaining >= 0)
        .min()
}

static RATE_LIMITER: OnceLock<Mutex<TokenBucket>> = OnceLock::new();

fn rate_limiter() -> &'static Mutex<TokenBucket> {
    RATE_LIMITER.get_or_init(|| Mutex::new(TokenBucket::new(RATE_BURST, RATE_PER_SEC)))
}

// A game reaches Nexus by declaring the domain slug in its package. An unsupported id is a
// real error, not a silent fallback to a default game.
pub(crate) fn nexus_domain(game_id: &str) -> Result<String, String> {
    sources::native_id("nexus", game_id)
        .ok_or_else(|| format!("nexus: no game domain mapping for '{game_id}'"))
}

// Reverse of nexus_domain, for nxm:// links where Nexus hands us its own
// domain and we need the internal game_id to route the download.
pub(crate) fn game_id_for_domain(domain: &str) -> Result<&'static str, String> {
    sources::game_id_for_native("nexus", domain)
        .ok_or_else(|| format!("nexus: no game id mapping for domain '{domain}'"))
}

// The GraphQL content API filters on Nexus's numeric game id, a different id than
// the domain slug nexus_domain returns. Both name the same game.
pub(crate) fn nexus_numeric_game_id(game_id: &str) -> Result<u32, String> {
    sources::nexus_numeric_id(game_id)
        .ok_or_else(|| format!("nexus: no numeric game id for '{game_id}'"))
}

fn nexus_headers(app: &AppHandle, token: &str) -> Vec<(&'static str, String)> {
    vec![
        ("Authorization", format!("Bearer {token}")),
        ("User-Agent", user_agent(app)),
        ("Application-Name", "Modrex".to_string()),
        (
            "Application-Version",
            app.package_info().version.to_string(),
        ),
    ]
}

// Shared retry/rate-limit loop for both the REST GET client and the GraphQL
// POST client below, build re-creates the request fresh each attempt
// since a sent RequestBuilder can't be replayed. It takes the auth headers as a
// parameter so a retry can rebuild the request around a newly refreshed token.
// label is only for errors.
async fn send_with_retry(
    app: &AppHandle,
    label: &str,
    build: impl Fn(&[(&'static str, String)]) -> reqwest::RequestBuilder,
) -> Result<Value, String> {
    let build = &build;
    json_with_retry(label, |mut state| async move {
        let response = request_with_retry(app, label, build, &mut state).await;
        (state, response)
    })
    .await
}

// One budget covers every send of a request: the state goes into each send and comes
// back with what the request loop spent, so a body that breaks off after transient
// statuses cannot start a fresh set of retries.
async fn json_with_retry<F>(
    label: &str,
    mut send: impl FnMut(RetryState) -> F,
) -> Result<Value, String>
where
    F: std::future::Future<Output = (RetryState, Result<reqwest::Response, String>)>,
{
    let mut state = RetryState::default();
    loop {
        let (spent, response) = send(state).await;
        state = spent;
        if let Some(value) = read_or_retry(response?, label, &mut state).await? {
            return Ok(value);
        }
    }
}

enum ReadFailure {
    Interrupted(String),
    Rejected(String),
}

// A body that breaks off after the headers is a transport failure like a refused
// connection, so it spends the same retry budget as one. None means wait over, send
// again. A body that arrives whole and does not parse would only fail again, so it is
// returned at once.
async fn read_or_retry(
    response: reqwest::Response,
    label: &str,
    state: &mut RetryState,
) -> Result<Option<Value>, String> {
    let error = match response_json(response, label).await {
        Ok(value) => return Ok(Some(value)),
        Err(ReadFailure::Rejected(error)) => return Err(error),
        Err(ReadFailure::Interrupted(error)) => error,
    };
    let RequestAction::Retry(delay) = state.next(None) else {
        return Err(error);
    };
    log::warn!("Nexus response for {label} broke off, retrying: {error}");
    tokio::time::sleep(delay).await;
    Ok(None)
}

#[derive(Default)]
struct RetryState {
    retries: u64,
    refreshed: bool,
}

#[derive(Debug, PartialEq)]
enum RequestAction {
    Refresh,
    Retry(Duration),
    Exhausted(u16),
    Return,
}

impl RetryState {
    fn next(&mut self, response: Option<&reqwest::Response>) -> RequestAction {
        let delay = match response {
            // Nexus can retire a token before its stored expiry. Replacing it once
            // does not spend a retry, even after the last transient failure.
            Some(res) if res.status() == 401 && !self.refreshed => {
                self.refreshed = true;
                return RequestAction::Refresh;
            }
            Some(res) if !retryable_status(res.status()) => return RequestAction::Return,
            Some(res) if self.retries == MAX_RETRIES => {
                return RequestAction::Exhausted(res.status().as_u16());
            }
            Some(res) => retry_delay(res.headers(), self.retries),
            None if self.retries == MAX_RETRIES => return RequestAction::Return,
            None => retry_delay(&HeaderMap::new(), self.retries),
        };
        self.retries += 1;
        RequestAction::Retry(delay)
    }
}

async fn request_with_retry(
    app: &AppHandle,
    label: &str,
    build: impl Fn(&[(&'static str, String)]) -> reqwest::RequestBuilder,
    state: &mut RetryState,
) -> Result<reqwest::Response, String> {
    let mut token = nexus_oauth::access_token(app).await?;

    loop {
        let wait = rate_limiter()
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .consume();
        if !wait.is_zero() {
            tokio::time::sleep(wait).await;
        }

        let remaining = RATE_REMAINING.load(Ordering::Relaxed);
        if (0..=LOW_REMAINING_THRESHOLD).contains(&remaining) {
            tokio::time::sleep(LOW_REMAINING_PAUSE).await;
        }

        let response = build(&nexus_headers(app, &token))
            .timeout(Duration::from_secs(15))
            .send()
            .await
            // Download URLs can contain the key from an nxm link.
            .map_err(reqwest::Error::without_url);
        let res = response.as_ref().ok();
        if let Some(remaining) = res.and_then(|r| parse_nexus_remaining(r.headers())) {
            RATE_REMAINING.store(remaining, Ordering::Relaxed);
        }
        match state.next(res) {
            RequestAction::Refresh => {
                token = nexus_oauth::force_refresh(app, &token).await?;
            }
            RequestAction::Retry(delay) => {
                if let Err(error) = &response {
                    log::warn!(
                        "Nexus request failed, retrying: {}",
                        describe_request_error(error)
                    );
                }
                drop(response);
                tokio::time::sleep(delay).await;
            }
            RequestAction::Exhausted(status) => return Err(format!("nexus API {status}: {label}")),
            RequestAction::Return => {
                return response.map_err(|error| describe_request_error(&error))
            }
        }
    }
}

async fn response_json(res: reqwest::Response, label: &str) -> Result<Value, ReadFailure> {
    if res.status() == 403 {
        return Err(ReadFailure::Rejected(
            "nexus: 403 — this endpoint may require Premium, or the credentials are invalid".into(),
        ));
    }
    if !res.status().is_success() {
        return Err(ReadFailure::Rejected(format!(
            "nexus API {}: {label}",
            res.status()
        )));
    }
    // Download link URLs carry the key from an nxm link, and reqwest names the URL in body
    // errors, so the body is read here without it.
    let body = res
        .bytes()
        .await
        .map_err(|e| ReadFailure::Interrupted(describe_request_error(&e.without_url())))?;
    serde_json::from_slice(&body)
        .map_err(|e| ReadFailure::Rejected(format!("nexus: malformed response for {label}: {e}")))
}

async fn nexus_get(
    app: &AppHandle,
    path: &str,
    query: Vec<(&str, String)>,
) -> Result<Value, String> {
    json_with_retry(path, |mut state| {
        let query = query.clone();
        async move {
            let response = get_response(app, path, query, &mut state).await;
            (state, response)
        }
    })
    .await
}

async fn get_response(
    app: &AppHandle,
    path: &str,
    query: Vec<(&str, String)>,
    state: &mut RetryState,
) -> Result<reqwest::Response, String> {
    let mut url = reqwest::Url::parse(&format!("{BASE}{path}")).map_err(|e| e.to_string())?;
    {
        let mut pairs = url.query_pairs_mut();
        for (k, v) in &query {
            pairs.append_pair(k, v);
        }
    }
    let build = |headers: &[(&'static str, String)]| {
        let mut req = http_client()
            .get(url.clone())
            .header("Accept", "application/json");
        for (k, v) in headers {
            req = req.header(*k, v);
        }
        req
    };
    request_with_retry(app, path, build, state).await
}

pub(crate) enum NexusFileMetadata {
    Found(Value),
    Missing,
    Forbidden,
}

/// A missing pin needs a file choice. A failed lookup leaves the pin unresolved.
pub(crate) async fn share_file_lookup(
    app: &AppHandle,
    domain: &str,
    mod_id: u32,
    file_id: Option<u32>,
) -> Result<NexusFileMetadata, String> {
    let path = match file_id {
        Some(id) => format!("/games/{domain}/mods/{mod_id}/files/{id}.json"),
        None => format!("/games/{domain}/mods/{mod_id}/files.json"),
    };
    let response = get_response(app, &path, vec![], &mut RetryState::default()).await?;
    match response.status().as_u16() {
        404 | 410 => Ok(NexusFileMetadata::Missing),
        403 => Ok(NexusFileMetadata::Forbidden),
        _ => match response_json(response, &path).await {
            Ok(value) => Ok(NexusFileMetadata::Found(value)),
            Err(ReadFailure::Interrupted(error) | ReadFailure::Rejected(error)) => Err(error),
        },
    }
}

pub(crate) async fn nexus_get_mod(
    app: AppHandle,
    game_id: String,
    mod_id: u32,
) -> Result<Value, String> {
    let domain = nexus_domain(&game_id)?;
    nexus_get(&app, &format!("/games/{domain}/mods/{mod_id}.json"), vec![]).await
}

// Renderer-facing detail fetch for the Nexus mod detail page. Reuses the same
// pub(crate) nexus_get_mod the nxm flow already calls. Only the parse into the
// neutral ModDetail shape is new.
#[tauri::command]
#[specta::specta]
pub async fn nexus_get_mod_detail(
    app: AppHandle,
    game_id: String,
    mod_id: u32,
) -> Result<crate::commands::domain::ModDetail, String> {
    let game = sources::nexus_numeric_id(&game_id)
        .ok_or_else(|| format!("nexus: no numeric game id for '{game_id}'"))?;
    let changelog = optional_part({
        let app = app.clone();
        async move { nexus_changelog(&app, game, mod_id).await }
    });
    let extras = optional_part({
        let app = app.clone();
        async move { nexus_detail_extras(&app, game, mod_id).await }
    });
    let (value, changelog, extras) = futures::join!(
        nexus_get_mod(app.clone(), game_id, mod_id),
        changelog,
        extras
    );
    let mut detail = crate::commands::domain::parse_nexus_detail(value?)?;
    // Every v3 mods operation is Experimental in Nexus's spec, so a failure here costs
    // only the Changelog tab, never the page.
    detail.changelog = changelog
        .and_then(crate::commands::domain::parse_nexus_changelog)
        .unwrap_or_else(|error| {
            log::warn!("nexus changelog for mod {mod_id} unavailable: {error}");
            None
        });
    // A failure here costs the tags, the avatar and the requirements, never the page.
    match extras.and_then(|value| crate::commands::domain::parse_nexus_detail_extras(value, game)) {
        Ok(extras) => {
            detail.tags = extras.tags;
            detail.user.avatar = extras.avatar;
            detail.nexus_requirements = extras.requirements;
        }
        Err(error) => {
            log::warn!("nexus tags and requirements for mod {mod_id} unavailable: {error}")
        }
    }
    Ok(detail)
}

// The optional parts of a mod page, so their retries can hold the page at most this long.
const OPTIONAL_PART_DEADLINE: Duration = Duration::from_secs(10);

// Spawned rather than awaited in place, so the deadline drops only the wait. A token
// refresh the request started finishes and stores the rotated token either way.
async fn optional_part(
    request: impl std::future::Future<Output = Result<Value, String>> + Send + 'static,
) -> Result<Value, String> {
    let request = tauri::async_runtime::spawn(request);
    tokio::time::timeout(OPTIONAL_PART_DEADLINE, request)
        .await
        .map_err(|_| format!("no answer in {} seconds", OPTIONAL_PART_DEADLINE.as_secs()))?
        .map_err(|e| format!("request ended early ({e})"))?
}

const DETAIL_EXTRAS_QUERY: &str = r#"
query ModrexDetailExtras($uids: [ID!]!) {
    modsByUid(uids: $uids, count: 1) {
        nodes {
            tags { id name }
            uploader { avatar }
            modRequirements {
                nexusRequirements {
                    nodes { modId modName url notes externalRequirement gameId }
                }
            }
        }
    }
}
"#;

async fn nexus_detail_extras(app: &AppHandle, game: u32, mod_id: u32) -> Result<Value, String> {
    let body = serde_json::json!({
        "query": DETAIL_EXTRAS_QUERY,
        "variables": { "uids": [mod_uid(game, mod_id)] },
    });
    send_with_retry(app, "modsByUid", |headers| {
        let mut req = http_client().post(GRAPHQL_BASE).json(&body);
        for (k, v) in headers {
            req = req.header(*k, v);
        }
        req
    })
    .await
}

// The v1 changelogs.json object loses its release order through serde_json's sorted map,
// and v3 returns a list. 100 is v3's largest page, so a mod with more releases shows its
// newest 100.
async fn nexus_changelog(app: &AppHandle, game: u32, mod_id: u32) -> Result<Value, String> {
    let url = format!(
        "{V3_BASE}/mods/{}/changelogs?page_size=100",
        mod_uid(game, mod_id)
    );
    send_with_retry(app, "changelogs", |headers| {
        let mut req = http_client().get(&url).header("Accept", "application/json");
        for (k, v) in headers {
            req = req.header(*k, v);
        }
        req
    })
    .await
}

// Renderer-facing file list for the Nexus mod detail page's Downloads tab. Same
// pub(crate) nexus_get the search/detail calls already use.
#[tauri::command]
#[specta::specta]
pub async fn nexus_list_mod_files(
    app: AppHandle,
    game_id: String,
    mod_id: u32,
) -> Result<crate::commands::domain::FilePage, String> {
    let domain = nexus_domain(&game_id)?;
    let value = nexus_get(
        &app,
        &format!("/games/{domain}/mods/{mod_id}/files.json"),
        vec![],
    )
    .await?;
    crate::commands::domain::parse_nexus_files(value, &domain, mod_id)
}

fn mod_uid(game: u32, id: u32) -> String {
    ((u64::from(game) << 32) | u64::from(id)).to_string()
}

const INSTALLED_QUERY: &str = r#"
query ModrexInstalled($uids: [ID!]!, $count: Int!) {
    modsByUid(uids: $uids, count: $count) {
        nodes {
            modId name version updatedAt author pictureUrl adultContent thumbnailBlurredUrl
        }
    }
}
"#;

#[tauri::command]
#[specta::specta]
pub async fn nexus_installed_mods(
    app: AppHandle,
    game_id: String,
    mod_ids: Vec<u32>,
) -> Result<Vec<crate::commands::domain::ModSummary>, String> {
    let game = sources::nexus_numeric_id(&game_id)
        .ok_or_else(|| format!("nexus: no numeric game id for '{game_id}'"))?;
    let uids: Vec<_> = mod_ids.iter().map(|&id| mod_uid(game, id)).collect();
    let body = serde_json::json!({
        "query": INSTALLED_QUERY,
        "variables": { "uids": uids, "count": uids.len() },
    });
    let value = send_with_retry(&app, "modsByUid", |headers| {
        let mut req = http_client().post(GRAPHQL_BASE).json(&body);
        for (k, v) in headers {
            req = req.header(*k, v);
        }
        req
    })
    .await?;
    parse_installed_mods(value, uids.len())
}

// A response with errors can still carry a partial modsByUid. The caller asks about each
// mod missing from the answer on its own, so a failed batch must fail whole instead.
fn parse_installed_mods(
    mut value: Value,
    count: usize,
) -> Result<Vec<crate::commands::domain::ModSummary>, String> {
    if let Some(errors) = value.get("errors") {
        return Err(format!("nexus graphql error: {errors}"));
    }
    let mods = value
        .pointer_mut("/data/modsByUid")
        .ok_or_else(|| "nexus: missing modsByUid response".to_string())?;
    Ok(crate::commands::domain::parse_nexus_page(mods.take(), 1, count as i64)?.data)
}

#[tauri::command]
#[specta::specta]
pub async fn nexus_check_installed(
    app: AppHandle,
    game_id: String,
    mod_id: u32,
    file_ids: Vec<u32>,
) -> Result<Vec<crate::commands::domain::NexusFileCheck>, String> {
    let domain = nexus_domain(&game_id)?;
    let listing = nexus_get(
        &app,
        &format!("/games/{domain}/mods/{mod_id}/files.json"),
        vec![],
    )
    .await?;
    crate::commands::domain::parse_nexus_file_checks(listing, &file_ids)
}

// Single-file details; carries file_name, which the nxm flow needs when the
// download URI's path has no usable filename.
pub(crate) async fn nexus_get_file(
    app: &AppHandle,
    game_id: &str,
    mod_id: u32,
    file_id: u32,
) -> Result<Value, String> {
    let domain = nexus_domain(game_id)?;
    nexus_get(
        app,
        &format!("/games/{domain}/mods/{mod_id}/files/{file_id}.json"),
        vec![],
    )
    .await
}

// key/expires come from a real nxm:// link, proof the download was authorized via a
// site click, and passing them lets this endpoint succeed for free accounts too.
// Omitted, it 403s free accounts by design (confirmed live, not a bug here), because
// that direct path is for Premium only.
pub(crate) async fn nexus_get_download_link(
    app: AppHandle,
    game_id: String,
    mod_id: u32,
    file_id: u32,
    key: Option<String>,
    expires: Option<String>,
) -> Result<Value, String> {
    let domain = nexus_domain(&game_id)?;
    let path = format!("/games/{domain}/mods/{mod_id}/files/{file_id}/download_link.json");
    let query = match (key, expires) {
        (Some(key), Some(expires)) => vec![("key", key), ("expires", expires)],
        (None, None) => vec![],
        _ => return Err("nexus: key and expires must be provided together".to_string()),
    };
    nexus_get(&app, &path, query).await
}

// Verified live against the real schema via introspection; ModsFilter's
// name field takes WILDCARD-op predicates.
const SEARCH_QUERY: &str = r#"
query ModrexSearch($filter: ModsFilter, $sort: [ModsSort!], $count: Int, $offset: Int) {
    mods(filter: $filter, sort: $sort, count: $count, offset: $offset) {
        totalCount
        nodes {
            modId
            name
            version
            summary
            adultContent
            thumbnailBlurredUrl
            pictureUrl
            author
            downloads
            endorsements
            updatedAt
        }
    }
}
"#;

const PAGE_SIZE: u32 = 24;

fn validate_sort_field(sort: &str) -> Result<&str, String> {
    match sort {
        "relevance" | "downloads" | "endorsements" | "updatedAt" => Ok(sort),
        other => Err(format!("nexus: unknown sort field '{other}'")),
    }
}

// Nexus matches a tag predicate by tag name, never by id, and requires every predicate
// in the list, so included tags must all be present and excluded ones all absent.
// Verified live against the cyberpunk2077 catalog.
fn search_filter(domain: &str, query: &str, include_adult: bool, tags: &TagFilter) -> Value {
    let mut filter = serde_json::json!({
        "op": "AND",
        "gameDomainName": [{ "op": "EQUALS", "value": domain }],
    });
    if !include_adult {
        filter["adultContent"] = serde_json::json!([{ "op": "EQUALS", "value": false }]);
    }
    if !query.trim().is_empty() {
        filter["name"] = serde_json::json!([{ "op": "WILDCARD", "value": query.trim() }]);
    }
    let predicates: Vec<Value> = tags
        .include
        .iter()
        .map(|name| serde_json::json!({ "op": "EQUALS", "value": name }))
        .chain(
            tags.exclude
                .iter()
                .map(|name| serde_json::json!({ "op": "NOT_EQUALS", "value": name })),
        )
        .collect();
    if !predicates.is_empty() {
        filter["tag"] = Value::Array(predicates);
    }
    filter
}

/// Tag names a search requires and tag names it rules out.
#[derive(Debug, Default, serde::Deserialize, specta::Type)]
pub struct TagFilter {
    pub include: Vec<String>,
    pub exclude: Vec<String>,
}

const TAGS_QUERY: &str = r#"
query ModrexTags($gameId: ID, $excludeAdult: Boolean) {
    legacyTags(gameId: $gameId, excludeAdult: $excludeAdult) { id name parentId }
}
"#;

/// The tags a game's Nexus mods can be filtered by.
#[tauri::command]
#[specta::specta]
pub async fn nexus_list_tags(
    app: AppHandle,
    game_id: String,
    include_adult: bool,
) -> Result<Vec<crate::commands::domain::ModTag>, String> {
    let game = sources::nexus_numeric_id(&game_id)
        .ok_or_else(|| format!("nexus: no numeric game id for '{game_id}'"))?;
    let body = serde_json::json!({
        "query": TAGS_QUERY,
        "variables": { "gameId": game.to_string(), "excludeAdult": !include_adult },
    });
    let value = send_with_retry(&app, "legacyTags", |headers| {
        let mut req = http_client().post(GRAPHQL_BASE).json(&body);
        for (k, v) in headers {
            req = req.header(*k, v);
        }
        req
    })
    .await?;
    crate::commands::domain::parse_nexus_tags(value)
}

// One query for both browse and search: an empty query string omits the
// name filter entirely rather than sending a WILDCARD match-everything.
#[tauri::command]
#[specta::specta]
pub async fn nexus_search_mods(
    app: AppHandle,
    game_id: String,
    query: String,
    sort: String,
    offset: Option<u32>,
    include_adult: bool,
    tags: TagFilter,
) -> Result<crate::commands::domain::ModPage, String> {
    let domain = nexus_domain(&game_id)?;
    let sort_field = validate_sort_field(&sort)?;

    let filter = search_filter(&domain, &query, include_adult, &tags);

    // json! doesn't support a computed key, and the sort field name is one
    // of the four validated above, so build that one object by hand.
    let mut sort_entry = serde_json::Map::new();
    sort_entry.insert(
        sort_field.to_string(),
        serde_json::json!({ "direction": "DESC" }),
    );

    let body = serde_json::json!({
        "query": SEARCH_QUERY,
        "variables": {
            "filter": filter,
            "sort": [Value::Object(sort_entry)],
            "count": PAGE_SIZE,
            "offset": offset.unwrap_or(0),
        },
    });

    let value = send_with_retry(&app, "search", |headers| {
        let mut req = http_client().post(GRAPHQL_BASE).json(&body);
        for (k, v) in headers {
            req = req.header(*k, v);
        }
        req
    })
    .await?;

    if let Some(errors) = value.get("errors") {
        return Err(format!("nexus graphql error: {errors}"));
    }
    let mods = value
        .get("data")
        .and_then(|d| d.get("mods"))
        .cloned()
        .ok_or_else(|| "nexus: malformed graphql response".to_string())?;
    let page = offset.unwrap_or(0) / PAGE_SIZE + 1;
    crate::commands::domain::parse_nexus_page(mods, page as i64, PAGE_SIZE as i64)
}

// Nexus hashes the published archive with MD5. The installed content SHA256
// cannot identify it. The matched file version can differ from the page version.
const FILE_HASHES_QUERY: &str = r#"
query ModrexFileHashes($md5s: [String!]!) {
    fileHashes(md5s: $md5s) {
        md5 fileName fileSize gameId modFileId
        modFile { modId fileId name version }
    }
}
"#;

#[derive(Debug, Clone, PartialEq, serde::Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct NexusHashMatch {
    pub mod_id: u32,
    pub file_id: u32,
    pub name: String,
    pub version: String,
    pub file_name: String,
    pub file_size: i64,
}

// BigInt scalars (fileSize here) are not guaranteed to arrive as a JSON number, since
// some GraphQL servers serialize them as a string to avoid JS float-precision loss
// on large values, matching the quoted-string convention the input filter already
// uses for the same field (see the modFileContents fileSize filter note).
fn parse_big_int(value: &Value) -> Option<i64> {
    value.as_i64().or_else(|| value.as_str()?.parse().ok())
}

fn parse_hash_matches(value: &Value, want_game_id: u32) -> Result<Vec<NexusHashMatch>, String> {
    if let Some(errors) = value.get("errors") {
        return Err(format!("nexus graphql error: {errors}"));
    }

    let hashes = value
        .get("data")
        .and_then(|d| d.get("fileHashes"))
        .and_then(|h| h.as_array())
        .ok_or_else(|| "nexus: malformed graphql response".to_string())?;

    // A hash Nexus has seen but never associated with a mod file carries no
    // modFile; that is a real "not identifiable this way" outcome, not a
    // parse failure, so it is dropped rather than erroring the whole lookup.
    Ok(hashes
        .iter()
        .filter(|h| h.get("gameId").and_then(Value::as_u64) == Some(want_game_id as u64))
        .filter_map(|h| {
            let mod_file = h.get("modFile")?;
            Some(NexusHashMatch {
                mod_id: mod_file.get("modId")?.as_u64()? as u32,
                file_id: mod_file.get("fileId")?.as_u64()? as u32,
                name: mod_file.get("name")?.as_str()?.to_string(),
                version: mod_file.get("version")?.as_str()?.to_string(),
                file_name: h.get("fileName")?.as_str()?.to_string(),
                file_size: parse_big_int(h.get("fileSize")?)?,
            })
        })
        .collect())
}

// Per-archive identification: given the whole downloaded archive's MD5, find the
// Nexus mod(s) it belongs to. Only the current game's matches are returned, and
// discarding a cross-game gameId is the same isolation mod_index.rs enforces via
// games.name, and it matters here because Nexus's md5 index is global.
pub(crate) async fn nexus_lookup_by_md5(
    app: AppHandle,
    game_id: String,
    md5s: Vec<String>,
) -> Result<Vec<NexusHashMatch>, String> {
    let want = nexus_numeric_game_id(&game_id)?;

    let body = serde_json::json!({
        "query": FILE_HASHES_QUERY,
        "variables": { "md5s": md5s },
    });

    let value = send_with_retry(&app, "fileHashes", |headers| {
        let mut req = http_client().post(GRAPHQL_BASE).json(&body);
        for (k, v) in headers {
            req = req.header(*k, v);
        }
        req
    })
    .await?;

    parse_hash_matches(&value, want)
}

/// What identifying a dropped archive against Nexus produced. Returned in the Ok
/// channel, mirroring InstallOutcome (mods/mod.rs), so the renderer handles every
/// case explicitly instead of guessing from an empty list.
#[derive(Debug, Clone, serde::Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub enum NexusArchiveIdentity {
    NotFound,
    Identified(NexusHashMatch),
    /// The same archive bytes are published under more than one Nexus mod, a real and
    /// observed shape for cross-posted content, and fileSize cannot tell them apart because
    /// they are by definition the same size. The caller must ask the user.
    Ambiguous(Vec<NexusHashMatch>),
}

// Never picks a match on its own beyond what the data actually disambiguates: exactly
// one candidate is the only case that resolves silently. fileSize matching the local
// archive is a genuine discriminator when fileHashes ever returns candidates of
// different sizes; when every candidate is the same size (typical, since they are
// duplicates of the same bytes) this correctly falls through to Ambiguous.
fn resolve_archive_identity(matches: Vec<NexusHashMatch>, local_size: i64) -> NexusArchiveIdentity {
    match matches.len() {
        0 => NexusArchiveIdentity::NotFound,
        1 => {
            NexusArchiveIdentity::Identified(matches.into_iter().next().expect("len checked above"))
        }
        _ => {
            let mut by_size: Vec<NexusHashMatch> = matches
                .iter()
                .filter(|m| m.file_size == local_size)
                .cloned()
                .collect();
            if by_size.len() == 1 {
                NexusArchiveIdentity::Identified(by_size.remove(0))
            } else {
                NexusArchiveIdentity::Ambiguous(matches)
            }
        }
    }
}

/// Identifies a whole archive file against Nexus's fileHash index by MD5. Shared by
/// the renderer-facing identify_dropped_archive command and install_dropped_file's own
/// best-effort identification at install time (mods/mod.rs), so both go through the
/// same disambiguation rule instead of duplicating it.
pub(crate) async fn identify_archive_by_md5(
    app: AppHandle,
    game_id: String,
    file: &std::path::Path,
) -> Result<NexusArchiveIdentity, String> {
    let local_size = tokio::fs::metadata(file)
        .await
        .map_err(|e| e.to_string())?
        .len() as i64;
    let md5 = crate::commands::mods::compute_md5(file).await?;

    let matches = nexus_lookup_by_md5(app, game_id, vec![md5]).await?;
    Ok(resolve_archive_identity(matches, local_size))
}

/// Renderer-facing wrapper for a dropped file the user is about to install manually
/// (e.g. from a picker UI) rather than through install_dropped_file's own automatic
/// attempt. A NotFound or Ambiguous result is not an error, and the caller falls through
/// to the existing unidentified install path either way.
#[tauri::command]
#[specta::specta]
pub async fn identify_dropped_archive(
    app: AppHandle,
    game_id: String,
    path: String,
) -> Result<NexusArchiveIdentity, String> {
    identify_archive_by_md5(app, game_id, std::path::Path::new(&path)).await
}

// modFileContents carries no hash, unlike fileHash(es) above, so this is the closest
// legal equivalent to a SHA256 lookup Nexus permits, matching on the file(s) Modrex
// already has extracted on disk instead of an archive it may no longer hold. Which
// variant applies is a ModUnit decision, made by the caller in mods/, not here: this
// module only knows how to ask Nexus each shape of question, not which one a given
// game's mods need.
const CONTENT_QUERY: &str = r#"
query ModrexFileContents($filter: ModFileContentSearchFilter, $count: Int) {
    modFileContents(filter: $filter, count: $count) {
        totalCount
        nodes { modId fileSize }
    }
}
"#;

const CONTENT_PAGE_SIZE: u32 = 50;

#[derive(Debug, Clone, PartialEq)]
pub(crate) enum NexusContentQuery {
    /// File-unit games (PD3, Crime Boss): the .pak's published name. fileSize is not
    /// sent as a filter (see content_filter_json), being used client-side only, and only
    /// when the name alone is ambiguous.
    FileNameAndSize { file_name: String, file_size: i64 },
    /// Directory-unit games (PD2, PDTH, RAID): the mod's folder name as a path segment.
    FolderSegment { segment: String },
}

// fileSize is deliberately never sent as a Nexus-side filter for FileNameAndSize: a
// mod's currently-published file is often a newer upload than what's installed
// locally, so an exact byte-size match against the live index silently rejects a
// fileName match that is otherwise unique (confirmed live: a real installed archive's
// byte size no longer matched Nexus's current index for that same mod, even though
// its fileName alone resolved to exactly one mod). fileSize is still requested in the
// response and used to disambiguate client-side, only when fileName alone returns
// more than one candidate. See parse_content_mod_ids.
fn content_filter_json(want_game_id: u32, query: &NexusContentQuery) -> Value {
    let mut filter = serde_json::json!({
        "gameId": [{ "value": want_game_id, "op": "EQUALS" }],
    });
    match query {
        NexusContentQuery::FileNameAndSize { file_name, .. } => {
            filter["fileNameWildcard"] =
                serde_json::json!([{ "value": file_name, "op": "EQUALS" }]);
        }
        NexusContentQuery::FolderSegment { segment } => {
            filter["filePathPartsExact"] =
                serde_json::json!([{ "value": segment, "op": "EQUALS" }]);
        }
    }
    filter
}

fn content_node_ids(nodes: &[Value]) -> Vec<u32> {
    let mut ids: Vec<u32> = nodes
        .iter()
        .filter_map(|n| n.get("modId").and_then(Value::as_u64))
        .map(|id| id as u32)
        .collect();
    ids.sort_unstable();
    ids.dedup();
    ids
}

/// disambiguate_by_size is the local file's byte size for a FileNameAndSize query, and
/// None for FolderSegment, which has no analogous per-node signal to fall back on. Only
/// consulted when fileName alone returns more than one distinct mod. See
/// content_filter_json for why fileSize is never sent as a request filter.
fn parse_content_mod_ids(
    value: &Value,
    disambiguate_by_size: Option<i64>,
) -> Result<Vec<u32>, String> {
    if let Some(errors) = value.get("errors") {
        return Err(format!("nexus graphql error: {errors}"));
    }

    let nodes = value
        .get("data")
        .and_then(|d| d.get("modFileContents"))
        .and_then(|c| c.get("nodes"))
        .and_then(|n| n.as_array())
        .ok_or_else(|| "nexus: malformed graphql response".to_string())?;

    let ids = content_node_ids(nodes);
    let (Some(target_size), true) = (disambiguate_by_size, ids.len() > 1) else {
        return Ok(ids);
    };

    let size_matched_nodes: Vec<Value> = nodes
        .iter()
        .filter(|n| {
            n.get("fileSize")
                .and_then(parse_big_int)
                .is_some_and(|s| s == target_size)
        })
        .cloned()
        .collect();
    let by_size = content_node_ids(&size_matched_nodes);
    // A miss here just means the fileSize signal did not narrow it down further
    // (e.g. none of the candidates' currently-indexed size matches), so fall back to
    // the full name-matched set rather than manufacturing a false empty result.
    Ok(if by_size.len() == 1 { by_size } else { ids })
}

/// Distinct Nexus mod ids whose published content matches query. Zero is a normal,
/// expected outcome, since roughly a quarter of mods are never indexed, so an empty result
/// is never an error. More than one means the match was not unique, and the caller must not
/// guess which mod it is.
pub(crate) async fn nexus_lookup_content_mod_ids(
    app: AppHandle,
    game_id: String,
    query: NexusContentQuery,
) -> Result<Vec<u32>, String> {
    let want = nexus_numeric_game_id(&game_id)?;
    let filter = content_filter_json(want, &query);
    let disambiguate_by_size = match &query {
        NexusContentQuery::FileNameAndSize { file_size, .. } => Some(*file_size),
        NexusContentQuery::FolderSegment { .. } => None,
    };

    let body = serde_json::json!({
        "query": CONTENT_QUERY,
        "variables": { "filter": filter, "count": CONTENT_PAGE_SIZE },
    });

    let value = send_with_retry(&app, "modFileContents", |headers| {
        let mut req = http_client().post(GRAPHQL_BASE).json(&body);
        for (k, v) in headers {
            req = req.header(*k, v);
        }
        req
    })
    .await?;

    parse_content_mod_ids(&value, disambiguate_by_size)
}

#[cfg(test)]
#[path = "nexus_tests.rs"]
mod tests;
