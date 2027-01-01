//! Expected arguments, outputs and fixtures for published CLI help examples.

use super::Example;

pub(super) const LOCK: &str = "examples/fair-lock/fair_lock.model";
const ROLLBACK: &str = "examples/rollback/rollback.model";
const STARTUP: &str = "examples/startup/startup.model";
const PRINT_SHOP: &str = "examples/print-shop/print_shop.model";
const QUALITY_MANIFEST: &str = "examples/print-shop/quality.json";
const BUNDLE_MANIFEST: &str = "examples/rollback/releases.bundle.json";
const DEVICE_LOG: &str = "crates/workbench/tests/fixtures/device_log.model";
const SHORT_LOG: &str = "crates/workbench/tests/fixtures/log_in_short.model";
const REFINEMENT_MAPPING: &str = "crates/workbench/tests/fixtures/log_refinement.json";
const REFINEMENT_EVIDENCE: &str = "safety.refinement.json";
const PUBLISHING: &str = "examples/structural-proof/publishing.model";
#[cfg(feature = "owned-structural-solver")]
const PROOF: &str = "proof.json";
const ORDERED_NOTICES: &str = "examples/ordered-notices/ordered_notices.model";
pub(super) const TRACE: &str = "waiting trace.json";

const INBOX: &str = "examples/durable-inbox/durable_inbox.model";
const INBOX_MAPPING: &str = "examples/durable-inbox/recordings/mapping.json";
const INBOX_RECORDING: &str = "examples/durable-inbox/recordings/atomic.recording.json";

pub(super) const FIXTURES: &[&str] = &[
    LOCK,
    ROLLBACK,
    BUNDLE_MANIFEST,
    PRINT_SHOP,
    QUALITY_MANIFEST,
    STARTUP,
    DEVICE_LOG,
    SHORT_LOG,
    REFINEMENT_MAPPING,
    PUBLISHING,
    ORDERED_NOTICES,
    INBOX,
    INBOX_MAPPING,
    INBOX_RECORDING,
];

pub(super) const CHECK: &[Example] = &[
    Example {
        args: &[
            "check",
            LOCK,
            "--scenario",
            "Weak",
            "--property",
            "BothWaiting",
            "--trace",
            TRACE,
        ],
        status: 0,
        marker: "verdict=found",
        creates: Some(TRACE),
    },
    Example {
        args: &[
            "check",
            ROLLBACK,
            "--scenario",
            "reorderable",
            "--property",
            "ConvergedWhenQuiescent",
        ],
        status: 1,
        marker: "verdict=violation",
        creates: None,
    },
    Example {
        args: &[
            "check",
            LOCK,
            "--scenario",
            "Weak",
            "--property",
            "BothWaiting",
            "--work-limit",
            "0",
        ],
        status: 3,
        marker: "verdict=cutoff",
        creates: None,
    },
];
pub(super) const REPLAY: &[Example] = &[Example {
    args: &["replay", LOCK, TRACE],
    status: 0,
    marker: "verdict=valid-replay",
    creates: None,
}];
const COMPARE: &[Example] = &[Example {
    args: &[
        "compare",
        LOCK,
        "--property",
        "MutualExclusion",
        "--scenario",
        "Weak",
        "--scenario",
        "Strong",
    ],
    status: 0,
    marker: "scenario=\"Strong\"",
    creates: None,
}];

const BUNDLE: &[Example] = &[Example {
    args: &["bundle", BUNDLE_MANIFEST, "deployment"],
    status: 0,
    marker: "// model-workbench bundle v1 ",
    creates: None,
}];

const COMPARE_RUNS: &[Example] = &[Example {
    args: &["compare-runs", "before.json", "after.json"],
    status: 0,
    marker: "comparison=completed_after_cutoff before=cutoff after=holds",
    creates: None,
}];

const QUALITY: &[Example] = &[Example {
    args: &["quality", PRINT_SHOP, QUALITY_MANIFEST],
    status: 0,
    marker: "\"schema\":\"model-workbench/quality/v1\"",
    creates: None,
}];

const ENUMERATE: &[Example] = &[Example {
    args: &[
        "enumerate",
        STARTUP,
        "--scenario",
        "Fair",
        "--property",
        "HasDependency",
        "--limit",
        "1",
    ],
    status: 0,
    marker: "\"status\":\"more\"",
    creates: None,
}];

const INSPECT: &[Example] = &[Example {
    args: &[
        "inspect-property",
        LOCK,
        "--scenario",
        "Strong",
        "--property",
        "NoStarvation",
    ],
    status: 0,
    marker: "NoStarvation in Strong",
    creates: None,
}];

const REFINE: &[Example] = &[Example {
    args: &[
        "refine",
        DEVICE_LOG,
        SHORT_LOG,
        REFINEMENT_MAPPING,
        "--scenario",
        "PositionFirst",
        "--property",
        "NothingSkipped",
        "--abstract-scenario",
        "Fair",
        "--abstract-property",
        "NeverAhead",
        "--work-limit",
        "100000000",
        "--json",
        "--evidence-dir",
        ".",
    ],
    status: 1,
    marker: "\"schema\":\"model-workbench/refinement/v1\"",
    creates: Some(REFINEMENT_EVIDENCE),
}];

const REPLAY_REFINEMENT: &[Example] = &[Example {
    args: &[
        "replay-refinement",
        DEVICE_LOG,
        SHORT_LOG,
        REFINEMENT_EVIDENCE,
    ],
    status: 0,
    marker: "Verified Safety failure after 5 steps",
    creates: None,
}];

#[cfg(feature = "owned-structural-solver")]
const REPLAY_PROOF: &[Example] = &[
    Example {
        args: &[
            "check",
            PUBLISHING,
            "--scenario",
            "S",
            "--property",
            "Valid",
            "--solver",
            "owned",
            "--proof-out",
            PROOF,
            "--json",
        ],
        status: 0,
        marker: "\"verdict\":\"holds\"",
        creates: Some(PROOF),
    },
    Example {
        args: &[
            "replay-proof",
            PUBLISHING,
            PROOF,
            "--scenario",
            "S",
            "--property",
            "Valid",
            "--phase",
            "target",
        ],
        status: 0,
        marker: "verified Boolean contradiction for \"target\" phase",
        creates: None,
    },
];

const FAIRNESS: &[Example] = &[Example {
    args: &[
        "fairness",
        LOCK,
        "--property",
        "NoStarvation",
        "--scenario",
        "Weak",
        "--scenario",
        "Strong",
        "--reuse-graph",
    ],
    status: 0,
    marker: "scenario=Strong verdict=holds",
    creates: None,
}];

const CONTRAST: &[Example] = &[Example {
    args: &[
        "contrast",
        LOCK,
        "--property",
        "NoStarvation",
        "--baseline",
        "Weak",
        "--alternative",
        "Strong",
    ],
    status: 0,
    marker: "assessment=excluded",
    creates: None,
}];

const SENSITIVITY: &[Example] = &[Example {
    args: &[
        "sensitivity",
        ORDERED_NOTICES,
        "--scenario",
        "TwoCarriers",
        "--rules",
        "rejectStale,secondCarrier",
        "--pairs",
        "--property",
        "NeverShowOlder",
        "--property",
        "FinalNoticeIsLatest",
        "--json",
    ],
    status: 1,
    marker: "\"schema\":\"model-workbench/rule-sensitivity/v4\"",
    creates: None,
}];

const SKILL_SHOW: &[Example] = &[Example {
    args: &["skill", "show"],
    status: 0,
    marker: "name: model-checking",
    creates: None,
}];

const SKILL_WRITE: &[Example] = &[
    Example {
        args: &["skill", "write", "exported skill"],
        status: 0,
        marker: "wrote ",
        creates: Some("exported skill/SKILL.md"),
    },
    Example {
        args: &["skill", "write", "exported skill", "--check"],
        status: 0,
        marker: "current ",
        creates: None,
    },
];

const CHECK_RECORDING: &[Example] = &[Example {
    args: &[
        "check-recording",
        INBOX,
        "--scenario",
        "Safe",
        "--mapping",
        INBOX_MAPPING,
        "--recording",
        INBOX_RECORDING,
    ],
    status: 0,
    marker: "Recording matched",
    creates: None,
}];

const REVIEW_INVENTORY: &[Example] = &[Example {
    args: &[
        "review",
        "inventory",
        LOCK,
        "--scenario",
        "Weak",
        "--property",
        "MutualExclusion",
        ">",
        "inventory.json",
    ],
    status: 0,
    marker: "model-workbench/review-inventory/v4",
    creates: Some("inventory.json"),
}];
const REVIEW_DRAFT: &[Example] = &[Example {
    args: &[
        "review",
        "draft",
        LOCK,
        "inventory.json",
        "--scenario",
        "Weak",
        "--property",
        "MutualExclusion",
        ">",
        "draft.md",
    ],
    status: 0,
    marker: "<!-- workbench-pending: 1 -->",
    creates: Some("draft.md"),
}];
const REVIEW_VERIFY: &[Example] = &[Example {
    args: &[
        "review",
        "verify",
        LOCK,
        "inventory.json",
        "review.md",
        "--scenario",
        "Weak",
        "--property",
        "MutualExclusion",
        "--json",
    ],
    status: 0,
    marker: "model-workbench/review-verification/v1",
    creates: None,
}];

pub(super) const COVERED: &[(&str, &[Example])] = &[
    ("check", CHECK),
    ("replay", REPLAY),
    ("compare", COMPARE),
    ("bundle", BUNDLE),
    ("compare-runs", COMPARE_RUNS),
    ("quality", QUALITY),
    ("enumerate", ENUMERATE),
    ("inspect-property", INSPECT),
    ("refine", REFINE),
    ("fairness", FAIRNESS),
    ("contrast", CONTRAST),
    ("sensitivity", SENSITIVITY),
    ("skill show", SKILL_SHOW),
    ("skill write", SKILL_WRITE),
    ("check-recording", CHECK_RECORDING),
    ("review inventory", REVIEW_INVENTORY),
    ("review draft", REVIEW_DRAFT),
    ("review verify", REVIEW_VERIFY),
    ("replay-refinement", REPLAY_REFINEMENT),
    #[cfg(feature = "owned-structural-solver")]
    ("replay-proof", REPLAY_PROOF),
];
pub(super) const PENDING: &[&str] = &[
    #[cfg(not(feature = "owned-structural-solver"))]
    "replay-proof",
];
