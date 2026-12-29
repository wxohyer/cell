#!/usr/bin/env python3
"""Profile-Guided Optimization (PGO) build pipeline for native Cell binaries.

Workflow:
  1. Instrumented build (`-Cprofile-generate=<pgo_dir>`) using `--profile pgo`.
  2. Training run (e.g. `eui_studio` with `EUI_STUDIO_AUTOPLAY=1` or custom command)
     generating `.profraw` files under `<pgo_dir>`.
  3. Merge `.profraw` files into `merged.profdata` via Rust's bundled `llvm-profdata`.
  4. Optimized final build (`-Cprofile-use=<merged.profdata> -Cllvm-args=-pgo-warn-missing-function`).

Examples:
  python3 scripts/build_pgo.py --package eui_studio
  python3 scripts/build_pgo.py --package cell_editor --bin cell_editor_desktop --workload-cmd "..."
  python3 scripts/build_pgo.py --package eui_studio --use-profdata target/pgo/eui_studio/merged.profdata
"""

from __future__ import annotations

import argparse
import os
import shlex
import shutil
import subprocess
import sys
from pathlib import Path


DEFAULT_BIN_BY_PACKAGE = {
    "eui_studio": "eui_studio",
    "cell_editor": "cell_editor_desktop",
    "cell_editor_cli": "cell_editor_cli",
}


def find_llvm_profdata(sysroot: Path | None = None) -> Path:
    """Locate `llvm-profdata` from rustc's llvm-tools component or PATH."""
    if sysroot is None:
        raw = subprocess.check_output(["rustc", "--print", "sysroot"], text=True).strip()
        sysroot = Path(raw)

    lib_rustlib = sysroot / "lib" / "rustlib"
    if lib_rustlib.is_dir():
        for candidate in lib_rustlib.glob("*/bin/llvm-profdata*"):
            if candidate.is_file() and os.access(candidate, os.X_OK):
                return candidate

    found = shutil.which("llvm-profdata")
    if found:
        return Path(found)

    raise FileNotFoundError(
        "llvm-profdata not found. Install it with: rustup component add llvm-tools-preview"
    )


def merge_rustflags(existing: str | None, extra_flags: list[str]) -> str:
    parts = shlex.split(existing) if existing else []
    parts.extend(extra_flags)
    return " ".join(shlex.quote(p) for p in parts)


def build_cargo_command(
    package: str,
    bin_name: str,
    profile: str,
    features: str | None,
    no_default_features: bool,
    target_triple: str | None,
) -> list[str]:
    cmd = [
        "cargo",
        "build",
        "--profile",
        profile,
        "-p",
        package,
        "--bin",
        bin_name,
    ]
    if no_default_features:
        cmd.append("--no-default-features")
    if features:
        cmd.extend(["--features", features])
    if target_triple:
        cmd.extend(["--target", target_triple])
    return cmd


def binary_output_path(
    repo_root: Path,
    profile: str,
    bin_name: str,
    target_triple: str | None = None,
) -> Path:
    target_dir = repo_root / "target"
    if target_triple:
        target_dir = target_dir / target_triple
    profile_dir = "release" if profile == "release" else profile
    suffix = ".exe" if os.name == "nt" else ""
    return target_dir / profile_dir / f"{bin_name}{suffix}"


def run_step(cmd: list[str], env: dict[str, str], cwd: Path, dry_run: bool) -> None:
    printable = " ".join(shlex.quote(c) for c in cmd)
    rustflags = env.get("RUSTFLAGS", "")
    prefix = f"RUSTFLAGS={shlex.quote(rustflags)} " if rustflags else ""
    print(f"[pgo] $ {prefix}{printable}")
    if dry_run:
        return
    subprocess.run(cmd, env=env, cwd=cwd, check=True)


def parse_args(argv: list[str] | None = None) -> argparse.Namespace:
    parser = argparse.ArgumentParser(description="Build native Cell binaries with LLVM PGO.")
    parser.add_argument(
        "--package",
        default="eui_studio",
        help="Cargo package to build (default: eui_studio).",
    )
    parser.add_argument(
        "--bin",
        dest="bin_name",
        default=None,
        help="Cargo binary target name (inferred from --package when omitted).",
    )
    parser.add_argument(
        "--profile",
        default="pgo",
        help="Cargo profile to use (default: pgo).",
    )
    parser.add_argument(
        "--features",
        default=None,
        help="Optional comma-separated Cargo features.",
    )
    parser.add_argument(
        "--no-default-features",
        action="store_true",
        help="Pass --no-default-features to cargo build.",
    )
    parser.add_argument(
        "--target",
        dest="target_triple",
        default=None,
        help="Optional rustc target triple.",
    )
    parser.add_argument(
        "--pgo-dir",
        type=Path,
        default=None,
        help="Directory for .profraw and merged.profdata (default: target/pgo/<bin>).",
    )
    parser.add_argument(
        "--use-profdata",
        type=Path,
        default=None,
        help="Skip instrumentation/training and build directly with an existing .profdata file.",
    )
    parser.add_argument(
        "--profile-only",
        action="store_true",
        help="Stop after building instrumented binary, running workload, and merging .profdata.",
    )
    parser.add_argument(
        "--workload-cmd",
        default=None,
        help="Custom shell command for training run (uses {bin} placeholder). Defaults to running the built binary.",
    )
    parser.add_argument(
        "--dry-run",
        action="store_true",
        help="Print commands without executing them.",
    )
    return parser.parse_args(argv)


def main(argv: list[str] | None = None) -> int:
    args = parse_args(argv)
    repo_root = Path(__file__).resolve().parent.parent
    bin_name = args.bin_name or DEFAULT_BIN_BY_PACKAGE.get(args.package, args.package)
    pgo_dir = (args.pgo_dir or (repo_root / "target" / "pgo" / bin_name)).resolve()
    merged_profdata = (
        args.use_profdata.resolve() if args.use_profdata else (pgo_dir / "merged.profdata")
    )

    base_env = os.environ.copy()
    base_env.setdefault("CARGO_INCREMENTAL", "0")

    cargo_cmd = build_cargo_command(
        package=args.package,
        bin_name=bin_name,
        profile=args.profile,
        features=args.features,
        no_default_features=args.no_default_features,
        target_triple=args.target_triple,
    )

    if args.use_profdata is None:
        if not args.dry_run:
            if pgo_dir.exists():
                for old in pgo_dir.glob("*.profraw"):
                    old.unlink()
            pgo_dir.mkdir(parents=True, exist_ok=True)

        # Step 1: Instrumented build
        gen_env = base_env.copy()
        gen_env["RUSTFLAGS"] = merge_rustflags(
            base_env.get("RUSTFLAGS"),
            [f"-Cprofile-generate={pgo_dir}"],
        )
        run_step(cargo_cmd, gen_env, repo_root, args.dry_run)

        # Step 2: Training workload
        built_bin = binary_output_path(repo_root, args.profile, bin_name, args.target_triple)
        train_env = base_env.copy()
        train_env["LLVM_PROFILE_FILE"] = str(pgo_dir / f"{bin_name}-%p-%m.profraw")
        if args.package == "eui_studio" and args.workload_cmd is None:
            train_env.setdefault("EUI_STUDIO_AUTOPLAY", "1")
            train_env.setdefault("EUI_PERF_TRACE", "1")

        if args.workload_cmd:
            workload_args = shlex.split(args.workload_cmd.format(bin=str(built_bin)))
        else:
            workload_args = [str(built_bin)]
        run_step(workload_args, train_env, repo_root, args.dry_run)

        # Step 3: Merge .profraw -> merged.profdata
        profdata_tool = (
            Path("llvm-profdata") if args.dry_run else find_llvm_profdata()
        )
        profraw_files = (
            [pgo_dir / f"{bin_name}.profraw"]
            if args.dry_run
            else sorted(pgo_dir.glob("*.profraw"))
        )
        if not profraw_files:
            print(f"[pgo] error: no .profraw files produced under {pgo_dir}", file=sys.stderr)
            return 1

        merge_cmd = [
            str(profdata_tool),
            "merge",
            "-o",
            str(merged_profdata),
            *(str(p) for p in profraw_files),
        ]
        run_step(merge_cmd, base_env, repo_root, args.dry_run)

        if args.profile_only:
            print(f"[pgo] merged profile written to {merged_profdata}")
            return 0

    # Step 4: PGO-optimized build
    if not args.dry_run and not merged_profdata.is_file():
        print(f"[pgo] error: profdata not found: {merged_profdata}", file=sys.stderr)
        return 1

    use_env = base_env.copy()
    use_env["RUSTFLAGS"] = merge_rustflags(
        base_env.get("RUSTFLAGS"),
        [
            f"-Cprofile-use={merged_profdata}",
            "-Cllvm-args=-pgo-warn-missing-function",
        ],
    )
    run_step(cargo_cmd, use_env, repo_root, args.dry_run)
    print(f"[pgo] optimized binary ready: {binary_output_path(repo_root, args.profile, bin_name, args.target_triple)}")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
