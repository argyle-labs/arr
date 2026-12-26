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
//! - `lidarr.usenet_preference` — **detection.** Delay profiles that prefer
//!   usenet without a torrent delay, so torrents are still grabbed first.
//! - `lidarr.system_status` — app name / version / instance.
//!
//! Lidarr speaks `/api/v1` with a `/artist` media model; the [`Flavor`] is
//! fixed to `Lidarr`.
//!
//! Imports flow through `plugin_toolkit::prelude::*` only.
#![allow(clippy::disallowed_types)]

use plugin_toolkit::prelude::*;

use arr_base::{
    ArrClient, ArrConfig, ArrIndexer, Flavor, HealthIssue, IndexerTestResult, SystemStatus,
    UsenetPreferenceGap,
};

#[endpoint_resource(plugin = "lidarr")]
pub struct LidarrEndpoint {
    pub name: String,
    #[secret]
    pub api_key: String,
}

/// Resolve a registered Lidarr endpoint to a live [`ArrClient`], picking the
/// first reachable address from the endpoint's fallback list.
async fn make_client(name: &str) -> Result<ArrClient> {
    let row = {
        endpoint_db::get(name)?
            .with_context(|| format!("lidarr endpoint '{name}' not registered"))?
    };
    if !row.enabled {
        bail!("lidarr endpoint '{name}' is disabled");
    }
    let base_url = route::resolve_reachable(name, &row.routes, false).await?;
    Ok(ArrClient::new(ArrConfig::new(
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

#[orca_tool(
    id = "01a26b49-c12a-7118-b105-1563f6ba742b",
    domain = "lidarr",
    verb = "health",
    description = "**Detection.** Health issues currently raised by a registered Lidarr server."
)]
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
    pub indexers: Vec<ArrIndexer>,
}

#[orca_tool(
    id = "01a26b49-c12a-7184-9633-67d1d78c8e75",
    domain = "lidarr",
    verb = "indexers",
    description = "Configured indexers on a registered Lidarr server."
)]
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

#[orca_tool(
    id = "01a26b49-c12b-7943-bb52-69fd1e19412f",
    domain = "lidarr",
    verb = "test_indexers",
    description = "**Remediation.** Re-test every indexer on a registered Lidarr server, clearing stale backoff so recovered indexers are used again immediately."
)]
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

#[orca_tool(
    id = "01a26b49-c12b-768e-8723-931edab7650c",
    domain = "lidarr",
    verb = "category_collisions",
    description = "**Detection.** Download-client categories shared by more than one enabled Lidarr endpoint (e.g. a 4K instance on the main instance's category), which lets one instance import the other's grabs. Read-only. Covers this app's endpoints only; categories used by other *arr apps are not compared."
)]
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
pub struct LidarrUsenetPreferenceArgs {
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
pub struct LidarrUsenetPreferenceOutput {
    /// Delay profiles whose usenet preference is ineffective.
    pub gaps: Vec<UsenetPreferenceGap>,
}

#[orca_tool(
    id = "01a26b49-c12b-768b-a680-50f4dfdbd20f",
    domain = "lidarr",
    verb = "usenet_preference",
    description = "**Detection.** Delay profiles that prefer usenet but whose torrent delay does not exceed the usenet delay, so a torrent is grabbed before a usenet release has had time to appear. Read-only."
)]
async fn lidarr_usenet_preference(
    args: LidarrUsenetPreferenceArgs,
    _ctx: &ToolCtx,
) -> Result<LidarrUsenetPreferenceOutput> {
    let gaps = arr_base::ops::usenet_preference(&make_client(&args.endpoint).await?).await?;
    Ok(LidarrUsenetPreferenceOutput { gaps })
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

#[orca_tool(
    id = "01a26b49-c12b-78d3-abe9-4645f8cccba5",
    domain = "lidarr",
    verb = "system_status",
    description = "App name, version, and instance name from `/system/status`."
)]
async fn lidarr_system_status(
    args: LidarrSystemStatusArgs,
    _ctx: &ToolCtx,
) -> Result<SystemStatus> {
    Ok(arr_base::ops::system_status(&make_client(&args.endpoint).await?).await?)
}

// TODO: lidarr.add_artist — Lidarr-specific media tool over `/api/v1/artist`.
