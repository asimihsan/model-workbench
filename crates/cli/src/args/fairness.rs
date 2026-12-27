use std::{ffi::OsString, path::PathBuf};

use model_workbench::Diagnostic;

use super::{input, required, text};

pub(super) fn parse(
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
