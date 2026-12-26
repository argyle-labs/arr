//! Readarr tool surface — `readarr.*`. Thin wrappers over the shared
//! `arr_base` base library.
//!
//! Tool surface (one-tool-per-resource):
//!
//! - `readarr.{list, detail, create, update, delete}` — endpoint registry CRUD.
//! - `readarr.health` — **detection.** Health issues from `/api/v1/health`.
//! - `readarr.indexers` — configured indexers from `/api/v1/indexer`.
//! - `readarr.test_indexers` — **remediation.** Re-test every indexer.
//! - `readarr.category_collisions` — **detection.** Download-client categories
//!   shared by more than one registered Readarr endpoint.
//! - `readarr.usenet_preference` — **detection.** Delay profiles that prefer
//!   usenet without a torrent delay, so torrents are still grabbed first.
//! - `readarr.system_status` — app name / version / instance.
//!
//! Readarr speaks `/api/v1` with a `/author` media model; the [`Flavor`] is
//! fixed to `Readarr`.
//!
//! Imports flow through `plugin_toolkit::prelude::*` only.
#![allow(clippy::disallowed_types)]

use plugin_toolkit::prelude::*;

use arr_base::{
    ArrClient, ArrConfig, ArrIndexer, Flavor, HealthIssue, IndexerTestResult, SystemStatus,
    UsenetPreferenceGap,
};

#[endpoint_resource(plugin = "readarr")]
pub struct ReadarrEndpoint {
    pub name: String,
    #[secret]
    pub api_key: String,
}

/// Resolve a registered Readarr endpoint to a live [`ArrClient`], picking the
/// first reachable address from the endpoint's fallback list.
async fn make_client(name: &str) -> Result<ArrClient> {
    let row = {
        endpoint_db::get(name)?
            .with_context(|| format!("readarr endpoint '{name}' not registered"))?
    };
    if !row.enabled {
        bail!("readarr endpoint '{name}' is disabled");
    }
    let base_url = route::resolve_reachable(name, &row.routes, false).await?;
    Ok(ArrClient::new(ArrConfig::new(
        base_url,
        row.api_key,
        Flavor::Readarr,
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
pub struct ReadarrHealthArgs {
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
pub struct ReadarrHealthOutput {
    /// Total health issues raised.
    pub issue_count: usize,
    /// Health issues from `/health`.
    pub issues: Vec<HealthIssue>,
}

#[orca_tool(
    id = "01a26b49-c12a-731b-b7ee-899bbf117849",
    domain = "readarr",
    verb = "health",
    description = "**Detection.** Health issues currently raised by a registered Readarr server."
)]
async fn readarr_health(args: ReadarrHealthArgs, _ctx: &ToolCtx) -> Result<ReadarrHealthOutput> {
    let issues = arr_base::ops::health(&make_client(&args.endpoint).await?).await?;
    Ok(ReadarrHealthOutput {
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
pub struct ReadarrIndexersArgs {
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
pub struct ReadarrIndexersOutput {
    /// Configured indexers from `/indexer`.
    pub indexers: Vec<ArrIndexer>,
}

#[orca_tool(
    id = "01a26b49-c12a-798c-9962-2439d3989c44",
    domain = "readarr",
    verb = "indexers",
    description = "Configured indexers on a registered Readarr server."
)]
async fn readarr_indexers(
    args: ReadarrIndexersArgs,
    _ctx: &ToolCtx,
) -> Result<ReadarrIndexersOutput> {
    let indexers = arr_base::ops::indexers(&make_client(&args.endpoint).await?).await?;
    Ok(ReadarrIndexersOutput { indexers })
}

#[derive(
    plugin_toolkit::clap::Args,
    plugin_toolkit::serde::Serialize,
    plugin_toolkit::serde::Deserialize,
    plugin_toolkit::schemars::JsonSchema,
)]
#[serde(crate = "plugin_toolkit::serde")]
#[schemars(crate = "plugin_toolkit::schemars")]
pub struct ReadarrTestIndexersArgs {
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
pub struct ReadarrTestIndexersOutput {
    /// Indexers tested.
    pub tested_count: usize,
    /// Indexers that passed.
    pub valid_count: usize,
    /// Per-indexer result.
    pub results: Vec<IndexerTestResult>,
}

#[orca_tool(
    id = "01a26b49-c12a-7513-8ad4-db6279515d6c",
    domain = "readarr",
    verb = "test_indexers",
    description = "**Remediation.** Re-test every indexer on a registered Readarr server, clearing stale backoff so recovered indexers are used again immediately."
)]
async fn readarr_test_indexers(
    args: ReadarrTestIndexersArgs,
    _ctx: &ToolCtx,
) -> Result<ReadarrTestIndexersOutput> {
    let results = arr_base::ops::test_indexers(&make_client(&args.endpoint).await?).await?;
    let valid_count = results
        .iter()
        .filter(|r| r.is_valid.unwrap_or(false))
        .count();
    Ok(ReadarrTestIndexersOutput {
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
pub struct ReadarrCategoryCollisionsArgs {}

#[orca_tool(
    id = "01a26b49-c12a-72e7-bb70-2242a21deefc",
    domain = "readarr",
    verb = "category_collisions",
    description = "**Detection.** Download-client categories shared by more than one enabled Readarr endpoint (e.g. a 4K instance on the main instance's category), which lets one instance import the other's grabs. Read-only. Covers this app's endpoints only; categories used by other *arr apps are not compared."
)]
async fn readarr_category_collisions(
    _args: ReadarrCategoryCollisionsArgs,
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
pub struct ReadarrUsenetPreferenceArgs {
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
pub struct ReadarrUsenetPreferenceOutput {
    /// Delay profiles whose usenet preference is ineffective.
    pub gaps: Vec<UsenetPreferenceGap>,
}

#[orca_tool(
    id = "01a26b49-c12a-7423-b988-88eb01911f6e",
    domain = "readarr",
    verb = "usenet_preference",
    description = "**Detection.** Delay profiles that prefer usenet but whose torrent delay does not exceed the usenet delay, so a torrent is grabbed before a usenet release has had time to appear. Read-only."
)]
async fn readarr_usenet_preference(
    args: ReadarrUsenetPreferenceArgs,
    _ctx: &ToolCtx,
) -> Result<ReadarrUsenetPreferenceOutput> {
    let gaps = arr_base::ops::usenet_preference(&make_client(&args.endpoint).await?).await?;
    Ok(ReadarrUsenetPreferenceOutput { gaps })
}

#[derive(
    plugin_toolkit::clap::Args,
    plugin_toolkit::serde::Serialize,
    plugin_toolkit::serde::Deserialize,
    plugin_toolkit::schemars::JsonSchema,
)]
#[serde(crate = "plugin_toolkit::serde")]
#[schemars(crate = "plugin_toolkit::schemars")]
pub struct ReadarrSystemStatusArgs {
    /// Registered endpoint name.
    pub endpoint: String,
}

#[orca_tool(
    id = "01a26b49-c12a-7bdd-80e8-e3781393c56b",
    domain = "readarr",
    verb = "system_status",
    description = "App name, version, and instance name from `/system/status`."
)]
async fn readarr_system_status(
    args: ReadarrSystemStatusArgs,
    _ctx: &ToolCtx,
) -> Result<SystemStatus> {
    Ok(arr_base::ops::system_status(&make_client(&args.endpoint).await?).await?)
}

// TODO: readarr.add_author — Readarr-specific media tool over `/api/v1/author`.
