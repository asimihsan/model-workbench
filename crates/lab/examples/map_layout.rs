//! Narrow fixed-ordinal-key microbenchmark; not a production evaluator benchmark.
//! Run with `rustc --edition=2024 -O crates/lab/examples/map_layout.rs -o PATH`.
//! No Cargo dependencies are needed, keeping dependency-pin changes out of this experiment.

use std::{collections::BTreeMap, error::Error, hint::black_box, time::Instant};

fn measure(
    keys: usize,
    queries: usize,
    samples: usize,
    expected: u64,
    mut lookup: impl FnMut(usize) -> u64,
) -> Vec<f64> {
    let mut elapsed = Vec::with_capacity(samples);
    for _ in 0..samples {
        let started = Instant::now();
        let mut checksum = 0_u64;
        for query in 0..queries {
            // Every tested size is a power of two and 17 is coprime to it.
            // All layouts visit exactly the same keys in the same order.
            let key = black_box((query.wrapping_mul(17).wrapping_add(3)) % keys);
            checksum = checksum.wrapping_add(black_box(lookup(key)));
        }
        let nanos = started.elapsed().as_secs_f64() * 1_000_000_000.0;
        assert_eq!(black_box(checksum), expected, "lookup results differ");
        elapsed.push(nanos / queries as f64);
    }
    elapsed
}

fn row(keys: usize, layout: &str, elapsed: &[f64], comma: bool) {
    let mut sorted = elapsed.to_vec();
    sorted.sort_by(f64::total_cmp);
    let median = sorted[sorted.len() / 2];
    println!(
        "{}{{\"keys\":{keys},\"layout\":\"{layout}\",\"median_ns_per_lookup\":{median},\"samples_ns_per_lookup\":{elapsed:?}}}",
        if comma { "," } else { "" }
    );
}

fn main() -> Result<(), Box<dyn Error>> {
    let arguments: Vec<_> = std::env::args().collect();
    if arguments.len() > 3 {
        return Err("usage: map_layout [queries_per_sample] [odd_samples]".into());
    }
    let queries: usize = arguments.get(1).map_or(Ok(200_000), |s| s.parse())?;
    let samples: usize = arguments.get(2).map_or(Ok(9), |s| s.parse())?;
    if !(1_000..=10_000_000).contains(&queries)
        || !(3..=31).contains(&samples)
        || samples.is_multiple_of(2)
    {
        return Err("queries must be 1000..10000000; odd samples must be 3..31".into());
    }
    println!(
        "{{\"benchmark\":\"ordinal-key-map-layout\",\"measurement\":\"native_microbenchmark_elapsed_ns_per_lookup\",\"os\":\"{}\",\"arch\":\"{}\",\"queries_per_sample\":{queries},\"samples\":{samples},\"rows\":[",
        std::env::consts::OS,
        std::env::consts::ARCH
    );
    let mut comma = false;
    for keys in [2_usize, 8, 64] {
        let values: Vec<u64> = (0..keys).map(|key| (key as u64) * 23 + 7).collect();
        let tree: BTreeMap<usize, u64> = values.iter().copied().enumerate().collect();
        // Check every lookup, independently of timed checksum agreement.
        for (key, value) in values.iter().enumerate() {
            assert_eq!(tree.get(&key), Some(value));
        }
        let expected = (0..queries).fold(0_u64, |sum, query| {
            sum.wrapping_add(values[(query.wrapping_mul(17).wrapping_add(3)) % keys])
        });
        let elapsed = measure(keys, queries, samples, expected, |key| {
            *black_box(&tree).get(&key).expect("total map key")
        });
        row(keys, "btree_borrowed_lookup", &elapsed, comma);
        comma = true;
        let elapsed = measure(keys, queries, samples, expected, |key| {
            let copied = black_box(&tree).clone();
            let result = *black_box(&copied).get(&key).expect("total map key");
            black_box(copied);
            result
        });
        row(keys, "btree_clone_then_lookup", &elapsed, comma);
        let elapsed = measure(keys, queries, samples, expected, |key| {
            *black_box(&values).get(key).expect("total map key")
        });
        row(keys, "dense_borrowed_lookup", &elapsed, comma);
        let elapsed = measure(keys, queries, samples, expected, |key| {
            let copied = black_box(&values).clone();
            let result = *black_box(&copied).get(key).expect("total map key");
            black_box(copied);
            result
        });
        row(keys, "dense_clone_then_lookup", &elapsed, comma);
    }
    println!("]}}");
    Ok(())
}
