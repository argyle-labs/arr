mod client;

use std::marker::PhantomData;

use plugin_toolkit::anyhow::{Result, anyhow};
use plugin_toolkit::contract::BoxFuture;
use plugin_toolkit::contract::config::OrcaEnv;
use plugin_toolkit::contract::diagnostics::{
    DiagnoseArgs, DiagnosticsProvider, Finding, FindingKind, Severity, finding,
};
use plugin_toolkit::instances::{InstanceConfig, PluginInstance, instances};
use plugin_toolkit::plugin::PluginServer;
use plugin_toolkit::secrets::get_required;
use plugin_toolkit::serde::Deserialize;
use plugin_toolkit::service::{
    Routes, Runtime, ServiceBackend, ServiceCapability, ServiceError, ServiceStatus, WorkloadSpec,
};
use plugin_toolkit::tool_manifest::minimal_ctx;

pub use client::*;

pub trait App:
    Clone + Default + std::fmt::Debug + Send + Sync + plugin_toolkit::schemars::JsonSchema + 'static
{
    const PLUGIN: &'static str;
    const FLAVOR: Flavor;
    const DEFAULT_PORT: u16;
}

macro_rules! apps {
    ($($app:ident = $plugin:literal, $port:literal;)*) => {$(
        #[derive(Debug, Clone, Default, plugin_toolkit::schemars::JsonSchema)]
        #[schemars(crate = "plugin_toolkit::schemars")]
        pub struct $app;

        impl App for $app {
            const PLUGIN: &'static str = $plugin;
            const FLAVOR: Flavor = Flavor::$app;
            const DEFAULT_PORT: u16 = $port;
        }
    )*};
}

apps! {
    Sonarr = "sonarr", 8989;
    Radarr = "radarr", 7878;
    Prowlarr = "prowlarr", 9696;
    Lidarr = "lidarr", 8686;
    Readarr = "readarr", 8787;
}

#[derive(Debug, Clone, Deserialize, plugin_toolkit::schemars::JsonSchema)]
#[serde(crate = "plugin_toolkit::serde")]
#[schemars(crate = "plugin_toolkit::schemars")]
pub struct ArrInstance<A: App> {
    pub base_url: String,
    #[serde(skip)]
    #[schemars(skip)]
    app: PhantomData<A>,
}

impl<A: App> InstanceConfig for ArrInstance<A> {
    const PLUGIN: &'static str = A::PLUGIN;
}

fn enabled<A: App>() -> Result<Vec<PluginInstance<ArrInstance<A>>>> {
    let mut ctx = minimal_ctx(OrcaEnv::default());
    ctx.set_plugin_principal(A::PLUGIN);
    Ok(instances::<ArrInstance<A>>(&ctx)?
        .into_iter()
        .filter(|i| i.enabled)
        .collect())
}

fn connect<A: App>(instance: &PluginInstance<ArrInstance<A>>) -> Result<ArrClient> {
    let key = instance
        .secrets
        .get("api_key")
        .ok_or_else(|| anyhow!("instance `{}` has no `api_key` secret", instance.name))?;
    let api_key = get_required(&key.path.to_string())?;
    Ok(ArrClient::new(ArrConfig {
        base_url: instance.config.base_url.clone(),
        api_key,
        flavor: A::FLAVOR,
    }))
}

fn client_named<A: App>(name: &str) -> Result<ArrClient> {
    let instance = enabled::<A>()?
        .into_iter()
        .find(|i| i.name == name)
        .ok_or_else(|| anyhow!("no enabled {} instance named `{name}`", A::PLUGIN))?;
    connect(&instance)
}

pub fn serve<A: App>() -> Result<()> {
    PluginServer::named(A::PLUGIN, plugin_toolkit::plugin_version!())
        .service(ArrServiceBackend::<A>::default())
        .diagnostics(ArrDiagnostics::<A>::default())
        .instance_config::<ArrInstance<A>>()
        .serve()
}

#[derive(Debug, Clone, Default)]
pub struct ArrServiceBackend<A> {
    app: PhantomData<A>,
}

impl<A: App> ServiceBackend for ArrServiceBackend<A> {
    fn provider(&self) -> &str {
        A::PLUGIN
    }

    fn runtimes(&self) -> Vec<Runtime> {
        vec![Runtime::Docker, Runtime::Podman, Runtime::Lxc, Runtime::Vm]
    }

    fn capabilities(&self) -> Vec<ServiceCapability> {
        vec![ServiceCapability::Status]
    }

    fn default_port(&self) -> u16 {
        A::DEFAULT_PORT
    }

    fn data_paths(&self) -> Vec<String> {
        vec!["/config".to_string()]
    }

    fn workload_spec<'a>(
        &'a self,
        _runtime: Runtime,
        _instance: &'a str,
        _routes: &'a Routes,
    ) -> BoxFuture<'a, Result<WorkloadSpec, ServiceError>> {
        Box::pin(async move { Err(ServiceError::unimplemented("workload_spec")) })
    }

    fn configure<'a>(
        &'a self,
        _instance: &'a str,
        _routes: &'a Routes,
        _config: &'a str,
    ) -> BoxFuture<'a, Result<(), ServiceError>> {
        Box::pin(async move { Err(ServiceError::unimplemented("configure")) })
    }

    fn status<'a>(
        &'a self,
        instance: &'a str,
        _routes: &'a Routes,
    ) -> BoxFuture<'a, Result<ServiceStatus, ServiceError>> {
        Box::pin(async move {
            let client = client_named::<A>(instance)
                .map_err(|e| ServiceError::Other(format!("{e:#}")))?;
            let status = client
                .system_status()
                .await
                .map_err(|e| ServiceError::Transport(e.to_string()))?;
            Ok(ServiceStatus {
                healthy: true,
                detail: format!(
                    "{} {}",
                    status.app_name.as_deref().unwrap_or(A::PLUGIN),
                    status.version.as_deref().unwrap_or("unknown")
                ),
                ..Default::default()
            })
        })
    }
}

const UNREACHABLE: &str = "unreachable";
const HEALTH: &str = "health";
const STUCK_QUEUE: &str = "stuck-queue";
const USENET_PREFERENCE: &str = "usenet-preference";
const CATEGORY_COLLISION: &str = "category-collision";
const INDEXER_BACKOFF: &str = "indexer-backoff";
const STUCK_AFTER_HOURS: f64 = 6.0;

#[derive(Debug, Clone, Default)]
pub struct ArrDiagnostics<A> {
    app: PhantomData<A>,
}

impl<A: App> DiagnosticsProvider for ArrDiagnostics<A> {
    fn name(&self) -> &str {
        A::PLUGIN
    }

    fn kinds(&self) -> Vec<FindingKind> {
        kinds(A::FLAVOR).into_iter().map(FindingKind::from).collect()
    }

    fn diagnose(&self, _args: DiagnoseArgs) -> BoxFuture<'_, Result<Vec<Finding>>> {
        Box::pin(async move {
            let mut reads = Vec::new();
            for instance in enabled::<A>()? {
                let client = connect(&instance);
                reads.push((instance.name, client));
            }
            Ok(diagnose(A::FLAVOR, reads, plugin_toolkit::time::now().unix_seconds()).await)
        })
    }
}

fn kinds(flavor: Flavor) -> Vec<&'static str> {
    let mut kinds = vec![UNREACHABLE, HEALTH];
    if flavor.has_queue_tracking() {
        kinds.push(STUCK_QUEUE);
    }
    if flavor.grabs_downloads() {
        kinds.extend([USENET_PREFERENCE, CATEGORY_COLLISION]);
    } else {
        kinds.push(INDEXER_BACKOFF);
    }
    kinds
}

async fn diagnose(
    flavor: Flavor,
    reads: Vec<(String, Result<ArrClient>)>,
    now_secs: i64,
) -> Vec<Finding> {
    let mut findings = Vec::new();
    let mut claims = Vec::new();
    for (name, client) in reads {
        match client {
            Ok(client) => {
                let mut audit = InstanceAudit {
                    name: &name,
                    findings: &mut findings,
                };
                audit.run(flavor, &client, now_secs, &mut claims).await;
            }
            Err(e) => findings.push(unreachable(&name, &format!("{e:#}"))),
        }
    }
    findings.extend(category_collisions(&claims).into_iter().map(|c| {
        let consumers: Vec<String> = c
            .claims
            .iter()
            .map(|c| format!("{} ({:?})", c.consumer, c.category))
            .collect();
        finding(
            CATEGORY_COLLISION,
            c.target,
            Severity::Warn,
            "instances share one download-client category, so each imports the others' grabs",
            consumers.join(", "),
        )
    }));
    findings
}

fn unreachable(name: &str, error: &str) -> Finding {
    finding(UNREACHABLE, name, Severity::Crit, "instance did not answer", error)
}

struct InstanceAudit<'a> {
    name: &'a str,
    findings: &'a mut Vec<Finding>,
}

impl InstanceAudit<'_> {
    fn read<T>(&mut self, result: Result<T, plugin_toolkit::http::HttpError>) -> Option<T> {
        result
            .map_err(|e| self.findings.push(unreachable(self.name, &e.to_string())))
            .ok()
    }

    fn push(&mut self, kind: &str, severity: Severity, cause: String, detail: String) {
        self.findings
            .push(finding(kind, self.name, severity, cause, detail));
    }

    async fn run(
        &mut self,
        flavor: Flavor,
        client: &ArrClient,
        now_secs: i64,
        claims: &mut Vec<CategoryClaim>,
    ) {
        let Some(issues) = self.read(client.health().await) else {
            return;
        };
        for issue in issues {
            let severity = match issue.kind.as_deref() {
                Some("error") => Severity::Crit,
                Some("warning") => Severity::Warn,
                _ => Severity::Info,
            };
            self.push(
                HEALTH,
                severity,
                issue.message.unwrap_or_default(),
                issue.wiki_url.unwrap_or_default(),
            );
        }
        if flavor.has_queue_tracking()
            && let Some(records) = self.read(client.queue().await)
        {
            for item in stuck_queue_items(&records, now_secs, STUCK_AFTER_HOURS) {
                self.push(
                    STUCK_QUEUE,
                    Severity::Warn,
                    format!(
                        "{} stuck for {:.0}h",
                        item.record.title.unwrap_or_default(),
                        item.age_hours
                    ),
                    item.reasons.join("; "),
                );
            }
        }
        if !flavor.grabs_downloads() {
            if let Some(statuses) = self.read(client.indexer_status().await) {
                for s in statuses.into_iter().filter(|s| s.disabled_till.is_some()) {
                    self.push(
                        INDEXER_BACKOFF,
                        Severity::Warn,
                        format!(
                            "indexer {} backed off until {}",
                            s.indexer_id.unwrap_or_default(),
                            s.disabled_till.unwrap_or_default()
                        ),
                        s.most_recent_failure.unwrap_or_default(),
                    );
                }
            }
            return;
        }
        if let Some(profiles) = self.read(client.delay_profiles().await) {
            for p in profiles.iter().filter(|p| p.usenet_preference_is_ineffective()) {
                self.push(
                    USENET_PREFERENCE,
                    Severity::Warn,
                    format!(
                        "delay profile {} prefers usenet but torrentDelay ({}m) <= usenetDelay ({}m)",
                        p.id.unwrap_or_default(),
                        p.torrent_delay,
                        p.usenet_delay
                    ),
                    String::new(),
                );
            }
        }
        if let Some(clients) = self.read(client.download_clients().await) {
            claims.extend(category_claims(self.name, &clients));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use plugin_toolkit::serde_json::json;
    use wiremock::matchers::{method, path};
    use wiremock::{Mock, MockServer, ResponseTemplate};

    async fn radarr(category: &str) -> MockServer {
        let server = MockServer::start().await;
        for (at, body) in [
            ("/api/v3/health", json!([{"type": "warning", "message": "indexers down"}])),
            ("/api/v3/queue", json!({"records": []})),
            (
                "/api/v3/delayprofile",
                json!([{"id": 1, "enableUsenet": true, "enableTorrent": true,
                        "preferredProtocol": "usenet", "usenetDelay": 0, "torrentDelay": 0}]),
            ),
            (
                "/api/v3/downloadclient",
                json!([{"enable": true, "fields": [
                    {"name": "host", "value": "qbit"}, {"name": "port", "value": 8080},
                    {"name": "movieCategory", "value": category}
                ]}]),
            ),
        ] {
            Mock::given(method("GET"))
                .and(path(at))
                .respond_with(ResponseTemplate::new(200).set_body_json(body))
                .mount(&server)
                .await;
        }
        server
    }

    fn client(server: &MockServer) -> Result<ArrClient> {
        Ok(ArrClient::new(ArrConfig::new(
            server.uri(),
            "key",
            Flavor::Radarr,
        )))
    }

    #[tokio::test]
    async fn diagnose_spans_instances_and_reports_unreachable_ones() {
        let main = radarr("radarr").await;
        let uhd = radarr("Radarr").await;
        let findings = diagnose(
            Flavor::Radarr,
            vec![
                ("radarr".into(), client(&main)),
                ("radarr-4k".into(), client(&uhd)),
                ("radarr-gone".into(), Err(anyhow!("no secret"))),
            ],
            0,
        )
        .await;
        let count = |kind: &str| findings.iter().filter(|f| f.kind.0 == kind).count();
        assert_eq!(count(HEALTH), 2);
        assert_eq!(count(USENET_PREFERENCE), 2);
        assert_eq!(count(CATEGORY_COLLISION), 1);
        assert_eq!(count(UNREACHABLE), 1);
    }

    #[test]
    fn prowlarr_declares_indexer_backoff_instead_of_grab_checks() {
        let prowlarr = kinds(Flavor::Prowlarr);
        assert!(prowlarr.contains(&INDEXER_BACKOFF));
        assert!(!prowlarr.contains(&CATEGORY_COLLISION));
        assert!(kinds(Flavor::Sonarr).contains(&STUCK_QUEUE));
        assert!(!kinds(Flavor::Lidarr).contains(&STUCK_QUEUE));
    }

    #[test]
    fn service_backend_carries_the_app_identity() {
        let b = ArrServiceBackend::<Sonarr>::default();
        assert_eq!(b.provider(), "sonarr");
        assert_eq!(b.default_port(), 8989);
    }
}
