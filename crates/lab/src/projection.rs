//! Matched ordinary and reduced checks with bounded witness replay.
use std::{fs, time::Instant};

use model_workbench::{
    DiagnosticKind, Document, EmptyGroupCacheStats, Outcome, PrefixCutoff,
    ProjectedEmptyCacheReport, ProjectionCutoff, ProjectionOutcome, ProjectionReport,
    ProjectionVerdict, check, encode_trace, prepare, replay, study_fixed_ordered_safety,
    study_fixed_projected_payload_classes, study_fixed_projected_payload_empty_cache,
    study_fixed_projected_payload_safety, study_fixed_safety_prefix,
    study_fixed_safety_projected_prefix, study_fixed_safety_projection,
    study_fixed_safety_projection_empty_cache,
};
use serde_json::{Value, json};

#[derive(Debug, Default)]
struct Observation {
    outcome: &'static str,
    cutoff: Option<&'static str>,
    states: u64,
    named_edges: u64,
    work: u64,
    analysis_work: Option<u64>,
    replay_work: Option<u64>,
    witness_actions: Option<Vec<String>>,
    binding_counts: Option<(u64, u64)>,
    empty_cache: Option<EmptyGroupCacheStats>,
}

pub fn run(mut args: impl Iterator<Item = String>) -> Result<Value, String> {
    let mode = args.next().ok_or("missing projection study mode")?;
    let model = args.next().ok_or("missing model source path")?;
    let scenario = args.next().ok_or("missing scenario")?;
    let property = args.next().ok_or("missing state invariant")?;
    let limit = args
        .next()
        .ok_or("missing work limit")?
        .parse::<u64>()
        .map_err(|_| "invalid work limit")?;
    let args: Vec<_> = args.collect();
    const CLASS_CACHE: &str = "projected-classes-empty-cache";
    const PROJECTED_CACHE: &str = "projected-empty-cache";
    let class_mode = matches!(mode.as_str(), "projected-classes" | CLASS_CACHE);
    let swap = match (mode.as_str(), args.as_slice()) {
        ("projected-symmetry", [sort, first, second]) => Some((sort.as_str(), [first.as_str(), second.as_str()])),
        ("ordered" | "projected-classes" | CLASS_CACHE, [_, ..]) | ("ordinary" | "prefix" | "projected" | "projected-prefix" | PROJECTED_CACHE, []) => None,
        _ => return Err("usage: model-workbench-lab projection MODE MODEL SCENARIO PROPERTY LIMIT [SORT [FIRST SECOND] | SORT:MEMBER,MEMBER ...]".into()),
    };
    let classes = if class_mode {
        parse_classes(&args)?
    } else {
        Vec::new()
    };
    let representative = matches!(
        mode.as_str(),
        "projected"
            | "projected-prefix"
            | "ordered"
            | "projected-symmetry"
            | "projected-classes"
            | CLASS_CACHE
            | PROJECTED_CACHE
    );
    if crate::heap::allocator() != "system" {
        return Err("projection comparison requires an ordinary system-allocator build".into());
    }
    let source = fs::read_to_string(model).map_err(|error| error.to_string())?;
    let setup = Instant::now();
    let (document, preparation) = crate::phases::collect(|| prepare(&source));
    let document = document.map_err(|error| error.to_string())?;
    let prepare_ns = setup.elapsed().as_nanos().to_string();

    let start = Instant::now();
    let (sample, phases) = crate::phases::collect(|| match mode.as_str() {
        "prefix" => prefix(&document, &scenario, &property, limit),
        "projected" | "projected-prefix" => projected(
            &document,
            &scenario,
            &property,
            limit,
            mode == "projected-prefix",
        ),
        PROJECTED_CACHE => {
            let result =
                study_fixed_safety_projection_empty_cache(&document, &scenario, &property, limit)
                    .map_err(|error| error.to_string())?;
            empty_cache_observation(result)
        }
        "projected-symmetry" => {
            let (sort, variants) = swap.expect("the symmetric study requires an enum swap");
            let result = study_fixed_projected_payload_safety(
                &document, &scenario, &property, sort, variants, limit,
            )
            .map_err(|error| error.to_string())?;
            reduced_observation(result)
        }
        "projected-classes" | CLASS_CACHE => {
            let groups = classes
                .iter()
                .map(|(sort, members)| (*sort, members.as_slice()))
                .collect::<Vec<_>>();
            if mode == CLASS_CACHE {
                let result = study_fixed_projected_payload_empty_cache(
                    &document, &scenario, &property, &groups, limit,
                )
                .map_err(|error| error.to_string())?;
                return empty_cache_observation(result);
            }
            let result = study_fixed_projected_payload_classes(
                &document, &scenario, &property, &groups, limit,
            )
            .map_err(|error| error.to_string())?;
            reduced_observation(result)
        }
        "ordered" => {
            let sorts = args.iter().map(String::as_str).collect::<Vec<_>>();
            let result = study_fixed_ordered_safety(&document, &scenario, &property, &sorts, limit)
                .map_err(|error| error.to_string())?;
            reduced_observation(result)
        }
        _ => ordinary(&document, &scenario, &property, limit),
    });
    let check_ns = start.elapsed().as_nanos().to_string();
    let sample = sample?;
    if sample.work > limit {
        return Err("projection study exceeded its work allowance".into());
    }
    let mut report = json!({
        "schema": "model-workbench-lab/safety-projection/v1",
        "revision": env!("WORKBENCH_BUILD_REVISION"),
        "source_sha256": document.source_sha256(),
        "mode": mode,
        "scenario": scenario,
        "property": property,
        "limit": limit.to_string(),
        "phase_events": cfg!(feature = "phase-events"),
        "preparation": preparation,
        "phases": phases,
        "prepare_ns": prepare_ns,
        "check_ns": check_ns,
        "outcome": sample.outcome,
        "cutoff": sample.cutoff,
        "count_basis": if representative { "representative" } else { "labeled" },
        "states": sample.states.to_string(),
        "generated_named_edges": sample.named_edges.to_string(),
        "work": sample.replay_work.map(|_| sample.work.to_string()),
        "search_work": (sample.work - sample.replay_work.unwrap_or_default()).to_string(),
        "analysis_work": sample.analysis_work.map(|work| work.to_string()),
        "replay_work": sample.replay_work.map(|work| work.to_string()),
        "witness_depth": sample.witness_actions.as_ref().map(Vec::len),
    });
    if let Some(actions) = sample.witness_actions {
        report["witness_actions"] = json!(actions);
    }
    if let Some((candidates, rejections)) = sample.binding_counts {
        report["binding_candidates"] = json!(candidates.to_string());
        report["prefix_rejections"] = json!(rejections.to_string());
    }
    if let Some((sort, variants)) = swap {
        report["atom_swap"] = json!([sort, variants[0], variants[1]]);
    }
    if mode == "ordered" {
        report["anonymous_sorts"] = json!(args);
    }
    if class_mode {
        report["atom_classes"] = json!(classes);
    }
    if matches!(mode.as_str(), CLASS_CACHE | PROJECTED_CACHE) {
        report["empty_cache"] = sample.empty_cache.map_or(Value::Null, |cache| {
            json!({
                "hits": cache.hits.to_string(),
                "charged_work": cache.charged_work.to_string(),
                "retained_keys": cache.retained_keys.to_string(),
                "retained_ordinals": cache.retained_ordinals.to_string(),
            })
        });
    }
    Ok(report)
}

pub(crate) fn parse_classes(args: &[String]) -> Result<Vec<(&str, Vec<&str>)>, String> {
    args.iter()
        .map(|group| {
            let (sort, members) = group
                .split_once(':')
                .ok_or("expected an enum class as SORT:MEMBER,MEMBER")?;
            let members: Vec<_> = members.split(',').collect();
            if sort.is_empty() || members.len() < 2 || members.iter().any(|name| name.is_empty()) {
                return Err("expected an enum class as SORT:MEMBER,MEMBER");
            }
            Ok((sort, members))
        })
        .collect::<Result<Vec<_>, _>>()
        .map_err(str::to_owned)
}

fn ordinary(
    document: &Document,
    scenario: &str,
    property: &str,
    limit: u64,
) -> Result<Observation, String> {
    let check =
        check(document, scenario, property, Some(limit)).map_err(|error| error.to_string())?;
    let mut sample = Observation {
        states: check.stats.states,
        named_edges: check.stats.named_edges,
        work: check.stats.work,
        replay_work: Some(0),
        ..Observation::default()
    };
    sample.outcome = match check.outcome {
        Outcome::Holds => "holds",
        Outcome::Cutoff => {
            sample.cutoff = Some("check");
            "cutoff"
        }
        Outcome::Violation => {
            let trace = encode_trace(&check).map_err(|error| error.to_string())?;
            let remaining = limit
                .checked_sub(sample.work)
                .ok_or("check exceeded the work limit")?;
            match replay(document, &trace, Some(remaining)) {
                Ok(verified) => {
                    sample.replay_work = Some(verified.work);
                    sample.work = sample
                        .work
                        .checked_add(verified.work)
                        .ok_or("check and replay work overflowed")?;
                    sample.witness_actions = Some(
                        verified
                            .witness
                            .steps
                            .into_iter()
                            .map(|step| step.action)
                            .collect(),
                    );
                    "violation"
                }
                // Workbench's replay diagnostic does not expose the actual work
                // spent on an interrupted replay. Retain only the search work.
                Err(error) if error.kind == DiagnosticKind::Cutoff => {
                    sample.cutoff = Some("replay");
                    sample.replay_work = None;
                    "cutoff"
                }
                Err(error) => return Err(error.to_string()),
            }
        }
        other => {
            return Err(format!(
                "expected a state-invariant result, received {other:?}"
            ));
        }
    };
    Ok(sample)
}

fn projected(
    document: &Document,
    scenario: &str,
    property: &str,
    limit: u64,
    prune_bindings: bool,
) -> Result<Observation, String> {
    let report = if prune_bindings {
        study_fixed_safety_projected_prefix(document, scenario, property, limit)
    } else {
        study_fixed_safety_projection(document, scenario, property, limit)
    }
    .map_err(|error| error.to_string())?;
    reduced_observation(report)
}

fn empty_cache_observation(report: ProjectedEmptyCacheReport) -> Result<Observation, String> {
    let mut sample = reduced_observation(report.reference)?;
    sample.empty_cache = report.cache;
    Ok(sample)
}

fn reduced_observation(report: ProjectionReport) -> Result<Observation, String> {
    let (outcome, witness_actions) = match report.outcome {
        ProjectionOutcome::Checked(ProjectionVerdict::Holds) => ("holds", None),
        ProjectionOutcome::Checked(ProjectionVerdict::Cutoff) => ("cutoff", None),
        ProjectionOutcome::Checked(ProjectionVerdict::Violation(witness)) => (
            "violation",
            Some(
                witness
                    .edges
                    .iter()
                    .map(|edge| edge.name.to_string())
                    .collect(),
            ),
        ),
        other => {
            return Err(format!(
                "reduced search did not yield a checked safety result: {other:?}"
            ));
        }
    };
    let cutoff = report.cutoff.map(projection_cutoff);
    Ok(Observation {
        outcome,
        cutoff,
        states: u64::try_from(report.stats.states).map_err(|_| "state counter overflowed")?,
        named_edges: report.stats.named_edges,
        work: report.stats.work,
        analysis_work: Some(report.analysis_work),
        replay_work: Some(report.replay_work),
        witness_actions,
        empty_cache: None,
        binding_counts: report
            .binding_counts
            .map(|counts| (counts.candidates, counts.rejections)),
    })
}

pub(crate) fn projection_cutoff(reason: ProjectionCutoff) -> &'static str {
    match reason {
        ProjectionCutoff::Planning => "planning",
        ProjectionCutoff::Traversal => "traversal",
        ProjectionCutoff::Retention => "retention",
        ProjectionCutoff::Replay => "replay",
    }
}

fn prefix(
    document: &Document,
    scenario: &str,
    property: &str,
    limit: u64,
) -> Result<Observation, String> {
    let report = study_fixed_safety_prefix(document, scenario, property, limit)
        .map_err(|error| error.to_string())?;
    let (outcome, witness_actions) = match report.report.verdict {
        ProjectionVerdict::Holds => ("holds", None),
        ProjectionVerdict::Cutoff => ("cutoff", None),
        ProjectionVerdict::NoInitialState => ("no_initial_state", None),
        ProjectionVerdict::NoInstance => ("no_instance", None),
        ProjectionVerdict::Violation(witness) => (
            "violation",
            Some(
                witness
                    .edges
                    .iter()
                    .map(|edge| edge.name.to_string())
                    .collect(),
            ),
        ),
        other => {
            return Err(format!(
                "binding-prefix search did not yield an applicable safety result: {other:?}"
            ));
        }
    };
    let cutoff = report.cutoff.map(|reason| match reason {
        PrefixCutoff::Admission => "admission",
        PrefixCutoff::Planning => "planning",
        PrefixCutoff::Traversal => "traversal",
        PrefixCutoff::Replay => "replay",
    });
    Ok(Observation {
        outcome,
        cutoff,
        states: u64::try_from(report.report.stats.states)
            .map_err(|_| "state counter overflowed")?,
        named_edges: report.report.stats.named_edges,
        work: report.report.stats.work,
        analysis_work: Some(report.analysis_work),
        replay_work: Some(report.replay_work),
        witness_actions,
        binding_counts: Some((report.candidates_visited, report.prefix_rejections)),
        empty_cache: None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ordered_command_reports_representatives_and_checked_failure() {
        let model = concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../examples/ordered-request-queue/ordered_request_queue.model"
        );
        let request = |property| ["ordered", model, "Open", property, "1000000", "Request"];
        let measured = run(request("WithinCapacity").into_iter().map(str::to_owned));
        if crate::heap::allocator() != "system" {
            assert!(measured.unwrap_err().contains("system-allocator"));
            return;
        }
        let full = measured.unwrap();
        assert_eq!(full["outcome"], "holds");
        assert_eq!(full["count_basis"], "representative");
        assert_eq!(full["states"], "4");
        assert_eq!(full["generated_named_edges"], "9");
        assert_eq!(full["anonymous_sorts"], json!(["Request"]));

        let violation = run(request("NoDuplicates").into_iter().map(str::to_owned)).unwrap();
        assert_eq!(violation["outcome"], "violation");
        assert_eq!(violation["witness_depth"], 2);
        assert_eq!(violation["witness_actions"], json!(["submit", "submit"]));
        assert!(
            violation["replay_work"]
                .as_str()
                .unwrap()
                .parse::<u64>()
                .unwrap()
                > 0
        );

        let missing_sort = request("WithinCapacity")
            .into_iter()
            .take(5)
            .map(str::to_owned);
        assert!(run(missing_sort).is_err());
    }
    #[test]
    fn projected_classes_report_a_lifting_cutoff() {
        let model = concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../examples/approval-recording/approval_recording.model"
        );
        let result = run([
            "projected-classes",
            model,
            "Review",
            "RecordedMatchesEndorsement",
            "1",
            "Reviewer:FirstReviewer,SecondReviewer",
        ]
        .into_iter()
        .map(str::to_owned));
        if crate::heap::allocator() != "system" {
            assert!(result.unwrap_err().contains("system-allocator"));
            return;
        }
        let cutoff = result.unwrap();
        assert_eq!(cutoff["cutoff"], "planning");
        assert_eq!(cutoff["states"], "0");
        assert_eq!(cutoff["analysis_work"], cutoff["search_work"]);
        assert_eq!(
            cutoff["atom_classes"],
            json!([["Reviewer", ["FirstReviewer", "SecondReviewer"]]])
        );
    }

    #[test]
    fn projection_only_cache_reports_representatives_without_a_class_argument() {
        let source = concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../examples/durable-inbox/durable_inbox.model"
        );
        let arguments = [
            "projected-empty-cache",
            source,
            "Safe",
            "AtMostOnce",
            "5000000",
        ];
        let sample = run(arguments.into_iter().map(str::to_owned));
        if crate::heap::allocator() != "system" {
            assert!(sample.unwrap_err().contains("system-allocator"));
            return;
        }
        let report = sample.unwrap();
        assert_eq!(report["outcome"], "holds");
        assert_eq!(report["count_basis"], "representative");
        assert_eq!(report["states"], "27");
        assert_eq!(report["generated_named_edges"], "72");
        assert!(report.get("atom_classes").is_none());
        let cache = &report["empty_cache"];
        assert!(cache["hits"].as_str().unwrap().parse::<u64>().unwrap() > 0);
        assert!(
            cache["charged_work"]
                .as_str()
                .unwrap()
                .parse::<u64>()
                .unwrap()
                > 0
        );
        assert!(
            run(arguments
                .into_iter()
                .chain(["Request:First,Second"])
                .map(str::to_owned))
            .is_err()
        );
    }
}
