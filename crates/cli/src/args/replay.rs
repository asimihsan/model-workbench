use std::{ffi::OsString, path::PathBuf};

use model_workbench::Diagnostic;

use super::{diagram::DiagramFlags, input, required, text, work_limit as parse_work_limit};
use crate::replay::{Mode, Request};

pub(super) fn parse(
    model: PathBuf,
    mut args: impl Iterator<Item = OsString>,
) -> Result<Request, Diagnostic> {
    let trace = required(&mut args, "TRACE")?.into();
    let mut work_limit = None;
    let mut explain_fairness = false;
    let mut guard_work = None;
    let mut shorten_loop = None;
    let mut drawing = DiagramFlags::default();
    while let Some(flag) = args.next() {
        match flag.to_str() {
            Some("--work-limit") if work_limit.is_none() => {
                work_limit = Some(parse_work_limit(&mut args)?);
            }
            Some("--explain-fairness") if !explain_fairness => explain_fairness = true,
            Some("--shorten-loop") if shorten_loop.is_none() => {
                let path = required(&mut args, "--shorten-loop")?;
                if path.is_empty() {
                    return Err(input("--shorten-loop requires an output path"));
                }
                shorten_loop = Some(path.into());
            }
            Some("--explain-guards") if guard_work.is_none() => {
                guard_work =
                    Some(text(&mut args, "--explain-guards")?.parse().map_err(|_| {
                        input("--explain-guards requires an unsigned work allowance")
                    })?);
            }
            _ if drawing.parse(&flag, &mut args)? => {}
            _ => return Err(input(format!("unexpected or repeated argument {:?}", flag))),
        }
    }
    let diagram = drawing.finish()?;
    let mode = if let Some(path) = shorten_loop {
        if explain_fairness || guard_work.is_some() || diagram.is_some() {
            return Err(input(
                "--shorten-loop cannot be combined with fairness, guard or diagram options",
            ));
        }
        Mode::Shorten(path)
    } else if let Some(work) = guard_work {
        Mode::ExplainGuards(work)
    } else if explain_fairness {
        Mode::ExplainFairness
    } else {
        Mode::Plain
    };
    Ok(Request {
        model,
        trace,
        work_limit,
        mode,
        diagram,
    })
}
