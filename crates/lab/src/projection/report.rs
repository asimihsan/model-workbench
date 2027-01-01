//! JSON projections for measured binding and cache execution metadata.
use model_workbench::{
    BindingExecution, BindingStrategy, BindingStrategyCounts, TransitionCacheAvailability,
    TransitionCacheExecution, TransitionCacheKind,
};
use serde_json::{Value, json};

pub(super) fn cache_execution_report(execution: TransitionCacheExecution) -> Value {
    let requested = match execution.requested {
        TransitionCacheKind::EmptyGroups => "empty_groups",
        TransitionCacheKind::Deltas => "deltas",
    };
    let availability = match execution.availability {
        TransitionCacheAvailability::NotPlanned => json!({"status": "not_planned"}),
        TransitionCacheAvailability::AnalysisLimit => json!({"status": "analysis_limit"}),
        TransitionCacheAvailability::Ready {
            eligible_actions,
            retention_disabled,
        } => json!({
            "status": "ready",
            "eligible_actions": eligible_actions.to_string(),
            "retention_disabled": retention_disabled,
        }),
    };
    json!({
        "requested": requested,
        "availability": availability,
        "retention_limited_groups": execution.retention_limited_groups.to_string(),
    })
}

pub(super) fn binding_execution_report(execution: BindingExecution) -> Value {
    let requested = match execution.requested {
        BindingStrategy::Enumerate => "enumerate",
        BindingStrategy::Prefix => "prefix",
        BindingStrategy::Membership => "membership",
    };
    let counters = |counts: BindingStrategyCounts| {
        json!({
            "enumerate": counts.enumerate.to_string(),
            "prefix": counts.prefix.to_string(),
            "membership": counts.membership.to_string(),
        })
    };
    json!({
        "requested": requested,
        "planned_actions": counters(execution.planned_actions),
        "started_groups": counters(execution.started_groups),
    })
}
