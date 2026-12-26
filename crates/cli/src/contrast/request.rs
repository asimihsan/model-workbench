use std::ffi::OsString;

use model_workbench::{ContrastMode, Diagnostic};

use super::Request;
use crate::args;

pub(crate) fn parse(mut args: impl Iterator<Item = OsString>) -> Result<Request, Diagnostic> {
    let model = args::required(&mut args, "MODEL")?.into();
    let (mut property, mut baseline, mut work_limit) = (None, None, None);
    let mut alternatives = Vec::new();
    let mut mode = None;
    let mut instance = None;
    let mut baseline_trace = None;
    let mut trace_dir = None;
    let mut json = false;
    let mut ad_hoc = false;
    let mut derived_model = None;
    let mut observables = Vec::new();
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
            Some("--instance") if instance.is_none() => {
                instance = Some(args::required(&mut args, "--instance")?.into());
            }
            Some("--baseline-trace") if baseline_trace.is_none() => {
                baseline_trace = Some(args::required(&mut args, "--baseline-trace")?.into());
            }
            Some("--trace-dir") if trace_dir.is_none() => {
                trace_dir = Some(args::required(&mut args, "--trace-dir")?.into());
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
                    _ => return Err(args::input("contrast --mode requires fairness or behavior")),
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
        observables,
        json,
        ad_hoc,
        derived_model,
    })
}
