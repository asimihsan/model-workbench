// SPDX-License-Identifier: MPL-2.0
//! Matched, single-process observations for explicit and inferred classes.
//! The matched class arms use membership indexing and original-model replay.
use model_workbench::{
    BindingStrategy, ClassDiscovery, OrdinaryReason, Outcome, ProjectionOutcome,
    ReducedCheckOptions, ReducedSafetyCheck, SafetyGoal, SafetySelection, check_reduced_safety,
    check_reduced_safety_with_options, encode_trace, prepare, replay, study_discovered_classes,
    study_safety_selection,
};
use serde::Serialize;
use std::{fs, time::Instant};

#[derive(Serialize)]
struct Sample<'a> {
    schema: &'static str,
    revision: &'static str,
    source_sha256: &'a str,
    scenario: &'a str,
    property: &'a str,
    mode: &'a str,
    limit: String,
    proposed: Vec<(&'a str, Vec<&'a str>)>,
    discovery_work: String,
    total_work: String,
    check_ns: String,
    result: ResultKind,
}

#[derive(Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
enum ResultKind {
    Ordinary {
        reason: &'static str,
        outcome: &'static str,
        labeled_states: String,
        named_edges: String,
        trace_sha256: Option<String>,
        // Ordinary replay has a separate allowance and is outside total_work.
        separate_replay_work: Option<String>,
    },
    NoCandidates,
    DiscoveryCutoff,
    ScreeningCutoff {
        phase: &'static str,
    },
    LiftingDeclined,
    Unsupported,
    Checked {
        outcome: &'static str,
        cutoff: Option<&'static str>,
        representatives: String,
        named_edges: String,
        analysis_work: String,
        replay_work: String,
        trace_sha256: Option<String>,
    },
}

fn checked(check: ReducedSafetyCheck) -> Result<ResultKind, String> {
    if matches!(check.projection.outcome, ProjectionOutcome::Unsupported) {
        return Ok(ResultKind::Unsupported);
    }
    let outcome = match check.outcome().map_err(|e| e.to_string())? {
        Outcome::Holds => "holds",
        Outcome::Violation => "violation",
        Outcome::Cutoff => "cutoff",
        _ => return Err("expected fixed safety outcome".into()),
    };
    let trace = check.trace.transpose().map_err(|e| e.to_string())?;
    if trace.is_some() != (outcome == "violation") {
        return Err("expected a replayed trace exactly for a violation".into());
    }
    let p = check.projection;
    Ok(ResultKind::Checked {
        outcome,
        cutoff: p.cutoff.map(crate::projection::projection_cutoff),
        representatives: p.stats.states.to_string(),
        named_edges: p.stats.named_edges.to_string(),
        analysis_work: p.analysis_work.to_string(),
        replay_work: p.replay_work.to_string(),
        trace_sha256: trace.map(|bytes| crate::identity::digest(&bytes)),
    })
}

type Observation<'a> = (Vec<(&'a str, Vec<&'a str>)>, u64, u64, ResultKind);

fn discovered(result: ClassDiscovery<'_>) -> Result<Observation<'_>, String> {
    Ok(match result {
        ClassDiscovery::NoCandidates { work } => (vec![], work, work, ResultKind::NoCandidates),
        ClassDiscovery::DiscoveryCutoff { work } => {
            (vec![], work, work, ResultKind::DiscoveryCutoff)
        }
        ClassDiscovery::ScreeningCutoff { work, phase } => (
            vec![],
            work,
            work,
            ResultKind::ScreeningCutoff {
                phase: crate::projection::projection_cutoff(phase),
            },
        ),
        ClassDiscovery::LiftingDeclined {
            proposed,
            discovery_work,
            work,
            ..
        } => (proposed, discovery_work, work, ResultKind::LiftingDeclined),
        ClassDiscovery::Attempt {
            proposed,
            discovery_work,
            check,
        } => (
            proposed,
            discovery_work,
            check.projection.stats.work,
            checked(*check)?,
        ),
    })
}

pub fn run(args: crate::cli::study::ClassDiscovery) -> Result<String, String> {
    use crate::cli::study::ClassMode::*;
    use clap::ValueEnum;
    let mode = args.mode;
    let (path, scenario, property) = (
        &args.grouped.query.model,
        args.grouped.query.scenario.as_str(),
        args.grouped.query.property.as_str(),
    );
    let limit = args.grouped.limit;
    let groups = &args.grouped.groups;
    if (mode == Explicit) == groups.is_empty() {
        return Err("supply classes only in explicit mode, with at least one group".into());
    }
    if crate::heap::allocator() != "system" {
        return Err("class discovery requires the system allocator".into());
    }
    let source = fs::read_to_string(path).map_err(|e| e.to_string())?;
    let doc = prepare(&source).map_err(|e| e.to_string())?;
    let start = Instant::now();
    let (proposed, scan, work, result) = match mode {
        Discover => discovered(
            study_discovered_classes(&doc, scenario, property, limit).map_err(|e| e.to_string())?,
        )?,
        Project => {
            let check = check_reduced_safety(&doc, scenario, property, &[], limit, true)
                .map_err(|e| e.to_string())?;
            (vec![], 0, check.projection.stats.work, checked(check)?)
        }
        Select | Labeled => {
            let goal = if mode == Labeled {
                SafetyGoal::Labeled
            } else {
                SafetyGoal::Verdict
            };
            match study_safety_selection(&doc, scenario, property, limit, goal)
                .map_err(|e| e.to_string())?
            {
                SafetySelection::Classes(result) => discovered(result)?,
                SafetySelection::Projection {
                    discovery_work,
                    check,
                } => (
                    vec![],
                    discovery_work,
                    check.projection.stats.work,
                    checked(*check)?,
                ),
                SafetySelection::Ordinary {
                    reason,
                    discovery_work,
                    report,
                } => {
                    let reason = match reason {
                        OrdinaryReason::FullKey => "full_key",
                        OrdinaryReason::RelationalAction => "relational_action",
                        OrdinaryReason::Labeled => "labeled",
                        OrdinaryReason::SmallLayout => "small_layout",
                        OrdinaryReason::PartialQueueQuery => "partial_queue_query",
                        OrdinaryReason::NoClass => "no_class",
                    };
                    let outcome = match report.outcome {
                        Outcome::Holds => "holds",
                        Outcome::Violation => "violation",
                        Outcome::Cutoff => "cutoff",
                        _ => return Err("expected ordinary fixed safety outcome".into()),
                    };
                    let (trace_sha256, separate_replay_work) =
                        if report.outcome == Outcome::Violation {
                            let trace = encode_trace(&report).map_err(|e| e.to_string())?;
                            let verified =
                                replay(&doc, &trace, Some(limit)).map_err(|e| e.to_string())?;
                            (
                                Some(crate::identity::digest(&trace)),
                                Some(verified.work.to_string()),
                            )
                        } else {
                            (None, None)
                        };
                    (
                        vec![],
                        discovery_work,
                        report.stats.work,
                        ResultKind::Ordinary {
                            reason,
                            outcome,
                            labeled_states: report.stats.states.to_string(),
                            named_edges: report.stats.named_edges.to_string(),
                            trace_sha256,
                            separate_replay_work,
                        },
                    )
                }
            }
        }
        Explicit => {
            let classes = crate::cli::study::parse_classes(groups)?;
            let requested = classes
                .iter()
                .map(|(k, v)| (*k, v.as_slice()))
                .collect::<Vec<_>>();
            let check = check_reduced_safety_with_options(
                &doc,
                scenario,
                property,
                &requested,
                ReducedCheckOptions {
                    work_limit: limit,
                    include_trace: true,
                    analysis_work_limit: None,
                    bindings: BindingStrategy::Membership,
                    empty_cache: None,
                },
            )
            .map_err(|e| e.to_string())?;
            (classes, 0, check.projection.stats.work, checked(check)?)
        }
    };
    if scan > work || work > limit {
        return Err("invalid discovery work accounting".into());
    }
    serde_json::to_string(&Sample {
        schema: if matches!(mode, Discover | Explicit) {
            "model-workbench-lab/class-discovery/v1"
        } else {
            "model-workbench-lab/safety-selection/v1"
        },
        revision: env!("WORKBENCH_BUILD_REVISION"),
        source_sha256: doc.source_sha256(),
        scenario,
        property,
        mode: mode
            .to_possible_value()
            .expect("valid discovery mode")
            .get_name(),
        limit: limit.to_string(),
        proposed,
        discovery_work: scan.to_string(),
        total_work: work.to_string(),
        check_ns: start.elapsed().as_nanos().to_string(),
        result,
    })
    .map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {

    fn run(args: impl Iterator<Item = String>) -> Result<String, String> {
        let crate::cli::Command::ClassDiscovery(args) =
            crate::cli::study_command("class-discovery", args)?
        else {
            unreachable!("class-discovery arguments");
        };
        super::run(args)
    }
    use serde_json::{Value, json};

    #[test]
    fn selector_preserves_the_early_outbox_violation_and_reports_replay_separately() {
        if crate::heap::allocator() != "system" {
            return;
        }
        let path = concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../examples/transactional-outbox/inductive_outbox.model"
        );
        let observe = |mode: &str, limit: &str| -> Value {
            let args = [mode, path, "Speculative", "DurablePublication", limit];
            serde_json::from_str(&run(args.into_iter().map(str::to_owned)).unwrap()).unwrap()
        };
        let selected = observe("select", "184");
        assert_eq!(
            selected["schema"],
            "model-workbench-lab/safety-selection/v1"
        );
        assert_eq!(selected["result"]["kind"], "ordinary");
        assert_eq!(selected["result"]["reason"], "small_layout");
        assert_eq!(selected["total_work"], "184");
        assert_eq!(selected["result"]["outcome"], "violation");
        assert!(
            selected["result"]["separate_replay_work"]
                .as_str()
                .unwrap()
                .parse::<u64>()
                .unwrap()
                > 0
        );
        assert_eq!(
            selected["result"]["trace_sha256"].as_str().unwrap().len(),
            64
        );
        assert!(selected["result"].get("representatives").is_none());
        let labeled = observe("labeled", "184");
        assert_eq!(labeled["result"]["reason"], "labeled");
        assert_eq!(
            selected["result"]["trace_sha256"],
            labeled["result"]["trace_sha256"]
        );
        let interrupted = observe("select", "183");
        assert_eq!(interrupted["result"]["outcome"], "cutoff");
        assert!(interrupted["result"]["trace_sha256"].is_null());
        let projected = observe("project", "184");
        assert_eq!(projected["result"]["outcome"], "cutoff");
        assert_eq!(projected["result"]["cutoff"], "traversal");
        assert!(projected["result"].get("labeled_states").is_none());
    }

    #[test]
    fn a_full_key_spends_planning_work_before_ordinary_search() {
        if crate::heap::allocator() != "system" {
            return;
        }
        let path = concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../examples/lease-cancellation/lease_cancellation.model"
        );
        let observe = |mode: &str, limit: &str| -> Value {
            let args = [mode, path, "Named", "LeadNeverCanceled", limit];
            serde_json::from_str(&run(args.into_iter().map(str::to_owned)).unwrap()).unwrap()
        };
        let selected = observe("select", "1397");
        let labeled = observe("labeled", "1397");
        let result = &selected["result"];
        assert_eq!(result["reason"], "full_key");
        assert_eq!(result["outcome"], "violation");
        assert_eq!(result["separate_replay_work"], "275");
        assert_eq!(result["trace_sha256"], labeled["result"]["trace_sha256"]);
        assert_eq!(selected["discovery_work"], "495");
        assert_eq!(selected["total_work"], "1298");
        let total = selected["total_work"]
            .as_str()
            .unwrap()
            .parse::<u64>()
            .unwrap();
        assert_eq!(
            total,
            803 + selected["discovery_work"]
                .as_str()
                .unwrap()
                .parse::<u64>()
                .unwrap()
        );
        let short = observe("select", &(total - 1).to_string());
        assert_eq!(short["result"]["outcome"], "cutoff");
        assert!(short["result"]["trace_sha256"].is_null());
        assert_eq!(observe("select", &total.to_string())["result"], *result);
    }

    #[test]
    fn matched_receipt_separates_scan_from_search() {
        if crate::heap::allocator() != "system" {
            return;
        }
        let path = concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../examples/authorization-scale/approval_membership_control.model"
        );
        let observe = |mode: &str, limit: u64, groups: &[&str]| {
            let budget = limit.to_string();
            let args = [mode, path, "Review", "RecordedMatchesEndorsement", &budget];
            run(args
                .into_iter()
                .chain(groups.iter().copied())
                .map(str::to_owned))
            .map(|s| serde_json::from_str::<Value>(&s).unwrap())
        };
        let group = ["Reviewer:FirstReviewer,SecondReviewer"];
        assert!(observe("explicit", 5000, &[]).is_err());
        assert!(observe("discover", 5000, &group).is_err());
        let first = observe("discover", 5_000_000, &[]).unwrap();
        let work = |key: &str| first[key].as_str().unwrap().parse::<u64>().unwrap();
        let scan = work("discovery_work");
        let selected = observe("select", 5_000_000, &[]).unwrap();
        for field in ["result", "proposed", "discovery_work", "total_work"] {
            assert_eq!(selected[field], first[field]);
        }
        assert!(scan > 0);
        assert_eq!(
            first["proposed"],
            json!([["Reviewer", ["FirstReviewer", "SecondReviewer"]]])
        );
        assert_eq!(first["result"]["representatives"], "5");
        assert_eq!(first["result"]["outcome"], "holds");
        let interrupted = observe("discover", scan - 1, &[]).unwrap();
        assert_eq!(interrupted["result"], json!({"kind":"discovery_cutoff"}));
        assert_eq!(interrupted["total_work"], (scan - 1).to_string());
        for delta in [0, 1] {
            let limit = work("total_work") - delta;
            let matched = observe("explicit", limit - scan, &group).unwrap();
            let auto = observe("discover", limit, &[]).unwrap();
            assert_eq!(
                auto["result"]["outcome"],
                if delta == 0 { "holds" } else { "cutoff" }
            );
            for path in ["/total_work", "/result/analysis_work"] {
                let amount = |row: &Value| {
                    row.pointer(path)
                        .unwrap()
                        .as_str()
                        .unwrap()
                        .parse::<u64>()
                        .unwrap()
                };
                assert_eq!(amount(&auto), amount(&matched) + scan);
            }
            for key in [
                "outcome",
                "cutoff",
                "representatives",
                "named_edges",
                "trace_sha256",
                "replay_work",
            ] {
                assert_eq!(auto["result"][key], matched["result"][key]);
            }
        }
    }
}
