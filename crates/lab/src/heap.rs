// Copyright 2026 Asim Ihsan
// SPDX-License-Identifier: MPL-2.0
// The jemalloc adapter retains the license of the SheepText source it adapts.

//! Native allocator adapters. Sampled heap is distinct from cumulative allocations.
//! The jemalloc checkpoint pattern is adapted from SheepText's MPL-2.0 layout-lab.
#[cfg(all(feature = "dhat-heap-profiler", feature = "jemalloc-heap-profiler"))]
compile_error!("DHAT and jemalloc profiling require separate builds");
#[cfg(all(
    target_arch = "wasm32",
    any(feature = "dhat-heap-profiler", feature = "jemalloc-heap-profiler")
))]
compile_error!("native heap profilers cannot enter a WASM build");
#[cfg(all(feature = "jemalloc-heap-profiler", not(target_os = "linux")))]
compile_error!("jemalloc sampled heap capture requires Linux");

#[cfg(feature = "dhat-heap-profiler")]
#[global_allocator]
static ALLOCATOR: dhat::Alloc = dhat::Alloc;
#[cfg(all(target_os = "linux", feature = "jemalloc-heap-profiler"))]
#[global_allocator]
static ALLOCATOR: tikv_jemallocator::Jemalloc = tikv_jemallocator::Jemalloc;

pub const fn allocator() -> &'static str {
    if cfg!(feature = "dhat-heap-profiler") {
        "dhat"
    } else if cfg!(feature = "jemalloc-heap-profiler") {
        "jemalloc"
    } else {
        "system"
    }
}

#[cfg(all(target_os = "linux", feature = "jemalloc-heap-profiler"))]
pub fn snapshot(name: &str) -> Result<(), String> {
    use serde_json::json;
    let Some(dir) = std::env::var_os("WORKBENCH_JEMALLOC_DIR") else {
        return Ok(());
    };
    let dir = std::path::PathBuf::from(dir);
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let control = jemalloc_pprof::PROF_CTL
        .as_ref()
        .ok_or("jemalloc profiling control unavailable")?;
    let (mut profile, sampling) = {
        let mut control = control.blocking_lock();
        if !control.activated() {
            return Err("jemalloc profiling inactive; require prof:true,prof_active:true".into());
        }
        (
            control.dump().map_err(|e| e.to_string())?,
            control.lg_sample(),
        )
    };
    // Raw dumps include the target's mappings. Parsing and resolving DWARF here
    // retains tens of MB of symbolizer caches in later workload checkpoints.
    // The controller converts these files only after this target has exited.
    let mut destination = std::fs::File::create(dir.join(format!("heap-{name}.jeheap")))
        .map_err(|e| e.to_string())?;
    std::io::copy(&mut profile, &mut destination).map_err(|e| e.to_string())?;
    let executable = std::fs::read_link("/proc/self/exe").map_err(|e| e.to_string())?;
    let summary = json!({"measurement":"raw_sampled_in_use_heap","sample_rate_log2":sampling,"checkpoint":name,"executable":executable,"symbolization":"offline_only"});
    std::fs::write(
        dir.join(format!("heap-{name}.json")),
        serde_json::to_vec_pretty(&summary).map_err(|e| e.to_string())?,
    )
    .map_err(|e| e.to_string())
}

/// Two adjacent checkpoints, with no modeled workload between them.
/// This control exposes collector-owned retained allocations independently of
/// the parser and checker. Offline conversion cannot change either raw dump.
pub fn isolation_control() -> Result<serde_json::Value, String> {
    if allocator() != "jemalloc" {
        return Err("heap-control requires a Linux jemalloc profiling build".into());
    }
    if std::env::var_os("WORKBENCH_JEMALLOC_DIR").is_none() {
        return Err("WORKBENCH_JEMALLOC_DIR is required for heap-control".into());
    }
    // Keep a known allocation live so empty samples cannot masquerade as a
    // successfully decoded no-growth control. It predates both checkpoints.
    let baseline = vec![0_u8; 2 * 1024 * 1024];
    snapshot("control-before")?;
    snapshot("control-after")?;
    std::hint::black_box(&baseline);
    Ok(
        serde_json::json!({"control":"no_work_between_checkpoints","checkpoints":2,"baseline_live_bytes":baseline.len(),"symbolization":"offline_only"}),
    )
}
#[cfg(not(all(target_os = "linux", feature = "jemalloc-heap-profiler")))]
pub fn snapshot(_name: &str) -> Result<(), String> {
    if std::env::var_os("WORKBENCH_JEMALLOC_DIR").is_some() {
        Err("sampled jemalloc heap requested in an unsupported build".into())
    } else {
        Ok(())
    }
}
