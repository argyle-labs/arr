//! Radarr tool surface — `radarr.*`. Thin wrappers over the shared
//! `arr_base` base library.
//!
//! Tool surface (one-tool-per-resource):
//!
//! - `radarr.{list, detail, create, update, delete}` — endpoint registry CRUD.
//! - `radarr.health` — **detection.** Health issues from `/api/v3/health`.
//! - `radarr.indexers` — configured indexers from `/api/v3/indexer`.
//! - `radarr.test_indexers` — **remediation.** Re-test every indexer.
//! - `radarr.category_collisions` — **detection.** Download-client categories
//!   shared by more than one registered Radarr endpoint.
//! - `radarr.delay_profile.sync` — **remediation.** Prefer usenet: delay torrents (dry run by default).
//! - `radarr.queue.recover` — **remediation.** Stuck torrents, import backlog, wedged rescans (dry run by default).
//! - `radarr.root_folders.status` — **detection.** Root folders missing or showing local disk.
//! - `radarr.system_status` — app name / version / instance.
//!
//! Radarr speaks `/api/v3` with a `/movie` media model; the [`Flavor`] is
//! fixed to `Radarr`.
//!
//! Imports flow through `plugin_toolkit::prelude::*` only.
#![allow(clippy::disallowed_types)]

use plugin_toolkit::prelude::*;

use arr_base::{Client, Config, Flavor, HealthIssue, Indexer, IndexerTestResult, SystemStatus};

#[endpoint_resource(plugin = "radarr")]
pub struct RadarrEndpoint {
    pub name: String,
    #[secret]
    pub api_key: String,
}

/// Resolve a registered Radarr endpoint to a live [`Client`], picking the
/// first reachable address from the endpoint's fallback list.
async fn make_client(name: &str) -> Result<Client> {
    let row = {
        endpoint_db::get(name)?
            .with_context(|| format!("radarr endpoint '{name}' not registered"))?
    };
    if !row.enabled {
        bail!("radarr endpoint '{name}' is disabled");
    }
    let base_url = route::resolve_reachable(name, &row.routes, false).await?;
    Ok(Client::new(Config::new(
        base_url,
        row.api_key,
        Flavor::Radarr,
    )))
}

#[derive(
    plugin_toolkit::clap::Args,
    plugin_toolkit::serde::Serialize,
    plugin_toolkit::serde::Deserialize,
    plugin_toolkit::schemars::JsonSchema,
)]
#[serde(crate = "plugin_toolkit::serde")]
#[schemars(crate = "plugin_toolkit::schemars")]
pub struct RadarrHealthArgs {
    /// Registered endpoint name.
    pub endpoint: String,
}

#[derive(
    plugin_toolkit::serde::Serialize,
    plugin_toolkit::serde::Deserialize,
    plugin_toolkit::schemars::JsonSchema,
)]
#[serde(crate = "plugin_toolkit::serde")]
#[schemars(crate = "plugin_toolkit::schemars")]
pub struct RadarrHealthOutput {
    /// Total health issues raised.
    pub issue_count: usize,
    /// Health issues from `/health`.
    pub issues: Vec<HealthIssue>,
}

/// **Detection.** Health issues currently raised by a registered Radarr server.
#[orca_tool(domain = "radarr", verb = "health")]
async fn radarr_health(args: RadarrHealthArgs, _ctx: &ToolCtx) -> Result<RadarrHealthOutput> {
    let issues = arr_base::ops::health(&make_client(&args.endpoint).await?).await?;
    Ok(RadarrHealthOutput {
        issue_count: issues.len(),
        issues,
    })
}

#[derive(
    plugin_toolkit::clap::Args,
    plugin_toolkit::serde::Serialize,
    plugin_toolkit::serde::Deserialize,
    plugin_toolkit::schemars::JsonSchema,
)]
#[serde(crate = "plugin_toolkit::serde")]
#[schemars(crate = "plugin_toolkit::schemars")]
pub struct RadarrIndexersArgs {
    /// Registered endpoint name.
    pub endpoint: String,
}

#[derive(
    plugin_toolkit::serde::Serialize,
    plugin_toolkit::serde::Deserialize,
    plugin_toolkit::schemars::JsonSchema,
)]
#[serde(crate = "plugin_toolkit::serde")]
#[schemars(crate = "plugin_toolkit::schemars")]
pub struct RadarrIndexersOutput {
    /// Configured indexers from `/indexer`.
    pub indexers: Vec<Indexer>,
}

/// Configured indexers on a registered Radarr server.
#[orca_tool(domain = "radarr", verb = "indexers")]
async fn radarr_indexers(args: RadarrIndexersArgs, _ctx: &ToolCtx) -> Result<RadarrIndexersOutput> {
    let indexers = arr_base::ops::indexers(&make_client(&args.endpoint).await?).await?;
    Ok(RadarrIndexersOutput { indexers })
}

#[derive(
    plugin_toolkit::clap::Args,
    plugin_toolkit::serde::Serialize,
    plugin_toolkit::serde::Deserialize,
    plugin_toolkit::schemars::JsonSchema,
)]
#[serde(crate = "plugin_toolkit::serde")]
#[schemars(crate = "plugin_toolkit::schemars")]
pub struct RadarrTestIndexersArgs {
    /// Registered endpoint name.
    pub endpoint: String,
}

#[derive(
    plugin_toolkit::serde::Serialize,
    plugin_toolkit::serde::Deserialize,
    plugin_toolkit::schemars::JsonSchema,
)]
#[serde(crate = "plugin_toolkit::serde")]
#[schemars(crate = "plugin_toolkit::schemars")]
pub struct RadarrTestIndexersOutput {
    /// Indexers tested.
    pub tested_count: usize,
    /// Indexers that passed.
    pub valid_count: usize,
    /// Per-indexer result.
    pub results: Vec<IndexerTestResult>,
}

/// **Remediation.** Re-test every indexer on a registered Radarr server,
/// clearing stale backoff so recovered indexers are used again immediately.
#[orca_tool(domain = "radarr", verb = "test_indexers")]
async fn radarr_test_indexers(
    args: RadarrTestIndexersArgs,
    _ctx: &ToolCtx,
) -> Result<RadarrTestIndexersOutput> {
    let results = arr_base::ops::test_indexers(&make_client(&args.endpoint).await?).await?;
    let valid_count = results
        .iter()
        .filter(|r| r.is_valid.unwrap_or(false))
        .count();
    Ok(RadarrTestIndexersOutput {
        tested_count: results.len(),
        valid_count,
        results,
    })
}

#[derive(
    plugin_toolkit::clap::Args,
    plugin_toolkit::serde::Serialize,
    plugin_toolkit::serde::Deserialize,
    plugin_toolkit::schemars::JsonSchema,
)]
#[serde(crate = "plugin_toolkit::serde")]
#[schemars(crate = "plugin_toolkit::schemars")]
pub struct RadarrCategoryCollisionsArgs {}

/// **Detection.** Download-client categories shared by more than one enabled
/// Radarr endpoint (e.g. a 4K instance on the main instance's category), which
/// lets one instance import the other's grabs. Read-only. Covers this app's
/// endpoints only; categories used by other *arr apps are not compared.
#[orca_tool(domain = "radarr", verb = "category_collisions")]
async fn radarr_category_collisions(
    _args: RadarrCategoryCollisionsArgs,
    _ctx: &ToolCtx,
) -> Result<arr_base::CategoryReport> {
    let mut instances = Vec::new();
    for row in endpoint_db::list()?.into_iter().filter(|r| r.enabled) {
        let client = make_client(&row.name).await.map_err(|e| format!("{e:#}"));
        instances.push((row.name, client));
    }
    Ok(arr_base::ops::category_report(instances).await)
}

#[derive(
    plugin_toolkit::clap::Args,
    plugin_toolkit::serde::Serialize,
    plugin_toolkit::serde::Deserialize,
    plugin_toolkit::schemars::JsonSchema,
)]
#[serde(crate = "plugin_toolkit::serde")]
#[schemars(crate = "plugin_toolkit::schemars")]
pub struct RadarrDelayProfileSyncArgs {
    /// Registered endpoint name.
    pub endpoint: String,
    /// Minimum torrent delay in minutes, so a usenet release can win first.
    #[arg(long, default_value_t = 60)]
    #[serde(default = "arr_base::remediate::default_torrent_delay")]
    pub torrent_delay_minutes: i64,
    /// Apply. Omitted, reports drift and changes nothing.
    #[arg(long)]
    #[serde(default)]
    pub execute: bool,
    /// Plan items from the dry run to act on (repeatable). Execute acts on
    /// these only.
    #[arg(long = "item")]
    #[serde(default)]
    pub items: Vec<String>,
}

/// **Remediation.** Set every delay profile to prefer usenet with at least
/// `torrent_delay_minutes` before a torrent is grabbed. Execute writes only
/// the dry run's `items` echoed back, then verifies the write.
#[orca_tool(
    domain = "radarr",
    verb = "delay_profile.sync",
    role = "admin",
    execute_gated = false
)]
async fn radarr_delay_profile_sync(
    args: RadarrDelayProfileSyncArgs,
    ctx: &ToolCtx,
) -> Result<arr_base::remediate::DelayProfileSync> {
    arr_base::remediate::require_admin("radarr.delay_profile.sync", ctx)?;
    let c = make_client(&args.endpoint).await?;
    Ok(arr_base::remediate::delay_profile_sync(
        &c,
        args.torrent_delay_minutes,
        args.execute,
        &args.items,
    )
    .await?)
}

#[derive(
    plugin_toolkit::clap::Args,
    plugin_toolkit::serde::Serialize,
    plugin_toolkit::serde::Deserialize,
    plugin_toolkit::schemars::JsonSchema,
)]
#[serde(crate = "plugin_toolkit::serde")]
#[schemars(crate = "plugin_toolkit::schemars")]
pub struct RadarrQueueRecoverArgs {
    /// Registered endpoint name.
    pub endpoint: String,
    /// Minutes a rescan may run before it counts as wedged.
    #[arg(long, default_value_t = 60)]
    #[serde(default = "arr_base::remediate::default_wedge_minutes")]
    pub wedge_minutes: i64,
    /// Minutes a torrent must sit stuck in the queue before it counts.
    #[arg(long, default_value_t = 60)]
    #[serde(default = "arr_base::remediate::default_stuck_minutes")]
    pub min_age_minutes: i64,
    /// Remove stuck torrents from the client and blocklist them. Omitted,
    /// reports only.
    #[arg(long)]
    #[serde(default)]
    pub execute: bool,
    /// Plan items from the dry run to act on (repeatable). Execute acts on
    /// these only.
    #[arg(long = "item")]
    #[serde(default)]
    pub items: Vec<String>,
}

/// **Remediation.** Report stuck torrents (one per download, after
/// `min_age_minutes`), the import backlog and wedged
/// rescans; with `execute`, remove and blocklist the stuck torrents named in
/// the dry run's `items` echoed back, so the app
/// searches again. A wedged rescan cannot be cancelled over the API.
#[orca_tool(
    domain = "radarr",
    verb = "queue.recover",
    role = "admin",
    execute_gated = false
)]
async fn radarr_queue_recover(
    args: RadarrQueueRecoverArgs,
    ctx: &ToolCtx,
) -> Result<arr_base::remediate::QueueReport> {
    arr_base::remediate::require_admin("radarr.queue.recover", ctx)?;
    let c = make_client(&args.endpoint).await?;
    Ok(arr_base::remediate::queue_report(
        &c,
        args.wedge_minutes,
        args.min_age_minutes,
        arr_base::remediate::now_unix(),
        args.execute,
        &args.items,
    )
    .await?)
}

#[derive(
    plugin_toolkit::clap::Args,
    plugin_toolkit::serde::Serialize,
    plugin_toolkit::serde::Deserialize,
    plugin_toolkit::schemars::JsonSchema,
)]
#[serde(crate = "plugin_toolkit::serde")]
#[schemars(crate = "plugin_toolkit::schemars")]
pub struct RadarrRootFoldersStatusArgs {
    /// Registered endpoint name.
    pub endpoint: String,
    /// Smallest total size, in bytes, a network-backed root may report.
    #[arg(long)]
    #[serde(default)]
    pub min_total_bytes: Option<u64>,
}

#[derive(
    plugin_toolkit::serde::Serialize,
    plugin_toolkit::serde::Deserialize,
    plugin_toolkit::schemars::JsonSchema,
)]
#[serde(crate = "plugin_toolkit::serde")]
#[schemars(crate = "plugin_toolkit::schemars")]
pub struct RadarrRootFoldersStatusOutput {
    pub root_folders: Vec<arr_base::remediate::RootFolderStatus>,
}

/// **Detection.** Root folders that are missing, or that report local-disk
/// size because the app started before its network mount.
#[orca_tool(domain = "radarr", verb = "root_folders.status")]
async fn radarr_root_folders_status(
    args: RadarrRootFoldersStatusArgs,
    _ctx: &ToolCtx,
) -> Result<RadarrRootFoldersStatusOutput> {
    let c = make_client(&args.endpoint).await?;
    Ok(RadarrRootFoldersStatusOutput {
        root_folders: arr_base::remediate::root_folders(&c, args.min_total_bytes).await?,
    })
}

#[derive(
    plugin_toolkit::clap::Args,
    plugin_toolkit::serde::Serialize,
    plugin_toolkit::serde::Deserialize,
    plugin_toolkit::schemars::JsonSchema,
)]
#[serde(crate = "plugin_toolkit::serde")]
#[schemars(crate = "plugin_toolkit::schemars")]
pub struct RadarrSystemStatusArgs {
    /// Registered endpoint name.
    pub endpoint: String,
}

/// App name, version, and instance name from `/system/status`.
#[orca_tool(domain = "radarr", verb = "system_status")]
async fn radarr_system_status(
    args: RadarrSystemStatusArgs,
    _ctx: &ToolCtx,
) -> Result<SystemStatus> {
    Ok(arr_base::ops::system_status(&make_client(&args.endpoint).await?).await?)
}

// TODO: radarr.add_movie — Radarr-specific media tool over `/api/v3/movie`.

#[cfg(test)]
mod admin_gate_tests {
    use super::*;

    fn ctx() -> ToolCtx {
        use plugin_toolkit::contract::config::{Config, Model, Ports};
        ToolCtx::new(std::sync::Arc::new(Config {
            anthropic_api_key: None,
            lmstudio_url: String::new(),
            ollama_url: String::new(),
            default_model: Model::LMStudio {
                id: String::new(),
                url: String::new(),
            },
            app_dir: std::env::temp_dir(),
            memory_root: std::env::temp_dir(),
            db_path: std::env::temp_dir().join("orca-arr-test.db"),
            ports: Ports::default(),
        }))
    }

    #[tokio::test]
    async fn mutating_verbs_refuse_a_dry_run_without_admin() {
        let err = radarr_delay_profile_sync(
            RadarrDelayProfileSyncArgs {
                endpoint: "e".into(),
                torrent_delay_minutes: 60,
                execute: false,
                items: Vec::new(),
            },
            &ctx(),
        )
        .await
        .err()
        .unwrap();
        assert!(
            err.to_string().contains("radarr.delay_profile.sync"),
            "{err}"
        );
        let err = radarr_queue_recover(
            RadarrQueueRecoverArgs {
                endpoint: "e".into(),
                wedge_minutes: 60,
                min_age_minutes: 60,
                execute: false,
                items: Vec::new(),
            },
            &ctx(),
        )
        .await
        .err()
        .unwrap();
        assert!(err.to_string().contains("radarr.queue.recover"), "{err}");
    }
}
