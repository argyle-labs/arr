//! The diagnostics seam for one *arr app. Everything the app can detect —
//! health issues, indexer backoff, stuck downloads, ineffective usenet
//! preference, download-category collisions — surfaces as a [`Finding`]; the
//! one remediation (re-testing indexers) is a [`RepairSpec`] run through
//! `repair`.

use plugin_toolkit::anyhow::{Result, anyhow};
use plugin_toolkit::contract::BoxFuture;
use plugin_toolkit::contract::diagnostics::{
    DiagnoseArgs, DiagnosticsProvider, Finding, RepairArgs, RepairOutcome, RepairSpec, Severity,
};

use crate::app::ArrApp;
use crate::{ArrClient, HealthIssue, category_report, stuck_queue_items, usenet_preference_gaps};

const STUCK_AFTER_HOURS: f64 = 6.0;
const TEST_INDEXERS: &str = "test-indexers";

pub struct ArrDiagnostics {
    app: ArrApp,
}

impl ArrDiagnostics {
    pub fn new(app: ArrApp) -> Self {
        Self { app }
    }

    fn finding(&self, id: String, severity: Severity, title: String, detail: String) -> Finding {
        Finding {
            id,
            provider: self.app.provider.to_owned(),
            severity,
            title,
            detail,
            repair: None,
        }
    }

    async fn diagnose_all(&self) -> Result<Vec<Finding>> {
        let instances = self.app.instances().await.map_err(|e| anyhow!(e))?;
        let mut findings = Vec::new();
        for (name, client) in &instances {
            match client {
                Ok(client) => findings.extend(self.diagnose_instance(name, client).await),
                Err(error) => findings.push(self.finding(
                    format!("unreachable::{name}"),
                    Severity::Crit,
                    format!("{} '{name}' is unreachable", self.app.provider),
                    error.clone(),
                )),
            }
        }
        if self.app.flavor.acquires() {
            findings.extend(self.category_findings(instances).await);
        }
        Ok(findings)
    }

    async fn diagnose_instance(&self, name: &str, client: &ArrClient) -> Vec<Finding> {
        let mut findings = Vec::new();
        match client.system_status().await {
            Ok(status) => findings.push(self.finding(
                format!("status::{name}"),
                Severity::Ok,
                format!("{} '{name}' is answering", self.app.provider),
                format!(
                    "{} {}",
                    status.app_name.unwrap_or_default(),
                    status.version.unwrap_or_default()
                ),
            )),
            Err(e) => {
                findings.push(self.finding(
                    format!("unreachable::{name}"),
                    Severity::Crit,
                    format!("{} '{name}' does not answer its API", self.app.provider),
                    e.to_string(),
                ));
                return findings;
            }
        }
        match client.health().await {
            Ok(issues) => findings.extend(issues.iter().map(|i| self.health_finding(name, i))),
            Err(e) => findings.push(self.read_failure(name, "health", &e.to_string())),
        }
        if !self.app.flavor.acquires() {
            match client.indexer_status().await {
                Ok(backed_off) if !backed_off.is_empty() => {
                    let mut f = self.finding(
                        format!("indexer-backoff::{name}"),
                        Severity::Warn,
                        format!("{} indexer(s) backed off on '{name}'", backed_off.len()),
                        backed_off
                            .iter()
                            .map(|s| {
                                format!(
                                    "indexer {} disabled until {}",
                                    s.indexer_id.unwrap_or_default(),
                                    s.disabled_till.as_deref().unwrap_or("unknown")
                                )
                            })
                            .collect::<Vec<_>>()
                            .join("\n"),
                    );
                    f.repair = Some(test_indexers_repair(name));
                    findings.push(f);
                }
                Ok(_) => {}
                Err(e) => findings.push(self.read_failure(name, "indexer status", &e.to_string())),
            }
            return findings;
        }
        match client.delay_profiles().await {
            Ok(profiles) => {
                findings.extend(usenet_preference_gaps(&profiles).into_iter().map(|g| {
                    self.finding(
                        format!(
                            "usenet-preference::{name}::{}",
                            g.profile.id.unwrap_or_default()
                        ),
                        Severity::Warn,
                        format!("Delay profile on '{name}' grabs torrents before usenet"),
                        g.message,
                    )
                }))
            }
            Err(e) => findings.push(self.read_failure(name, "delay profiles", &e.to_string())),
        }
        match client.queue().await {
            Ok(records) => findings.extend(
                stuck_queue_items(
                    &records,
                    plugin_toolkit::time::now().unix_seconds(),
                    STUCK_AFTER_HOURS,
                )
                .into_iter()
                .map(|s| {
                    self.finding(
                        format!(
                            "stuck-download::{name}::{}",
                            s.record.id.unwrap_or_default()
                        ),
                        Severity::Warn,
                        format!(
                            "'{}' stuck on '{name}' for {:.0}h",
                            s.record.title.unwrap_or_default(),
                            s.age_hours
                        ),
                        s.reasons.join("\n"),
                    )
                }),
            ),
            Err(e) => findings.push(self.read_failure(name, "queue", &e.to_string())),
        }
        findings
    }

    fn health_finding(&self, name: &str, issue: &HealthIssue) -> Finding {
        let source = issue.source.clone().unwrap_or_default();
        let severity = match issue.kind.as_deref() {
            Some("error") => Severity::Crit,
            Some("warning") => Severity::Warn,
            _ => Severity::Info,
        };
        let mut f = self.finding(
            format!("health::{name}::{source}"),
            severity,
            issue.message.clone().unwrap_or_else(|| source.clone()),
            issue.wiki_url.clone().unwrap_or_default(),
        );
        if source.contains("Indexer") {
            f.repair = Some(test_indexers_repair(name));
        }
        f
    }

    fn read_failure(&self, name: &str, what: &str, error: &str) -> Finding {
        self.finding(
            format!("read-failed::{name}::{what}"),
            Severity::Warn,
            format!("Could not read {what} from '{name}'"),
            error.to_owned(),
        )
    }

    async fn category_findings(
        &self,
        instances: Vec<(String, Result<ArrClient, String>)>,
    ) -> Vec<Finding> {
        category_report(instances)
            .await
            .collisions
            .into_iter()
            .map(|c| {
                let consumers: Vec<String> = c
                    .claims
                    .iter()
                    .map(|claim| format!("{} -> '{}'", claim.consumer, claim.category))
                    .collect();
                self.finding(
                    format!("category-collision::{}", c.target),
                    Severity::Warn,
                    format!("Instances share one download category on {}", c.target),
                    format!(
                        "Each instance imports the others' completed grabs: {}",
                        consumers.join(", ")
                    ),
                )
            })
            .collect()
    }

    async fn test_indexers(&self, repair_id: &str) -> RepairOutcome {
        let outcome = |ok: bool, message: String| RepairOutcome {
            id: repair_id.to_owned(),
            provider: self.app.provider.to_owned(),
            ok,
            message,
        };
        let Some(name) = repair_id
            .strip_prefix(TEST_INDEXERS)
            .and_then(|r| r.strip_prefix("::"))
        else {
            return outcome(false, format!("unknown repair '{repair_id}'"));
        };
        let client = match (self.app.connect)(name.to_owned()).await {
            Ok(client) => client,
            Err(e) => return outcome(false, e),
        };
        match client.test_indexers().await {
            Ok(results) => {
                let valid = results
                    .iter()
                    .filter(|r| r.is_valid.unwrap_or(false))
                    .count();
                outcome(
                    true,
                    format!("{valid} of {} indexers passed on '{name}'", results.len()),
                )
            }
            Err(e) => outcome(false, e.to_string()),
        }
    }
}

fn test_indexers_repair(name: &str) -> RepairSpec {
    RepairSpec {
        id: format!("{TEST_INDEXERS}::{name}"),
        description: format!(
            "Re-test every indexer on '{name}', clearing stale backoff so recovered indexers are used again"
        ),
        automatic: true,
        privileged: false,
        delegate: None,
    }
}

impl DiagnosticsProvider for ArrDiagnostics {
    fn name(&self) -> &str {
        self.app.provider
    }

    fn diagnose(&self, _args: DiagnoseArgs) -> BoxFuture<'_, Result<Vec<Finding>>> {
        Box::pin(self.diagnose_all())
    }

    fn repair(&self, args: RepairArgs) -> BoxFuture<'_, Result<RepairOutcome>> {
        Box::pin(async move { Ok(self.test_indexers(&args.repair_id).await) })
    }
}
