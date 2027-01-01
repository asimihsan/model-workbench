use std::{ffi::OsString, num::NonZeroUsize, path::PathBuf};

use model_workbench::{CanonicalRows, Diagnostic, ExecutionMode, GenerationMode, SolverMode};
use model_workbench_protocol::check::v2::BatchFilters;
#[cfg(feature = "behavioral-reduction-study")]
use model_workbench_protocol::reduced_safety::{BindingStrategy, EmptyCacheLimits};

use super::super::{
    diagram::DiagramFlags, input, required, text, versioned, work_limit as parse_work_limit,
};

#[derive(Clone, Copy)]
pub(super) enum VersionedJson {
    Automatic,
    PinnedV2,
}

#[derive(Default)]
pub(super) struct Syntax {
    pub(super) filters: BatchFilters,
    pub(super) work_limit: Option<u64>,
    pub(super) solver: Option<SolverMode>,
    pub(super) proof_out: Option<PathBuf>,
    pub(super) proof_work_limit: Option<u64>,
    pub(super) trace: Option<PathBuf>,
    pub(super) replace_trace: bool,
    pub(super) instance: Option<PathBuf>,
    pub(super) instance_out: Option<PathBuf>,
    pub(super) generation: Option<GenerationMode>,
    pub(super) symmetry: Option<CanonicalRows>,
    pub(super) execution: Option<ExecutionMode>,
    pub(super) drawing: DiagramFlags,
    pub(super) all: bool,
    pub(super) share_safety: bool,
    pub(super) jobs: Option<NonZeroUsize>,
    #[cfg(feature = "behavioral-reduction-study")]
    pub(super) reduce_safety: bool,
    #[cfg(feature = "behavioral-reduction-study")]
    pub(super) classes: Vec<(String, Vec<String>)>,
    #[cfg(feature = "behavioral-reduction-study")]
    pub(super) analysis_work_limit: Option<u64>,
    #[cfg(feature = "behavioral-reduction-study")]
    pub(super) binding_strategy: Option<Option<BindingStrategy>>,
    #[cfg(feature = "behavioral-reduction-study")]
    pub(super) empty_cache_limits: Option<EmptyCacheLimits>,
    pub(super) progress: bool,
    pub(super) json: bool,
    pub(super) versioned_json: Option<VersionedJson>,
    pub(super) verdict_words: bool,
    pub(super) quality: bool,
    pub(super) ad_hoc: bool,
    pub(super) declared_or_ad_hoc: bool,
    pub(super) derived_model: Option<PathBuf>,
    pub(super) trace_dir: Option<PathBuf>,
}

pub(super) fn parse(mut args: impl Iterator<Item = OsString>) -> Result<Syntax, Diagnostic> {
    let mut syntax = Syntax::default();
    while let Some(flag) = args.next() {
        match flag.to_str() {
            Some("--scenario") => {
                syntax
                    .filters
                    .scenarios
                    .push(text(&mut args, "--scenario")?);
            }
            Some("--property") => {
                syntax
                    .filters
                    .properties
                    .push(text(&mut args, "--property")?);
            }
            #[cfg(not(feature = "behavioral-reduction-study"))]
            Some(
                "--reduce-safety"
                | "--symmetry-class"
                | "--analysis-work-limit"
                | "--binding-strategy"
                | "--empty-cache-limits",
            ) => {
                return Err(input(
                    "this CLI was built without certified safety reduction support",
                ));
            }
            #[cfg(feature = "behavioral-reduction-study")]
            Some("--reduce-safety") if !syntax.reduce_safety => {
                syntax.reduce_safety = true;
            }
            #[cfg(feature = "behavioral-reduction-study")]
            Some("--symmetry-class") => {
                syntax.classes.push(crate::check::reduced::class(&text(
                    &mut args,
                    "--symmetry-class",
                )?)?);
            }
            #[cfg(feature = "behavioral-reduction-study")]
            Some("--binding-strategy") if syntax.binding_strategy.is_none() => {
                syntax.binding_strategy = Some(crate::check::reduced::binding_strategy(&text(
                    &mut args,
                    "--binding-strategy",
                )?)?);
            }
            #[cfg(feature = "behavioral-reduction-study")]
            Some("--empty-cache-limits") if syntax.empty_cache_limits.is_none() => {
                syntax.empty_cache_limits = Some(crate::check::reduced::empty_cache_limits(
                    &text(&mut args, "--empty-cache-limits")?,
                )?);
            }
            #[cfg(feature = "behavioral-reduction-study")]
            Some("--analysis-work-limit") if syntax.analysis_work_limit.is_none() => {
                syntax.analysis_work_limit = Some(
                    text(&mut args, "--analysis-work-limit")?
                        .parse()
                        .map_err(|_| input("--analysis-work-limit requires an unsigned integer"))?,
                );
            }
            Some("--jobs") if syntax.jobs.is_none() => {
                syntax.jobs = Some(versioned::batch_jobs(&text(&mut args, "--jobs")?)?);
            }
            Some("--share-safety") if !syntax.share_safety => {
                if !cfg!(feature = "shared-safety-study") {
                    return Err(input(
                        "--share-safety requires a CLI build with the shared-safety-study feature",
                    ));
                }
                syntax.share_safety = true;
            }
            Some("--solver") if syntax.solver.is_none() => {
                syntax.solver = Some(match text(&mut args, "--solver")?.as_str() {
                    "exhaustive" => SolverMode::Exhaustive,
                    "owned" => SolverMode::Owned,
                    "auto" => SolverMode::Auto,
                    _ => return Err(input("--solver requires exhaustive, owned or auto")),
                });
            }
            Some("--proof-out") if syntax.proof_out.is_none() => {
                syntax.proof_out = Some(required(&mut args, "--proof-out")?.into());
            }
            Some("--proof-work-limit") if syntax.proof_work_limit.is_none() => {
                syntax.proof_work_limit = Some(
                    text(&mut args, "--proof-work-limit")?
                        .parse()
                        .map_err(|_| input("--proof-work-limit requires an unsigned integer"))?,
                );
            }
            Some("--work-limit") if syntax.work_limit.is_none() => {
                syntax.work_limit = Some(parse_work_limit(&mut args)?);
            }
            Some("--trace") if syntax.trace.is_none() => {
                syntax.trace = Some(required(&mut args, "--trace")?.into());
            }
            Some("--replace-trace") if !syntax.replace_trace => syntax.replace_trace = true,
            Some("--instance") if syntax.instance.is_none() => {
                syntax.instance = Some(required(&mut args, "--instance")?.into());
            }
            Some("--instance-out") if syntax.instance_out.is_none() => {
                syntax.instance_out = Some(required(&mut args, "--instance-out")?.into());
            }
            Some("--generation") if syntax.generation.is_none() => {
                syntax.generation = Some(match text(&mut args, "--generation")?.as_str() {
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
            Some("--execution") if syntax.execution.is_none() => {
                syntax.execution = Some(match text(&mut args, "--execution")?.as_str() {
                    "auto" => ExecutionMode::Auto,
                    "enumerate" => ExecutionMode::Enumerate,
                    _ => return Err(input("--execution requires auto or enumerate")),
                });
            }
            Some("--canonical-keys") if syntax.symmetry.is_none() => {
                let keys = text(&mut args, "--canonical-keys")?
                    .split(',')
                    .map(str::to_owned)
                    .collect::<Vec<_>>();
                if keys.iter().any(String::is_empty) {
                    return Err(input("--canonical-keys requires nonempty names"));
                }
                syntax.symmetry = Some(CanonicalRows { keys });
            }
            Some("--progress") if !syntax.progress => syntax.progress = true,
            Some("--ad-hoc") if !syntax.ad_hoc => syntax.ad_hoc = true,
            Some("--declared-or-ad-hoc") if !syntax.declared_or_ad_hoc => {
                syntax.declared_or_ad_hoc = true;
            }
            Some("--derived-model") if syntax.derived_model.is_none() => {
                syntax.derived_model = Some(required(&mut args, "--derived-model")?.into());
            }
            Some("--quality") if !syntax.quality => syntax.quality = true,
            Some("--verdict-words") if !syntax.verdict_words => {
                syntax.verdict_words = true;
            }
            Some("--json-v1") if !syntax.json => syntax.json = true,
            Some("--json" | "--json-v2") if syntax.versioned_json.is_none() => {
                syntax.versioned_json = Some(if flag == "--json-v2" {
                    VersionedJson::PinnedV2
                } else {
                    VersionedJson::Automatic
                });
            }
            Some("--all") if !syntax.all => syntax.all = true,
            Some("--trace-dir") if syntax.trace_dir.is_none() => {
                syntax.trace_dir = Some(required(&mut args, "--trace-dir")?.into());
            }
            _ if syntax.drawing.parse(&flag, &mut args)? => {}
            _ => return Err(input(format!("unexpected or repeated argument {:?}", flag))),
        }
    }
    Ok(syntax)
}
