use std::collections::BTreeMap;

use plugin_toolkit::http::{Client as HttpClient, HttpError};
use plugin_toolkit::secrets::Secret;
use plugin_toolkit::serde::Deserialize;
use plugin_toolkit::serde_json::Value;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Flavor {
    Sonarr,
    Radarr,
    Prowlarr,
    Lidarr,
    Readarr,
}

impl Flavor {
    pub fn api_version(self) -> &'static str {
        match self {
            Self::Sonarr | Self::Radarr => "v3",
            Self::Lidarr | Self::Prowlarr | Self::Readarr => "v1",
        }
    }

    pub fn grabs_downloads(self) -> bool {
        self != Self::Prowlarr
    }

    pub fn has_queue_tracking(self) -> bool {
        matches!(self, Self::Sonarr | Self::Radarr)
    }
}

#[derive(Debug, Clone)]
pub struct ArrConfig {
    pub base_url: String,
    pub api_key: Secret<String>,
    pub flavor: Flavor,
}

impl ArrConfig {
    pub fn new(base_url: impl Into<String>, api_key: impl Into<String>, flavor: Flavor) -> Self {
        Self {
            base_url: base_url.into(),
            api_key: Secret::new(api_key.into()),
            flavor,
        }
    }
}

#[derive(Debug, Clone, Deserialize)]
#[serde(crate = "plugin_toolkit::serde", rename_all = "camelCase")]
pub struct HealthIssue {
    #[serde(default)]
    pub source: Option<String>,
    #[serde(rename = "type", default)]
    pub kind: Option<String>,
    #[serde(default)]
    pub message: Option<String>,
    #[serde(default)]
    pub wiki_url: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(crate = "plugin_toolkit::serde", rename_all = "camelCase")]
pub struct DelayProfile {
    #[serde(default)]
    pub id: Option<i64>,
    #[serde(default)]
    pub enable_usenet: bool,
    #[serde(default)]
    pub enable_torrent: bool,
    #[serde(default)]
    pub preferred_protocol: Option<String>,
    #[serde(default)]
    pub usenet_delay: i64,
    #[serde(default)]
    pub torrent_delay: i64,
}

impl DelayProfile {
    pub fn usenet_preference_is_ineffective(&self) -> bool {
        self.enable_usenet
            && self.enable_torrent
            && self.preferred_protocol.as_deref() == Some("usenet")
            && self.torrent_delay <= self.usenet_delay
    }
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(crate = "plugin_toolkit::serde", rename_all = "camelCase")]
pub struct QueueStatusMessage {
    #[serde(default)]
    pub messages: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(crate = "plugin_toolkit::serde", rename_all = "camelCase")]
pub struct QueueRecord {
    #[serde(default)]
    pub id: Option<i64>,
    #[serde(default)]
    pub title: Option<String>,
    #[serde(default)]
    pub tracked_download_status: Option<String>,
    #[serde(default)]
    pub tracked_download_state: Option<String>,
    #[serde(default)]
    pub status_messages: Vec<QueueStatusMessage>,
    #[serde(default)]
    pub error_message: Option<String>,
    #[serde(default)]
    pub added: Option<String>,
}

#[derive(Debug, Deserialize)]
#[serde(crate = "plugin_toolkit::serde")]
struct QueuePage {
    #[serde(default)]
    records: Vec<QueueRecord>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct StuckQueueItem {
    pub record: QueueRecord,
    pub age_hours: f64,
    pub reasons: Vec<String>,
}

const STUCK_STATES: [&str; 3] = ["importPending", "importBlocked", "failedPending"];

pub fn stuck_queue_items(
    records: &[QueueRecord],
    now_secs: i64,
    older_than_hours: f64,
) -> Vec<StuckQueueItem> {
    records
        .iter()
        .filter_map(|r| {
            let added = plugin_toolkit::time::Timestamp::parse_rfc3339(r.added.as_deref()?).ok()?;
            let age_hours = (now_secs - added.unix_seconds()) as f64 / 3600.0;
            if age_hours < older_than_hours {
                return None;
            }
            let mut reasons = Vec::new();
            if let Some(status) = r
                .tracked_download_status
                .as_deref()
                .filter(|s| s.eq_ignore_ascii_case("warning") || s.eq_ignore_ascii_case("error"))
            {
                reasons.push(format!("trackedDownloadStatus={status}"));
            }
            if let Some(state) = r
                .tracked_download_state
                .as_deref()
                .filter(|s| STUCK_STATES.iter().any(|t| t.eq_ignore_ascii_case(s)))
            {
                reasons.push(format!("trackedDownloadState={state}"));
            }
            if reasons.is_empty() {
                return None;
            }
            reasons.extend(
                r.status_messages
                    .iter()
                    .flat_map(|m| m.messages.iter().cloned())
                    .chain(r.error_message.clone()),
            );
            Some(StuckQueueItem {
                record: r.clone(),
                age_hours,
                reasons,
            })
        })
        .collect()
}

#[derive(Debug, Clone, Deserialize)]
#[serde(crate = "plugin_toolkit::serde", rename_all = "camelCase")]
pub struct IndexerStatus {
    #[serde(default)]
    pub indexer_id: Option<i64>,
    #[serde(default)]
    pub disabled_till: Option<String>,
    #[serde(default)]
    pub most_recent_failure: Option<String>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(crate = "plugin_toolkit::serde", rename_all = "camelCase")]
pub struct SystemStatus {
    #[serde(default)]
    pub app_name: Option<String>,
    #[serde(default)]
    pub version: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(crate = "plugin_toolkit::serde", from = "RawDownloadClient")]
pub struct ArrDownloadClient {
    pub enable: bool,
    pub target: Option<String>,
    pub category: Option<String>,
}

#[derive(Deserialize)]
#[serde(crate = "plugin_toolkit::serde")]
struct RawDownloadClient {
    #[serde(default)]
    enable: Option<bool>,
    #[serde(default)]
    fields: Vec<RawField>,
}

#[derive(Deserialize)]
#[serde(crate = "plugin_toolkit::serde")]
struct RawField {
    name: String,
    #[serde(default)]
    value: Option<Value>,
}

pub const CATEGORY_FIELDS: &[&str] = &[
    "movieCategory",
    "tvCategory",
    "musicCategory",
    "bookCategory",
];

impl From<RawDownloadClient> for ArrDownloadClient {
    fn from(raw: RawDownloadClient) -> Self {
        let field = |name: &str| -> Option<String> {
            let s = match raw.fields.iter().find(|f| f.name == name)?.value.as_ref()? {
                Value::String(s) => s.trim().to_string(),
                Value::Number(n) => n.to_string(),
                Value::Bool(b) => b.to_string(),
                _ => return None,
            };
            (!s.is_empty()).then_some(s)
        };
        let target = field("host").map(|host| {
            client_target(
                &host,
                field("port").as_deref(),
                field("useSsl").as_deref() == Some("true"),
                field("urlBase").as_deref(),
            )
        });
        ArrDownloadClient {
            enable: raw.enable.unwrap_or(true),
            target,
            category: CATEGORY_FIELDS.iter().find_map(|f| field(f)),
        }
    }
}

pub fn client_target(
    host: &str,
    port: Option<&str>,
    use_ssl: bool,
    url_base: Option<&str>,
) -> String {
    let host = host.trim().trim_end_matches('/').to_ascii_lowercase();
    let host = host
        .strip_prefix("https://")
        .or_else(|| host.strip_prefix("http://"))
        .unwrap_or(&host);
    let host = match host {
        "127.0.0.1" | "::1" | "[::1]" | "localhost" => "localhost",
        h => h,
    };
    let scheme = if use_ssl { "https" } else { "http" };
    let port = port.map(|p| format!(":{p}")).unwrap_or_default();
    let base = url_base
        .map(|b| b.trim_matches('/'))
        .filter(|b| !b.is_empty())
        .map(|b| format!("/{}", b.to_ascii_lowercase()))
        .unwrap_or_default();
    format!("{scheme}://{host}{port}{base}")
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CategoryClaim {
    pub consumer: String,
    pub target: String,
    pub category: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CategoryCollision {
    pub target: String,
    pub claims: Vec<CategoryClaim>,
}

pub fn category_claims(consumer: &str, clients: &[ArrDownloadClient]) -> Vec<CategoryClaim> {
    clients
        .iter()
        .filter(|c| c.enable)
        .filter_map(|c| {
            Some(CategoryClaim {
                consumer: consumer.to_string(),
                target: c.target.clone()?,
                category: c.category.clone().unwrap_or_default(),
            })
        })
        .collect()
}

pub fn category_collisions(claims: &[CategoryClaim]) -> Vec<CategoryCollision> {
    let mut groups: BTreeMap<(String, String), Vec<CategoryClaim>> = BTreeMap::new();
    for c in claims {
        groups
            .entry((c.target.clone(), c.category.to_lowercase()))
            .or_default()
            .push(c.clone());
    }
    groups
        .into_iter()
        .filter_map(|((target, _), mut claims)| {
            claims.sort_by(|a, b| a.consumer.cmp(&b.consumer));
            claims.dedup_by(|a, b| a.consumer == b.consumer);
            (claims.len() > 1).then_some(CategoryCollision { target, claims })
        })
        .collect()
}

#[derive(Clone)]
pub struct ArrClient {
    cfg: ArrConfig,
    http: HttpClient,
}

impl ArrClient {
    pub fn new(cfg: ArrConfig) -> Self {
        Self {
            cfg,
            http: HttpClient::new(),
        }
    }

    pub async fn health(&self) -> Result<Vec<HealthIssue>, HttpError> {
        self.get("/health").await
    }

    pub async fn indexer_status(&self) -> Result<Vec<IndexerStatus>, HttpError> {
        self.get("/indexerstatus").await
    }

    pub async fn system_status(&self) -> Result<SystemStatus, HttpError> {
        self.get("/system/status").await
    }

    pub async fn download_clients(&self) -> Result<Vec<ArrDownloadClient>, HttpError> {
        self.get("/downloadclient").await
    }

    pub async fn delay_profiles(&self) -> Result<Vec<DelayProfile>, HttpError> {
        self.get("/delayprofile").await
    }

    pub async fn queue(&self) -> Result<Vec<QueueRecord>, HttpError> {
        let page: QueuePage = self
            .get("/queue?page=1&pageSize=1000&includeUnknownSeriesItems=true&includeUnknownMovieItems=true")
            .await?;
        Ok(page.records)
    }

    async fn get<T: plugin_toolkit::serde::de::DeserializeOwned>(
        &self,
        tail: &str,
    ) -> Result<T, HttpError> {
        let url = format!(
            "{}/api/{}{tail}",
            self.cfg.base_url.trim_end_matches('/'),
            self.cfg.flavor.api_version()
        );
        self.http
            .get(url)
            .header("x-api-key", self.cfg.api_key.expose_secret().as_str())
            .header("accept", "application/json")
            .send()
            .await?
            .json::<T>()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use plugin_toolkit::serde_json::{self, json};
    use wiremock::matchers::{header, method, path};
    use wiremock::{Mock, MockServer, ResponseTemplate};

    async fn serve(flavor: Flavor, at: &str, body: Value) -> (MockServer, ArrClient) {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path(at))
            .and(header("x-api-key", "key"))
            .respond_with(ResponseTemplate::new(200).set_body_json(body))
            .mount(&server)
            .await;
        let client = ArrClient::new(ArrConfig::new(server.uri(), "key", flavor));
        (server, client)
    }

    #[tokio::test]
    async fn stuck_queue_flags_old_warning_and_import_pending_items() {
        let (_server, client) = serve(
            Flavor::Sonarr,
            "/api/v3/queue",
            json!({"records": [
                {"id": 1, "trackedDownloadStatus": "warning", "trackedDownloadState": "downloading",
                 "added": "2026-10-20T00:00:00Z",
                 "statusMessages": [{"messages": ["The download is stalled with no connections"]}]},
                {"id": 2, "trackedDownloadStatus": "ok", "trackedDownloadState": "importPending",
                 "added": "2026-10-19T00:00:00Z"},
                {"id": 3, "trackedDownloadStatus": "warning", "added": "2026-10-20T11:00:00Z"},
                {"id": 4, "trackedDownloadStatus": "ok", "trackedDownloadState": "downloading",
                 "added": "2026-10-01T00:00:00Z"}
            ]}),
        )
        .await;
        let records = client.queue().await.unwrap();
        let now = plugin_toolkit::time::Timestamp::parse_rfc3339("2026-10-20T12:00:00Z")
            .unwrap()
            .unix_seconds();
        let stuck = stuck_queue_items(&records, now, 6.0);
        let ids: Vec<i64> = stuck.iter().filter_map(|s| s.record.id).collect();
        assert_eq!(ids, vec![1, 2]);
        assert_eq!(stuck[0].age_hours, 12.0);
        assert_eq!(
            stuck[0].reasons,
            vec![
                "trackedDownloadStatus=warning".to_string(),
                "The download is stalled with no connections".to_string()
            ]
        );
    }

    #[test]
    fn flavor_api_versions() {
        assert_eq!(Flavor::Sonarr.api_version(), "v3");
        assert_eq!(Flavor::Radarr.api_version(), "v3");
        assert_eq!(Flavor::Lidarr.api_version(), "v1");
        assert_eq!(Flavor::Prowlarr.api_version(), "v1");
    }

    #[tokio::test]
    async fn health_parses_on_the_flavor_api_version() {
        let (_server, client) = serve(
            Flavor::Prowlarr,
            "/api/v1/health",
            json!([{"source": "IndexerStatusCheck", "type": "warning", "message": "down"}]),
        )
        .await;
        let issues = client.health().await.unwrap();
        assert_eq!(issues[0].source.as_deref(), Some("IndexerStatusCheck"));
        assert_eq!(issues[0].kind.as_deref(), Some("warning"));
    }

    #[tokio::test]
    async fn system_status_parses() {
        let (_server, client) = serve(
            Flavor::Sonarr,
            "/api/v3/system/status",
            json!({"appName": "Sonarr", "version": "4.0.0"}),
        )
        .await;
        let status = client.system_status().await.unwrap();
        assert_eq!(status.app_name.as_deref(), Some("Sonarr"));
        assert_eq!(status.version.as_deref(), Some("4.0.0"));
    }

    fn dc(host: &str, port: i64, field: &str, cat: &str, enable: bool) -> ArrDownloadClient {
        serde_json::from_value(json!({
            "enable": enable,
            "fields": [
                {"name": "host", "value": host},
                {"name": "port", "value": port},
                {"name": "username", "value": "admin"},
                {"name": "password", "value": "hunter2"},
                {"name": field, "value": cat},
                {"name": "movieImportedCategory", "value": "imported"}
            ]
        }))
        .unwrap()
    }

    #[test]
    fn credentials_are_not_retained() {
        let out = format!("{:?}", dc("qbit", 8080, "movieCategory", "radarr", true));
        assert!(!out.contains("hunter2") && !out.contains("admin"), "{out}");
    }

    #[test]
    fn shared_category_on_one_client_collides_and_keeps_configured_case() {
        let mut claims = category_claims(
            "radarr",
            &[dc("freyr", 8080, "movieCategory", "radarr", true)],
        );
        claims.extend(category_claims(
            "radarr-4k",
            &[dc("FREYR", 8080, "movieCategory", "Radarr", true)],
        ));
        claims.extend(category_claims(
            "sonarr",
            &[dc("freyr", 8080, "tvCategory", "sonarr", true)],
        ));
        let c = category_collisions(&claims);
        assert_eq!(c.len(), 1);
        assert_eq!(c[0].target, "http://freyr:8080");
        let cats: Vec<(&str, &str)> = c[0]
            .claims
            .iter()
            .map(|c| (c.consumer.as_str(), c.category.as_str()))
            .collect();
        assert_eq!(cats, vec![("radarr", "radarr"), ("radarr-4k", "Radarr")]);
    }

    #[test]
    fn distinct_clients_or_disabled_entries_do_not_collide() {
        let mut claims = category_claims(
            "radarr",
            &[dc("freyr", 8080, "movieCategory", "radarr", true)],
        );
        claims.extend(category_claims(
            "radarr-4k",
            &[dc("freyr", 8081, "movieCategory", "radarr", true)],
        ));
        claims.extend(category_claims(
            "radarr-old",
            &[dc("freyr", 8080, "movieCategory", "radarr", false)],
        ));
        assert!(category_collisions(&claims).is_empty());
    }

    #[test]
    fn empty_categories_collide_as_empty_string() {
        let mut claims = category_claims("radarr", &[dc("qbit", 8080, "movieCategory", "", true)]);
        claims.extend(category_claims(
            "sonarr",
            &[dc("qbit", 8080, "tvCategory", " ", true)],
        ));
        let c = category_collisions(&claims);
        assert_eq!(c.len(), 1);
        assert!(c[0].claims.iter().all(|c| c.category.is_empty()));
    }

    #[test]
    fn only_listed_category_fields_count() {
        assert_eq!(
            dc("h", 1, "musicCategory", "lidarr", true).category.as_deref(),
            Some("lidarr")
        );
        assert_eq!(dc("h", 1, "someOtherCategory", "x", true).category, None);
    }

    #[test]
    fn target_normalization() {
        assert_eq!(
            client_target("LocalHost", Some("8080"), false, None),
            "http://localhost:8080"
        );
        assert_eq!(
            client_target("127.0.0.1", Some("8080"), false, Some("/")),
            "http://localhost:8080"
        );
        assert_eq!(
            client_target("qbit", Some("443"), true, Some("/QB/")),
            "https://qbit:443/qb"
        );
    }

    #[test]
    fn config_debug_redacts_the_api_key() {
        let dbg = format!(
            "{:?}",
            ArrConfig::new("http://x", "s3cr3tkey", Flavor::Radarr)
        );
        assert!(!dbg.contains("s3cr3tkey"), "{dbg}");
    }

    #[test]
    fn usenet_preference_without_torrent_delay_is_ineffective() {
        let profile = |pref: &str, torrent: bool, ud: i64, td: i64| DelayProfile {
            id: Some(1),
            enable_usenet: true,
            enable_torrent: torrent,
            preferred_protocol: Some(pref.into()),
            usenet_delay: ud,
            torrent_delay: td,
        };
        assert!(profile("usenet", true, 0, 0).usenet_preference_is_ineffective());
        assert!(profile("usenet", true, 30, 30).usenet_preference_is_ineffective());
        assert!(!profile("usenet", true, 0, 60).usenet_preference_is_ineffective());
        assert!(!profile("torrent", true, 0, 0).usenet_preference_is_ineffective());
        assert!(!profile("usenet", false, 0, 0).usenet_preference_is_ineffective());
    }
}
