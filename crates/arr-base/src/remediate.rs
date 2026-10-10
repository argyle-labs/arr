//! Detection and dry-run-by-default remediation shared by the *arr apps:
//! usenet-preferred delay profiles, stuck queue items, wedged library rescans
//! and root folders that lost their network mount.

use plugin_toolkit::prelude::*;
use plugin_toolkit::serde_json::Value;

use crate::{ArrError, Client};

/// Mutating tools own their `execute` flag (`execute_gated = false`), which
/// also skips orca's central role check, so this replaces it.
pub fn require_admin(tool: &str, ctx: &ToolCtx) -> Result<()> {
    match ctx.caller() {
        Some(c) if c.role == "admin" => Ok(()),
        Some(c) => bail!(
            "{tool} requires role 'admin'; caller '{}' has '{}'",
            c.username,
            c.role
        ),
        None => bail!(
            "{tool} refused: the call carries no caller identity, so admin cannot be verified"
        ),
    }
}

/// Keep the planned items the caller echoed back from the dry run. Execute
/// with no items is refused while anything is planned; an echoed item no
/// longer planned is reported in the second list and never acted on.
pub fn confirm(
    tool: &str,
    planned: &[String],
    items: &[String],
) -> Result<(Vec<String>, Vec<String>), ArrError> {
    if items.is_empty() && !planned.is_empty() {
        return Err(ArrError::Other(format!(
            "{tool}: execute needs the items from the dry run; re-run without execute and pass them as items"
        )));
    }
    let kept = planned
        .iter()
        .filter(|p| items.contains(p))
        .cloned()
        .collect();
    let skipped = items
        .iter()
        .filter(|i| !planned.contains(i))
        .map(|i| format!("skipped {i}: no longer planned"))
        .collect();
    Ok((kept, skipped))
}

pub fn default_torrent_delay() -> i64 {
    60
}

pub fn default_wedge_minutes() -> i64 {
    60
}

pub fn default_stuck_minutes() -> i64 {
    60
}

// ── §1 prefer usenet ────────────────────────────────────────────────────────

#[orca_struct]
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DelayProfileDrift {
    pub id: i64,
    pub preferred_protocol: String,
    pub torrent_delay_minutes: i64,
    /// What a sync would change; empty when the profile complies.
    pub changes: Vec<String>,
}

#[orca_struct]
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DelayProfileSync {
    pub profiles: Vec<DelayProfileDrift>,
    /// Plan items (`delay_profile <id>`) to echo back as `items` on execute.
    pub items: Vec<String>,
    /// Confirmed items no longer planned; not acted on.
    pub skipped: Vec<String>,
    pub changed: bool,
    pub dry_run: bool,
}

/// `torrentDelay` alone does not prefer usenet: with `preferredProtocol` on
/// torrent, or a zero delay, a torrent is grabbed the moment one appears.
/// A profile with usenet disabled is left alone: preferring usenet there would
/// only delay torrents with nothing to wait for.
fn desired(profile: &Value, min_delay: i64) -> (Value, Vec<String>) {
    let mut want = profile.clone();
    let mut changes = Vec::new();
    if profile.get("enableUsenet").and_then(Value::as_bool) == Some(false) {
        return (want, changes);
    }
    if profile.get("preferredProtocol").and_then(Value::as_str) != Some("usenet") {
        want["preferredProtocol"] = "usenet".into();
        changes.push("preferredProtocol -> usenet".into());
    }
    let delay = profile
        .get("torrentDelay")
        .and_then(Value::as_i64)
        .unwrap_or(0);
    let torrents = profile
        .get("enableTorrent")
        .and_then(Value::as_bool)
        .unwrap_or(true);
    if torrents && delay < min_delay {
        want["torrentDelay"] = min_delay.into();
        changes.push(format!("torrentDelay {delay} -> {min_delay} min"));
    }
    (want, changes)
}

pub async fn delay_profile_sync(
    c: &Client,
    min_delay: i64,
    execute: bool,
    items: &[String],
) -> Result<DelayProfileSync, ArrError> {
    if min_delay < 0 {
        return Err(ArrError::Other(format!(
            "torrent_delay_minutes must be 0 or more, got {min_delay}"
        )));
    }
    let profiles = c.get_value("/delayprofile").await?;
    let mut out = Vec::new();
    let mut writes = Vec::new();
    for p in profiles.as_array().into_iter().flatten() {
        // Without an id there is nothing to address a write to.
        let Some(id) = p.get("id").and_then(Value::as_i64) else {
            continue;
        };
        let (want, changes) = desired(p, min_delay);
        if !changes.is_empty() {
            writes.push((format!("delay_profile {id}"), id, want));
        }
        out.push(DelayProfileDrift {
            id,
            preferred_protocol: p
                .get("preferredProtocol")
                .and_then(Value::as_str)
                .unwrap_or("")
                .into(),
            torrent_delay_minutes: p.get("torrentDelay").and_then(Value::as_i64).unwrap_or(0),
            changes,
        });
    }
    let planned: Vec<String> = writes.iter().map(|w| w.0.clone()).collect();
    let mut skipped = Vec::new();
    let mut changed = false;
    if execute {
        let (kept, s) = confirm("delay_profile.sync", &planned, items)?;
        skipped = s;
        let todo: Vec<&(String, i64, Value)> =
            writes.iter().filter(|w| kept.contains(&w.0)).collect();
        for (_, id, body) in &todo {
            c.put_value(&format!("/delayprofile/{id}"), body).await?;
        }
        changed = !todo.is_empty();
        if changed {
            let done: Vec<i64> = todo.iter().map(|w| w.1).collect();
            let after = c.get_value("/delayprofile").await?;
            let still: Vec<i64> = after
                .as_array()
                .into_iter()
                .flatten()
                .filter(|p| !desired(p, min_delay).1.is_empty())
                .filter_map(|p| p.get("id").and_then(Value::as_i64))
                .filter(|id| done.contains(id))
                .collect();
            if !still.is_empty() {
                return Err(ArrError::Other(format!(
                    "delay profiles did not take: {still:?}"
                )));
            }
        }
    }
    Ok(DelayProfileSync {
        profiles: out,
        items: planned,
        skipped,
        changed,
        dry_run: !execute,
    })
}

// ── §2 stuck queue + wedged rescans ─────────────────────────────────────────

#[orca_struct]
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StuckItem {
    pub id: i64,
    /// Download client id, or `id:<id>` when the record has none.
    pub download_id: String,
    pub title: String,
    pub reason: String,
}

impl StuckItem {
    /// Bound to the download as well as the queue id, so a queue id reused
    /// for another download after the dry run is not confirmed.
    pub fn item(&self) -> String {
        format!("queue {} {}", self.id, self.download_id)
    }
}

#[orca_struct]
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WedgedCommand {
    pub id: i64,
    pub name: String,
    pub started: String,
    pub minutes_running: i64,
}

#[orca_struct]
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct QueueReport {
    /// Torrents with no peers that will never finish.
    pub stuck: Vec<StuckItem>,
    /// Completed downloads waiting to import.
    pub import_pending: usize,
    /// Library rescans running longer than the threshold. A started command
    /// cannot be cancelled over the API; while one runs, imports wait.
    pub wedged_rescans: Vec<WedgedCommand>,
    /// Plan items (`queue <id> <downloadId>`) to echo back as `items` on execute.
    pub items: Vec<String>,
    /// Stuck items removed from the client and blocklisted (execute only).
    pub removed: Vec<i64>,
    /// Confirmed items no longer planned; not acted on.
    pub skipped: Vec<String>,
    pub dry_run: bool,
}

fn text_of(v: &Value) -> String {
    let mut out = Vec::new();
    for key in ["errorMessage", "status", "trackedDownloadStatus"] {
        if let Some(s) = v.get(key).and_then(Value::as_str) {
            out.push(s.to_lowercase());
        }
    }
    for m in v
        .get("statusMessages")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
    {
        for msg in m
            .get("messages")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
        {
            if let Some(s) = msg.as_str() {
                out.push(s.to_lowercase());
            }
        }
    }
    out.join(" ")
}

/// A torrent stalled with no connections, or one that never received metadata
/// (size 0 with bytes still left).
pub fn stuck_reason(item: &Value) -> Option<String> {
    if item.get("protocol").and_then(Value::as_str) != Some("torrent") {
        return None;
    }
    let text = text_of(item);
    let size = item.get("size").and_then(Value::as_f64).unwrap_or(0.0);
    let left = item.get("sizeleft").and_then(Value::as_f64).unwrap_or(0.0);
    if text.contains("stalled") && text.contains("no connections") {
        Some("stalled with no connections".into())
    } else if size == 0.0 && (left > 0.0 || text.contains("metadata")) {
        Some("zero-byte torrent (no metadata)".into())
    } else {
        None
    }
}

fn records(queue: &Value) -> Vec<Value> {
    queue
        .get("records")
        .or(Some(queue))
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default()
}

#[cfg(test)]
pub fn import_pending(queue: &Value) -> usize {
    records(queue)
        .iter()
        .filter(|r| r.get("trackedDownloadState").and_then(Value::as_str) == Some("importPending"))
        .count()
}

/// Rescan commands still `started` after `threshold_min` minutes. `now` and
/// `started` are RFC 3339.
pub fn wedged_rescans(commands: &Value, now: i64, threshold_min: i64) -> Vec<WedgedCommand> {
    commands
        .as_array()
        .into_iter()
        .flatten()
        .filter(|c| c.get("status").and_then(Value::as_str) == Some("started"))
        .filter_map(|c| {
            let name = c.get("name").and_then(Value::as_str)?;
            if !name.contains("Rescan") && name != "RefreshMonitoredDownloads" {
                return None;
            }
            let started = c.get("started").and_then(Value::as_str)?;
            let t = plugin_toolkit::time::Timestamp::parse_rfc3339(started).ok()?;
            let minutes = (now - t.unix_seconds()) / 60;
            (minutes >= threshold_min).then(|| WedgedCommand {
                id: c.get("id").and_then(Value::as_i64).unwrap_or(0),
                name: name.to_string(),
                started: started.to_string(),
                minutes_running: minutes,
            })
        })
        .collect()
}

/// Every queue record, page by page.
async fn queue_records(c: &Client) -> Result<Vec<Value>, ArrError> {
    const PAGE: usize = 500;
    let mut out = Vec::new();
    for page in 1.. {
        let v = c
            .get_value(&format!("/queue?page={page}&pageSize={PAGE}"))
            .await?;
        let batch = records(&v);
        let total = v
            .get("totalRecords")
            .and_then(Value::as_u64)
            .map(|t| t as usize);
        let n = batch.len();
        out.extend(batch);
        // A bare-array response (older APIs) is unpaged.
        if n < PAGE || total.is_some_and(|t| out.len() >= t) || v.is_array() {
            break;
        }
    }
    Ok(out)
}

/// Stuck items older than `min_age_min`, one per download: a season pack is one
/// torrent behind many queue records. A record with no `added` time is skipped
/// rather than guessed young or old.
pub fn stuck_items(records: &[Value], now: i64, min_age_min: i64) -> Vec<StuckItem> {
    let mut seen = std::collections::BTreeSet::new();
    records
        .iter()
        .filter_map(|r| {
            let reason = stuck_reason(r)?;
            let added = r.get("added").and_then(Value::as_str)?;
            let t = plugin_toolkit::time::Timestamp::parse_rfc3339(added).ok()?;
            if (now - t.unix_seconds()) / 60 < min_age_min {
                return None;
            }
            let id = r.get("id")?.as_i64()?;
            let key = r
                .get("downloadId")
                .and_then(Value::as_str)
                .map(str::to_string)
                .unwrap_or_else(|| format!("id:{id}"));
            seen.insert(key.clone()).then(|| StuckItem {
                id,
                download_id: key,
                title: r.get("title").and_then(Value::as_str).unwrap_or("").into(),
                reason,
            })
        })
        .collect()
}

fn is_not_found(e: &ArrError) -> bool {
    matches!(
        e,
        ArrError::Http(plugin_toolkit::http::HttpError::Status { status: 404, .. })
    )
}

pub async fn queue_report(
    c: &Client,
    threshold_min: i64,
    min_age_min: i64,
    now: i64,
    execute: bool,
    items: &[String],
) -> Result<QueueReport, ArrError> {
    let records = queue_records(c).await?;
    let stuck = stuck_items(&records, now, min_age_min);
    let commands = c.get_value("/command").await?;
    let planned: Vec<String> = stuck.iter().map(StuckItem::item).collect();
    let mut removed = Vec::new();
    let mut skipped = Vec::new();
    if execute {
        let (kept, s) = confirm("queue.recover", &planned, items)?;
        skipped = s;
        for s in stuck.iter().filter(|s| kept.contains(&s.item())) {
            // Blocklisting makes the app search again, where the usenet
            // preference applies. A 404 means it already left the queue.
            match c
                .delete(
                    &format!("/queue/{}", s.id),
                    &[("removeFromClient", "true"), ("blocklist", "true")],
                )
                .await
            {
                Ok(()) => removed.push(s.id),
                Err(e) if is_not_found(&e) => {}
                Err(e) => return Err(e),
            }
        }
    }
    Ok(QueueReport {
        import_pending: records
            .iter()
            .filter(|r| {
                r.get("trackedDownloadState").and_then(Value::as_str) == Some("importPending")
            })
            .count(),
        wedged_rescans: wedged_rescans(&commands, now, threshold_min),
        stuck,
        items: planned,
        removed,
        skipped,
        dry_run: !execute,
    })
}

// ── §4 root folders ─────────────────────────────────────────────────────────

#[orca_struct]
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RootFolderStatus {
    pub path: String,
    /// Absent when the app did not report it.
    pub accessible: Option<bool>,
    pub total_bytes: Option<u64>,
    pub problem: Option<String>,
}

/// A network-backed root reporting less than `min_total_bytes` is the empty
/// local directory left when the app started before its mount was ready.
pub fn assess_root_folders(roots: &Value, min_total_bytes: Option<u64>) -> Vec<RootFolderStatus> {
    roots
        .as_array()
        .into_iter()
        .flatten()
        .map(|r| {
            let path = r.get("path").and_then(Value::as_str).unwrap_or("").to_string();
            let accessible = r.get("accessible").and_then(Value::as_bool);
            let total = r.get("totalSpace").and_then(Value::as_u64);
            let problem = if accessible.is_none() {
                Some(format!("{path} did not report whether it is accessible; status unknown"))
            } else if accessible == Some(false) {
                Some(format!("{path} is missing or not accessible"))
            } else {
                match (min_total_bytes, total) {
                    (Some(min), Some(t)) if t < min => Some(format!(
                        "{path} reports {t} bytes total, under the expected {min}: the network mount is likely absent in the container; restart it once the host mount is up"
                    )),
                    _ => None,
                }
            };
            RootFolderStatus { path, accessible, total_bytes: total, problem }
        })
        .collect()
}

pub async fn root_folders(
    c: &Client,
    min_total_bytes: Option<u64>,
) -> Result<Vec<RootFolderStatus>, ArrError> {
    Ok(assess_root_folders(
        &c.get_value("/rootfolder").await?,
        min_total_bytes,
    ))
}

pub fn now_unix() -> i64 {
    plugin_toolkit::time::Timestamp::now().unix_seconds()
}

#[cfg(test)]
mod tests {
    use super::*;
    use plugin_toolkit::serde_json::json;

    #[test]
    fn delay_profile_drift() {
        let (_, c) = desired(
            &json!({"id": 1, "preferredProtocol": "usenet", "torrentDelay": 0, "enableTorrent": true}),
            60,
        );
        assert_eq!(c, vec!["torrentDelay 0 -> 60 min"]);
        let (w, c) = desired(
            &json!({"id": 1, "preferredProtocol": "torrent", "torrentDelay": 90, "tags": [3]}),
            60,
        );
        assert_eq!(c.len(), 1);
        assert_eq!(w["tags"], json!([3]));
        let (_, c) = desired(
            &json!({"preferredProtocol": "usenet", "torrentDelay": 0, "enableTorrent": false}),
            60,
        );
        assert!(c.is_empty());
    }

    #[test]
    fn stuck_torrents() {
        let stalled = json!({"protocol": "torrent", "size": 100.0, "sizeleft": 100.0, "status": "warning",
            "statusMessages": [{"messages": ["The download is stalled with no connections"]}]});
        assert_eq!(
            stuck_reason(&stalled).unwrap(),
            "stalled with no connections"
        );
        let zero = json!({"protocol": "torrent", "size": 0, "sizeleft": 5});
        assert!(stuck_reason(&zero).unwrap().contains("zero-byte"));
        assert!(stuck_reason(&json!({"protocol": "usenet", "size": 0, "sizeleft": 5})).is_none());
        assert!(stuck_reason(&json!({"protocol": "torrent", "size": 9, "sizeleft": 5})).is_none());
    }

    #[test]
    fn import_pending_and_wedged_rescans() {
        let q = json!({"records": [{"trackedDownloadState": "importPending"}, {"trackedDownloadState": "downloading"}]});
        assert_eq!(import_pending(&q), 1);
        let now = plugin_toolkit::time::Timestamp::parse_rfc3339("2026-10-10T12:00:00Z")
            .unwrap()
            .unix_seconds();
        let cmds = json!([
            {"id": 1, "name": "RescanFolders", "status": "started", "started": "2026-10-10T10:30:00Z"},
            {"id": 2, "name": "RescanFolders", "status": "started", "started": "2026-10-10T11:55:00Z"},
            {"id": 3, "name": "RescanFolders", "status": "completed", "started": "2026-10-10T08:00:00Z"},
            {"id": 4, "name": "MoviesSearch", "status": "started", "started": "2026-10-10T08:00:00Z"}
        ]);
        let w = wedged_rescans(&cmds, now, 60);
        assert_eq!(w.len(), 1);
        assert_eq!((w[0].id, w[0].minutes_running), (1, 90));
    }

    #[test]
    fn root_folders_flag_missing_and_shrunken_mounts() {
        let r = assess_root_folders(
            &json!([
                {"path": "/data/media", "accessible": true, "totalSpace": 356_000_000_000u64},
                {"path": "/data/4k", "accessible": false},
                {"path": "/data/ok", "accessible": true, "totalSpace": 50_000_000_000_000u64}
            ]),
            Some(10_000_000_000_000),
        );
        assert!(r[0].problem.as_ref().unwrap().contains("network mount"));
        assert!(r[1].problem.as_ref().unwrap().contains("not accessible"));
        assert!(r[2].problem.is_none());
    }

    use wiremock::matchers::{method, path};
    use wiremock::{Mock, MockServer, ResponseTemplate};

    async fn arr(profiles: Value) -> (MockServer, Client) {
        let s = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/api/v3/delayprofile"))
            .respond_with(ResponseTemplate::new(200).set_body_json(profiles))
            .mount(&s)
            .await;
        Mock::given(method("PUT"))
            .respond_with(ResponseTemplate::new(202))
            .mount(&s)
            .await;
        let c = Client::new(crate::Config::new(s.uri(), "k", crate::Flavor::Radarr));
        (s, c)
    }

    async fn puts(s: &MockServer) -> usize {
        s.received_requests()
            .await
            .unwrap()
            .iter()
            .filter(|r| r.method.as_str() == "PUT")
            .count()
    }

    #[tokio::test]
    async fn delay_profile_dry_run_writes_nothing() {
        let (s, c) =
            arr(json!([{"id": 1, "preferredProtocol": "usenet", "torrentDelay": 0}])).await;
        let r = delay_profile_sync(&c, 60, false, &[]).await.unwrap();
        assert!(r.dry_run && !r.changed);
        assert_eq!(r.profiles[0].changes.len(), 1);
        assert_eq!(puts(&s).await, 0);
    }

    #[tokio::test]
    async fn delay_profile_execute_verifies_the_write() {
        let (s, c) =
            arr(json!([{"id": 1, "preferredProtocol": "usenet", "torrentDelay": 0}])).await;
        let err = delay_profile_sync(&c, 60, true, &["delay_profile 1".into()])
            .await
            .unwrap_err();
        assert!(err.to_string().contains("did not take"), "{err}");
        assert_eq!(puts(&s).await, 1);
    }

    fn stalled(id: i64, download: &str, added: &str) -> Value {
        json!({"id": id, "downloadId": download, "protocol": "torrent", "size": 9, "sizeleft": 9,
               "added": added, "statusMessages": [{"messages": ["stalled with no connections"]}]})
    }

    #[test]
    fn stuck_items_need_age_and_dedupe_by_download() {
        let now = plugin_toolkit::time::Timestamp::parse_rfc3339("2026-10-10T12:00:00Z")
            .unwrap()
            .unix_seconds();
        let recs = vec![
            stalled(1, "A", "2026-10-10T09:00:00Z"),
            stalled(2, "A", "2026-10-10T09:00:00Z"),
            stalled(3, "B", "2026-10-10T11:50:00Z"),
            json!({"id": 4, "protocol": "torrent", "size": 0, "sizeleft": 5}),
        ];
        let s = stuck_items(&recs, now, 60);
        assert_eq!(s.iter().map(|s| s.id).collect::<Vec<_>>(), vec![1]);
    }

    async fn queue_server(records: Value) -> MockServer {
        use wiremock::matchers::query_param;
        let s = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/api/v3/queue"))
            .and(query_param("page", "1"))
            .respond_with(
                ResponseTemplate::new(200)
                    .set_body_json(json!({"totalRecords": 2, "records": records})),
            )
            .mount(&s)
            .await;
        Mock::given(method("GET"))
            .and(path("/api/v3/command"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!([])))
            .mount(&s)
            .await;
        Mock::given(method("DELETE"))
            .and(path("/api/v3/queue/1"))
            .respond_with(ResponseTemplate::new(200))
            .mount(&s)
            .await;
        Mock::given(method("DELETE"))
            .and(path("/api/v3/queue/2"))
            .respond_with(ResponseTemplate::new(404))
            .mount(&s)
            .await;
        s
    }

    async fn deletes(s: &MockServer) -> Vec<String> {
        s.received_requests()
            .await
            .unwrap()
            .iter()
            .filter(|r| r.method.as_str() == "DELETE")
            .map(|r| format!("{}?{}", r.url.path(), r.url.query().unwrap_or("")))
            .collect()
    }

    #[tokio::test]
    async fn queue_recover_dry_run_deletes_nothing_execute_blocklists_and_tolerates_404() {
        let recs = json!([
            stalled(1, "A", "2026-10-10T09:00:00Z"),
            stalled(2, "B", "2026-10-10T09:00:00Z")
        ]);
        let now = plugin_toolkit::time::Timestamp::parse_rfc3339("2026-10-10T12:00:00Z")
            .unwrap()
            .unix_seconds();
        let s = queue_server(recs.clone()).await;
        let c = Client::new(crate::Config::new(s.uri(), "k", crate::Flavor::Radarr));
        let dry = queue_report(&c, 60, 60, now, false, &[]).await.unwrap();
        assert_eq!(dry.stuck.len(), 2);
        assert!(dry.removed.is_empty() && deletes(&s).await.is_empty());
        assert!(queue_report(&c, 60, 60, now, true, &[]).await.is_err());
        let stale = "queue 1 OTHER".to_string();
        let mut items = dry.items.clone();
        items.push(stale);
        let done = queue_report(&c, 60, 60, now, true, &items).await.unwrap();
        assert_eq!(done.removed, vec![1]);
        assert_eq!(
            done.skipped,
            vec!["skipped queue 1 OTHER: no longer planned"]
        );
        let d = deletes(&s).await;
        assert_eq!(d.len(), 2);
        assert!(d[0].starts_with("/api/v3/queue/1?"));
        assert!(
            d[0].contains("removeFromClient=true") && d[0].contains("blocklist=true"),
            "{d:?}"
        );
    }

    #[tokio::test]
    async fn queue_records_paginate() {
        use wiremock::matchers::query_param;
        let s = MockServer::start().await;
        let page = |n: usize, start: usize| json!({"totalRecords": 600, "records": (start..start + n).map(|i| json!({"id": i})).collect::<Vec<_>>()});
        Mock::given(method("GET"))
            .and(path("/api/v3/queue"))
            .and(query_param("page", "1"))
            .respond_with(ResponseTemplate::new(200).set_body_json(page(500, 0)))
            .mount(&s)
            .await;
        Mock::given(method("GET"))
            .and(path("/api/v3/queue"))
            .and(query_param("page", "2"))
            .respond_with(ResponseTemplate::new(200).set_body_json(page(100, 500)))
            .mount(&s)
            .await;
        let c = Client::new(crate::Config::new(s.uri(), "k", crate::Flavor::Radarr));
        assert_eq!(queue_records(&c).await.unwrap().len(), 600);
    }

    #[tokio::test]
    async fn delay_sync_confirms_items_skips_idless_and_rejects_negative() {
        let s = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/api/v3/delayprofile"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!([
                {"id": 1, "preferredProtocol": "torrent", "torrentDelay": 0},
                {"id": 2, "preferredProtocol": "torrent", "torrentDelay": 0},
                {"preferredProtocol": "torrent", "torrentDelay": 0}
            ])))
            .mount(&s)
            .await;
        Mock::given(method("PUT"))
            .respond_with(ResponseTemplate::new(202).set_body_json(json!({})))
            .mount(&s)
            .await;
        let c = Client::new(crate::Config::new(s.uri(), "k", crate::Flavor::Radarr));
        assert!(delay_profile_sync(&c, -1, false, &[]).await.is_err());
        let dry = delay_profile_sync(&c, 60, false, &[]).await.unwrap();
        assert_eq!(dry.items, vec!["delay_profile 1", "delay_profile 2"]);
        assert_eq!(dry.profiles.len(), 2);
        assert!(delay_profile_sync(&c, 60, true, &[]).await.is_err());
        // Only profile 1 confirmed; the mock still reports drift, so the
        // re-read flags it, and profile 2 is never written.
        let err = delay_profile_sync(&c, 60, true, &["delay_profile 1".into()])
            .await
            .unwrap_err()
            .to_string();
        assert!(err.contains("[1]"), "{err}");
        let puts: Vec<String> = s
            .received_requests()
            .await
            .unwrap()
            .iter()
            .filter(|r| r.method.as_str() == "PUT")
            .map(|r| r.url.path().to_string())
            .collect();
        assert_eq!(puts, vec!["/api/v3/delayprofile/1"]);
    }
}
