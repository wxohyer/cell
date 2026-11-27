//! Read-only lossless upgrade and compaction of a v2 `.cell` project into v3.
//!
//! Usage:
//!   cargo run --release --locked -p cell_editor_cli --example upgrade_v2_project -- <src_v2.cell> <dst_v3.cell>

use std::{os::unix::fs::MetadataExt as _, path::Path, time::Instant};

use cell_editor::document_upgrade_compactor::compact_document_raw_resource;
use cell_project::DesktopProjectStoreProvider;
use serde_json::json;

fn walk_tree_stats(root: &Path) -> std::io::Result<(u64, u64, usize, usize)> {
    let mut logical = 0u64;
    let mut allocated = 0u64;
    let mut files = 0usize;
    let mut dirs = 0usize;
    fn visit(
        dir: &Path,
        logical: &mut u64,
        allocated: &mut u64,
        files: &mut usize,
        dirs: &mut usize,
    ) -> std::io::Result<()> {
        for entry in std::fs::read_dir(dir)? {
            let entry = entry?;
            let meta = entry.metadata()?;
            if meta.is_dir() {
                *dirs += 1;
                visit(&entry.path(), logical, allocated, files, dirs)?;
            } else if meta.is_file() {
                *files += 1;
                *logical += meta.len();
                *allocated += meta.blocks() * 512;
            }
        }
        Ok(())
    }
    visit(root, &mut logical, &mut allocated, &mut files, &mut dirs)?;
    Ok((logical, allocated, files, dirs))
}

fn main() {
    let mut args = std::env::args_os().skip(1);
    let Some(src) = args.next().map(std::path::PathBuf::from) else {
        eprintln!("usage: upgrade_v2_project <src_v2.cell> <dst_v3.cell>");
        std::process::exit(2);
    };
    let Some(dst) = args.next().map(std::path::PathBuf::from) else {
        eprintln!("usage: upgrade_v2_project <src_v2.cell> <dst_v3.cell>");
        std::process::exit(2);
    };
    if args.next().is_some() {
        eprintln!("unexpected extra arguments");
        std::process::exit(2);
    }

    let (before_logical, before_allocated, before_files, before_dirs) =
        walk_tree_stats(&src).expect("stat source v2 project");

    let started = Instant::now();
    let provider = DesktopProjectStoreProvider::new();
    cell_editor::session_api::configure_product_provider(&provider)
        .expect("configure product domain adapters");
    let report = pollster::block_on(provider.upgrade_v2_document_project(
        &src,
        &dst,
        compact_document_raw_resource,
    ))
    .expect("upgrade v2 document project to v3");
    let elapsed_ms = started.elapsed().as_secs_f64() * 1000.0;

    let (after_logical, after_allocated, after_files, after_dirs) =
        walk_tree_stats(&dst).expect("stat upgraded v3 project");

    let summary = json!({
        "project": report.project,
        "author_assets": report.author_assets,
        "saved_assets": report.saved_assets,
        "sequence": report.sequence,
        "saved_through": report.saved_through,
        "output_segments": report.output_segments,
        "upgrade_ms": (elapsed_ms * 100.0).round() / 100.0,
        "v2_before": {
            "logical_bytes": before_logical,
            "allocated_bytes": before_allocated,
            "files": before_files,
            "dirs": before_dirs,
        },
        "v3_after": {
            "logical_bytes": after_logical,
            "allocated_bytes": after_allocated,
            "files": after_files,
            "dirs": after_dirs,
        },
        "logical_ratio": (after_logical as f64 / before_logical.max(1) as f64 * 10000.0).round() / 10000.0,
        "allocated_ratio": (after_allocated as f64 / before_allocated.max(1) as f64 * 10000.0).round() / 10000.0,
    });
    println!("{}", serde_json::to_string_pretty(&summary).unwrap());
}
