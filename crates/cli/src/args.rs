use std::{ffi::OsString, path::PathBuf};

use model_workbench::{
    ActionLane, CanonicalRows, CheckOptions, Diagnostic, DiagnosticKind, DiagramDetail,
    ExecutionMode, GenerationMode,
};

pub(crate) const USAGE: &str = "model-workbench check MODEL --scenario S --property P [--work-limit N] [--solver exhaustive|owned] [--trace PATH] [--instance PATH] [--instance-out PATH] [--generation auto|generic|structured|projected] [--canonical-keys KEY,...] [--json] [--ad-hoc [--derived-model PATH]]\n\
     model-workbench check MODEL --all [--solver exhaustive] [--trace-dir DIR] [--work-limit N] [--json | --verdict-words]\n\
     model-workbench contrast MODEL --property P --baseline A --alternative B [--alternative C] [--mode fairness|behavior] [--observe VARIABLE] [--ad-hoc [--derived-model PATH]] [--instance PATH] [--baseline-trace PATH] [--work-limit N] [--json] [--trace-dir DIR] [--mermaid PATH]\n\
     model-workbench enumerate MODEL --scenario S --property P [--limit N] [--after INSTANCE] [--out-dir DIR] [--work-limit N]\n\
     model-workbench quality MODEL MANIFEST [--work-limit N]\n\
     model-workbench compare-runs BEFORE AFTER\n\
     model-workbench compare MODEL --property P --scenario S --scenario T [--trace-dir DIR] [--work-limit N]\n\
     model-workbench fairness MODEL --property P --scenario S [--scenario T] [--instance PATH] [--trace-dir DIR] [--work-limit N] [--json]\n\
     model-workbench fairness MODEL --property P --scenario S --relax\n\
     model-workbench fairness MODEL --property P --setting S=1,0 [--setting T=0,1] [--json]\n\
       Setting coordinates define the caller's order among listed scenarios.\n\
       Setting mode also accepts --instance, --trace-dir and --work-limit.\n\
       The --scenario and --setting comparisons accept --reuse-graph within one request.\n\
     A single check accepts --progress to describe an invariant or temporal cutoff\n\
     model-workbench replay-proof MODEL PROOF --scenario S --property P --phase target|facts [--work-limit N] [--json]\n\
     model-workbench replay MODEL TRACE [--work-limit N] [--explain-fairness] [--explain-guards WORK]\n\
     Check also accepts --execution auto|enumerate\n\
     A check with --solver owned also accepts [--proof-out PATH [--proof-work-limit N]]\n\
     --all runs every declared query in source order and judges each against its `expect` clause\n\
     Check and replay also accept --mermaid PATH to write the witness as a Mermaid sequence diagram, with\n\
       --diagram-style STYLE.json  participants, labels and words for the model's terms\n\
       --lane ACTION=FROM:TO       draw an action between two participants (repeatable)\n\
       --caption TEXT              the diagram's title\n\
       --diagram-detail explained|full  full dumps every variable at every step\n\
     Single-alternative behavior contrasts also accept --mermaid PATH, --diagram-style, --lane and --caption\n\
     e.g. --mermaid lock.mmd --lane acquire=Client:Lock";

#[derive(Clone, Copy, Eq, PartialEq)]
enum Solver {
    Exhaustive,
    Owned,
}

pub(crate) enum Command {
    Help,
    CompareRuns {
        before: PathBuf,
        after: PathBuf,
    },
    Check {
        model: PathBuf,
        scenario: String,
        property: String,
        options: CheckOptions,
        progress: bool,
        json: bool,
        ad_hoc: bool,
        derived_model: Option<PathBuf>,
        trace: Option<PathBuf>,
        instance: Option<PathBuf>,
        instance_out: Option<PathBuf>,
        diagram: Option<Diagram>,
    },
    /// Every declared query, in source order.
    CheckAll {
        model: PathBuf,
        options: CheckOptions,
        trace_dir: Option<PathBuf>,
        json: bool,
        verdict_words: bool,
    },
    OwnedCheck(crate::owned_check::Request),
    ReplayProof(crate::proof_replay::Request),
    Fairness(crate::fairness::Request),
    Compare(crate::scenario_compare::Request),
    Contrast(crate::contrast::Request),
    Quality(crate::quality::Request),
    Enumerate(crate::enumeration::Request),
    Replay {
        model: PathBuf,
        trace: PathBuf,
        work_limit: Option<u64>,
        explain_fairness: bool,
        guard_work: Option<u64>,
        diagram: Option<Diagram>,
    },
}

/// Where to write a witness as Mermaid, and how to draw it.
pub(crate) struct Diagram {
    pub(crate) path: PathBuf,
    pub(crate) style: model_workbench::DiagramStyle,
    pub(crate) lanes: Vec<ActionLane>,
    pub(crate) caption: Option<String>,
    pub(crate) detail: DiagramDetail,
}

pub(crate) fn parse(mut args: impl Iterator<Item = OsString>) -> Result<Command, Diagnostic> {
    let command = args.next();
    if matches!(
        command.as_deref().and_then(|command| command.to_str()),
        Some("-h" | "--help")
    ) {
        return Ok(Command::Help);
    }
    if command.as_deref().and_then(|command| command.to_str()) == Some("compare-runs") {
        let before = required(&mut args, "BEFORE")?.into();
        let after = required(&mut args, "AFTER")?.into();
        if args.next().is_some() {
            return Err(input("compare-runs accepts exactly two report files"));
        }
        return Ok(Command::CompareRuns { before, after });
    }
    if command.as_deref().and_then(|command| command.to_str()) == Some("compare") {
        return crate::scenario_compare::parse(args).map(Command::Compare);
    }
    if command.as_deref().and_then(|command| command.to_str()) == Some("contrast") {
        return crate::contrast::parse(args).map(Command::Contrast);
    }
    if command.as_deref().and_then(|command| command.to_str()) == Some("enumerate") {
        return crate::enumeration::parse(args).map(Command::Enumerate);
    }
    if command.as_deref().and_then(|command| command.to_str()) == Some("replay-proof") {
        return crate::proof_replay::parse(args).map(Command::ReplayProof);
    }
    if command.as_deref().and_then(|command| command.to_str()) == Some("quality") {
        return crate::quality::parse(args).map(Command::Quality);
    }
    let command = match command.as_deref().and_then(|command| command.to_str()) {
        Some(command @ ("check" | "replay" | "fairness")) => command,
        _ => return Err(input(USAGE)),
    };
    let model = required(&mut args, "MODEL")?.into();
    if command == "fairness" {
        return parse_fairness(model, args).map(Command::Fairness);
    }
    let replay_trace = if command == "replay" {
        Some(required(&mut args, "TRACE")?)
    } else {
        None
    };
    let mut scenario = None;
    let mut property = None;
    let mut work_limit = None;
    let mut solver = None;
    let mut proof_out = None;
    let mut proof_work_limit = None;
    let mut trace = None;
    let mut instance = None;
    let mut instance_out = None;
    let mut generation = None;
    let mut symmetry = None;
    let mut execution = None;
    let mut mermaid: Option<PathBuf> = None;
    let mut lanes: Vec<ActionLane> = Vec::new();
    let mut style: Option<PathBuf> = None;
    let mut caption: Option<String> = None;
    let mut detail: Option<DiagramDetail> = None;
    let mut all = false;
    let mut progress = false;
    let mut json = false;
    let mut verdict_words = false;
    let mut ad_hoc = false;
    let mut derived_model = None;
    let mut trace_dir: Option<PathBuf> = None;
    let mut explain_fairness = false;
    let mut guard_work = None;
    while let Some(flag) = args.next() {
        match flag.to_str() {
            Some("--scenario") if command == "check" && scenario.is_none() => {
                scenario = Some(text(&mut args, "--scenario")?);
            }
            Some("--property") if command == "check" && property.is_none() => {
                property = Some(text(&mut args, "--property")?);
            }
            Some("--solver") if command == "check" && solver.is_none() => {
                solver = Some(match text(&mut args, "--solver")?.as_str() {
                    "exhaustive" => Solver::Exhaustive,
                    "owned" => Solver::Owned,
                    _ => return Err(input("--solver requires exhaustive or owned")),
                });
            }
            Some("--proof-out") if command == "check" && proof_out.is_none() => {
                proof_out = Some(required(&mut args, "--proof-out")?.into());
            }
            Some("--proof-work-limit") if command == "check" && proof_work_limit.is_none() => {
                proof_work_limit = Some(
                    text(&mut args, "--proof-work-limit")?
                        .parse()
                        .map_err(|_| input("--proof-work-limit requires an unsigned integer"))?,
                );
            }
            Some("--work-limit") if work_limit.is_none() => {
                work_limit = Some(
                    text(&mut args, "--work-limit")?
                        .parse()
                        .map_err(|_| input("--work-limit requires an unsigned integer"))?,
                );
            }
            Some("--trace") if command == "check" && trace.is_none() => {
                trace = Some(required(&mut args, "--trace")?.into());
            }
            Some("--instance") if command == "check" && instance.is_none() => {
                instance = Some(required(&mut args, "--instance")?.into());
            }
            Some("--instance-out") if command == "check" && instance_out.is_none() => {
                instance_out = Some(required(&mut args, "--instance-out")?.into());
            }
            Some("--generation") if command == "check" && generation.is_none() => {
                generation = Some(match text(&mut args, "--generation")?.as_str() {
                    "auto" => GenerationMode::Auto,
                    "generic" => GenerationMode::Generic,
                    "structured" => GenerationMode::Structured,
                    "projected" => GenerationMode::Projected,
                    _ => {
                        return Err(input(
                            "--generation requires auto, generic, structured, or projected",
                        ));
                    }
                });
            }
            Some("--execution") if command == "check" && execution.is_none() => {
                execution = Some(match text(&mut args, "--execution")?.as_str() {
                    "auto" => ExecutionMode::Auto,
                    "enumerate" => ExecutionMode::Enumerate,
                    _ => return Err(input("--execution requires auto or enumerate")),
                });
            }
            Some("--canonical-keys") if command == "check" && symmetry.is_none() => {
                let keys = text(&mut args, "--canonical-keys")?
                    .split(',')
                    .map(str::to_owned)
                    .collect::<Vec<_>>();
                if keys.iter().any(String::is_empty) {
                    return Err(input("--canonical-keys requires nonempty names"));
                }
                symmetry = Some(CanonicalRows { keys });
            }
            Some("--progress") if command == "check" && !progress => progress = true,
            Some("--ad-hoc") if command == "check" && !ad_hoc => ad_hoc = true,
            Some("--derived-model") if command == "check" && derived_model.is_none() => {
                derived_model = Some(required(&mut args, "--derived-model")?.into());
            }
            Some("--verdict-words") if command == "check" && !verdict_words => {
                verdict_words = true;
            }
            Some("--json") if command == "check" && !json => json = true,
            Some("--all") if command == "check" && !all => all = true,
            Some("--trace-dir") if command == "check" && trace_dir.is_none() => {
                trace_dir = Some(required(&mut args, "--trace-dir")?.into());
            }
            Some("--explain-fairness") if command == "replay" && !explain_fairness => {
                explain_fairness = true;
            }
            Some("--explain-guards") if command == "replay" && guard_work.is_none() => {
                guard_work =
                    Some(text(&mut args, "--explain-guards")?.parse().map_err(|_| {
                        input("--explain-guards requires an unsigned work allowance")
                    })?);
            }
            Some("--mermaid") if mermaid.is_none() => {
                mermaid = Some(required(&mut args, "--mermaid")?.into());
            }
            Some("--diagram-style") if style.is_none() => {
                style = Some(required(&mut args, "--diagram-style")?.into());
            }
            Some("--caption") if caption.is_none() => {
                caption = Some(text(&mut args, "--caption")?);
            }
            Some("--diagram-detail") if detail.is_none() => {
                detail = Some(match text(&mut args, "--diagram-detail")?.as_str() {
                    "explained" => DiagramDetail::Explained,
                    "full" => DiagramDetail::Full,
                    _ => return Err(input("--diagram-detail requires explained or full")),
                });
            }
            Some("--lane") => {
                let lane = lane(&text(&mut args, "--lane")?)?;
                if lanes.iter().any(|known| known.action == lane.action) {
                    return Err(input(format!("--lane repeats action {}", lane.action)));
                }
                lanes.push(lane);
            }
            _ => return Err(input(format!("unexpected or repeated argument {:?}", flag))),
        }
    }
    if proof_out.is_some() && solver != Some(Solver::Owned) {
        return Err(input("--proof-out requires --solver owned"));
    }
    if proof_work_limit.is_some() && proof_out.is_none() {
        return Err(input("--proof-work-limit requires --proof-out"));
    }
    if solver == Some(Solver::Owned) {
        if all
            || progress
            || trace.is_some()
            || instance.is_some()
            || instance_out.is_some()
            || trace_dir.is_some()
            || ad_hoc
            || derived_model.is_some()
            || verdict_words
            || generation.is_some()
            || symmetry.is_some()
            || execution.is_some()
            || mermaid.is_some()
            || style.is_some()
            || !lanes.is_empty()
            || caption.is_some()
            || detail.is_some()
        {
            return Err(input(
                "--solver owned accepts one declared structural query, --work-limit and --json",
            ));
        }
        return Ok(Command::OwnedCheck(crate::owned_check::Request {
            model,
            scenario: scenario.ok_or_else(|| input("missing --scenario"))?,
            property: property.ok_or_else(|| input("missing --property"))?,
            work_limit,
            json,
            proof_out,
            proof_work_limit,
        }));
    }
    if mermaid.is_none() {
        let drawing_flag = [
            (!lanes.is_empty(), "--lane"),
            (style.is_some(), "--diagram-style"),
            (caption.is_some(), "--caption"),
            (detail.is_some(), "--diagram-detail"),
        ]
        .into_iter()
        .find_map(|(given, flag)| given.then_some(flag));
        if let Some(flag) = drawing_flag {
            return Err(input(format!("{flag} requires --mermaid")));
        }
    }
    // Decoded here, so a broken style fails before the check runs, witness or not.
    let style = match style {
        Some(path) => model_workbench::decode_diagram_style(&crate::files::diagram_style(&path)?)?,
        None => model_workbench::DiagramStyle::default(),
    };
    let diagram = mermaid.map(|path| Diagram {
        path,
        style,
        lanes,
        caption,
        detail: detail.unwrap_or_default(),
    });
    let options = CheckOptions {
        storage: Default::default(),
        work_limit,
        generation: generation.unwrap_or_default(),
        symmetry,
        execution: execution.unwrap_or_default(),
    };
    if verdict_words && !all {
        return Err(input("--verdict-words requires --all"));
    }
    if verdict_words && json {
        return Err(input("--verdict-words cannot be combined with --json"));
    }
    if all {
        // These name or write one query's results; --all runs many.
        let single = [
            (ad_hoc, "--ad-hoc"),
            (derived_model.is_some(), "--derived-model"),
            (progress, "--progress"),
            (scenario.is_some(), "--scenario"),
            (property.is_some(), "--property"),
            (trace.is_some(), "--trace"),
            (instance.is_some(), "--instance"),
            (instance_out.is_some(), "--instance-out"),
            (diagram.is_some(), "--mermaid"),
        ]
        .into_iter()
        .find_map(|(given, flag)| given.then_some(flag));
        if let Some(flag) = single {
            return Err(input(format!("--all cannot be combined with {flag}")));
        }
        return Ok(Command::CheckAll {
            model,
            options,
            trace_dir,
            json,
            verdict_words,
        });
    }
    if trace_dir.is_some() {
        return Err(input("--trace-dir requires --all"));
    }
    if ad_hoc {
        if instance.is_some() {
            return Err(input("--ad-hoc cannot be combined with --instance"));
        }
        if derived_model.is_none()
            && (trace.is_some() || instance_out.is_some() || diagram.is_some())
        {
            return Err(input("ad hoc evidence requires --derived-model"));
        }
    } else if derived_model.is_some() {
        return Err(input("--derived-model requires --ad-hoc"));
    }
    if let Some(trace) = replay_trace {
        Ok(Command::Replay {
            model,
            trace: trace.into(),
            work_limit,
            explain_fairness: explain_fairness || guard_work.is_some(),
            guard_work,
            diagram,
        })
    } else {
        Ok(Command::Check {
            model,
            scenario: scenario.ok_or_else(|| input("missing --scenario (or --all)"))?,
            property: property.ok_or_else(|| input("missing --property"))?,
            options,
            progress,
            json,
            ad_hoc,
            derived_model,
            trace,
            instance,
            instance_out,
            diagram,
        })
    }
}

fn parse_fairness(
    model: PathBuf,
    mut args: impl Iterator<Item = OsString>,
) -> Result<crate::fairness::Request, Diagnostic> {
    use crate::fairness::{Request, Scope, Setting};

    let mut property = None;
    let mut scenarios = Vec::new();
    let mut settings = Vec::new();
    let mut relax = false;
    let mut instance = None;
    let mut trace_dir = None;
    let mut work_limit = None;
    let mut reuse_graph = false;
    let mut json = false;
    while let Some(flag) = args.next() {
        match flag.to_str() {
            Some("--property") if property.is_none() => {
                property = Some(text(&mut args, "--property")?);
            }
            Some("--relax") if !relax => relax = true,
            Some("--scenario") => {
                if !settings.is_empty() {
                    return Err(input("--scenario and --setting are mutually exclusive"));
                }
                if scenarios.len() == model_workbench::FAIRNESS_PROBE_LIMIT {
                    return Err(input("too many fairness scenarios"));
                }
                scenarios.push(text(&mut args, "--scenario")?);
            }
            Some("--setting") => {
                if !scenarios.is_empty() {
                    return Err(input("--scenario and --setting are mutually exclusive"));
                }
                if settings.len() == model_workbench::FAIRNESS_PROBE_LIMIT {
                    return Err(input("too many fairness settings"));
                }
                settings.push(Setting::parse(&text(&mut args, "--setting")?)?);
            }
            Some("--instance") if instance.is_none() => {
                instance = Some(required(&mut args, "--instance")?.into());
            }
            Some("--trace-dir") if trace_dir.is_none() => {
                trace_dir = Some(required(&mut args, "--trace-dir")?.into());
            }
            Some("--reuse-graph") if !reuse_graph => reuse_graph = true,
            Some("--work-limit") if work_limit.is_none() => {
                work_limit = Some(
                    text(&mut args, "--work-limit")?
                        .parse()
                        .map_err(|_| input("--work-limit requires an unsigned integer"))?,
                );
            }
            Some("--json") if !json => json = true,
            _ => return Err(input(format!("unexpected or repeated argument {flag:?}"))),
        }
    }
    if relax && json {
        return Err(input("--relax and --json are mutually exclusive"));
    }
    if relax && reuse_graph {
        return Err(input("--relax and --reuse-graph are mutually exclusive"));
    }
    if relax && (scenarios.len() != 1 || !settings.is_empty()) {
        return Err(input("--relax requires exactly one --scenario"));
    }
    if scenarios.is_empty() && settings.is_empty() {
        return Err(input(
            "fairness requires at least one --scenario or --setting",
        ));
    }
    Ok(Request {
        model,
        property: property.ok_or_else(|| input("missing --property"))?,
        scope: if relax {
            Scope::Relaxation(scenarios.pop().expect("validated single scenario"))
        } else if settings.is_empty() {
            Scope::Scenarios(scenarios)
        } else {
            Scope::Settings(settings)
        },
        instance,
        trace_dir,
        work_limit,
        reuse_graph,
        json,
    })
}

/// Parse `ACTION=FROM:TO`.
pub(crate) fn lane(spec: &str) -> Result<ActionLane, Diagnostic> {
    let malformed = || input(format!("--lane requires ACTION=FROM:TO, got {spec:?}"));
    let (action, route) = spec.split_once('=').ok_or_else(malformed)?;
    let (from, to) = route.split_once(':').ok_or_else(malformed)?;
    let [action, from, to] = [action, from, to].map(str::trim);
    if action.is_empty() || from.is_empty() || to.is_empty() || to.contains(':') {
        return Err(malformed());
    }
    Ok(ActionLane {
        action: action.to_owned(),
        from: from.to_owned(),
        to: to.to_owned(),
    })
}

pub(crate) fn required(
    args: &mut impl Iterator<Item = OsString>,
    name: &str,
) -> Result<OsString, Diagnostic> {
    args.next()
        .ok_or_else(|| input(format!("missing value for {name}")))
}

pub(crate) fn text(
    args: &mut impl Iterator<Item = OsString>,
    name: &str,
) -> Result<String, Diagnostic> {
    required(args, name)?
        .into_string()
        .map_err(|_| input(format!("{name} requires UTF-8 text")))
}

pub(crate) fn input(message: impl Into<String>) -> Diagnostic {
    Diagnostic {
        kind: DiagnosticKind::Input,
        message: message.into(),
        span: None,
    }
}
