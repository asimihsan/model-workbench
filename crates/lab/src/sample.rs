use crate::{cli::Sample, workloads::Workload};
use model_workbench::{CheckReport, Document, Instance, Outcome};
use serde_json::{Value, json};
use std::{
    hint::black_box,
    time::{Duration, Instant},
};

pub fn run(args: &Sample) -> Result<Value, String> {
    let options = &args.workload;
    let mut workload = Workload::load(&options.workload, options.work_limit)?;
    workload.options.execution = options.execution.into();
    workload.options.generation = options.generation.into();
    workload.options.storage = options.storage.into();
    let start = Instant::now();
    let (result, phases) = crate::phases::collect(|| sample(&workload, args));
    let mut value = result?;
    value["total_process_body_ms"] = json!(start.elapsed().as_secs_f64() * 1000.0);
    value["phase_events"] = phases;
    #[cfg(target_os = "linux")]
    if let Ok(status) = std::fs::read_to_string("/proc/self/status")
        && let Some(peak) = vm_hwm_bytes(&status)
    {
        value["linux_vm_hwm_bytes"] = json!(peak.to_string());
    }
    Ok(value)
}

#[cfg(target_os = "linux")]
fn vm_hwm_bytes(status: &str) -> Option<u64> {
    let row = status
        .lines()
        .find_map(|line| line.strip_prefix("VmHWM:"))?;
    let mut fields = row.split_whitespace();
    let kib: u64 = fields.next()?.parse().ok()?;
    if fields.next()? != "kB" || fields.next().is_some() || kib == 0 {
        return None;
    }
    kib.checked_mul(1024)
}

fn check(
    workload: &Workload,
    doc: &Document,
    pin: Option<&Instance>,
) -> Result<CheckReport, String> {
    let report = match pin {
        Some(pin) => model_workbench::check_instance_with_options(
            doc,
            workload.scenario,
            workload.property,
            pin,
            &workload.options,
        ),
        None => model_workbench::check_with_options(
            doc,
            workload.scenario,
            workload.property,
            &workload.options,
        ),
    }
    .map_err(|e| e.to_string())?;
    workload.validate(&report)?;
    Ok(report)
}
fn sample(workload: &Workload, args: &Sample) -> Result<Value, String> {
    let options = &args.workload;
    let prepared = Instant::now();
    let mut doc = model_workbench::prepare(&workload.source).map_err(|e| e.to_string())?;
    let prepare_ms = prepared.elapsed().as_secs_f64() * 1000.0;
    let pin = if let Some(property) = workload.pin_property {
        let report = model_workbench::check(&doc, workload.scenario, property, None)
            .map_err(|e| e.to_string())?;
        if report.outcome != Outcome::InstanceFound {
            return Err("pin setup failed".into());
        }
        report.instance
    } else {
        None
    };
    crate::heap::snapshot("prepared")?;
    let start = Instant::now();
    let mut elapsed = Vec::new();
    let mut iterations = 0u64;
    let mut last = None;
    loop {
        drop(last.take());
        let before = Instant::now();
        if options.prepare_each {
            doc = model_workbench::prepare(&workload.source).map_err(|e| e.to_string())?;
        }
        let report = check(workload, &doc, pin.as_ref())?;
        if elapsed.len() < usize::from(options.repeat.max(10)) {
            elapsed.push(before.elapsed().as_secs_f64() * 1000.0);
        }
        // Store only one report; completed states/witnesses never accumulate across loops.
        last.replace(report);
        black_box(&last);
        iterations += 1;
        if iterations >= u64::from(options.repeat)
            && start.elapsed() >= Duration::from_secs_f64(args.duration)
        {
            break;
        }
    }
    let loop_ms = start.elapsed().as_secs_f64() * 1000.0;
    crate::heap::snapshot("completed")?;
    let report = last.ok_or("no measured iteration")?;
    let mut sorted = elapsed.clone();
    sorted.sort_by(f64::total_cmp);
    let median = if sorted.len() % 2 == 1 {
        sorted[sorted.len() / 2]
    } else {
        (sorted[sorted.len() / 2 - 1] + sorted[sorted.len() / 2]) / 2.0
    };
    let replay = if options.replay && report.witness.is_some() {
        let trace = model_workbench::encode_trace(&report).map_err(|e| e.to_string())?;
        let replay = model_workbench::replay_with_options(
            &doc,
            &trace,
            &model_workbench::ReplayOptions {
                work_limit: workload.options.work_limit,
                storage: workload.options.storage,
            },
        )
        .map_err(|e| e.to_string())?;
        Some(json!({"valid":true,"work":replay.work.to_string(),"trace_bytes":trace.len()}))
    } else {
        None
    };
    Ok(json!({
        "pid":std::process::id().to_string(),
        "workload":workload.id,"model_sha256":crate::identity::digest(workload.source.as_bytes()),
        "scenario":workload.scenario,"property":workload.property,"source_bytes":workload.source.len(),
        "work_limit":workload.options.work_limit.unwrap_or(model_workbench::DEFAULT_WORK_LIMIT).to_string(),
        "storage":format!("{:?}",workload.options.storage),"requested_options":{"generation":workload.options.generation,"symmetry":workload.options.symmetry,"execution":workload.options.execution},
        "execution":report.execution,
        "coverage":format!("{:?}",report.coverage),"generation":format!("{:?}",report.engine),
        "allocator":crate::heap::allocator(),"measurement":if cfg!(feature="phase-events") {"instrumented_elapsed"} else {"uninstrumented_elapsed"},
        "preparation":"fresh_document","prepare_ms":prepare_ms,"prepare_each_iteration":options.prepare_each,
        "setup_query":workload.pin_property,"iterations":iterations.to_string(),
        "retained_timing_samples":elapsed,"median_ms":median,"min_ms":sorted.first(),"max_ms":sorted.last(),
        "loop_ms":loop_ms,"verdict":format!("{:?}",report.outcome),
        "semantic":{"work":report.stats.work.to_string(),"structural_work":report.stats.structural_work.to_string(),
            "transition_work":report.stats.transition_work.to_string(),"states":report.stats.states.to_string(),
            "named_edges":report.stats.named_edges.to_string(),"candidates":report.stats.candidates_started.to_string(),
            "instances":report.stats.admissible_instances.to_string()},"replay":replay
    }))
}

#[cfg(all(test, target_os = "linux"))]
mod tests {
    use super::vm_hwm_bytes;

    #[test]
    fn high_water_mark_is_read_from_the_current_linux_process() {
        assert_eq!(vm_hwm_bytes("VmRSS: 5 kB\nVmHWM: 9 kB\n"), Some(9 * 1024));
        assert_eq!(vm_hwm_bytes("VmRSS: 5 kB\n"), None);
        assert_eq!(vm_hwm_bytes("VmHWM: 9 MB\n"), None);
        assert_eq!(vm_hwm_bytes("VmHWM: 18446744073709551615 kB\n"), None);
    }
}
