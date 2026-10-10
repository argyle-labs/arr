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
//! - `readarr.delay_profile.sync` — **remediation.** Prefer usenet: delay torrents (dry run by default).
//! - `readarr.queue.recover` — **remediation.** Stuck torrents, import backlog, wedged rescans (dry run by default).
//! - `readarr.root_folders.status` — **detection.** Root folders missing or showing local disk.
//! - `readarr.system_status` — app name / version / instance.
//!
//! Readarr speaks `/api/v1` with a `/author` media model; the [`Flavor`] is
//! fixed to `Readarr`.
//!
//! Imports flow through `plugin_toolkit::prelude::*` only.
#![allow(clippy::disallowed_types)]

use plugin_toolkit::prelude::*;

use arr_base::{Client, Config, Flavor, HealthIssue, Indexer, IndexerTestResult, SystemStatus};

#[endpoint_resource(plugin = "readarr")]
pub struct ReadarrEndpoint {
    pub name: String,
    #[secret]
    pub api_key: String,
}

/// Resolve a registered Readarr endpoint to a live [`Client`], picking the
/// first reachable address from the endpoint's fallback list.
async fn make_client(name: &str) -> Result<Client> {
    let row = {
        endpoint_db::get(name)?
            .with_context(|| format!("readarr endpoint '{name}' not registered"))?
    };
    if !row.enabled {
        bail!("readarr endpoint '{name}' is disabled");
    }
    let base_url = route::resolve_reachable(name, &row.routes, false).await?;
    Ok(Client::new(Config::new(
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

/// **Detection.** Health issues currently raised by a registered Readarr server.
#[orca_tool(domain = "readarr", verb = "health")]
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
    pub indexers: Vec<Indexer>,
}

/// Configured indexers on a registered Readarr server.
#[orca_tool(domain = "readarr", verb = "indexers")]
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

/// **Remediation.** Re-test every indexer on a registered Readarr server,
/// clearing stale backoff so recovered indexers are used again immediately.
#[orca_tool(domain = "readarr", verb = "test_indexers")]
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

/// **Detection.** Download-client categories shared by more than one enabled
/// Readarr endpoint (e.g. a 4K instance on the main instance's category), which
/// lets one instance import the other's grabs. Read-only. Covers this app's
/// endpoints only; categories used by other *arr apps are not compared.
#[orca_tool(domain = "readarr", verb = "category_collisions")]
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
pub struct ReadarrDelayProfileSyncArgs {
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
    domain = "readarr",
    verb = "delay_profile.sync",
    role = "admin",
    execute_gated = false
)]
async fn readarr_delay_profile_sync(
    args: ReadarrDelayProfileSyncArgs,
    ctx: &ToolCtx,
) -> Result<arr_base::remediate::DelayProfileSync> {
    arr_base::remediate::require_admin("readarr.delay_profile.sync", ctx)?;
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
pub struct ReadarrQueueRecoverArgs {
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
    domain = "readarr",
    verb = "queue.recover",
    role = "admin",
    execute_gated = false
)]
async fn readarr_queue_recover(
    args: ReadarrQueueRecoverArgs,
    ctx: &ToolCtx,
) -> Result<arr_base::remediate::QueueReport> {
    arr_base::remediate::require_admin("readarr.queue.recover", ctx)?;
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
pub struct ReadarrRootFoldersStatusArgs {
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
pub struct ReadarrRootFoldersStatusOutput {
    pub root_folders: Vec<arr_base::remediate::RootFolderStatus>,
}

/// **Detection.** Root folders that are missing, or that report local-disk
/// size because the app started before its network mount.
#[orca_tool(domain = "readarr", verb = "root_folders.status")]
async fn readarr_root_folders_status(
    args: ReadarrRootFoldersStatusArgs,
    _ctx: &ToolCtx,
) -> Result<ReadarrRootFoldersStatusOutput> {
    let c = make_client(&args.endpoint).await?;
    Ok(ReadarrRootFoldersStatusOutput {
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
pub struct ReadarrSystemStatusArgs {
    /// Registered endpoint name.
    pub endpoint: String,
}

/// App name, version, and instance name from `/system/status`.
#[orca_tool(domain = "readarr", verb = "system_status")]
async fn readarr_system_status(
    args: ReadarrSystemStatusArgs,
    _ctx: &ToolCtx,
) -> Result<SystemStatus> {
    Ok(arr_base::ops::system_status(&make_client(&args.endpoint).await?).await?)
}

// TODO: readarr.add_author — Readarr-specific media tool over `/api/v1/author`.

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
        let err = readarr_delay_profile_sync(
            ReadarrDelayProfileSyncArgs {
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
            err.to_string().contains("readarr.delay_profile.sync"),
            "{err}"
        );
        let err = readarr_queue_recover(
            ReadarrQueueRecoverArgs {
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
        assert!(err.to_string().contains("readarr.queue.recover"), "{err}");
    }
}
