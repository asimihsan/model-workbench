// SPDX-License-Identifier: MPL-2.0
//! Matched, single-process observations for explicit and inferred classes.
//! Both arms use membership indexing and request original-model replay.
use model_workbench::{
    BindingStrategy, ClassDiscovery, Outcome, ProjectionOutcome, ReducedCheckOptions,
    ReducedSafetyCheck, check_reduced_safety_with_options, prepare, study_discovered_classes,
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

pub fn run(args: impl Iterator<Item = String>) -> Result<String, String> {
    let args: Vec<_> = args.collect();
    let [mode, path, scenario, property, limit, groups @ ..] = args.as_slice() else {
        return Err(
            "class-discovery discover|explicit MODEL SCENARIO PROPERTY LIMIT [SORT:A,B ...]".into(),
        );
    };
    if crate::heap::allocator() != "system" {
        return Err("class discovery requires the system allocator".into());
    }
    let limit = limit.parse::<u64>().map_err(|_| "invalid limit")?;
    let source = fs::read_to_string(path).map_err(|e| e.to_string())?;
    let doc = prepare(&source).map_err(|e| e.to_string())?;
    let start = Instant::now();
    let (proposed, scan, work, result) = match (mode.as_str(), groups.is_empty()) {
        ("discover", true) => match study_discovered_classes(&doc, scenario, property, limit)
            .map_err(|e| e.to_string())?
        {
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
        },
        ("explicit", false) => {
            let classes = crate::projection::parse_classes(groups)?;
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
        _ => return Err("supply classes only in explicit mode, with at least one group".into()),
    };
    if scan > work || work > limit {
        return Err("invalid discovery work accounting".into());
    }
    serde_json::to_string(&Sample {
        schema: "model-workbench-lab/class-discovery/v1",
        revision: env!("WORKBENCH_BUILD_REVISION"),
        source_sha256: doc.source_sha256(),
        scenario,
        property,
        mode,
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
    use super::*;
    use serde_json::{Value, json};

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
