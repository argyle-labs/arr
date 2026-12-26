//! Prowlarr tool surface — `prowlarr.*`. Thin wrappers over the shared
//! `arr_base` base library.
//!
//! Prowlarr is the indexer-manager of the *arr stack: it speaks `/api/v1`
//! (not `/api/v3` like sonarr/radarr) and is the only flavor exposing
//! `/indexerstatus`. The [`Flavor`] is fixed to `Prowlarr`.
//!
//! Tool surface (one-tool-per-resource):
//!
//! - `prowlarr.{list, detail, create, update, delete}` — endpoint registry CRUD.
//! - `prowlarr.health` — **detection.** Health issues from `/api/v1/health`.
//! - `prowlarr.indexers` — configured indexers from `/api/v1/indexer`.
//! - `prowlarr.indexer_status` — per-indexer backoff from `/api/v1/indexerstatus`.
//! - `prowlarr.test_indexers` — **remediation.** Re-test every indexer.
//! - `prowlarr.system_status` — app name / version / instance.
//!
//! Imports flow through `plugin_toolkit::prelude::*` only.
#![allow(clippy::disallowed_types)]

use plugin_toolkit::prelude::*;

use arr_base::{
    ArrClient, ArrConfig, ArrIndexer, Flavor, HealthIssue, IndexerStatus, IndexerTestResult,
    SystemStatus,
};

#[endpoint_resource(plugin = "prowlarr")]
pub struct ProwlarrEndpoint {
    pub name: String,
    #[secret]
    pub api_key: String,
}

/// Resolve a registered Prowlarr endpoint to a live [`ArrClient`], picking the
/// first reachable address from the endpoint's fallback list.
async fn make_client(name: &str) -> Result<ArrClient> {
    let row = {
        endpoint_db::get(name)?
            .with_context(|| format!("prowlarr endpoint '{name}' not registered"))?
    };
    if !row.enabled {
        bail!("prowlarr endpoint '{name}' is disabled");
    }
    let base_url = route::resolve_reachable(name, &row.routes, false).await?;
    Ok(ArrClient::new(ArrConfig::new(
        base_url,
        row.api_key,
        Flavor::Prowlarr,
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
pub struct ProwlarrHealthArgs {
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
pub struct ProwlarrHealthOutput {
    /// Total health issues raised.
    pub issue_count: usize,
    /// Health issues from `/health`.
    pub issues: Vec<HealthIssue>,
}

#[orca_tool(
    id = "01a26b49-c127-788c-bf93-a1c13233da52",
    domain = "prowlarr",
    verb = "health",
    description = "**Detection.** Health issues currently raised by a registered Prowlarr server."
)]
async fn prowlarr_health(args: ProwlarrHealthArgs, _ctx: &ToolCtx) -> Result<ProwlarrHealthOutput> {
    let issues = arr_base::ops::health(&make_client(&args.endpoint).await?).await?;
    Ok(ProwlarrHealthOutput {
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
pub struct ProwlarrIndexersArgs {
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
pub struct ProwlarrIndexersOutput {
    /// Configured indexers from `/indexer`.
    pub indexers: Vec<ArrIndexer>,
}

#[orca_tool(
    id = "01a26b49-c127-734a-a00c-e7397fa7db50",
    domain = "prowlarr",
    verb = "indexers",
    description = "Configured indexers on a registered Prowlarr server."
)]
async fn prowlarr_indexers(
    args: ProwlarrIndexersArgs,
    _ctx: &ToolCtx,
) -> Result<ProwlarrIndexersOutput> {
    let indexers = arr_base::ops::indexers(&make_client(&args.endpoint).await?).await?;
    Ok(ProwlarrIndexersOutput { indexers })
}

#[derive(
    plugin_toolkit::clap::Args,
    plugin_toolkit::serde::Serialize,
    plugin_toolkit::serde::Deserialize,
    plugin_toolkit::schemars::JsonSchema,
)]
#[serde(crate = "plugin_toolkit::serde")]
#[schemars(crate = "plugin_toolkit::schemars")]
pub struct ProwlarrIndexerStatusArgs {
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
pub struct ProwlarrIndexerStatusOutput {
    /// Per-indexer backoff status from `/indexerstatus` — rows present only for
    /// indexers currently backed off.
    pub status: Vec<IndexerStatus>,
}

#[orca_tool(
    id = "01a26b49-c127-7909-b32a-8ae05e930adc",
    domain = "prowlarr",
    verb = "indexer_status",
    description = "Per-indexer backoff status from Prowlarr's `/indexerstatus`. Rows appear only for indexers Prowlarr has temporarily disabled after failures."
)]
async fn prowlarr_indexer_status(
    args: ProwlarrIndexerStatusArgs,
    _ctx: &ToolCtx,
) -> Result<ProwlarrIndexerStatusOutput> {
    let status = arr_base::ops::indexer_status(&make_client(&args.endpoint).await?).await?;
    Ok(ProwlarrIndexerStatusOutput { status })
}

#[derive(
    plugin_toolkit::clap::Args,
    plugin_toolkit::serde::Serialize,
    plugin_toolkit::serde::Deserialize,
    plugin_toolkit::schemars::JsonSchema,
)]
#[serde(crate = "plugin_toolkit::serde")]
#[schemars(crate = "plugin_toolkit::schemars")]
pub struct ProwlarrTestIndexersArgs {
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
pub struct ProwlarrTestIndexersOutput {
    /// Indexers tested.
    pub tested_count: usize,
    /// Indexers that passed.
    pub valid_count: usize,
    /// Per-indexer result.
    pub results: Vec<IndexerTestResult>,
}

#[orca_tool(
    id = "01a26b49-c127-7e19-a62f-8d4aac5b6d48",
    domain = "prowlarr",
    verb = "test_indexers",
    description = "**Remediation.** Re-test every indexer on a registered Prowlarr server, clearing stale backoff so recovered indexers are used again immediately."
)]
async fn prowlarr_test_indexers(
    args: ProwlarrTestIndexersArgs,
    _ctx: &ToolCtx,
) -> Result<ProwlarrTestIndexersOutput> {
    let results = arr_base::ops::test_indexers(&make_client(&args.endpoint).await?).await?;
    let valid_count = results
        .iter()
        .filter(|r| r.is_valid.unwrap_or(false))
        .count();
    Ok(ProwlarrTestIndexersOutput {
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
pub struct ProwlarrSystemStatusArgs {
    /// Registered endpoint name.
    pub endpoint: String,
}

#[orca_tool(
    id = "01a26b49-c127-7925-bda9-ba5e99e9a0a9",
    domain = "prowlarr",
    verb = "system_status",
    description = "App name, version, and instance name from `/system/status`."
)]
async fn prowlarr_system_status(
    args: ProwlarrSystemStatusArgs,
    _ctx: &ToolCtx,
) -> Result<SystemStatus> {
    Ok(arr_base::ops::system_status(&make_client(&args.endpoint).await?).await?)
}

// TODO: prowlarr.add_indexer — add an indexer over `/api/v1/indexer`.
// TODO: prowlarr.sync_apps — push indexers to linked sonarr/radarr/lidarr apps
//       over `/api/v1/applications`.
