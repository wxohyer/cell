//! Explicit read-only CPU microbenchmark. Disk reads precede timing; this is not project-open time.

#[cfg(not(target_arch = "wasm32"))]
#[test]
#[ignore = "requires CELL_BENCH_MODEL and CELL_BENCH_OBJECTS paths to an existing local model"]
fn real_model_checked_batch_cpu_timings() {
    use cell_3d::asset::*;
    use std::{collections::BTreeMap, path::PathBuf, time::Instant};

    let model_path = std::env::var_os("CELL_BENCH_MODEL").expect("CELL_BENCH_MODEL");
    let objects =
        PathBuf::from(std::env::var_os("CELL_BENCH_OBJECTS").expect("CELL_BENCH_OBJECTS"));
    let descriptor = std::fs::read(model_path).unwrap();
    let document = AssetDocument::decode(&descriptor).unwrap();
    let AssetData::Model(model) = &document.data else {
        panic!("not Model")
    };
    let mut blocks = BTreeMap::new();
    for block in document.blobs() {
        blocks.entry(block.blob).or_insert_with(|| {
            let id = block.blob.to_string();
            let hash = id.strip_prefix("blob:").unwrap();
            let bytes = std::fs::read(objects.join(&hash[..2]).join(hash)).unwrap();
            assert_eq!(bytes.len() as u64, block.len);
            assert_eq!(db::BlobId::for_bytes(&bytes), block.blob);
            bytes
        });
    }
    let primitive_count: usize = model.meshes.iter().map(|m| m.primitives.len()).sum();
    eprintln!(
        "cpu_fixture roles={} unique_blocks={} unique_bytes={} primitives={}",
        model.blocks.len(),
        blocks.len(),
        blocks.values().map(Vec::len).sum::<usize>(),
        primitive_count
    );
    // Alternate order so the comparison does not always give the new implementation warm caches.
    for round in 0..3 {
        for batch in if round % 2 == 0 {
            [false, true]
        } else {
            [true, false]
        } {
            let start = Instant::now();
            if batch {
                let checked = document.validated().unwrap();
                for block in document.blobs() {
                    checked
                        .validate_blob(&block.role, &blocks[&block.blob])
                        .unwrap();
                }
            } else {
                for block in document.blobs() {
                    document
                        .validate_blob(&block.role, &blocks[&block.blob])
                        .unwrap();
                }
            }
            let validation_ms = start.elapsed().as_secs_f64() * 1000.;
            let start = Instant::now();
            let checked = batch.then(|| model.validated().unwrap());
            let mut vertices = 0;
            for primitive in model.meshes.iter().flat_map(|m| &m.primitives) {
                let read = |block: &DataBlock| blocks.get(&block.blob).map(Vec::as_slice);
                let decoded = match &checked {
                    Some(checked) => {
                        checked.decode_primitive(&primitive.id, 64 * 1024 * 1024, read)
                    }
                    None => model.decode_primitive(&primitive.id, 64 * 1024 * 1024, read),
                }
                .unwrap();
                vertices += std::hint::black_box(decoded).positions.len();
            }
            eprintln!(
                "cpu_timing round={round} batch={batch} blob_validation_ms={validation_ms:.3} primitive_decode_ms={:.3} vertices={vertices}",
                start.elapsed().as_secs_f64() * 1000.
            );
        }
    }
}
