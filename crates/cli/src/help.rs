//! Command usage shared by global and scoped help.

use std::{
    ffi::OsStr,
    io::{self, Write},
};

use clap::CommandFactory;

#[derive(Clone, Copy)]
pub(crate) struct Topic {
    name: &'static str,
    about: &'static str,
    pub(crate) available: bool,
    forms: &'static [&'static str],
    notes: &'static [&'static str],
}

const TOPICS: &[Topic] = &[
    Topic {
        name: "skill",
        available: true,
        about: "Export the embedded modeling skill",
        forms: &[
            "model-workbench skill show",
            "model-workbench skill write DIR [--check | --force]",
        ],
        notes: &[
            "Export the embedded modeling skill and its build manifest without network access.",
            "--check compares the installed files without writing. --force replaces conflicting skill files.",
        ],
    },
    Topic {
        name: "check",
        available: true,
        about: "Check model properties and save witnesses",
        forms: &[
            "model-workbench check MODEL --scenario S --property P [--work-limit N] [--solver auto|exhaustive|owned] [--trace PATH [--replace-trace]] [--instance PATH] [--instance-out PATH] [--generation auto|generic|structured|projected] [--canonical-keys KEY,...] [--json | --json-v1 | --json-v2 | --quality] [--ad-hoc | --declared-or-ad-hoc] [--derived-model PATH]",
            "model-workbench check MODEL --all [--scenario S ...] [--property P ...] [--jobs N] [--solver auto|exhaustive|owned] [--trace-dir DIR] [--work-limit N] [--json | --json-v1 | --json-v2 | --verdict-words | --quality]",
        ],
        notes: &[
            "Use --json for the latest output schema. Use --json-v1 or --json-v2 to pin a version.",
            "--all checks selected queries in declaration order and judges them against their expect clauses.",
            "Filtered batches support text and --json. Pinned reports require an unfiltered batch.",
            #[cfg(feature = "shared-safety-study")]
            "--share-safety shares traversal across compatible batch queries. Check with --all and automatic or exhaustive solving. Exhaustive sharing requires --json.",
            #[cfg(not(feature = "owned-structural-solver"))]
            "This build does not include the owned solver.",
            "Batch quality checks accept --jobs and report observations and traces in declaration order.",
            "--declared-or-ad-hoc keeps an exact declared query, or synthesizes one without an expectation.",
            "Batch text accepts --verdict-words. Declared text and v2 checks use automatic solver selection by default.",
            "--execution auto|enumerate controls finite-check execution.",
            "Exhaustive single checks in text or v1 format accept --progress and diagram options.",
            #[cfg(feature = "owned-structural-solver")]
            "A single owned check in text or v1 format accepts --proof-out PATH and --proof-work-limit N.",
            #[cfg(feature = "owned-structural-solver")]
            "Single v2 checks with --solver auto or owned accept --proof-out PATH within --work-limit.",
            #[cfg(feature = "behavioral-reduction-study")]
            "--reduce-safety with --symmetry-class uses --binding-strategy membership by default (also prefix|enumerate).",
            #[cfg(feature = "behavioral-reduction-study")]
            "Membership indexing accepts --empty-cache-limits KEYS,ORDINALS for bounded reuse.",
            "--mermaid PATH writes a witness diagram. --diagram-style FILE supplies project terms and labels.",
            "--lane ACTION=FROM:TO assigns participants and can repeat. --caption TEXT sets the title. Use --caption=TEXT for a flag-like title.",
            "--diagram-detail explained|full selects state detail.",
        ],
    },
    Topic {
        name: "contrast",
        available: true,
        about: "Find differences between scenarios",
        forms: &[
            "model-workbench contrast MODEL --property P --baseline A --alternative B [--alternative C] [--mode fairness|behavior|distinguish] [--observe VARIABLE] [--ad-hoc [--derived-model PATH]] [--instance PATH] [--baseline-trace PATH] [--work-limit N] [--pair-limit N] [--value-limit N] [--json] [--trace-dir DIR] [--mermaid PATH]",
            "model-workbench contrast MODEL --mode distinguish-temporal --property P --baseline A --alternative B [--prefix-limit N] [--loop-limit N] [--work-limit N] [--value-limit N] [--json] [--trace-dir DIR]",
        ],
        notes: &[
            "Distinguish mode takes a single alternative. It gives the shortest verified distinguishing schedule within the supported fragment.",
            "Distinguish-temporal mode searches bounded prefixes and loops for a verified distinction on a response property.",
            "Single-alternative behavior contrast also accepts --diagram-style, --lane and --caption. Use --caption=TEXT for a flag-like title.",
        ],
    },
    Topic {
        name: "enumerate",
        available: true,
        about: "List admissible configurations",
        forms: &[
            "model-workbench enumerate MODEL --scenario S --property P [--limit N] [--after INSTANCE_OR_CURSOR] [--solver exhaustive|owned] [--out-dir DIR] [--work-limit N]",
        ],
        notes: &[],
    },
    Topic {
        name: "review",
        available: true,
        about: "Collect and verify review evidence",
        forms: &[
            "model-workbench review inventory MODEL [--scenario S ...] [--property P ...] [ATTACHMENTS] [--work-limit N]",
            "model-workbench review draft MODEL INVENTORY [--scenario S ...] [--property P ...] [ATTACHMENTS] [--work-limit N]",
            "model-workbench review verify MODEL INVENTORY REVIEW [--scenario S ...] [--property P ...] [ATTACHMENTS] [--work-limit N] [--json]",
        ],
        notes: &[
            "Draft creates pending references for a reproduced inventory. Resolve every reference before verification.",
            "Reproduce declared checks, strict replays and the review's explicit evidence references.",
            "Attach recordings with --recording SCENARIO MAPPING RECORDING or --operation-recording SCENARIO MAPPING RECORDING. Pass the same attachments in order for every action.",
            "Attach bounded progress evidence with --temporal-comparison REPORT.",
        ],
    },
    Topic {
        name: "check-recording",
        available: true,
        about: "Check a recording against a model",
        forms: &[
            "model-workbench check-recording MODEL --scenario S (--mapping FILE | --operation-mapping FILE) --recording FILE [--work-limit N] [--json | --explain-path]",
        ],
        notes: &[
            "--explain-path requires --operation-mapping and lists grounded model steps for each matched command.",
        ],
    },
    Topic {
        name: "sensitivity",
        available: true,
        about: "Measure effects of changing assumptions",
        forms: &[
            "model-workbench sensitivity MODEL --scenario S [--scenario T] (--rules RULE,... | --events NAME,... | --sweep NAME --value VALUE ...) --property P [--property Q] [--activation-invariant NAME] [--pairs | --subsets] [--jobs N] [--progress] [--work-limit N] [--cell-work-limit N] [--trace-dir DIR] [--json | --json-v1]",
            "model-workbench sensitivity MODEL --scenario S [--scenario T] --mutate-effects --property P [--property Q] [--jobs N] [--progress] [--work-limit N] [--cell-work-limit N] [--trace-dir DIR] [--json]",
            "model-workbench sensitivity MODEL --scenario S [--scenario T] --events NAME,... --sweep ENUM --value VALUE [--value VALUE ...] --property P [--property Q] [--activation-invariant NAME] [--jobs N] [--progress] [--work-limit N] [--cell-work-limit N] [--trace-dir DIR] [--json]",
        ],
        notes: &[],
    },
    Topic {
        name: "refine",
        available: true,
        about: "Check a refinement mapping",
        forms: &[
            "model-workbench refine CONCRETE ABSTRACT MAPPING --scenario S --property P --abstract-scenario T --abstract-property Q [--work-limit N] [--evidence-dir DIR] [--json | --json-v1]",
        ],
        notes: &[],
    },
    Topic {
        name: "bundle",
        available: true,
        about: "Resolve a model bundle entry",
        forms: &["model-workbench bundle MANIFEST ENTRY"],
        notes: &[],
    },
    Topic {
        name: "replay-refinement",
        available: true,
        about: "Verify saved refinement evidence",
        forms: &["model-workbench replay-refinement CONCRETE ABSTRACT EVIDENCE [--work-limit N]"],
        notes: &[],
    },
    Topic {
        name: "quality",
        available: true,
        about: "Assess model and query coverage",
        forms: &["model-workbench quality MODEL MANIFEST [--work-limit N]"],
        notes: &[],
    },
    Topic {
        name: "inspect-property",
        available: true,
        about: "Explain a model property",
        forms: &[
            "model-workbench inspect-property MODEL --scenario S --property P [--work-limit N] [--influence] [--json]",
        ],
        notes: &[],
    },
    Topic {
        name: "compare-runs",
        available: true,
        about: "Compare two saved reports",
        forms: &["model-workbench compare-runs BEFORE AFTER"],
        notes: &[],
    },
    Topic {
        name: "fairness",
        available: true,
        about: "Evaluate scheduling assumptions",
        forms: &[
            "model-workbench fairness MODEL --property P --scenario S [--scenario T] [--instance PATH] [--trace-dir DIR] [--work-limit N] [--json]",
            "model-workbench fairness MODEL --property P --scenario S --relax",
            "model-workbench fairness MODEL --property P --setting S=1,0 [--setting T=0,1] [--json]",
        ],
        notes: &[
            "Setting coordinates define the order of the checks. Setting mode accepts --instance, --trace-dir and --work-limit.",
            "Scenario and setting comparisons accept --reuse-graph.",
        ],
    },
    Topic {
        name: "replay-proof",
        available: crate::proof_replay::AVAILABLE,
        about: if crate::proof_replay::AVAILABLE {
            "Verify a structural proof"
        } else {
            "Unavailable without the owned-structural-solver feature"
        },
        forms: &[
            "model-workbench replay-proof MODEL PROOF --scenario S --property P --phase target|facts [--work-limit N] [--json]",
        ],
        notes: &[],
    },
    Topic {
        name: "replay",
        available: true,
        about: "Verify a saved execution",
        forms: &[
            "model-workbench replay MODEL TRACE [--work-limit N] [--explain-fairness] [--explain-guards WORK]",
            "model-workbench replay MODEL TRACE --shorten-loop NEW_TRACE [--work-limit N]",
        ],
        notes: &[
            "Replay requires the exact model source and verifies the saved execution.",
            "--mermaid PATH writes a witness diagram. --diagram-style FILE supplies project terms and labels.",
            "--lane ACTION=FROM:TO assigns participants and can repeat. --caption TEXT sets the title. Use --caption=TEXT for a flag-like title.",
            "--diagram-detail explained|full selects state detail.",
        ],
    },
];

fn topic(name: &str) -> Option<Topic> {
    TOPICS.iter().copied().find(|topic| topic.name == name)
}

pub(crate) fn select(arguments: &[std::ffi::OsString]) -> Option<crate::args::Command> {
    use crate::args::Command;
    match arguments {
        [flag] if is_help(flag) => Some(Command::Help(None)),
        [name, flag] if is_help(flag) => Some(Command::Help(Some(topic(name.to_str()?)?))),
        [name, first, flag] if is_help(flag) => {
            let name = name.to_str()?;
            let selected = match name {
                name if is_family(name) => leaf(name, first.to_str()?)?,
                "check" | "replay" | "contrast" | "enumerate" | "fairness" | "inspect-property"
                | "sensitivity" | "check-recording" | "replay-proof"
                    if !first.as_encoded_bytes().starts_with(b"-") =>
                {
                    topic(name)?
                }
                _ => return None,
            };
            Some(Command::Help(Some(selected)))
        }
        _ => None,
    }
}

fn is_help(value: &OsStr) -> bool {
    value == "--help" || value == "-h"
}

fn is_family(name: &str) -> bool {
    matches!(name, "review" | "skill")
}

fn form_action(form: &str) -> Option<&str> {
    form.split_whitespace().nth(2)
}

pub(crate) fn legacy_leaves() -> impl Iterator<Item = (String, Topic)> {
    TOPICS.iter().flat_map(|&topic| {
        if !is_family(topic.name) {
            return vec![(topic.name.to_owned(), topic)];
        }
        topic
            .forms
            .iter()
            .filter_map(|form| {
                let action = form_action(form)?;
                Some((
                    format!("{} {action}", topic.name),
                    leaf(topic.name, action)?,
                ))
            })
            .collect()
    })
}

fn leaf(name: &str, action: &str) -> Option<Topic> {
    let topic = topic(name)?;
    let index = topic
        .forms
        .iter()
        .position(|form| form_action(form) == Some(action))?;
    let notes = match (name, action) {
        ("skill", "show") => &topic.notes[..1],
        _ => topic.notes,
    };
    Some(Topic {
        forms: &topic.forms[index..=index],
        notes,
        ..topic
    })
}

pub(crate) fn write(out: &mut impl Write, selected: Option<Topic>) -> io::Result<()> {
    if let Some(topic) = selected {
        return write_topic(out, topic);
    }
    writeln!(out, "Usage: model-workbench <COMMAND> [OPTIONS]")?;
    writeln!(out, "       model-workbench --version")?;
    writeln!(out, "\nCommands:")?;
    let compare = crate::scenario_compare::Arguments::command();
    for topic in TOPICS {
        writeln!(out, "  {:<19} {}", topic.name, topic.about)?;
    }
    writeln!(
        out,
        "  {:<19} {}",
        compare.get_name(),
        compare.get_about().unwrap()
    )?;
    writeln!(
        out,
        "\nUse model-workbench COMMAND --help for scoped options."
    )
}

pub(crate) fn write_topic(out: &mut impl Write, topic: Topic) -> io::Result<()> {
    writeln!(out, "{}.", topic.about)?;
    for form in topic.forms {
        if cfg!(feature = "owned-structural-solver") {
            writeln!(out, "{form}")?;
        } else {
            writeln!(out, "{}", form.replace("|owned", ""))?;
        }
    }
    #[cfg(feature = "behavioral-reduction-study")]
    match topic.name {
        "check" => {
            writeln!(
                out,
                "model-workbench check MODEL --scenario S --property P --reduce-safety [--symmetry-class SORT=MEMBER,MEMBER ...] [--analysis-work-limit N] [--work-limit N] [--json] [--trace PATH [--replace-trace]]"
            )?;
            writeln!(
                out,
                "model-workbench check MODEL --all --reduce-safety [--scenario S ...] [--property P ...] [--analysis-work-limit N] [--work-limit N] [--trace-dir DIR] [--json]"
            )?;
        }
        "inspect-property" => writeln!(
            out,
            "model-workbench inspect-property MODEL --scenario S --property P --explain-search [--symmetry-class SORT=MEMBER,MEMBER ...] [--analysis-work-limit N] [--work-limit N] [--json]"
        )?,
        _ => {}
    }
    for note in topic.notes {
        writeln!(out, "  {note}")?;
    }
    if topic.name == "review"
        && topic
            .forms
            .iter()
            .any(|form| form_action(form) == Some("verify"))
    {
        writeln!(
            out,
            "  Use verify --json to record the reproduced inventory identity and citation coverage."
        )?;
    }
    match topic.name {
        "check" => writeln!(
            out,
            r#"
From the repository root, choose a fresh trace destination.
The second command shows a failed check (1). The third shows a cutoff (3).

Examples:
  model-workbench check examples/fair-lock/fair_lock.model \
    --scenario Weak --property BothWaiting --trace "waiting trace.json"
  model-workbench check examples/rollback/rollback.model \
    --scenario reorderable --property ConvergedWhenQuiescent
  model-workbench check examples/fair-lock/fair_lock.model \
    --scenario Weak --property BothWaiting --work-limit 0"#
        )?,
        "replay" => writeln!(
            out,
            r#"
Run the first example in check --help to create the trace.

Examples:
  model-workbench replay examples/fair-lock/fair_lock.model \
    "waiting trace.json""#
        )?,
        _ => {}
    }
    Ok(())
}
