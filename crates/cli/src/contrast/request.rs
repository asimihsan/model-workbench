use std::ffi::OsString;

use model_workbench::{
    ContrastMode, Diagnostic, DistinguishingOptions, TemporalDistinguishingOptions,
};

use super::Request;
use crate::args;

pub(crate) fn parse(mut args: impl Iterator<Item = OsString>) -> Result<Request, Diagnostic> {
    let model = args::required(&mut args, "MODEL")?.into();
    let (mut property, mut baseline, mut work_limit) = (None, None, None);
    let mut alternatives = Vec::new();
    let mut mode = None;
    let mut distinguish = false;
    let mut distinguish_temporal = false;
    let (mut prefix_limit, mut loop_limit) = (None, None);
    let (mut pair_limit, mut value_limit) = (None, None);
    let mut instance = None;
    let mut baseline_trace = None;
    let mut trace_dir = None;
    let mut json = false;
    let mut ad_hoc = false;
    let mut derived_model = None;
    let mut observables = Vec::new();
    let mut mermaid = None;
    let mut diagram_style: Option<std::path::PathBuf> = None;
    let mut caption = None;
    let mut lanes: Vec<model_workbench::ActionLane> = Vec::new();
    while let Some(flag) = args.next() {
        match flag.to_str() {
            Some("--property") if property.is_none() => {
                property = Some(args::text(&mut args, "--property")?);
            }
            Some("--baseline") if baseline.is_none() => {
                baseline = Some(args::text(&mut args, "--baseline")?);
            }
            Some("--alternative")
                if alternatives.len() < model_workbench::MAX_CONTRAST_ALTERNATIVES =>
            {
                alternatives.push(args::text(&mut args, "--alternative")?);
            }
            Some("--work-limit") if work_limit.is_none() => {
                work_limit = Some(
                    args::text(&mut args, "--work-limit")?
                        .parse()
                        .map_err(|_| args::input("--work-limit requires an unsigned integer"))?,
                );
            }
            Some("--pair-limit") if pair_limit.is_none() => {
                pair_limit = Some(retention_allowance(&mut args, "--pair-limit")?);
            }
            Some("--value-limit") if value_limit.is_none() => {
                value_limit = Some(retention_allowance(&mut args, "--value-limit")?);
            }
            Some("--prefix-limit") if prefix_limit.is_none() => {
                prefix_limit = Some(retention_allowance(&mut args, "--prefix-limit")?);
            }
            Some("--loop-limit") if loop_limit.is_none() => {
                loop_limit = Some(retention_allowance(&mut args, "--loop-limit")?);
            }
            Some("--instance") if instance.is_none() => {
                instance = Some(args::required(&mut args, "--instance")?.into());
            }
            Some("--baseline-trace") if baseline_trace.is_none() => {
                baseline_trace = Some(args::required(&mut args, "--baseline-trace")?.into());
            }
            Some("--trace-dir") if trace_dir.is_none() => {
                trace_dir = Some(args::required(&mut args, "--trace-dir")?.into());
            }
            Some("--mermaid") if mermaid.is_none() => {
                mermaid = Some(args::required(&mut args, "--mermaid")?.into());
            }
            Some("--diagram-style") if diagram_style.is_none() => {
                diagram_style = Some(args::required(&mut args, "--diagram-style")?.into());
            }
            Some(flag) if caption.is_none() && flag.starts_with("--caption=") => {
                caption = Some(flag["--caption=".len()..].to_owned());
            }
            Some("--caption") if caption.is_none() => {
                caption = Some(args::text(&mut args, "--caption")?);
            }
            Some("--lane") => {
                let lane = args::lane(&args::text(&mut args, "--lane")?)?;
                if lanes.iter().any(|known| known.action == lane.action) {
                    return Err(args::input(format!(
                        "--lane repeats action {}",
                        lane.action
                    )));
                }
                lanes.push(lane);
            }
            Some("--json") if !json => json = true,
            Some("--ad-hoc") if !ad_hoc => ad_hoc = true,
            Some("--derived-model") if derived_model.is_none() => {
                derived_model = Some(args::required(&mut args, "--derived-model")?.into());
            }
            Some("--observe") => observables.push(args::text(&mut args, "--observe")?),
            Some("--mode") if mode.is_none() => {
                mode = Some(match args::text(&mut args, "--mode")?.as_str() {
                    "fairness" => ContrastMode::Fairness,
                    "behavior" => ContrastMode::Behavior,
                    "distinguish" => {
                        distinguish = true;
                        ContrastMode::Behavior
                    }
                    "distinguish-temporal" => {
                        distinguish_temporal = true;
                        ContrastMode::Behavior
                    }
                    _ => {
                        return Err(args::input(
                            "contrast --mode requires fairness, behavior, distinguish or distinguish-temporal",
                        ));
                    }
                });
            }
            _ => {
                return Err(args::input(format!(
                    "unknown or repeated contrast option {flag:?}"
                )));
            }
        }
    }
    let mode = mode.unwrap_or(ContrastMode::Fairness);
    if !distinguish && pair_limit.is_some() {
        return Err(args::input("pair allowances require --mode distinguish"));
    }
    if !distinguish && !distinguish_temporal && value_limit.is_some() {
        return Err(args::input(
            "value allowances require --mode distinguish or distinguish-temporal",
        ));
    }
    if !distinguish_temporal && (prefix_limit.is_some() || loop_limit.is_some()) {
        return Err(args::input(
            "--prefix-limit and --loop-limit require --mode distinguish-temporal",
        ));
    }
    if (distinguish || distinguish_temporal)
        && (alternatives.len() != 1
            || ad_hoc
            || instance.is_some()
            || baseline_trace.is_some()
            || mermaid.is_some()
            || !observables.is_empty())
    {
        return Err(args::input(
            "distinguishing search requires one alternative and accepts only search limits, --json and --trace-dir with the named selections",
        ));
    }
    if ad_hoc && mode != ContrastMode::Behavior {
        return Err(args::input("--ad-hoc requires --mode behavior"));
    }
    if derived_model.is_some() && !ad_hoc {
        return Err(args::input("--derived-model requires --ad-hoc"));
    }
    if ad_hoc && trace_dir.is_some() && derived_model.is_none() {
        return Err(args::input(
            "ad hoc trace publication requires --derived-model",
        ));
    }
    let mut alternatives = alternatives.into_iter();
    let alternative = alternatives
        .next()
        .ok_or_else(|| args::input("missing --alternative"))?;
    let additional_alternatives: Vec<_> = alternatives.collect();
    if !additional_alternatives.is_empty() && mode != ContrastMode::Behavior {
        return Err(args::input("multiple alternatives require --mode behavior"));
    }
    if mermaid.is_none() && (diagram_style.is_some() || caption.is_some() || !lanes.is_empty()) {
        return Err(args::input(
            "--diagram-style, --lane and --caption require --mermaid",
        ));
    }
    if mermaid.is_some() && (mode != ContrastMode::Behavior || !additional_alternatives.is_empty())
    {
        return Err(args::input(
            "--mermaid requires --mode behavior with one alternative",
        ));
    }
    if mermaid.is_some() && ad_hoc && derived_model.is_none() {
        return Err(args::input(
            "ad hoc diagram publication requires --derived-model",
        ));
    }
    let diagram = mermaid
        .map(|path| {
            let style = diagram_style
                .as_deref()
                .map(crate::files::diagram_style)
                .transpose()?
                .map(|bytes| model_workbench::decode_diagram_style(&bytes))
                .transpose()?
                .unwrap_or_default();
            Ok::<_, Diagnostic>(super::diagram::Output {
                path,
                options: model_workbench::MermaidOptions {
                    style,
                    caption,
                    lanes,
                    ..Default::default()
                },
            })
        })
        .transpose()?;
    let distinguish = distinguish.then(|| {
        let defaults = DistinguishingOptions::default();
        DistinguishingOptions {
            work_limit: work_limit.unwrap_or(defaults.work_limit),
            pair_limit: pair_limit.unwrap_or(defaults.pair_limit),
            value_limit: value_limit.unwrap_or(defaults.value_limit),
        }
    });
    let distinguish_temporal = distinguish_temporal.then(|| {
        let defaults = TemporalDistinguishingOptions::default();
        TemporalDistinguishingOptions {
            work_limit: work_limit.unwrap_or(defaults.work_limit),
            prefix_steps: prefix_limit.unwrap_or(defaults.prefix_steps),
            loop_steps: loop_limit.unwrap_or(defaults.loop_steps),
            path_values: value_limit.unwrap_or(defaults.path_values),
        }
    });
    Ok(Request {
        model,
        property: property.ok_or_else(|| args::input("missing --property"))?,
        baseline: baseline.ok_or_else(|| args::input("missing --baseline"))?,
        alternative,
        additional_alternatives,
        work_limit,
        instance,
        baseline_trace,
        trace_dir,
        mode,
        distinguish,
        distinguish_temporal,
        observables,
        json,
        ad_hoc,
        derived_model,
        diagram,
    })
}

fn retention_allowance(
    args: &mut impl Iterator<Item = OsString>,
    flag: &str,
) -> Result<usize, Diagnostic> {
    args::text(args, flag)?.parse().map_err(|_| {
        args::input(format!(
            "{flag} requires an unsigned integer that fits this platform"
        ))
    })
}
