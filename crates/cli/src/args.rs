mod fairness;
mod versioned;

use std::{ffi::OsString, num::NonZeroUsize, path::PathBuf};

use model_workbench_protocol::check::v2::BatchFilters;

use model_workbench::{
    ActionLane, CanonicalRows, CheckOptions, Diagnostic, DiagnosticKind, DiagramDetail,
    ExecutionMode, GenerationMode, SolverMode,
};

pub(crate) enum Command {
    Help(Option<crate::help::Topic>),
    Version,
    Skill(crate::skill::Request),
    CompareRuns {
        before: PathBuf,
        after: PathBuf,
    },
    Bundle(crate::bundle::Request),
    Check(crate::check::Request),
    VerifiedCheck(crate::check::versioned::Request),
    #[cfg(feature = "behavioral-reduction-study")]
    ReducedCheck(crate::check::reduced::Request),
    #[cfg(feature = "behavioral-reduction-study")]
    ReducedBatch(crate::check::reduced::batch::Request),
    /// Every declared query, in source order.
    CheckAll(crate::check::BatchRequest),
    VerifiedBatch(crate::check::versioned::batch::Request),
    OwnedCheck(crate::owned_check::Request),
    ReplayProof(crate::proof_replay::Request),
    Fairness(crate::fairness::Request),
    Compare(crate::scenario_compare::Request),
    Contrast(crate::contrast::Request),
    Quality(crate::quality::Request),
    InspectProperty(crate::inspection::Request),
    Refine(crate::refinement::Request),
    ReplayRefinement(crate::refinement::ReplayRequest),
    Sensitivity(crate::sensitivity::Request),
    CheckRecording(crate::recording::Request),
    Review(crate::review::Request),
    Enumerate(crate::enumeration::Request),
    Replay {
        model: PathBuf,
        trace: PathBuf,
        work_limit: Option<u64>,
        explain_fairness: bool,
        guard_work: Option<u64>,
        shorten_loop: Option<PathBuf>,
        diagram: Option<Diagram>,
    },
}

/// Where to write a witness as Mermaid, and how to draw it.
pub(crate) struct Diagram {
    pub(crate) path: PathBuf,
    pub(crate) style: model_workbench::DiagramStyle,
    pub(crate) style_source: Option<PathBuf>,
    pub(crate) lanes: Vec<ActionLane>,
    pub(crate) caption: Option<String>,
    pub(crate) detail: DiagramDetail,
}

pub(crate) fn parse(args: impl Iterator<Item = OsString>) -> Result<Command, Diagnostic> {
    let mut args = args.peekable();
    let command = args.next();
    if matches!(
        command.as_deref().and_then(|command| command.to_str()),
        Some("-h" | "--help")
    ) {
        return Ok(Command::Help(None));
    }
    if let Some(topic) = command
        .as_deref()
        .and_then(|name| name.to_str())
        .and_then(crate::help::topic)
        && matches!(
            args.peek().and_then(|flag| flag.to_str()),
            Some("--help" | "-h")
        )
    {
        return Ok(Command::Help(Some(topic)));
    }
    if command.as_deref().and_then(|command| command.to_str()) == Some("--version") {
        if args.next().is_some() {
            return Err(input("--version accepts no arguments"));
        }
        return Ok(Command::Version);
    }
    if command.as_deref().and_then(|command| command.to_str()) == Some("compare-runs") {
        let before = required(&mut args, "BEFORE")?.into();
        let after = required(&mut args, "AFTER")?.into();
        if args.next().is_some() {
            return Err(input("compare-runs accepts exactly two report files"));
        }
        return Ok(Command::CompareRuns { before, after });
    }
    let command = match command.as_deref().and_then(|command| command.to_str()) {
        Some("skill") => return crate::skill::parse(args).map(Command::Skill),
        Some("review") => return crate::review::parse(args).map(Command::Review),
        Some("compare") => return crate::scenario_compare::parse(args).map(Command::Compare),
        Some("contrast") => return crate::contrast::parse(args).map(Command::Contrast),
        Some("enumerate") => return crate::enumeration::parse(args).map(Command::Enumerate),
        Some("replay-proof") => return crate::proof_replay::parse(args).map(Command::ReplayProof),
        Some("sensitivity") => return crate::sensitivity::parse(args).map(Command::Sensitivity),
        Some("bundle") => return crate::bundle::parse(args).map(Command::Bundle),
        Some("refine") => return crate::refinement::parse(args).map(Command::Refine),
        Some("replay-refinement") => {
            return crate::refinement::parse_replay(args).map(Command::ReplayRefinement);
        }
        Some("quality") => return crate::quality::parse(args).map(Command::Quality),
        Some("inspect-property") => {
            return crate::inspection::parse(args).map(Command::InspectProperty);
        }
        Some("check-recording") => {
            return crate::recording::parse(args).map(Command::CheckRecording);
        }
        Some(command @ ("check" | "replay" | "fairness")) => command,
        _ => {
            return Err(input(
                "expected a command. Run model-workbench --help for usage.",
            ));
        }
    };
    let model = required(&mut args, "MODEL")?.into();
    if command == "fairness" {
        return fairness::parse(model, args).map(Command::Fairness);
    }
    let replay_trace = if command == "replay" {
        Some(required(&mut args, "TRACE")?)
    } else {
        None
    };
    let mut filters = BatchFilters::default();
    let mut work_limit = None;
    let mut solver = None;
    let mut proof_out = None;
    let mut proof_work_limit = None;
    let mut trace = None;
    let mut replace_trace = false;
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
    let mut share_safety = false;
    let mut jobs = None;
    #[cfg(feature = "behavioral-reduction-study")]
    let (mut reduce_safety, mut classes, mut analysis_work_limit) = (false, Vec::new(), None);
    #[cfg(feature = "behavioral-reduction-study")]
    let mut binding_strategy = None;
    #[cfg(feature = "behavioral-reduction-study")]
    let mut empty_cache_limits = None;
    let mut progress = false;
    let mut json = false;
    let mut json_v2 = false;
    let mut pinned_v2 = false;
    let mut verdict_words = false;
    let mut quality = false;
    let mut ad_hoc = false;
    let mut declared_or_ad_hoc = false;
    let mut derived_model = None;
    let mut trace_dir: Option<PathBuf> = None;
    let mut explain_fairness = false;
    let mut guard_work = None;
    let mut shorten_loop = None;
    while let Some(flag) = args.next() {
        match flag.to_str() {
            Some("--scenario") if command == "check" => {
                filters.scenarios.push(text(&mut args, "--scenario")?);
            }
            Some("--property") if command == "check" => {
                filters.properties.push(text(&mut args, "--property")?);
            }
            #[cfg(not(feature = "behavioral-reduction-study"))]
            Some(
                "--reduce-safety"
                | "--symmetry-class"
                | "--analysis-work-limit"
                | "--binding-strategy"
                | "--empty-cache-limits",
            ) if command == "check" => {
                return Err(input(
                    "this CLI was built without certified safety reduction support",
                ));
            }
            #[cfg(feature = "behavioral-reduction-study")]
            Some("--reduce-safety") if command == "check" && !reduce_safety => {
                reduce_safety = true;
            }
            #[cfg(feature = "behavioral-reduction-study")]
            Some("--symmetry-class") if command == "check" => {
                classes.push(crate::check::reduced::class(&text(
                    &mut args,
                    "--symmetry-class",
                )?)?);
            }
            #[cfg(feature = "behavioral-reduction-study")]
            Some("--binding-strategy") if command == "check" && binding_strategy.is_none() => {
                binding_strategy = Some(crate::check::reduced::binding_strategy(&text(
                    &mut args,
                    "--binding-strategy",
                )?)?);
            }
            #[cfg(feature = "behavioral-reduction-study")]
            Some("--empty-cache-limits") if command == "check" && empty_cache_limits.is_none() => {
                empty_cache_limits = Some(crate::check::reduced::empty_cache_limits(&text(
                    &mut args,
                    "--empty-cache-limits",
                )?)?);
            }
            #[cfg(feature = "behavioral-reduction-study")]
            Some("--analysis-work-limit")
                if command == "check" && analysis_work_limit.is_none() =>
            {
                analysis_work_limit = Some(
                    text(&mut args, "--analysis-work-limit")?
                        .parse()
                        .map_err(|_| input("--analysis-work-limit requires an unsigned integer"))?,
                );
            }
            Some("--jobs") if command == "check" && jobs.is_none() => {
                jobs = Some(versioned::batch_jobs(&text(&mut args, "--jobs")?)?);
            }
            Some("--share-safety") if command == "check" && !share_safety => {
                if !cfg!(feature = "shared-safety-study") {
                    return Err(input(
                        "--share-safety requires a CLI build with the shared-safety-study feature",
                    ));
                }
                share_safety = true;
            }
            Some("--solver") if command == "check" && solver.is_none() => {
                solver = Some(match text(&mut args, "--solver")?.as_str() {
                    "exhaustive" => SolverMode::Exhaustive,
                    "owned" => SolverMode::Owned,
                    "auto" => SolverMode::Auto,
                    _ => return Err(input("--solver requires exhaustive, owned or auto")),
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
            Some("--replace-trace") if command == "check" && !replace_trace => replace_trace = true,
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
            Some("--declared-or-ad-hoc") if command == "check" && !declared_or_ad_hoc => {
                declared_or_ad_hoc = true;
            }
            Some("--derived-model") if command == "check" && derived_model.is_none() => {
                derived_model = Some(required(&mut args, "--derived-model")?.into());
            }
            Some("--quality") if command == "check" && !quality => quality = true,
            Some("--verdict-words") if command == "check" && !verdict_words => {
                verdict_words = true;
            }
            Some("--json-v1") if command == "check" && !json => json = true,
            Some("--json" | "--json-v2") if command == "check" && !json_v2 => {
                json_v2 = true;
                pinned_v2 = flag == "--json-v2";
            }
            Some("--all") if command == "check" && !all => all = true,
            Some("--trace-dir") if command == "check" && trace_dir.is_none() => {
                trace_dir = Some(required(&mut args, "--trace-dir")?.into());
            }
            Some("--explain-fairness") if command == "replay" && !explain_fairness => {
                explain_fairness = true;
            }
            Some("--shorten-loop") if command == "replay" && shorten_loop.is_none() => {
                let path = required(&mut args, "--shorten-loop")?;
                if path.is_empty() || path.as_encoded_bytes().starts_with(b"--") {
                    return Err(input("--shorten-loop requires an output path"));
                }
                shorten_loop = Some(path.into());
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
            Some(flag) if caption.is_none() && flag.starts_with("--caption=") => {
                caption = Some(flag["--caption=".len()..].to_owned());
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
    if declared_or_ad_hoc && (ad_hoc || all) {
        return Err(input(
            "--declared-or-ad-hoc requires one check and cannot be combined with --ad-hoc",
        ));
    }
    if declared_or_ad_hoc && json && solver == Some(SolverMode::Owned) {
        return Err(input(
            "--declared-or-ad-hoc with --solver owned requires --json or --json-v2",
        ));
    }
    if replace_trace && trace.is_none() {
        return Err(input("--replace-trace requires --trace"));
    }
    let (scenario, property) = if all {
        if !filters.is_empty() && (json || pinned_v2) {
            return Err(input("batch filters require --json or text output"));
        }
        (None, None)
    } else {
        if filters.scenarios.len() > 1 || filters.properties.len() > 1 {
            return Err(input(
                "repeatable scenario and property filters require --all",
            ));
        }
        (filters.scenarios.pop(), filters.properties.pop())
    };
    if quality
        && (json
            || json_v2
            || verdict_words
            || matches!(solver, Some(SolverMode::Auto | SolverMode::Owned)))
    {
        return Err(input("--quality requires exhaustive text output"));
    }
    if quality && !all {
        let incompatible = [
            (progress, "--progress"),
            (ad_hoc, "--ad-hoc"),
            (declared_or_ad_hoc, "--declared-or-ad-hoc"),
            (instance.is_some(), "--instance"),
        ];
        if let Some((_, flag)) = incompatible.into_iter().find(|(active, _)| *active) {
            return Err(input(format!("--quality cannot be combined with {flag}")));
        }
    }
    if share_safety && (!all || json || quality || solver == Some(SolverMode::Owned)) {
        return Err(input(
            "--share-safety requires --all with text or v2 JSON and automatic or exhaustive solver selection",
        ));
    }
    if share_safety && !json_v2 && solver == Some(SolverMode::Exhaustive) {
        return Err(input(
            "--share-safety with --solver exhaustive requires --json",
        ));
    }
    if jobs.is_some()
        && (!all
            || json
            || verdict_words
            || (!quality
                && !json_v2
                && matches!(solver, Some(SolverMode::Exhaustive | SolverMode::Owned))))
    {
        return Err(input(
            "--jobs requires --all with automatic text, quality text, or v2 JSON",
        ));
    }
    let incompatible = [
        (json, "--json-v1"),
        (
            ad_hoc || (derived_model.is_some() && !declared_or_ad_hoc),
            "ad hoc queries",
        ),
        (progress, "--progress"),
        (verdict_words, "--verdict-words"),
        (
            proof_work_limit.is_some(),
            "--proof-work-limit (proof checking uses --work-limit)",
        ),
        (
            mermaid.is_some()
                || style.is_some()
                || !lanes.is_empty()
                || caption.is_some()
                || detail.is_some(),
            "diagram options",
        ),
    ];
    #[cfg(feature = "behavioral-reduction-study")]
    {
        if !classes.is_empty() && !reduce_safety {
            return Err(input("--symmetry-class requires --reduce-safety"));
        }
        if analysis_work_limit.is_some() && !reduce_safety {
            return Err(input("--analysis-work-limit requires --reduce-safety"));
        }
        if binding_strategy.is_some() && (!reduce_safety || classes.is_empty()) {
            return Err(input(
                "--binding-strategy requires --reduce-safety with --symmetry-class",
            ));
        }
        // In reduced v1 reports an absent binding strategy denotes enumeration.
        // Resolve omission only after parsing all flags, including the classes.
        let binding_strategy = binding_strategy.unwrap_or_else(|| {
            (!classes.is_empty())
                .then_some(model_workbench_protocol::reduced_safety::BindingStrategy::Membership)
        });
        if empty_cache_limits.is_some()
            && binding_strategy
                != Some(model_workbench_protocol::reduced_safety::BindingStrategy::Membership)
        {
            return Err(input(
                "--empty-cache-limits requires --binding-strategy membership",
            ));
        }
        if reduce_safety {
            let reduced_conflicts = [
                (pinned_v2, "--json-v2"),
                (declared_or_ad_hoc, "--declared-or-ad-hoc"),
                (share_safety && !all, "--share-safety"),
                (
                    share_safety && !classes.is_empty(),
                    "--share-safety with symmetry classes",
                ),
                (quality, "--quality"),
                (solver.is_some(), "--solver"),
                (generation.is_some(), "--generation"),
                (symmetry.is_some(), "--canonical-keys"),
                (execution.is_some(), "--execution"),
                (proof_out.is_some(), "--proof-out"),
                (instance.is_some(), "--instance"),
                (instance_out.is_some(), "--instance-out"),
                (trace_dir.is_some() && !all, "--trace-dir"),
                (trace.is_some() && all, "--trace"),
            ];
            if let Some((_, option)) = reduced_conflicts
                .into_iter()
                .chain(incompatible)
                .find(|(present, _)| *present)
            {
                return Err(input(format!(
                    "--reduce-safety cannot be combined with {option}"
                )));
            }
            if all {
                return Ok(Command::ReducedBatch(
                    crate::check::reduced::batch::Request {
                        model,
                        json: json_v2,
                        filters,
                        classes,
                        work_limit,
                        analysis_work_limit,
                        binding_strategy,
                        empty_cache_limits,
                        share_safety,
                        jobs: jobs.unwrap_or(NonZeroUsize::MIN),
                        trace_dir,
                    },
                ));
            }
            return Ok(Command::ReducedCheck(crate::check::reduced::Request {
                model,
                json: json_v2,
                scenario: scenario.ok_or_else(|| input("--reduce-safety requires --scenario"))?,
                property: property.ok_or_else(|| input("--reduce-safety requires --property"))?,
                work_limit,
                analysis_work_limit,
                binding_strategy,
                empty_cache_limits,
                classes,
                trace,
                replace_trace,
            }));
        }
    }
    let default_verified = (solver.is_none()
        || (declared_or_ad_hoc && solver == Some(SolverMode::Owned)))
        && !quality
        && !incompatible.iter().any(|(present, _)| *present);
    let automatic_text = command == "check"
        && !json
        && (default_verified
            || solver == Some(SolverMode::Auto)
            || share_safety
            || (jobs.is_some() && !quality));
    if json_v2 || automatic_text {
        return versioned::select(
            versioned::Selection {
                model,
                all,
                json: json_v2,
                share_safety,
                jobs: jobs.unwrap_or(NonZeroUsize::MIN),
                scenario,
                property,
                filters,
                solver,
                proof_out,
                trace,
                replace_trace,
                trace_dir,
                instance,
                instance_out,
                declared_or_ad_hoc,
                derived_model,
                options: CheckOptions {
                    storage: Default::default(),
                    work_limit,
                    generation: generation.unwrap_or_default(),
                    symmetry,
                    execution: execution.unwrap_or_default(),
                },
            },
            incompatible,
        );
    }
    if solver == Some(SolverMode::Auto) {
        return Err(input("--solver auto cannot use --json-v1"));
    }
    if proof_out.is_some() && solver != Some(SolverMode::Owned) {
        return Err(input("--proof-out requires --solver owned"));
    }
    if proof_work_limit.is_some() && proof_out.is_none() {
        return Err(input("--proof-work-limit requires --proof-out"));
    }
    if solver == Some(SolverMode::Owned) {
        if all
            || progress
            || trace.is_some()
            || instance.is_some()
            || instance_out.is_some()
            || trace_dir.is_some()
            || ad_hoc
            || declared_or_ad_hoc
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
                "--solver owned accepts one declared structural query, --work-limit and --json-v1",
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
    let decoded_style = match style.as_deref() {
        Some(path) => model_workbench::decode_diagram_style(&crate::files::diagram_style(path)?)?,
        None => model_workbench::DiagramStyle::default(),
    };
    let diagram = mermaid.map(|path| Diagram {
        path,
        style: decoded_style,
        style_source: style,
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
        return Err(input("--verdict-words cannot be combined with --json-v1"));
    }
    if all {
        // These name or write one query's results; --all runs many.
        let single = [
            (ad_hoc, "--ad-hoc"),
            (derived_model.is_some(), "--derived-model"),
            (progress, "--progress"),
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
        return Ok(Command::CheckAll(crate::check::BatchRequest {
            model,
            options,
            trace_dir,
            filters,
            json,
            verdict_words,
            quality,
            jobs: jobs.unwrap_or(NonZeroUsize::MIN),
        }));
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
    } else if derived_model.is_some() && !declared_or_ad_hoc {
        return Err(input(
            "--derived-model requires --ad-hoc or --declared-or-ad-hoc",
        ));
    }
    if let Some(trace) = replay_trace {
        if shorten_loop.is_some() && (explain_fairness || guard_work.is_some() || diagram.is_some())
        {
            return Err(input(
                "--shorten-loop cannot be combined with fairness, guard or diagram options",
            ));
        }
        Ok(Command::Replay {
            model,
            trace: trace.into(),
            work_limit,
            explain_fairness: explain_fairness || guard_work.is_some(),
            guard_work,
            shorten_loop,
            diagram,
        })
    } else {
        Ok(Command::Check(crate::check::Request {
            model,
            scenario: scenario.ok_or_else(|| input("missing --scenario (or --all)"))?,
            property: property.ok_or_else(|| input("missing --property"))?,
            options,
            progress,
            quality,
            json,
            ad_hoc,
            declared_or_ad_hoc,
            derived_model,
            trace,
            replace_trace,
            instance,
            instance_out,
            diagram,
        }))
    }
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
        .filter(|value| !value.as_encoded_bytes().starts_with(b"--") && value != "-h")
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
