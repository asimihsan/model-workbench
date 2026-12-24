//! Isolated ownership experiment; this does not change production Value storage.
//! Buffer payload accounting excludes Arc headers and allocator bookkeeping.
use serde_json::{Value, json};
use std::{hint::black_box, sync::Arc, time::Instant};

#[derive(Clone)]
enum Buffer {
    Owned(Box<[usize]>),
    Shared(Arc<[usize]>),
}
impl Buffer {
    fn read(&self, index: usize) -> usize {
        match self {
            Self::Owned(values) => values[index],
            Self::Shared(values) => values[index],
        }
    }
    fn update(&mut self, index: usize, value: usize) {
        match self {
            Self::Owned(values) => values[index] = value,
            Self::Shared(values) => Arc::make_mut(values)[index] = value,
        }
    }
}
#[derive(Clone, Copy)]
enum Pattern {
    ReadHeavy,
    UpdateHeavy,
}
impl Pattern {
    fn label(self) -> &'static str {
        match self {
            Self::ReadHeavy => "read_heavy",
            Self::UpdateHeavy => "update_heavy",
        }
    }
}
struct Measurement {
    elapsed_ms: f64,
    checksum: usize,
    payload_allocations: usize,
    payload_bytes: usize,
    allocator: Value,
}
#[cfg(feature = "dhat-heap-profiler")]
fn allocated() -> Option<(u64, u64, usize, usize)> {
    let stats = dhat::HeapStats::get();
    Some((
        stats.total_blocks,
        stats.total_bytes,
        stats.curr_bytes,
        stats.max_bytes,
    ))
}
#[cfg(not(feature = "dhat-heap-profiler"))]
fn allocated() -> Option<(u64, u64, usize, usize)> {
    None
}
fn measure(width: usize, pattern: Pattern, shared: bool, iterations: usize) -> Measurement {
    let before = allocated();
    let start = Instant::now();
    let values: Vec<_> = (0..width).map(|i| i % 3).collect();
    let base = if shared {
        Buffer::Shared(values.into())
    } else {
        Buffer::Owned(values.into_boxed_slice())
    };
    let mut payload_allocations = if shared { 2 } else { 1 };
    let mut checksum = 0usize;
    for step in 0..iterations {
        // The source remains alive while snapshots are read or mutated, matching
        // graph exploration where a parent state survives all its successors.
        let mut snapshot = black_box(&base).clone();
        if !shared {
            payload_allocations += 1;
        }
        match pattern {
            Pattern::ReadHeavy => {
                for offset in 0..16 {
                    checksum =
                        checksum.wrapping_add(black_box(snapshot.read((step + offset) % width)));
                }
            }
            Pattern::UpdateHeavy => {
                if shared {
                    payload_allocations += 1;
                }
                for offset in 0..4 {
                    let index = (step + offset) % width;
                    let value = (snapshot.read(index) + 1) % 3;
                    snapshot.update(index, value);
                    checksum = checksum.wrapping_add(black_box(snapshot.read(index)));
                }
            }
        }
        black_box(snapshot);
    }
    black_box(base);
    let elapsed_ms = start.elapsed().as_secs_f64() * 1000.0;
    let allocator = match (before, allocated()) {
        (
            Some((blocks, bytes, live_before, _)),
            Some((after_blocks, after_bytes, live_after, peak)),
        ) => {
            json!({"measurement":"dhat_actual_allocation_traffic","blocks":(after_blocks-blocks).to_string(),"bytes":(after_bytes-bytes).to_string(),"live_bytes_before":live_before.to_string(),"live_bytes_after":live_after.to_string(),"profiler_lifetime_peak_bytes":peak.to_string()})
        }
        _ => json!({"measurement":"unavailable_in_system_allocator_build"}),
    };
    Measurement {
        elapsed_ms,
        checksum,
        payload_allocations,
        payload_bytes: payload_allocations * width * std::mem::size_of::<usize>(),
        allocator,
    }
}
pub fn run(
    repeat: usize,
    storage: Option<&str>,
    requested_width: Option<usize>,
    requested_pattern: Option<&str>,
) -> Result<Value, String> {
    if storage.is_some_and(|s| !matches!(s, "owned" | "arc-cow"))
        || requested_pattern.is_some_and(|s| !matches!(s, "read_heavy" | "update_heavy"))
        || requested_width.is_some_and(|w| !(1..=4096).contains(&w))
    {
        return Err(
            "buffer filters require owned|arc-cow, read_heavy|update_heavy and width1..4096".into(),
        );
    }
    #[cfg(feature = "dhat-heap-profiler")]
    let _profiler = dhat::Profiler::builder().testing().build();
    let mut rows = Vec::new();
    for width in requested_width.map_or_else(|| vec![4, 6, 64, 256, 4096], |w| vec![w]) {
        let iterations = if width >= 256 { 2000 } else { 20000 };
        for pattern in [Pattern::ReadHeavy, Pattern::UpdateHeavy] {
            if requested_pattern.is_some_and(|p| p != pattern.label()) {
                continue;
            }
            let mut expected = None;
            for repetition in 0..repeat {
                for shared in if repetition % 2 == 0 {
                    [false, true]
                } else {
                    [true, false]
                } {
                    if storage.is_some_and(|s| (s == "arc-cow") != shared) {
                        continue;
                    }
                    let data = measure(width, pattern, shared, iterations);
                    if expected
                        .replace(data.checksum)
                        .is_some_and(|old| old != data.checksum)
                    {
                        return Err("ownership experiment checksum mismatch".into());
                    }
                    rows.push(json!({"width":width,"pattern":pattern.label(),"storage":if shared {"arc_cow"} else {"owned"},"repetition":repetition,"iterations":iterations,"elapsed_ms":data.elapsed_ms,"checksum":data.checksum.to_string(),"dense_payload_allocations":data.payload_allocations,"dense_payload_bytes":data.payload_bytes,"allocator_traffic":data.allocator}));
                }
            }
        }
    }
    Ok(
        json!({"schema_version":1,"measurement":"synthetic_dense_map_buffer_ownership","production_storage_changed":false,"timing_allocator":crate::heap::allocator(),"identity":crate::identity::capture()?,"scope":"scalar usize buffers only; excludes Value/key layout integration, semantic accounting and browser execution","allocation_scope":"dense payload counts include initial Vec and Arc copy; Arc headers excluded; actual DHAT traffic separately labeled","samples":rows}),
    )
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn ownership_variants_follow_the_same_snapshot_trace() {
        #[cfg(feature = "dhat-heap-profiler")]
        let _profiler = dhat::Profiler::builder().testing().build();
        for width in [1, 4, 6, 64] {
            for pattern in [Pattern::ReadHeavy, Pattern::UpdateHeavy] {
                let owned = measure(width, pattern, false, 100);
                let shared = measure(width, pattern, true, 100);
                assert_eq!(owned.checksum, shared.checksum);
                assert!(shared.payload_allocations <= owned.payload_allocations + 1);
            }
        }
    }
}
