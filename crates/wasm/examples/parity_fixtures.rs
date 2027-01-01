//! Native oracle for the generated JavaScript export integration gate.
#[path = "parity_fixtures/bundle.rs"]
mod bundle;
#[path = "parity_fixtures/continuation.rs"]
mod continuation;
#[path = "parity_fixtures/contrast.rs"]
mod contrast;
#[path = "parity_fixtures/coverage.rs"]
mod coverage;
#[path = "parity_fixtures/fairness.rs"]
mod fairness;
#[path = "parity_fixtures/reduction.rs"]
mod reduction;
use serde_json::{Value, json};
fn add(fixtures: &mut Vec<Value>, request: Value) -> Value {
    let request = serde_json::to_string(&request).unwrap();
    let response: Value =
        serde_json::from_str(&model_workbench::wire::execute_json(&request)).unwrap();
    fixtures.push(json!({"request":request,"expected":response}));
    response
}
fn main() {
    let package = include_str!("../../../examples/pip/packages.model");
    let lock = include_str!("../../../examples/fair-lock/fair_lock.model");
    let mut cases = Vec::new();
    contrast::fixtures(&mut cases, lock);
    fairness::fixtures(&mut cases, lock);
    reduction::fixtures(&mut cases);
    continuation::fixtures(&mut cases);
    bundle::fixtures(&mut cases);
    let generated = add(
        &mut cases,
        json!({"operation":"check","source":package,"scenario":"inferred","property":"VersionClash"}),
    );
    assert_eq!(generated["ok"], true, "{generated}");
    assert_eq!(generated["report"]["outcome"], "instance_found");
    let artifact = generated["report"]["instance_artifact"].as_str().unwrap();
    let pinned = add(
        &mut cases,
        json!({"operation":"check_pinned","source":package,"scenario":"inferred","property":"InstalledDependencies","instance":artifact}),
    );
    assert_eq!(pinned["report"]["outcome"], "violation", "{pinned}");
    let replayed = add(
        &mut cases,
        json!({"operation":"replay","source":package,"trace":pinned["report"]["trace"]}),
    );
    assert_eq!(replayed["ok"], true, "{replayed}");
    let lasso = add(
        &mut cases,
        json!({"operation":"check","source":lock,"scenario":"Weak","property":"NoStarvation"}),
    );
    assert!(lasso["report"]["lasso"].is_object(), "{lasso}");
    let replayed = add(
        &mut cases,
        json!({"operation":"replay","source":lock,"trace":lasso["report"]["trace"]}),
    );
    assert_eq!(replayed["ok"], true, "{replayed}");
    for (source, trace) in [
        (package, &pinned["report"]["trace"]),
        (lock, &lasso["report"]["trace"]),
    ] {
        let drawn = add(
            &mut cases,
            json!({"operation":"replay_diagram","source":source,"trace":trace}),
        );
        assert_eq!(drawn["report"]["kind"], "replay_diagram_v1", "{drawn}");
    }
    for limit in [
        "0",
        "9007199254740991",
        "9007199254740992",
        "9007199254740993",
        "18446744073709551615",
    ] {
        let response = add(
            &mut cases,
            json!({"operation":"check","source":lock,"scenario":"Weak","property":"MutualExclusion","options":{"work_limit":limit}}),
        );
        assert_eq!(response["ok"], true, "{response}");
        assert_eq!(
            response["report"]["outcome"],
            if limit == "0" { "cutoff" } else { "holds" }
        );
    }
    for limit in [
        json!(9007199254740992u64),
        json!("18446744073709551616"),
        json!("01"),
    ] {
        let response = add(
            &mut cases,
            json!({"operation":"check","source":lock,"scenario":"Weak","property":"MutualExclusion","options":{"work_limit":limit}}),
        );
        assert_eq!(response["ok"], false);
    }
    for source in ["model", &" ".repeat(model_workbench::SOURCE_BYTE_LIMIT + 1)] {
        assert_eq!(
            add(
                &mut cases,
                json!({"operation":"check","source":source,"scenario":"S","property":"P"})
            )["ok"],
            false
        );
    }
    assert_eq!(
        add(
            &mut cases,
            json!({"operation":"check_pinned","source":format!("{package}\n"),"scenario":"inferred","property":"InstalledDependencies","instance":artifact})
        )["ok"],
        false
    );
    // Exercise the adapter's explicit representative request, then use its
    // concrete saved configuration through ordinary behavioral checking.
    let representative = add(
        &mut cases,
        json!({"operation":"check","source":package,"scenario":"inferred","property":"VersionClash","options":{"symmetry":{"keys":["name","version"]}}}),
    );
    assert_eq!(representative["ok"], true, "{representative}");
    assert_eq!(representative["report"]["coverage"], "representatives");
    assert_eq!(representative["report"]["engine"], "structured");
    let concrete = add(
        &mut cases,
        json!({"operation":"check_pinned","source":package,"scenario":"inferred","property":"InstalledDependencies","instance":representative["report"]["instance_artifact"]}),
    );
    assert_eq!(concrete["report"]["outcome"], "violation", "{concrete}");
    assert_eq!(concrete["report"]["engine"], "pinned");
    assert_eq!(
        add(
            &mut cases,
            json!({"operation":"replay","source":package,"trace":concrete["report"]["trace"]})
        )["ok"],
        true
    );
    for source in [
        "model C { sig V enum Color {A,B} const label: TotalMap<V,Color> fact Keys = allDistinct(label) predicate Pick = true scenario S {scope V = {a,b}} find instance Pick in S }",
        "model C { sig V enum Color {A,B} const label: TotalMap<V,Color> const extra: TotalMap<V,Color> fact Keys = allDistinct(label,extra) predicate Pick = true scenario S {scope V = exactly 2} find instance Pick in S }",
    ] {
        let response = add(
            &mut cases,
            json!({"operation":"check","source":source,"scenario":"S","property":"Pick","options":{"symmetry":{"keys":["label"]}}}),
        );
        assert_eq!(response["error"]["kind"], "unsupported", "{response}");
    }
    let names = (0..65)
        .map(|i| format!("v{i}"))
        .collect::<Vec<_>>()
        .join(",");
    for (edges, outcome) in [
        ("{(v0,v64)}", "instance_found"),
        ("{(v0,v64),(v64,v0)}", "no_instance"),
    ] {
        let source = format!(
            "model Wide {{sig V const edges: Rel<V,V> fact Dag = acyclic(edges) predicate Pick = true scenario S {{scope V = {{{names}}} bind edges = {edges}}} find instance Pick in S}}"
        );
        let response = add(
            &mut cases,
            json!({"operation":"check","source":source,"scenario":"S","property":"Pick"}),
        );
        if outcome == "instance_found" {
            assert_eq!(response["report"]["outcome"], outcome, "{response}");
        } else {
            assert_eq!(response["error"]["kind"], outcome, "{response}");
        }
    }
    let boundary = "model G {sig V const edges: Rel<V,V> fact Dag = acyclic(edges) predicate Pick = true scenario S {scope V = exactly 6} find instance Pick in S}";
    for mode in ["generic", "auto", "structured"] {
        let accepted = add(
            &mut cases,
            json!({"operation":"check","source":boundary.replace("exactly 6", "exactly 5"),"scenario":"S","property":"Pick","options":{"generation":mode}}),
        );
        assert_eq!(
            accepted["report"]["outcome"], "instance_found",
            "mode={mode}: {accepted}"
        );
        let response = add(
            &mut cases,
            json!({"operation":"check","source":boundary,"scenario":"S","property":"Pick","options":{"generation":mode}}),
        );
        assert_eq!(response["error"]["kind"], "unsupported", "{response}");
        for constants in [
            "const missing: Empty const edges: Rel<V,V>",
            "const edges: Rel<V,V> const missing: Empty",
        ] {
            let source = format!(
                "model G {{sig V sig Empty {constants} fact Dag = acyclic(edges) predicate Pick = true scenario S {{scope V = exactly 2 scope Empty = exactly 0}} find instance Pick in S}}"
            );
            let response = add(
                &mut cases,
                json!({"operation":"check","source":source,"scenario":"S","property":"Pick","options":{"generation":mode}}),
            );
            assert_eq!(
                response["error"]["kind"], "no_instance",
                "mode={mode}: {response}"
            );
        }
    }
    let startup = include_str!("../../../examples/startup/startup.model");
    let generated = add(
        &mut cases,
        json!({"operation":"check","source":startup,"scenario":"Fair","property":"HasDependency"}),
    );
    assert_eq!(
        generated["report"]["outcome"], "instance_found",
        "{generated}"
    );
    let startup_artifact = generated["report"]["instance_artifact"].as_str().unwrap();
    for (scenario, property, outcome) in [
        ("Fair", "RunningDependencies", "holds"),
        ("Fair", "AllStarted", "found"),
        ("Fair", "EventuallyStarted", "holds"),
        ("Fair", "UnsafeRunningDependencies", "violation"),
        ("Unfair", "EventuallyStarted", "violation"),
    ] {
        let response = add(
            &mut cases,
            json!({"operation":"check_pinned","source":startup,"scenario":scenario,"property":property,"instance":startup_artifact}),
        );
        assert_eq!(response["report"]["outcome"], outcome, "{response}");
        if property == "UnsafeRunningDependencies" || scenario == "Unfair" {
            assert_eq!(
                response["report"]["lasso"].is_object(),
                scenario == "Unfair"
            );
            let replayed = add(
                &mut cases,
                json!({"operation":"replay","source":startup,"trace":response["report"]["trace"]}),
            );
            assert_eq!(replayed["ok"], true, "{replayed}");
        }
    }
    for operation in ["check_pinned", "replay"] {
        let mut request = json!({"operation":operation,"source":startup,"scenario":"Fair","property":"HasDependency"});
        if operation == "check_pinned" {
            request["instance"] = json!(" ".repeat(model_workbench::INSTANCE_BYTE_LIMIT + 1));
        } else {
            request.as_object_mut().unwrap().remove("scenario");
            request.as_object_mut().unwrap().remove("property");
            request["trace"] = json!(" ".repeat(model_workbench::TRACE_BYTE_LIMIT + 1));
        }
        assert_eq!(add(&mut cases, request)["ok"], false);
    }
    let request = "{\"operation\":\"check\",\"operation\":\"check\"}";
    let response: Value =
        serde_json::from_str(&model_workbench::wire::execute_json(request)).unwrap();
    assert_eq!(response["ok"], false);
    cases.push(json!({"request":request,"expected":response}));
    let description = add(&mut cases, json!({"operation":"describe","source":lock}));
    assert_eq!(
        description["report"]["description"]["queries"]
            .as_array()
            .unwrap()
            .len(),
        5
    );
    for mode in ["auto", "enumerate"] {
        let response = add(
            &mut cases,
            json!({"operation":"check","source":lock,"scenario":"Weak","property":"BothWaiting","options":{"execution":mode}}),
        );
        assert_eq!(response["report"]["execution"]["mode"], mode);
        assert_eq!(response["report"]["outcome"], "found");
    }
    let six = lock.replace("scope Client = {alice, bob}", "scope Client = exactly 6");
    let response = add(
        &mut cases,
        json!({"operation":"check","source":six,"scenario":"Weak","property":"MutualExclusion"}),
    );
    assert_eq!(response["report"]["outcome"], "holds");
    assert_eq!(response["report"]["stats"]["states"], "256");
    let empty = "model EmptyMap { sig K sig V var m: TotalMap<K,Rel<V,V>> init { all k in K: m[k] == {} } action stay() where { m' == m } invariant Good = true scenario S {scope K = exactly 0 scope V = exactly 6} check Good in S }";
    let response = add(
        &mut cases,
        json!({"operation":"check","source":empty,"scenario":"S","property":"Good"}),
    );
    assert_eq!(response["report"]["outcome"], "holds", "{response}");
    assert_eq!(
        response["report"]["execution"]["direct_initialization"],
        true
    );
    let fencing = include_str!("../../../examples/fencing/fencing.model");
    for (scenario, outcome) in [
        ("Safe", "holds"),
        ("LeaseOnly", "violation"),
        ("VolatileFence", "violation"),
    ] {
        let response = add(
            &mut cases,
            json!({"operation":"check","source":fencing,"scenario":scenario,"property":"NoStaleWrites"}),
        );
        assert_eq!(response["report"]["outcome"], outcome);
        if outcome == "violation" {
            let replayed = add(
                &mut cases,
                json!({"operation":"replay","source":fencing,"trace":response["report"]["trace"]}),
            );
            assert_eq!(replayed["ok"], true);
        }
    }
    let quorums = include_str!("../../../examples/flexible-paxos/quorums.model");
    for (scenario, property) in [
        ("Safe", "SamePhaseDisjoint"),
        ("Permissive", "BadCrossPhase"),
    ] {
        let response = add(
            &mut cases,
            json!({"operation":"check","source":quorums,"scenario":scenario,"property":property}),
        );
        assert_eq!(response["report"]["outcome"], "instance_found");
    }
    // Canonical finite protocols: correct controls, broken controls and replay
    // must agree byte-for-byte through native and actual WASM bindings.
    for (source, scenario, property, outcome) in [
        (
            include_str!("../../../examples/two-phase-commit/two_phase_commit.model"),
            "Safe",
            "Consistent",
            "holds",
        ),
        (
            include_str!("../../../examples/two-phase-commit/two_phase_commit.model"),
            "Broken",
            "Consistent",
            "violation",
        ),
        (
            include_str!("../../../examples/workshop-claims/workshop_claims.model"),
            "SafeDesk",
            "OneVisitPerClaim",
            "holds",
        ),
        (
            include_str!("../../../examples/workshop-claims/workshop_claims.model"),
            "ReusableClaim",
            "OneVisitPerClaim",
            "violation",
        ),
        (
            include_str!("../../../examples/workshop-claims/workshop_claims.model"),
            "UncheckedSession",
            "NoOldAdmission",
            "violation",
        ),
        (
            include_str!("../../../examples/workshop-claims/workshop_claims.model"),
            "SafeDesk",
            "OldClaimsClear",
            "violation",
        ),
        (
            include_str!("../../../examples/workshop-claims/workshop_claims.model"),
            "ScheduledCleanup",
            "OldClaimsClear",
            "holds",
        ),
        (
            include_str!("../../../examples/durable-inbox/durable_inbox.model"),
            "Safe",
            "AtMostOnce",
            "holds",
        ),
        (
            include_str!("../../../examples/durable-inbox/durable_inbox.model"),
            "Split",
            "AtMostOnce",
            "violation",
        ),
        (
            include_str!("../../../examples/durable-inbox/durable_inbox.model"),
            "Forgotten",
            "AtMostOnce",
            "violation",
        ),
        (
            include_str!("../../../examples/durable-inbox/durable_inbox.model"),
            "LostEffect",
            "AckedEffect",
            "violation",
        ),
    ] {
        let response = add(
            &mut cases,
            json!({"operation":"check","source":source,"scenario":scenario,"property":property}),
        );
        assert_eq!(response["ok"], true, "{response}");
        assert_eq!(response["report"]["outcome"], outcome, "{response}");
        if outcome == "violation" {
            let replayed = add(
                &mut cases,
                json!({"operation":"replay","source":source,"trace":response["report"]["trace"]}),
            );
            assert_eq!(replayed["ok"], true, "{replayed}");
        }
    }
    let print_shop = include_str!("../../../examples/print-shop/print_shop.model");
    for (scenario, property, outcome) in [
        ("LateBookmark", "NoSkippedPage", "violation"),
        ("BellsOnly", "NoSkippedPage", "violation"),
        ("ReadThrough", "NoSkippedPage", "holds"),
        ("ReadThrough", "AllOrdersPrinted", "violation"),
        ("RoutineInspection", "NoSkippedPage", "holds"),
        ("RoutineInspection", "AllOrdersPrinted", "holds"),
        ("RoutineInspection", "Recovered", "found"),
    ] {
        let response = add(
            &mut cases,
            json!({"operation":"check","source":print_shop,"scenario":scenario,"property":property}),
        );
        assert_eq!(response["ok"], true, "{response}");
        assert_eq!(response["report"]["outcome"], outcome, "{response}");
        if matches!(outcome, "found" | "violation") {
            let replayed = add(
                &mut cases,
                json!({"operation":"replay","source":print_shop,"trace":response["report"]["trace"]}),
            );
            assert_eq!(replayed["ok"], true, "{replayed}");
        }
    }
    let rollback = include_str!("../../../examples/rollback/rollback.model");
    for (scenario, property, outcome) in [
        ("fifo", "Quiescent", "found"),
        ("reorderable", "Quiescent", "found"),
        ("fifo", "ConvergedWhenQuiescent", "holds"),
        ("reorderable", "ConvergedWhenQuiescent", "violation"),
    ] {
        let response = add(
            &mut cases,
            json!({"operation":"check","source":rollback,"scenario":scenario,"property":property}),
        );
        assert_eq!(response["ok"], true, "{response}");
        assert_eq!(response["report"]["outcome"], outcome, "{response}");
        if matches!(outcome, "found" | "violation") {
            let replayed = add(
                &mut cases,
                json!({"operation":"replay","source":rollback,"trace":response["report"]["trace"]}),
            );
            assert_eq!(replayed["ok"], true, "{replayed}");
        }
    }
    let durable_inbox = include_str!("../../../examples/durable-inbox/durable_inbox.model");
    for (scenario, property, outcome) in [
        ("Safe", "AckedEffect", "holds"),
        ("Safe", "Defined", "holds"),
        ("Split", "Defined", "holds"),
        ("Forgotten", "Defined", "holds"),
        ("LostEffect", "Defined", "holds"),
        ("Safe", "RecoveredBoth", "found"),
        ("Safe", "CrashBeforeAck", "found"),
    ] {
        let response = add(
            &mut cases,
            json!({"operation":"check","source":durable_inbox,"scenario":scenario,"property":property}),
        );
        assert_eq!(response["ok"], true, "{response}");
        assert_eq!(response["report"]["outcome"], outcome, "{response}");
        if outcome == "found" {
            let replayed = add(
                &mut cases,
                json!({"operation":"replay","source":durable_inbox,"trace":response["report"]["trace"]}),
            );
            assert_eq!(replayed["ok"], true, "{replayed}");
        }
    }
    let photo_submission =
        include_str!("../../../examples/photo-submission/photo_submission.model");
    for (scenario, property, outcome) in [
        (
            "CaptureTimeCursor",
            "NoSubmittedPhotoBehindCursor",
            "violation",
        ),
        (
            "AppendPositionCursor",
            "NoSubmittedPhotoBehindCursor",
            "holds",
        ),
        ("CaptureTimeCursor", "AlbumComplete", "found"),
        ("AppendPositionCursor", "AlbumComplete", "found"),
        ("CaptureTimeCursor", "SplitImportComplete", "unreachable"),
        ("AppendPositionCursor", "SplitImportComplete", "found"),
    ] {
        let response = add(
            &mut cases,
            json!({"operation":"check","source":photo_submission,"scenario":scenario,"property":property}),
        );
        assert_eq!(response["ok"], true, "{response}");
        assert_eq!(response["report"]["outcome"], outcome, "{response}");
        if matches!(outcome, "found" | "violation") {
            let replayed = add(
                &mut cases,
                json!({"operation":"replay","source":photo_submission,"trace":response["report"]["trace"]}),
            );
            assert_eq!(replayed["ok"], true, "{replayed}");
        }
    }
    let library_enrollment =
        include_str!("../../../examples/library-enrollment/library_enrollment.model");
    for (scenario, property, outcome) in [
        ("ForeignBookmark", "BookmarkWithinBulletin", "violation"),
        ("ForeignBookmark", "NoOwedAnnouncementSkipped", "violation"),
        ("SnapshotOnOpen", "BookmarkWithinBulletin", "holds"),
        ("SnapshotOnOpen", "NoOwedAnnouncementSkipped", "violation"),
        ("MemberBookmark", "BookmarkWithinBulletin", "holds"),
        ("MemberBookmark", "NoOwedAnnouncementSkipped", "holds"),
        ("MemberBookmark", "ReadWaitingAnnouncement", "found"),
        ("SnapshotOnOpen", "ReadAfterOpening", "found"),
        ("MemberBookmark", "ReadAfterOpening", "found"),
    ] {
        let response = add(
            &mut cases,
            json!({"operation":"check","source":library_enrollment,"scenario":scenario,"property":property}),
        );
        assert_eq!(response["ok"], true, "{response}");
        assert_eq!(response["report"]["outcome"], outcome, "{response}");
        if matches!(outcome, "found" | "violation") {
            let replayed = add(
                &mut cases,
                json!({"operation":"replay","source":library_enrollment,"trace":response["report"]["trace"]}),
            );
            assert_eq!(replayed["ok"], true, "{replayed}");
        }
    }
    let quorum = r"
model QuorumSize {
    enum Replica { A, B, C, D }
    const votes: Set<Replica>
    predicate Ready = 3 < cardinality(votes)
    scenario Enough { bind votes = {A, B, C, D, A} }
    scenario Short { bind votes = {A, B, C, A} }
    find instance Ready in Enough
    find instance Ready in Short
}
";
    for (scenario, outcome) in [
        ("Enough", "instance_found"),
        ("Short", "instance_not_found"),
    ] {
        let response = add(
            &mut cases,
            json!({"operation":"check","source":quorum,"scenario":scenario,"property":"Ready"}),
        );
        assert_eq!(response["ok"], true, "{response}");
        assert_eq!(response["report"]["outcome"], outcome, "{response}");
    }
    coverage::fixtures(&mut cases);
    if let Some(path) = std::env::args().nth(1) {
        let frozen: Vec<Value> = serde_json::from_slice(&std::fs::read(path).unwrap()).unwrap();
        assert_eq!(cases.len(), frozen.len(), "frozen fixture count changed");
        for (index, (current, reference)) in cases.iter().zip(&frozen).enumerate() {
            assert!(
                current == reference,
                "frozen request/response/artifact mismatch at fixture {index}"
            );
        }
        eprintln!(
            "{} frozen request/response/artifact controls matched",
            cases.len()
        );
    }
    println!("{}", serde_json::to_string(&cases).unwrap());
}
