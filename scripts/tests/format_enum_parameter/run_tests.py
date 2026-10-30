"""Portable actual-source tests; reviewed expectations are static package data."""
from pathlib import Path
import argparse
import hashlib
import importlib.util
import json
import shutil
import tempfile
import time
import unittest

PACKAGE = Path(__file__).resolve().parent
SOURCES = (
    'project/src/reference_format.rs',
    'project/src/reference_format/schema.rs',
    'project/src/reference_format/codec.rs',
    'db/src/project_layout.rs',
)
MODULES = (
    'test_enum_parameter_header.py',
    'test_declaration_closure.py',
    'test_macro_scope.py',
    'test_actual_source_macros.py',
    'test_r15_profile.py',
    'test_r1a_profile.py',
    'test_live_source_binding.py',
    'test_projection_commitment_binding.py',
    'test_domain_full_binding.py',
    'test_role_encode_binding.py',
    'test_diagnostic_lineage_binding.py',
)
PROFILES = (
    'reviewed-token-shapes.json',
    'reviewed-declaration-shapes.json',
    'reviewed-bound-names.json',
)


def _load(name, path):
    spec = importlib.util.spec_from_file_location(name, path)
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    return module


def configured_suite(checker, registry, *, root, scratch):
    """Copy actual source, never derive expectations from it; caller owns scratch."""
    root, scratch = Path(root), Path(scratch)
    (scratch / 'tmp').mkdir(parents=True, exist_ok=True)
    for relative in SOURCES:
        source = root / relative
        source.resolve().relative_to(root.resolve())
        target = scratch / 'fixture' / relative
        target.parent.mkdir(parents=True, exist_ok=True)
        shutil.copyfile(source, target)
    for filename in PROFILES:
        shutil.copyfile(PACKAGE / 'profiles' / filename, scratch / filename)
    for historical in ('independent-original', 'independent-r2-original'):
        shutil.copytree(PACKAGE / 'evidence' / historical, scratch / historical)
    shutil.copyfile(root / 'scripts/check_format_baseline.py', scratch / 'check_format_baseline.py')
    shutil.copyfile(PACKAGE / 'run_tests.py', scratch / 'portable_runner.py')
    rows = [row for row in registry['formats'] if row.get('enum_parameter_header') is not None]
    suite = unittest.TestSuite()
    for index, filename in enumerate(MODULES):
        tests = _load('_cell_enum_parameter_tests_' + str(index), PACKAGE / filename)
        if index == 0:
            suite.addTests(tests.configured_suite(checker, scratch / 'fixture', rows,
                                                 temp_root=scratch / 'tmp'))
        else:
            suite.addTests(tests.configured_suite(checker, scratch, rows))
    return suite


def run(*, root, registry_path=None, checker=None, temp_root=None):
    root = Path(root).resolve()
    registry_path = (Path(registry_path) if registry_path else
                     root / 'docs/architecture/format-baseline-registry.json')
    checker_path = root / 'scripts/check_format_baseline.py'
    if checker is None:
        checker = _load('_cell_enum_parameter_checker', checker_path)
    registry = json.loads(registry_path.read_text())
    started = time.monotonic()
    with tempfile.TemporaryDirectory(prefix='cell-enum-parameter-', dir=temp_root) as directory:
        suite = configured_suite(checker, registry, root=root, scratch=Path(directory))
        result = unittest.TextTestRunner(verbosity=2).run(suite)
    summary = {
        'status': 'PASS' if result.wasSuccessful() else 'FAIL',
        'test_groups': result.testsRun,
        'failures': len(result.failures),
        'errors': len(result.errors),
        'actual_source_sha256': {p: hashlib.sha256((root / p).read_bytes()).hexdigest() for p in SOURCES},
        'checker_sha256': hashlib.sha256(checker_path.read_bytes()).hexdigest(),
        'registry_sha256': hashlib.sha256(registry_path.read_bytes()).hexdigest(),
        'static_expected_sha256': {p: hashlib.sha256((PACKAGE / 'profiles' / p).read_bytes()).hexdigest()
                                   for p in PROFILES},
        'elapsed_seconds': time.monotonic() - started,
        'Rust_compilation_backend_GUI': 'NOT_RUN',
    }
    return summary


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--root', type=Path, required=True)
    parser.add_argument('--registry', type=Path)
    parser.add_argument('--temp-root', type=Path)
    parser.add_argument('--output', type=Path)
    args = parser.parse_args()
    summary = run(root=args.root, registry_path=args.registry, temp_root=args.temp_root)
    if args.output:
        args.output.write_text(json.dumps(summary, indent=2) + '\n')
    print(json.dumps(summary, indent=2))
    return 0 if summary['status'] == 'PASS' else 1


if __name__ == '__main__':
    raise SystemExit(main())
