use model_workbench::{
    BehaviorPath, ContrastAssessment, DistinguishingOptions as Options, Outcome,
    ScheduleFinding as Finding, SchedulePhase as Phase, find_distinguishing_schedule as find,
    prepare,
};

const PARCEL: &str = include_str!("../../../examples/parcel-signature/two_reasons.model");
const EARLY: &str = include_str!("fixtures/behavior-contrast-prefix.model");

#[test]
fn the_shared_tear_does_not_hide_a_wet_parcel() {
    let doc = prepare(PARCEL).unwrap();
    let run = |options| find(&doc, "NothingLost", "New", "Old", options).unwrap();
    let result = run(Options::default());
    assert!(result.shared_failures > 0);
    let Finding::Distinguished(report) = result.finding else {
        panic!("{result:?}")
    };
    let Some(ContrastAssessment::Behavior(assessment)) = report.assessment else {
        panic!()
    };
    assert_eq!(assessment.first_false, None);
    assert!(matches!(assessment.path,BehaviorPath::Blocked(b) if b.call==3 && b.action=="sign"));
    let trace = report.baseline.trace.unwrap();
    let steps = &trace.replay().witness.steps;
    assert_eq!(
        steps.iter().map(|s| s.action.as_str()).collect::<Vec<_>>(),
        ["soak", "take", "sign"]
    );
    assert_eq!(
        report.alternative.check.unwrap().result.unwrap().outcome,
        Outcome::Violation
    );
    assert!(matches!(
        find(&doc, "NothingLost", "Old", "New", Default::default())
            .unwrap()
            .finding,
        Finding::Exhausted
    ));
    for (work_limit, phase) in [
        (0, Phase::Initialization),
        (result.search_work - 1, Phase::Expansion),
        (result.search_work, Phase::Verification),
    ] {
        assert!(
            matches!(run(Options{work_limit,..Default::default()}).finding,Finding::Cutoff(p) if p==phase)
        );
    }
    for (pair_limit, value_limit) in [
        (0, 100),
        (100, 0),
        (result.pairs - 1, result.retained_values),
        (result.pairs, result.retained_values - 1),
    ] {
        assert!(matches!(
            run(Options {
                pair_limit,
                value_limit,
                ..Default::default()
            })
            .finding,
            Finding::Cutoff(Phase::Retention)
        ));
    }
}

#[test]
fn earlier_violation_disqualifies_a_later_block() {
    let doc = prepare(EARLY).unwrap();
    assert!(matches!(
        find(&doc, "Safe", "A", "B", Default::default())
            .unwrap()
            .finding,
        Finding::Exhausted
    ));
}

// Two live states per machine. Entries 0 and 1 select a state, 2 violates
// the invariant and 3 disables the call. Rows are indexed by policy, then
// current state, then action.
fn machine(table: &[u8; 8]) -> String {
    let mut source = String::from(
        "model Pair { const policy: Bool var flag: Bool var bad: Bool init { not flag and not bad } ",
    );
    for (action, name) in ["alpha", "beta"].iter().enumerate() {
        let predicate = |target| {
            let mut terms = vec!["false".to_owned()];
            for row in 0..4 {
                if table[row * 2 + action] == target {
                    terms.push(format!(
                        "(policy == {} and flag == {})",
                        row >= 2,
                        row % 2 == 1
                    ));
                }
            }
            format!("({})", terms.join(" or "))
        };
        source.push_str(&format!(
            "action {name}() when not {} {{ flag := {} bad := {} }} ",
            predicate(3),
            predicate(1),
            predicate(2)
        ));
    }
    source.push_str("invariant Safe = not bad scenario A { bind policy = false } scenario B { bind policy = true } check Safe in A check Safe in B }");
    source
}

// Enumerate words directly, even when their prefixes reach identical
// states. A shortest witness visits at most 2*(2+blocked) safe pairs.
fn oracle(table: &[u8; 8]) -> Option<(Vec<String>, Option<usize>)> {
    for length in 1..=6 {
        'word: for bits in 0..(1usize << length) {
            let (mut a, mut b, mut blocked) = (0, 0, None);
            let mut calls = vec![];
            for step in 1..=length {
                let call = (bits >> (length - step)) & 1;
                calls.push(["alpha", "beta"][call].to_owned());
                a = usize::from(table[a * 2 + call]);
                if a == 3 || (a == 2 && step < length) {
                    continue 'word;
                }
                if blocked.is_none() {
                    b = usize::from(table[4 + b * 2 + call]);
                    if b == 2 {
                        continue 'word;
                    }
                    if b == 3 {
                        blocked = Some(step);
                    }
                }
                if a == 2 {
                    return Some((calls, blocked));
                }
            }
        }
    }
    None
}

fn observed(table: &[u8; 8]) -> Option<(Vec<String>, Option<usize>)> {
    let doc = prepare(&machine(table)).unwrap();
    match find(&doc, "Safe", "A", "B", Options::default())
        .unwrap()
        .finding
    {
        Finding::Exhausted => None,
        Finding::Cutoff(p) => panic!("{p:?}"),
        Finding::Distinguished(report) => {
            let Some(ContrastAssessment::Behavior(assessment)) = report.assessment else {
                panic!()
            };
            let blocked = match assessment.path {
                BehaviorPath::Blocked(b) => Some(b.call),
                BehaviorPath::Completed => None,
                _ => panic!(),
            };
            let calls = report
                .baseline
                .trace
                .unwrap()
                .replay()
                .witness
                .steps
                .iter()
                .map(|s| s.action.clone())
                .collect();
            Some((calls, blocked))
        }
    }
}

#[test]
fn stuttering_on_the_left_changes_the_right() {
    // Direct beta fails both. After alpha only the baseline fails.
    for table in [[0, 2, 0, 0, 1, 2, 1, 0], [1, 3, 0, 2, 3, 2, 1, 0]] {
        assert_eq!(observed(&table), oracle(&table));
        assert_eq!(oracle(&table).unwrap().0, ["alpha", "beta"]);
    }
}

proptest::proptest! {
    #![proptest_config(proptest::test_runner::Config::with_cases(48))]
    #[test]
    fn ordered_first_failures_match_word_enumeration(table in proptest::array::uniform8(0u8..4)){
        proptest::prop_assert_eq!(observed(&table),oracle(&table));
    }
}

#[test]
fn the_last_assessment_unit_is_sufficient_even_if_full_check_cannot_start() {
    use model_workbench::{ContrastStage, ContrastStatus};
    let doc = prepare(PARCEL).unwrap();
    let run = |work_limit| {
        find(
            &doc,
            "NothingLost",
            "New",
            "Old",
            Options {
                work_limit,
                ..Default::default()
            },
        )
        .unwrap()
    };
    let full = run(5_000_000);
    let Finding::Distinguished(report) = full.finding else {
        panic!()
    };
    let exact = full.search_work
        + report
            .stages
            .iter()
            .take_while(|s| s.stage != ContrastStage::AlternativeCheck)
            .map(|s| s.charged.unwrap())
            .sum::<u64>();
    let short = run(exact - 1);
    assert!(matches!(
        short.finding,
        Finding::Cutoff(Phase::Verification)
    ));
    assert!(short.search_work + short.verification_charge < exact);
    let fit = run(exact);
    let Finding::Distinguished(verified) = fit.finding else {
        panic!("{fit:?}")
    };
    assert_eq!(fit.search_work + fit.verification_charge, exact);
    assert!(matches!(verified.status, ContrastStatus::Cutoff(_)));
    assert!(verified.alternative.check.is_none());
}

#[test]
fn unsupported_or_invalid_starts_do_not_establish_exhaustion() {
    use model_workbench::DiagnosticKind::{Evaluation, NoInitialState, Unsupported};
    for (start, kind) in [
        ("false", NoInitialState),
        ("phase == Start", Unsupported),
        ("phase == Start and bad", Unsupported),
        ("phase == Start and bad == policy", Unsupported),
    ] {
        let doc = prepare(&EARLY.replace("phase == Start and not bad", start)).unwrap();
        assert_eq!(
            find(&doc, "Safe", "A", "B", Options::default())
                .unwrap_err()
                .kind,
            kind
        );
    }
    let relational = EARLY.replace(
        "action one()",
        "action choose() where { true } action one()",
    );
    assert_eq!(
        find(
            &prepare(&relational).unwrap(),
            "Safe",
            "A",
            "B",
            Options::default()
        )
        .unwrap_err()
        .kind,
        Unsupported
    );
    let broken = EARLY
        .replace("init {", "var q: Seq<Bool, 1> init { q == [] and ")
        .replace("bad := policy", "bad := policy and head(q)");
    assert_eq!(
        find(
            &prepare(&broken).unwrap(),
            "Safe",
            "A",
            "B",
            Options::default()
        )
        .unwrap_err()
        .kind,
        Evaluation
    );
}

#[test]
fn unrelated_evaluation_error_keeps_the_verified_block() {
    let doc = prepare(
        "model Partial {
const policy: Bool
var bad: Bool
var q: Seq<Bool, 1>
init { not bad and q == [] }
action fire() when not policy { bad := true }
action probe() when true { bad := head(q) }
invariant Safe = not bad
scenario A { bind policy = false }
scenario B { bind policy = true }
check Safe in A
check Safe in B
}",
    )
    .unwrap();
    let result = find(&doc, "Safe", "A", "B", Options::default()).unwrap();
    let Finding::Distinguished(report) = result.finding else {
        panic!("{result:?}")
    };
    assert!(
        matches!(&report.status,model_workbench::ContrastStatus::Error(e) if e.kind==model_workbench::DiagnosticKind::Evaluation)
    );
    assert!(
        matches!(report.assessment,Some(ContrastAssessment::Behavior(a)) if matches!(&a.path,BehaviorPath::Blocked(b) if b.call==1))
    );
}
