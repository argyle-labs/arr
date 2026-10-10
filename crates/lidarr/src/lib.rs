//! Lidarr tool surface — `lidarr.*`. Thin wrappers over the shared
//! `arr_base` base library.
//!
//! Tool surface (one-tool-per-resource):
//!
//! - `lidarr.{list, detail, create, update, delete}` — endpoint registry CRUD.
//! - `lidarr.health` — **detection.** Health issues from `/api/v1/health`.
//! - `lidarr.indexers` — configured indexers from `/api/v1/indexer`.
//! - `lidarr.test_indexers` — **remediation.** Re-test every indexer.
//! - `lidarr.category_collisions` — **detection.** Download-client categories
//!   shared by more than one registered Lidarr endpoint.
//! - `lidarr.delay_profile.sync` — **remediation.** Prefer usenet: delay torrents (dry run by default).
//! - `lidarr.queue.recover` — **remediation.** Stuck torrents, import backlog, wedged rescans (dry run by default).
//! - `lidarr.root_folders.status` — **detection.** Root folders missing or showing local disk.
//! - `lidarr.system_status` — app name / version / instance.
//!
//! Lidarr speaks `/api/v1` with a `/artist` media model; the [`Flavor`] is
//! fixed to `Lidarr`.
//!
//! Imports flow through `plugin_toolkit::prelude::*` only.
#![allow(clippy::disallowed_types)]

use plugin_toolkit::prelude::*;

use arr_base::{Client, Config, Flavor, HealthIssue, Indexer, IndexerTestResult, SystemStatus};

#[endpoint_resource(plugin = "lidarr")]
pub struct LidarrEndpoint {
    pub name: String,
    #[secret]
    pub api_key: String,
}

/// Resolve a registered Lidarr endpoint to a live [`Client`], picking the
/// first reachable address from the endpoint's fallback list.
async fn make_client(name: &str) -> Result<Client> {
    let row = {
        endpoint_db::get(name)?
            .with_context(|| format!("lidarr endpoint '{name}' not registered"))?
    };
    if !row.enabled {
        bail!("lidarr endpoint '{name}' is disabled");
    }
    let base_url = route::resolve_reachable(name, &row.routes, false).await?;
    Ok(Client::new(Config::new(
        base_url,
        row.api_key,
        Flavor::Lidarr,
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
pub struct LidarrHealthArgs {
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
pub struct LidarrHealthOutput {
    /// Total health issues raised.
    pub issue_count: usize,
    /// Health issues from `/health`.
    pub issues: Vec<HealthIssue>,
}

/// **Detection.** Health issues currently raised by a registered Lidarr server.
#[orca_tool(domain = "lidarr", verb = "health")]
async fn lidarr_health(args: LidarrHealthArgs, _ctx: &ToolCtx) -> Result<LidarrHealthOutput> {
    let issues = arr_base::ops::health(&make_client(&args.endpoint).await?).await?;
    Ok(LidarrHealthOutput {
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
pub struct LidarrIndexersArgs {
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
pub struct LidarrIndexersOutput {
    /// Configured indexers from `/indexer`.
    pub indexers: Vec<Indexer>,
}

/// Configured indexers on a registered Lidarr server.
#[orca_tool(domain = "lidarr", verb = "indexers")]
async fn lidarr_indexers(args: LidarrIndexersArgs, _ctx: &ToolCtx) -> Result<LidarrIndexersOutput> {
    let indexers = arr_base::ops::indexers(&make_client(&args.endpoint).await?).await?;
    Ok(LidarrIndexersOutput { indexers })
}

#[derive(
    plugin_toolkit::clap::Args,
    plugin_toolkit::serde::Serialize,
    plugin_toolkit::serde::Deserialize,
    plugin_toolkit::schemars::JsonSchema,
)]
#[serde(crate = "plugin_toolkit::serde")]
#[schemars(crate = "plugin_toolkit::schemars")]
pub struct LidarrTestIndexersArgs {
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
pub struct LidarrTestIndexersOutput {
    /// Indexers tested.
    pub tested_count: usize,
    /// Indexers that passed.
    pub valid_count: usize,
    /// Per-indexer result.
    pub results: Vec<IndexerTestResult>,
}

/// **Remediation.** Re-test every indexer on a registered Lidarr server,
/// clearing stale backoff so recovered indexers are used again immediately.
#[orca_tool(domain = "lidarr", verb = "test_indexers")]
async fn lidarr_test_indexers(
    args: LidarrTestIndexersArgs,
    _ctx: &ToolCtx,
) -> Result<LidarrTestIndexersOutput> {
    let results = arr_base::ops::test_indexers(&make_client(&args.endpoint).await?).await?;
    let valid_count = results
        .iter()
        .filter(|r| r.is_valid.unwrap_or(false))
        .count();
    Ok(LidarrTestIndexersOutput {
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
pub struct LidarrCategoryCollisionsArgs {}

/// **Detection.** Download-client categories shared by more than one enabled
/// Lidarr endpoint (e.g. a 4K instance on the main instance's category), which
/// lets one instance import the other's grabs. Read-only. Covers this app's
/// endpoints only; categories used by other *arr apps are not compared.
#[orca_tool(domain = "lidarr", verb = "category_collisions")]
async fn lidarr_category_collisions(
    _args: LidarrCategoryCollisionsArgs,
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
pub struct LidarrDelayProfileSyncArgs {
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
}

/// **Remediation.** Set every delay profile to prefer usenet with at least
/// `torrent_delay_minutes` before a torrent is grabbed. Verifies the write.
#[orca_tool(
    domain = "lidarr",
    verb = "delay_profile.sync",
    role = "admin",
    execute_gated = false
)]
async fn lidarr_delay_profile_sync(
    args: LidarrDelayProfileSyncArgs,
    ctx: &ToolCtx,
) -> Result<arr_base::remediate::DelayProfileSync> {
    arr_base::remediate::require_admin("lidarr.delay_profile.sync", ctx)?;
    let c = make_client(&args.endpoint).await?;
    Ok(
        arr_base::remediate::delay_profile_sync(&c, args.torrent_delay_minutes, args.execute)
            .await?,
    )
}

#[derive(
    plugin_toolkit::clap::Args,
    plugin_toolkit::serde::Serialize,
    plugin_toolkit::serde::Deserialize,
    plugin_toolkit::schemars::JsonSchema,
)]
#[serde(crate = "plugin_toolkit::serde")]
#[schemars(crate = "plugin_toolkit::schemars")]
pub struct LidarrQueueRecoverArgs {
    /// Registered endpoint name.
    pub endpoint: String,
    /// Minutes a rescan may run before it counts as wedged.
    #[arg(long, default_value_t = 60)]
    #[serde(default = "arr_base::remediate::default_wedge_minutes")]
    pub wedge_minutes: i64,
    /// Remove stuck torrents from the client and blocklist them. Omitted,
    /// reports only.
    #[arg(long)]
    #[serde(default)]
    pub execute: bool,
}

/// **Remediation.** Report stuck torrents, the import backlog and wedged
/// rescans; with `execute`, remove and blocklist the stuck torrents so the app
/// searches again. A wedged rescan cannot be cancelled over the API.
#[orca_tool(
    domain = "lidarr",
    verb = "queue.recover",
    role = "admin",
    execute_gated = false
)]
async fn lidarr_queue_recover(
    args: LidarrQueueRecoverArgs,
    ctx: &ToolCtx,
) -> Result<arr_base::remediate::QueueReport> {
    arr_base::remediate::require_admin("lidarr.queue.recover", ctx)?;
    let c = make_client(&args.endpoint).await?;
    Ok(arr_base::remediate::queue_report(
        &c,
        args.wedge_minutes,
        arr_base::remediate::now_unix(),
        args.execute,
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
pub struct LidarrRootFoldersStatusArgs {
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
pub struct LidarrRootFoldersStatusOutput {
    pub root_folders: Vec<arr_base::remediate::RootFolderStatus>,
}

/// **Detection.** Root folders that are missing, or that report local-disk
/// size because the app started before its network mount.
#[orca_tool(domain = "lidarr", verb = "root_folders.status")]
async fn lidarr_root_folders_status(
    args: LidarrRootFoldersStatusArgs,
    _ctx: &ToolCtx,
) -> Result<LidarrRootFoldersStatusOutput> {
    let c = make_client(&args.endpoint).await?;
    Ok(LidarrRootFoldersStatusOutput {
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
pub struct LidarrSystemStatusArgs {
    /// Registered endpoint name.
    pub endpoint: String,
}

/// App name, version, and instance name from `/system/status`.
#[orca_tool(domain = "lidarr", verb = "system_status")]
async fn lidarr_system_status(
    args: LidarrSystemStatusArgs,
    _ctx: &ToolCtx,
) -> Result<SystemStatus> {
    Ok(arr_base::ops::system_status(&make_client(&args.endpoint).await?).await?)
}

// TODO: lidarr.add_artist — Lidarr-specific media tool over `/api/v1/artist`.
