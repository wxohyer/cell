#!/usr/bin/env python3
"""Build and run the real Editor lib tests with a pinned native function helper.

All generated files belong to explicit --output and --target-dir directories.
The copied test binary is run directly: clearing the runtime pin must not trigger
another Cargo build. HEAD/status are provenance, not a complete source snapshot.
"""
from __future__ import annotations

import argparse
from contextlib import contextmanager
import hashlib
import json
import os
from pathlib import Path
import re
import shutil
import stat
import subprocess
import sys

import package_macos_app as mac


ROOT = Path(__file__).resolve().parents[1]
PIN = "CELL_FUNCTION_HELPER_SHA256"
SAFE_ENVIRONMENT = ("CARGO_TARGET_DIR", "CARGO_BUILD_TARGET", "TMPDIR", PIN)


class NativeTestError(ValueError):
    """The requested test cannot run with the trusted native layout."""


def absolute_path(text):
    path = Path(text)
    if not path.is_absolute() or path.resolve() != path:
        raise argparse.ArgumentTypeError("use an absolute, normalized path without symlink parents")
    return path


def positive_integer(text):
    try:
        value = int(text)
    except ValueError as error:
        raise argparse.ArgumentTypeError("test threads must be a positive integer") from error
    if value < 1:
        raise argparse.ArgumentTypeError("test threads must be a positive integer")
    return value


def arguments(argv=None):
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--output", type=absolute_path, required=True,
                        help="New absolute run directory; existing paths are refused")
    parser.add_argument("--target-dir", type=absolute_path, required=True,
                        help="Explicit Cargo cache directory")
    parser.add_argument("--features", default="headless-runtime",
                        help="Editor features in addition to defaults; empty string adds none")
    parser.add_argument("--offline", action="store_true")
    parser.add_argument("--filter", help="One libtest name filter")
    parser.add_argument("--exact", action="store_true", help="Treat --filter as the exact test name")
    parser.add_argument("--test-threads", type=positive_integer, default=1)
    parser.add_argument("--no-run", action="store_true", help="Build, pin and stage without executing tests")
    args = parser.parse_args(argv)
    if args.exact and not args.filter:
        parser.error("--exact requires --filter")
    if args.filter is not None and (not args.filter or args.filter.startswith("-")):
        parser.error("--filter must be one nonempty test-name filter")
    if args.output == args.target_dir or args.output in args.target_dir.parents:
        parser.error("--target-dir cannot be inside the new --output directory")
    return args


def regular_file(path):
    if not stat.S_ISREG(path.lstat().st_mode):
        raise NativeTestError(f"not a regular nonsymlink file: {path}")


def digest(path):
    regular_file(path)
    value = hashlib.sha256()
    with path.open("rb") as source:
        for chunk in iter(lambda: source.read(1024 * 1024), b""):
            value.update(chunk)
    return value.hexdigest()


def immutable_copy(source, destination, expected):
    if digest(source) != expected:
        raise NativeTestError(f"source changed before copy: {source}")
    destination.parent.mkdir(parents=True, exist_ok=True)
    with source.open("rb") as incoming, destination.open("xb") as outgoing:
        shutil.copyfileobj(incoming, outgoing)
        outgoing.flush()
        os.fsync(outgoing.fileno())
    destination.chmod(0o555)
    if digest(source) != expected or digest(destination) != expected:
        raise NativeTestError(f"source or copy changed during copy: {source}")
    return destination


@contextmanager
def process_environment(environment):
    previous = os.environ.copy()
    os.environ.clear()
    os.environ.update(environment)
    try:
        yield
    finally:
        os.environ.clear()
        os.environ.update(previous)


class CommandRecorder:
    def __init__(self, output, manifest, process, source_root):
        self.output, self.manifest = output, manifest
        self.process, self.source_root = process, source_root

    def run(self, argv, *, cwd=None, env=None, check=False, label="command", **kwargs):
        if kwargs:
            raise NativeTestError(f"unexpected helper subprocess options: {sorted(kwargs)}")
        argv = [str(value) for value in argv]
        cwd = Path(cwd or self.source_root)
        number = len(self.manifest["commands"]) + 1
        prefix = self.output / "logs" / f"{number:03}-{label}"
        actual_env = dict(os.environ if env is None else env)
        entry = {
            "argv": argv, "cwd": str(cwd),
            "environment": {key: actual_env[key] for key in SAFE_ENVIRONMENT if key in actual_env},
            "stdout": str(prefix.with_suffix(".stdout.log").relative_to(self.output)),
            "stderr": str(prefix.with_suffix(".stderr.log").relative_to(self.output)),
            "returncode": None,
        }
        self.manifest["commands"].append(entry)
        completed = self.process(argv, cwd=cwd, env=actual_env, capture_output=True,
                                 text=True, errors="replace")
        prefix.with_suffix(".stdout.log").write_text(completed.stdout or "")
        prefix.with_suffix(".stderr.log").write_text(completed.stderr or "")
        entry["returncode"] = completed.returncode
        if check and completed.returncode:
            raise subprocess.CalledProcessError(completed.returncode, argv,
                                                completed.stdout, completed.stderr)
        return completed


@contextmanager
def recorded_macos_helper(recorder):
    """Reuse the packager's exact preparation while recording its real subprocesses."""
    previous = mac.subprocess

    class RecordedSubprocess:
        @staticmethod
        def run(argv, **kwargs):
            return recorder.run(argv, label="helper", **kwargs)

    mac.subprocess = RecordedSubprocess
    try:
        yield
    finally:
        mac.subprocess = previous


def select_test_executable(messages, source_root, target_dir):
    wanted_source = (source_root / "app/cell_editor/src/lib.rs").resolve()
    wanted_manifest = (source_root / "app/cell_editor/Cargo.toml").resolve()
    candidates = []
    for line in messages.splitlines():
        try:
            message = json.loads(line)
        except json.JSONDecodeError:
            continue
        if not isinstance(message, dict) or message.get("reason") != "compiler-artifact":
            continue
        target = message.get("target", {})
        profile = message.get("profile", {})
        kinds = target.get("kind", [])
        library_target = (isinstance(kinds, list) and bool(kinds)
                          and all(kind in {"lib", "rlib", "cdylib", "dylib", "staticlib"}
                                  for kind in kinds))
        if (target.get("name") != "cell_editor" or not library_target
                or profile.get("test") is not True or not message.get("executable")
                or Path(target.get("src_path", "")).resolve() != wanted_source
                or Path(message.get("manifest_path", "")).resolve() != wanted_manifest):
            continue
        executable = Path(message["executable"])
        if not executable.is_absolute() or executable.resolve() != executable:
            raise NativeTestError("Cargo returned a relative or redirected Editor test executable")
        if target_dir != executable and target_dir not in executable.parents:
            raise NativeTestError("Cargo test executable is outside the explicit target directory")
        regular_file(executable)
        candidates.append((executable, message.get("package_id")))
    if len(candidates) != 1:
        raise NativeTestError(f"expected exactly one real Editor libtest artifact, found {len(candidates)}")
    return candidates[0]


def run_suite(args, *, process=subprocess.run, platform=sys.platform, source_root=ROOT,
              helper_preparer=None):
    if platform not in ("darwin", "linux"):
        raise NativeTestError("native helper tests currently support macOS and Linux only")
    if args.output.exists() or args.output.is_symlink():
        raise NativeTestError("--output must be a new directory")
    args.output.mkdir(parents=True, exist_ok=False)
    (args.output / "logs").mkdir()
    (args.output / "tmp").mkdir()
    manifest = {
        "schema_id": "cell.editor_native_test_run", "schema_version": 1,
        "status": "preparing", "source_root": str(source_root),
        "source_scope": "Git HEAD and porcelain status only; not a complete source snapshot",
        "output": str(args.output), "target_dir": str(args.target_dir),
        "features": args.features, "default_features": True,
        "test_threads": args.test_threads, "filter": args.filter, "exact": args.exact,
        "no_run": args.no_run, "commands": [], "test_returncode": None,
        "runner_returncode": None,
    }
    recorder = CommandRecorder(args.output, manifest, process, source_root)
    environment = os.environ.copy()
    environment.pop(PIN, None)
    environment["CARGO_TARGET_DIR"] = str(args.target_dir)
    environment["TMPDIR"] = str(args.output / "tmp")
    try:
        head = recorder.run(["git", "rev-parse", "HEAD"], env=environment,
                            check=True, label="source-head").stdout.strip()
        if not re.fullmatch(r"[0-9a-f]{40,64}", head):
            raise NativeTestError("Git returned an invalid source HEAD")
        manifest["source_head"] = head
        manifest["source_status"] = recorder.run(
            ["git", "status", "--porcelain"], env=environment,
            check=True, label="source-status").stdout
        rustc = recorder.run(["rustc", "-vV"], env=environment,
                             check=True, label="toolchain").stdout
        match = re.search(r"^host: ([A-Za-z0-9_.-]+)$", rustc, re.MULTILINE)
        if match is None:
            raise NativeTestError("rustc did not report its native host target")
        host = match.group(1)
        if ((platform == "darwin" and not host.endswith("apple-darwin"))
                or (platform == "linux" and "-linux-" not in host)):
            raise NativeTestError("toolchain host target does not match this native OS")
        manifest["rustc"] = rustc
        manifest["host_target"] = host
        environment["CARGO_BUILD_TARGET"] = host
        artifact_root = args.target_dir / host
        if platform == "darwin":
            prepare = mac.prepare_function_helper if helper_preparer is None else helper_preparer
            with process_environment(environment), recorded_macos_helper(recorder):
                helper_source, expected = prepare(artifact_root, "debug", offline=args.offline)
        else:
            command = ["cargo", "build", "--locked", "-p", "cell_blueprint_function_wasm",
                       "--no-default-features", "--features", "native-process-profiles",
                       "--bin", "cell-function-runner", "--target-dir", str(args.target_dir)]
            if args.offline:
                command.append("--offline")
            recorder.run(command, env=environment, check=True, label="helper")
            helper_source = artifact_root / "debug/cell-function-runner"
            expected = digest(helper_source)
        helper_source = Path(helper_source)
        if not re.fullmatch(r"[0-9a-f]{64}", expected) or digest(helper_source) != expected:
            raise NativeTestError("prepared helper changed after its final signature/hash")
        helper_relative = Path("Helpers" if platform == "darwin" else "libexec") / "cell-function-runner"
        helper = immutable_copy(helper_source, args.output / helper_relative, expected)
        if platform == "darwin":
            recorder.run(["codesign", "--verify", "--strict", str(helper)],
                         env=environment, check=True, label="helper-copy-signature")
        manifest["helper"] = {
            "source": str(helper_source), "relative_path": str(helper_relative),
            "runtime_relative_path": f"../{helper_relative}",
            "sha256": expected, "policy": 1,
        }
        command = ["cargo", "test", "--locked", "-p", "cell_editor", "--lib", "--no-run",
                   "--message-format=json", "--target-dir", str(args.target_dir)]
        if args.features:
            command += ["--features", args.features]
        if args.offline:
            command.append("--offline")
        compiled = recorder.run(command, env={**environment, PIN: expected},
                                check=True, label="editor-test-build")
        if digest(helper_source) != expected or digest(helper) != expected:
            raise NativeTestError("helper changed while the Editor test binary was built")
        executable, package_id = select_test_executable(compiled.stdout, source_root, args.target_dir)
        test_hash = digest(executable)
        copied = immutable_copy(executable, args.output / "bin" / executable.name, test_hash)
        manifest["test_binary"] = {
            "source": str(executable), "relative_path": str(copied.relative_to(args.output)),
            "sha256": test_hash, "package_id": package_id,
        }
        if args.no_run:
            manifest["status"] = "built_not_run"
            manifest["runner_returncode"] = 0
        else:
            command = [str(copied)]
            if args.filter:
                command.append(args.filter)
            if args.exact:
                command.append("--exact")
            command += ["--test-threads", str(args.test_threads), "--nocapture"]
            if digest(helper) != expected or digest(copied) != test_hash:
                raise NativeTestError("staged test binary/helper changed before execution")
            environment.pop(PIN, None)
            completed = recorder.run(command, env=environment, label="editor-tests")
            manifest["test_returncode"] = completed.returncode
            if digest(helper) != expected or digest(copied) != test_hash:
                raise NativeTestError("staged test binary/helper changed during execution")
            manifest["status"] = "passed" if completed.returncode == 0 else "failed"
            manifest["runner_returncode"] = (completed.returncode if completed.returncode >= 0
                                              else 128 - completed.returncode)
    except (OSError, ValueError, subprocess.CalledProcessError) as error:
        manifest["status"] = "setup_or_integrity_failed"
        manifest["error"] = str(error)
        manifest["runner_returncode"] = 1
    finally:
        with (args.output / "manifest.json").open("x") as destination:
            json.dump(manifest, destination, ensure_ascii=False, indent=2)
            destination.write("\n")
    return manifest["runner_returncode"], manifest


def main(argv=None):
    args = arguments(argv)
    try:
        code, manifest = run_suite(args)
    except (OSError, NativeTestError) as error:
        print(f"Editor native tests: {error}", file=sys.stderr)
        return 1
    print(args.output / "manifest.json")
    if manifest.get("error"):
        print(f"Editor native tests: {manifest['error']}", file=sys.stderr)
    return code


if __name__ == "__main__":
    raise SystemExit(main())
