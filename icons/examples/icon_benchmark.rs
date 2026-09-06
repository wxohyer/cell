//! Dependency-free CPU baseline for the production Cell icon pack.
//!
//! Run: cargo run --locked --release -p cell_icons --features builtin --example icon_benchmark
//! A cold round creates a fresh registry; this is not an OS/process cold-start benchmark.

#[cfg(not(feature = "builtin"))]
fn main() {
    eprintln!(
        "Enable the production pack: cargo run --locked --release -p cell_icons \
         --features builtin --example icon_benchmark"
    );
    std::process::exit(2);
}

#[cfg(feature = "builtin")]
fn main() -> Result<(), cell_icons::IconError> {
    benchmark::run()
}

#[cfg(feature = "builtin")]
mod benchmark {
    use cell_icons::{IconError, IconRef, IconRegistry, builtin};
    use std::{
        collections::HashSet,
        hint::black_box,
        time::{Duration, Instant},
    };

    const COLD_ROUNDS: usize = 21;
    const HOT_ROUNDS: usize = 31;
    const HOT_REQUESTS: usize = 1000;
    const LOGICAL_SIZES: [u16; 4] = [16, 20, 24, 32];
    const DPR: [u32; 2] = [1, 2];

    struct Request {
        icon: IconRef,
        pixels: u32,
        logical_size: u16,
    }

    fn report(name: &str, samples: &[Duration], operations: usize) {
        let mut sorted = samples.to_vec();
        sorted.sort_unstable();
        let median = (sorted[(sorted.len() - 1) / 2].as_secs_f64()
            + sorted[sorted.len() / 2].as_secs_f64())
            * 500_000.0;
        let p95 = sorted[(sorted.len() * 95).div_ceil(100) - 1].as_secs_f64() * 1_000_000.0;
        println!(
            "{name}: samples={} operations_per_sample={operations} median_us={median:.3} \
             p95_us={p95:.3} median_ns_per_operation={:.3}",
            sorted.len(),
            median * 1000.0 / operations as f64,
        );
    }

    pub fn run() -> Result<(), IconError> {
        let inventory = builtin::pack()?;
        let mut seen = HashSet::new();
        let source_bytes: usize = inventory
            .icons
            .iter()
            .flat_map(|icon| {
                std::iter::once(&icon.source).chain(icon.variants.iter().map(|v| &v.source))
            })
            .filter(|source| seen.insert(source.path.as_str()))
            .map(|source| source.bytes.len())
            .sum();
        assert_eq!(
            inventory.icons.len(),
            40,
            "update the production baseline when the pack changes"
        );
        let mut requests = Vec::new();
        for icon in &inventory.icons {
            for logical_size in LOGICAL_SIZES {
                for dpr in DPR {
                    requests.push(Request {
                        icon: icon.key.clone(),
                        pixels: u32::from(logical_size) * dpr,
                        logical_size,
                    });
                }
            }
        }
        println!(
            "cell_icons CPU baseline: os={} arch={} debug_assertions={} icons={} \
             source_bytes={source_bytes} manifest_bytes={} logical_sizes={LOGICAL_SIZES:?} \
             dpr={DPR:?} requests_per_cold_round={}",
            std::env::consts::OS,
            std::env::consts::ARCH,
            cfg!(debug_assertions),
            inventory.icons.len(),
            include_bytes!("../packs/cell/manifest.json").len(),
            requests.len(),
        );
        println!(
            "Timers exclude stdout and assertions; source bytes are uncompressed, not binary size."
        );

        let mut load_times = Vec::with_capacity(COLD_ROUNDS);
        let mut register_times = Vec::with_capacity(COLD_ROUNDS);
        let mut raster_times = Vec::with_capacity(COLD_ROUNDS);
        let mut cold_times = Vec::with_capacity(COLD_ROUNDS);
        let mut hot_registry = None;
        for _ in 0..COLD_ROUNDS {
            let total_started = Instant::now();
            let started = Instant::now();
            let pack = builtin::pack()?;
            load_times.push(started.elapsed());
            let mut registry = IconRegistry::default();
            let started = Instant::now();
            registry.register_pack(pack)?;
            register_times.push(started.elapsed());
            let started = Instant::now();
            for request in &requests {
                black_box(registry.prepare_raster(
                    &request.icon,
                    request.pixels,
                    request.pixels,
                    request.logical_size,
                )?);
            }
            raster_times.push(started.elapsed());
            cold_times.push(total_started.elapsed());
            assert_eq!(registry.stats().icons, inventory.icons.len());
            assert!(registry.stats().parses > 0);
            assert!(registry.stats().rasterizations > 0);
            hot_registry = Some(registry);
        }
        report("cold_manifest_and_embedded_bytes", &load_times, 1);
        report(
            "cold_register_and_normalize",
            &register_times,
            inventory.icons.len(),
        );
        report("cold_raster_matrix", &raster_times, requests.len());
        report("cold_total", &cold_times, 1);

        let mut registry = hot_registry.expect("at least one cold round");
        let before = registry.stats();
        let mut hot_times = Vec::with_capacity(HOT_ROUNDS);
        for round in 0..HOT_ROUNDS {
            let started = Instant::now();
            for index in 0..HOT_REQUESTS {
                let request = &requests[(round * HOT_REQUESTS + index) % requests.len()];
                black_box(registry.prepare_raster(
                    &request.icon,
                    request.pixels,
                    request.pixels,
                    request.logical_size,
                )?);
            }
            hot_times.push(started.elapsed());
            let stats = registry.stats();
            assert_eq!(
                stats.parses, before.parses,
                "hot requests reparsed a source"
            );
            assert_eq!(
                stats.rasterizations, before.rasterizations,
                "hot requests rasterized again"
            );
            assert_eq!(stats.source_bytes, before.source_bytes);
            assert_eq!(stats.raster_bytes, before.raster_bytes);
            assert_eq!(
                stats.cache_hits - before.cache_hits,
                ((round + 1) * HOT_REQUESTS) as u64
            );
        }
        report("hot_1000_requests", &hot_times, HOT_REQUESTS);
        let after = registry.stats();
        println!(
            "warm_cache: parses={} rasterizations={} normalized_accounted_bytes={} \
             raster_bytes={} hot_parse_delta={} hot_raster_delta={} hot_cache_hits={}",
            before.parses,
            before.rasterizations,
            before.source_bytes,
            before.raster_bytes,
            after.parses - before.parses,
            after.rasterizations - before.rasterizations,
            after.cache_hits - before.cache_hits,
        );
        Ok(())
    }
}
