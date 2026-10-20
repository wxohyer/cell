#!/usr/bin/env python3
"""Build a managed, relocatable CLI directory with its fixed-layout Native helper.

This is deployment orchestration, not runtime authorization. The helper digest is
pinned in the CLI build; the JSON manifest only records delivered file identities.
macOS signing here is local ad-hoc signing, not Developer ID or notarization.
"""
import argparse
import contextlib
import ctypes
import hashlib
import json
import math
import os
from pathlib import Path
import re
import shutil
import stat
import subprocess
import sys
import tempfile

import package_macos_app as mac

ROOT = Path(__file__).resolve().parents[1]
MANAGER = 'cell.package_cell_editor_cli'
MANIFEST = Path('cell-editor-cli-deployment.json')
BINARY = Path('bin/cell_editor_cli')
POLICY_VERSION = 1
DEFAULT_TARGET = Path('/Volumes/App/codex/Cell-editor-cli/c7/build-cache')
MAX_FEATURES = 32
MAX_MANIFEST_BYTES = 128 * 1024


class DeploymentError(ValueError):
    """Deployment refused, or a precisely reported publication/rollback failure."""


def platform_name(value=None):
    value = sys.platform if value is None else value
    if value == 'darwin':
        return 'darwin'
    if value.startswith('linux'):
        return 'linux'
    raise DeploymentError('CLI deployment supports macOS and Linux only; no fallback transport or helper policy')


def helper_path(platform):
    return Path('Helpers/cell-function-runner' if platform_name(platform) == 'darwin'
                else 'libexec/cell-function-runner')


def helper_policy(platform, sha256):
    return {'version': POLICY_VERSION, 'relative_path': '../' + str(helper_path(platform)),
            'sha256': sha256, 'authority': 'CLI build-time CELL_FUNCTION_HELPER_SHA256; not this deployment manifest'}


def digest(path):
    return mac.digest(Path(path))


def regular_file(path):
    mode = path.lstat().st_mode
    if not stat.S_ISREG(mode) or mode & (stat.S_ISUID | stat.S_ISGID):
        raise DeploymentError(f'expected a regular non-setid file: {path}')


def file_record(path):
    regular_file(path)
    info = path.stat()
    if info.st_size > 8 * 1024 ** 3:
        raise DeploymentError(f'managed code exceeds the 8 GiB budget: {path}')
    if not info.st_mode & 0o111:
        raise DeploymentError(f'managed code must be executable: {path}')
    return {'sha256': digest(path), 'bytes': info.st_size, 'mode': stat.S_IMODE(info.st_mode)}


def selected_features(metadata, requested, no_default=False):
    """Only names declared by the actual CLI package may reach cargo --features."""
    packages = [p for p in metadata['packages'] if p['name'] == 'cell_editor_cli']
    if len(packages) != 1:
        raise DeploymentError('Cargo metadata must contain exactly one cell_editor_cli package')
    package = packages[0]
    names = []
    if sum(len(value) for value in requested) > 4096:
        raise DeploymentError('feature argument budget exceeded')
    for value in requested:
        for name in re.split(r'[\s,]+', value):
            if not name:
                continue
            if len(name) > 64 or not re.fullmatch(r'[A-Za-z0-9_][A-Za-z0-9_+.-]*', name):
                raise DeploymentError(f'invalid explicit CLI feature name: {name!r}')
            if name not in package.get('features', {}):
                raise DeploymentError(f'CLI Cargo metadata does not declare feature {name!r}')
            if name not in names:
                names.append(name)
    if len(names) > MAX_FEATURES:
        raise DeploymentError('at most 32 explicit CLI features are supported')
    return {'requested': sorted(names), 'default_features': not no_default,
            'declared_features_sha256': hashlib.sha256(json.dumps(package.get('features', {}),
                sort_keys=True, separators=(',', ':')).encode()).hexdigest()}


def run(command, *, cwd=ROOT, env=None, capture=False):
    result = subprocess.run(command, cwd=cwd, env=env, check=True,
                            stdout=subprocess.PIPE if capture else None,
                            text=True, encoding='utf-8', errors='surrogateescape')
    return result.stdout if capture else None


def source_inputs(command=run, *, source_root=ROOT):
    """Stream every Git-declared file, including untracked modules/include_bytes.

    Symlinks contribute their own link declaration, never an unbounded traversal.
    Submodule/directory inventory entries are refused rather than silently omitted.
    """
    listing = command(['git', 'ls-files', '--cached', '--others', '--exclude-standard', '-z'], capture=True)
    if len(listing.encode('utf-8', 'surrogateescape')) > 32 * 1024 * 1024:
        raise DeploymentError('source inventory path budget exceeded')
    names = sorted(set(name for name in listing.split('\0') if name), key=os.fsencode)
    if len(names) > 250000:
        raise DeploymentError('source inventory file-count budget exceeded')
    aggregate = hashlib.sha256()
    total = 0
    for name in names:
        raw_name = os.fsencode(name)
        relative = Path(name)
        if len(raw_name) > 8192 or relative.is_absolute() or '..' in relative.parts:
            raise DeploymentError('source inventory contains an unsafe or oversized path')
        path = source_root / relative
        before = path.lstat()
        aggregate.update(len(raw_name).to_bytes(8, 'big') + raw_name)
        if stat.S_ISLNK(before.st_mode):
            payload = os.fsencode(os.readlink(path))
            aggregate.update(b'link\0' + len(payload).to_bytes(8, 'big') + payload)
            total += len(payload)
        elif stat.S_ISREG(before.st_mode):
            if before.st_size > 8 * 1024 ** 3:
                raise DeploymentError('one source input exceeds the 8 GiB budget')
            aggregate.update(b'file\0' + (before.st_mode & 0o111).to_bytes(2, 'big')
                             + before.st_size.to_bytes(8, 'big'))
            descriptor = os.open(path, os.O_RDONLY | os.O_NOFOLLOW)
            with os.fdopen(descriptor, 'rb') as source:
                opened = os.fstat(source.fileno())
                if (opened.st_dev, opened.st_ino) != (before.st_dev, before.st_ino):
                    raise DeploymentError('source input binding changed while opening')
                count = 0
                for chunk in iter(lambda: source.read(1024 * 1024), b''):
                    count += len(chunk)
                    total += len(chunk)
                    if count > before.st_size or total > 128 * 1024 ** 3:
                        raise DeploymentError('source input changed size or exceeded total budget')
                    aggregate.update(chunk)
                after = os.fstat(source.fileno())
                if count != before.st_size or mac.file_stamp(opened) != mac.file_stamp(after):
                    raise DeploymentError('source input changed while hashing')
        else:
            raise DeploymentError(f'source inventory contains a directory/submodule/special file: {name}')
        if total > 128 * 1024 ** 3 or mac.file_stamp(before) != mac.file_stamp(path.lstat()):
            raise DeploymentError('source inventory changed or exceeded total byte budget')
    return {'source_inputs_sha256': aggregate.hexdigest(), 'source_input_files': len(names),
            'source_input_bytes': total}


def source_receipt(command=run, *, source_root=ROOT):
    head = command(['git', 'rev-parse', 'HEAD'], capture=True).strip()
    if not re.fullmatch(r'[0-9a-f]{40,64}', head):
        raise DeploymentError('git did not provide an exact source HEAD')
    status = command(['git', 'status', '--porcelain=v1', '--untracked-files=normal'], capture=True)
    if len(status.encode('utf-8', 'surrogateescape')) > 4 * 1024 * 1024:
        raise DeploymentError('source status budget exceeded')
    return {'source_head': head, 'source_dirty': bool(status),
            'source_status_sha256': hashlib.sha256(status.encode('utf-8', 'surrogateescape')).hexdigest(),
            **source_inputs(command, source_root=source_root)}


@contextlib.contextmanager
def target_environment(target, host):
    # Existing mac helper builder uses the process Cargo environment. Override
    # this one key for its narrow call, then restore the caller's environment.
    previous = {key: os.environ.get(key) for key in ('CARGO_TARGET_DIR', 'CARGO_BUILD_TARGET')}
    os.environ['CARGO_TARGET_DIR'] = str(target)
    os.environ['CARGO_BUILD_TARGET'] = host
    try:
        yield
    finally:
        for key, value in previous.items():
            if value is None:
                os.environ.pop(key, None)
            else:
                os.environ[key] = value


def independent_build_target(output, target):
    output = Path(output).expanduser().resolve()
    target = Path(target).expanduser().resolve()
    if output == target or output in target.parents or target in output.parents:
        raise DeploymentError('deployment and Cargo target directories must be independent; a build may not modify an old installation')


def build_artifacts(args, platform, *, command=run, helper_preparer=None, source_root=ROOT):
    platform = platform_name(platform)
    target = args.target_dir.expanduser().absolute()
    independent_build_target(args.output, target)
    environment = mac.build_environment(args.release, {**os.environ, 'CARGO_TARGET_DIR': str(target)})
    metadata_command = ['cargo', 'metadata', '--locked', '--no-deps', '--format-version', '1']
    if args.offline:
        metadata_command.append('--offline')
    metadata = json.loads(command(metadata_command, env=environment, capture=True))
    features = selected_features(metadata, args.features, args.no_default_features)
    source = source_receipt(command, source_root=source_root)
    toolchain = {'rustc': command(['rustc', '-Vv'], env=environment, capture=True).strip(),
                 'cargo': command(['cargo', '--version'], env=environment, capture=True).strip(),
                 'rust_toolchain_toml_sha256': digest(ROOT / 'rust-toolchain.toml')}
    target = Path(metadata['target_directory'])
    independent_build_target(args.output, target)
    match = re.search(r'^host: ([A-Za-z0-9_.-]+)$', toolchain['rustc'], re.MULTILINE)
    if match is None:
        raise DeploymentError('rustc did not identify a native host target')
    host = match.group(1)
    if (platform == 'darwin' and not host.endswith('apple-darwin')) or (platform == 'linux' and '-linux-' not in host):
        raise DeploymentError('packaging must use the actual target OS native Rust toolchain')
    environment['CARGO_BUILD_TARGET'] = host
    artifact_root = target / host
    toolchain['host_target'] = host
    profile = 'release' if args.release else 'debug'
    flags = (['--release'] if args.release else []) + (['--offline'] if args.offline else [])
    if platform == 'darwin':
        prepare = mac.prepare_function_helper if helper_preparer is None else helper_preparer
        with target_environment(target, host):
            helper, pinned = prepare(artifact_root, profile, offline=args.offline)
    else:
        command(['cargo', 'build', '--locked', '-p', 'cell_blueprint_function_wasm',
                 '--no-default-features', '--features', 'native-process-profiles',
                 '--bin', 'cell-function-runner'] + flags, env=environment)
        helper = artifact_root / profile / 'cell-function-runner'
        regular_file(helper)
        pinned = digest(helper)
    if not re.fullmatch(r'[0-9a-f]{64}', pinned) or digest(helper) != pinned:
        raise DeploymentError('helper changed after signing/hash capture and before CLI build')
    cli_command = ['cargo', 'build', '--locked', '-p', 'cell_editor_cli', '--bin', 'cell_editor_cli'] + flags
    if args.no_default_features:
        cli_command.append('--no-default-features')
    if features['requested']:
        cli_command += ['--features', ','.join(features['requested'])]
    command(cli_command, env={**environment, 'CELL_FUNCTION_HELPER_SHA256': pinned})
    if source_receipt(command, source_root=source_root) != source:
        raise DeploymentError('source HEAD, worktree status or declared input contents changed during the build; no deployment published')
    if digest(helper) != pinned:
        raise DeploymentError('helper changed while the CLI was built; pin no longer matches')
    package = next(p for p in metadata['packages'] if p['name'] == 'cell_editor_cli')
    receipt = {**source, 'source_root': str(source_root), 'platform': platform, 'features': features,
               'toolchain': toolchain, 'cargo_profile': profile, 'package_version': package['version']}
    return artifact_root / profile / 'cell_editor_cli', Path(helper), pinned, receipt


def atomic_publish(source, destination, *, swap=False, platform=None):
    """One exclusive creation or atomic exchange; no two-rename update gap."""
    platform = platform_name(platform)
    if platform != platform_name():
        raise DeploymentError('atomic publication must run on the target OS')
    if platform == 'darwin':
        return mac.rename_bundle(source, destination, swap=swap)
    library = ctypes.CDLL(None, use_errno=True)
    try:
        rename = library.renameat2
    except AttributeError as error:
        raise DeploymentError('Linux atomic deployment requires renameat2; no non-atomic fallback') from error
    rename.argtypes = [ctypes.c_int, ctypes.c_char_p, ctypes.c_int, ctypes.c_char_p, ctypes.c_uint]
    rename.restype = ctypes.c_int
    # Linux: AT_FDCWD=-100; RENAME_NOREPLACE=1; RENAME_EXCHANGE=2.
    if rename(-100, os.fsencode(source), -100, os.fsencode(destination), 2 if swap else 1):
        error = ctypes.get_errno()
        raise OSError(error, os.strerror(error), str(destination))


def sync_directory(path):
    descriptor = os.open(path, os.O_RDONLY)
    try:
        os.fsync(descriptor)
    finally:
        os.close(descriptor)


def read_deployment_manifest(path):
    """Bounded UTF-8 JSON with one unambiguous value for every object key."""
    path = Path(path)
    if path.stat().st_size > MAX_MANIFEST_BYTES:
        raise DeploymentError('deployment manifest exceeds budget')
    with path.open('rb') as manifest_file:
        data = manifest_file.read(MAX_MANIFEST_BYTES + 1)
    if len(data) > MAX_MANIFEST_BYTES:
        raise DeploymentError('deployment manifest exceeds budget')
    def unique_object(pairs):
        result = {}
        for key, value in pairs:
            if key in result:
                raise DeploymentError(f'duplicate deployment manifest key: {key}')
            result[key] = value
        return result
    def invalid_constant(value):
        raise DeploymentError(f'non-finite deployment manifest number: {value}')
    def finite_float(value):
        parsed = float(value)
        if not math.isfinite(parsed):
            invalid_constant(value)
        return parsed
    try:
        return json.loads(data.decode('utf-8'), object_pairs_hook=unique_object,
                          parse_constant=invalid_constant, parse_float=finite_float)
    except DeploymentError:
        raise
    except (ValueError, RecursionError) as error:
        # Includes JSON syntax, UTF-8 and integer parsing limits. Malformed
        # metadata never becomes permission to update a managed installation.
        raise DeploymentError(f'invalid deployment manifest JSON: {error}') from error


def validate_install(root, platform, *, verifier=mac.verify_signature):
    """Validate precisely this manager's fixed tree before permitting --update."""
    platform = platform_name(platform)
    root = Path(root)
    if not stat.S_ISDIR(root.lstat().st_mode) or root.is_symlink():
        raise DeploymentError('deployment root must be a real directory')
    manifest_path = root / MANIFEST
    regular_file(manifest_path)
    manifest = read_deployment_manifest(manifest_path)
    if not isinstance(manifest, dict) or not isinstance(manifest.get('files'), dict):
        raise DeploymentError('managed deployment manifest/files must be objects')
    expected_files = {str(BINARY), str(helper_path(platform)), str(MANIFEST)}
    if (manifest.get('managed_by') != MANAGER
            or type(manifest.get('schema_version')) is not int
            or manifest.get('schema_version') != 1
            or manifest.get('platform') != platform or manifest.get('executable') != str(BINARY)
            or manifest.get('signing') != ('ad-hoc' if platform == 'darwin' else 'not-applicable')
            or set(manifest.get('files', {})) != expected_files - {str(MANIFEST)}):
        raise DeploymentError('foreign or incompatible CLI deployment manifest')
    def exact_entries(directory, expected):
        found = set()
        with os.scandir(directory) as entries:
            for entry in entries:
                if entry.name not in expected or entry.name in found:
                    raise DeploymentError('deployment has unmanaged entries; update refused without traversal')
                found.add(entry.name)
        if found != expected:
            raise DeploymentError('deployment has missing managed entries')
    helper_directory = helper_path(platform).parent
    exact_entries(root, {'bin', str(helper_directory), str(MANIFEST)})
    for directory, filename in ((root / 'bin', BINARY.name),
                                 (root / helper_directory, helper_path(platform).name)):
        if not stat.S_ISDIR(directory.lstat().st_mode) or directory.is_symlink():
            raise DeploymentError('managed code directory must not be a symlink')
        exact_entries(directory, {filename})
    valid_hash = lambda value: isinstance(value, str) and re.fullmatch(r'[0-9a-f]{64}', value)
    features = manifest.get('features', {})
    toolchain = manifest.get('toolchain', {})
    if not isinstance(features, dict) or not isinstance(toolchain, dict):
        raise DeploymentError('managed feature and toolchain metadata must be objects')
    names = features.get('requested', [])
    if (not isinstance(manifest.get('source_head'), str)
            or not re.fullmatch(r'[0-9a-f]{40,64}', manifest['source_head'])
            or not isinstance(manifest.get('source_dirty'), bool)
            or not valid_hash(manifest.get('source_inputs_sha256'))
            or not isinstance(manifest.get('source_input_files'), int) or isinstance(manifest.get('source_input_files'), bool)
            or not 0 <= manifest['source_input_files'] <= 250000
            or not isinstance(manifest.get('source_input_bytes'), int) or isinstance(manifest.get('source_input_bytes'), bool)
            or not 0 <= manifest['source_input_bytes'] <= 128 * 1024 ** 3
            or not valid_hash(manifest.get('source_status_sha256'))
            or manifest.get('cargo_profile') not in ('debug', 'release')
            or not isinstance(names, list) or len(names) > MAX_FEATURES
            or any(not isinstance(name, str) or len(name) > 64
                   or not re.fullmatch(r'[A-Za-z0-9_][A-Za-z0-9_+.-]*', name) for name in names)
            or len(set(names)) != len(names)
            or not isinstance(features.get('default_features'), bool)
            or not valid_hash(features.get('declared_features_sha256'))
            or not valid_hash(toolchain.get('rust_toolchain_toml_sha256'))
            or any(not isinstance(toolchain.get(key), str) or not toolchain[key]
                   or len(toolchain[key]) > 16384 for key in ('rustc', 'cargo'))):
        raise DeploymentError('managed deployment source/features/toolchain provenance is invalid')
    for relative in expected_files - {str(MANIFEST)}:
        if file_record(root / relative) != manifest['files'][relative]:
            raise DeploymentError(f'managed file changed: {relative}')
    policy = helper_policy(platform, manifest['files'][str(helper_path(platform))]['sha256'])
    recorded_policy = manifest.get('native_function_helper')
    if (not isinstance(recorded_policy, dict)
            or type(recorded_policy.get('version')) is not int
            or recorded_policy != policy):
        raise DeploymentError('deployment helper layout/policy/hash is inconsistent')
    if platform == 'darwin':
        verifier(root / helper_path(platform))
        verifier(root / BINARY)
        # Verification is observational; do not accept a verifier changing code.
        for relative in expected_files - {str(MANIFEST)}:
            if file_record(root / relative) != manifest['files'][relative]:
                raise DeploymentError(f'managed code changed during signature verification: {relative}')
    return install_fingerprint(root, platform)


def install_fingerprint(root, platform):
    """Fixed six paths only; never recursively inspect an arbitrary update target."""
    result = []
    for relative in (Path('.'), Path('bin'), helper_path(platform).parent, BINARY, helper_path(platform), MANIFEST):
        path = root / relative
        info = path.lstat()
        result.append((str(relative), info.st_mode, info.st_mtime_ns, info.st_size,
                       digest(path) if stat.S_ISREG(info.st_mode) else None))
    return result


def publish_install(output, *, binary_source, helper_source, helper_sha256, build,
                    platform, update=False, signer=mac.sign_bundle,
                    verifier=mac.verify_signature, mover=atomic_publish, sync=sync_directory):
    """Stage/verify first; update only this manager's intact prior directory.

    Injected signer/verifier/mover are for pure orchestration tests. Production
    defaults invoke actual target-OS signing/atomic filesystem operations.
    """
    platform = platform_name(platform)
    output = Path(output).expanduser().absolute()
    if any(parent.is_symlink() for parent in output.parents):
        raise DeploymentError('output parent must use its real path, not a symlink')
    output.parent.mkdir(parents=True, exist_ok=True)
    if output.parent != output.parent.resolve():
        raise DeploymentError('output parent must be canonical')
    lock = output.parent / f'.{output.name}.cli-deploy.lock'
    try:
        lock.mkdir()
    except FileExistsError as error:
        raise DeploymentError(f'deployment lock exists: {lock}') from error
    stage = None
    keep_recovery = False
    try:
        (lock / 'owner.json').write_text(json.dumps({'pid': os.getpid(), 'output': str(output)}) + '\n')
        old = None
        if output.exists() or output.is_symlink():
            if not update:
                raise DeploymentError('output exists; explicit --update is required for a managed deployment')
            old = validate_install(output, platform, verifier=verifier)
        elif update:
            raise DeploymentError('--update requires an existing managed deployment')
        regular_file(Path(binary_source))
        regular_file(Path(helper_source))
        if digest(helper_source) != helper_sha256:
            raise DeploymentError('helper source no longer matches the CLI build-time pin')
        if platform == 'darwin':
            verifier(helper_source)
        if digest(helper_source) != helper_sha256:
            raise DeploymentError('helper changed during source signature verification')
        original_binary_hash = digest(binary_source)
        stage = Path(tempfile.mkdtemp(prefix=f'.{output.name}.cli-stage-', dir=output.parent))
        binary = stage / BINARY
        helper = stage / helper_path(platform)
        binary.parent.mkdir()
        helper.parent.mkdir()
        shutil.copy2(binary_source, binary)
        shutil.copy2(helper_source, helper)
        if digest(binary) != original_binary_hash or digest(binary_source) != original_binary_hash:
            raise DeploymentError('CLI artifact changed during copy')
        if digest(helper) != helper_sha256 or digest(helper_source) != helper_sha256:
            raise DeploymentError('signed helper bytes changed after CLI pinning')
        if platform == 'darwin':
            verifier(helper)
            # Sign this executable only. Re-signing a nested helper would invalidate
            # the digest already compiled into the CLI.
            signer(binary)
            verifier(binary)
            verifier(helper)
        if digest(helper) != helper_sha256:
            raise DeploymentError('helper changed after signing/hash capture; refusing mismatched pin')
        files = {str(BINARY): file_record(binary), str(helper_path(platform)): file_record(helper)}
        manifest = {**build, 'schema_version': 1, 'managed_by': MANAGER, 'platform': platform,
                    'executable': str(BINARY), 'files': files,
                    'source_binary_sha256': original_binary_hash,
                    'native_function_helper': helper_policy(platform, helper_sha256),
                    'signing': 'ad-hoc' if platform == 'darwin' else 'not-applicable'}
        (stage / MANIFEST).write_text(json.dumps(manifest, indent=2, ensure_ascii=False) + '\n', encoding='utf-8')
        validate_install(stage, platform, verifier=verifier)
        for path in (binary, helper, stage / MANIFEST):
            with path.open('rb') as file:
                os.fsync(file.fileno())
        for directory in (binary.parent, helper.parent, stage):
            sync(directory)
        if old is not None and install_fingerprint(output, platform) != old:
            raise DeploymentError('managed deployment changed while staging; update refused')
        try:
            mover(stage, output, swap=old is not None, platform=platform)
        except BaseException as failure:
            # A thrown wrapper/signal after an OS call is not proof that no
            # exchange occurred. Never delete a possibly-original recovery tree.
            try:
                unchanged = (install_fingerprint(output, platform) == old) if old is not None else not output.exists()
            except (OSError, ValueError):
                unchanged = False
            if not unchanged:
                keep_recovery = True
                raise DeploymentError(f'publication outcome needs recovery ({failure}); '
                                      f'output {output}, stage {stage}, lock {lock} retained') from failure
            raise
        try:
            validate_install(output, platform, verifier=verifier)
            sync(output.parent)
        except BaseException as failure:
            try:
                if old is not None:
                    mover(stage, output, swap=True, platform=platform)
                else:
                    mover(output, stage, platform=platform)
                sync(output.parent)
            except BaseException as rollback:
                keep_recovery = True
                raise DeploymentError(f'post-install verification failed ({failure}); rollback failed ({rollback}); '
                                      f'retain output, stage {stage}, and lock {lock} for recovery') from rollback
            raise DeploymentError(f'post-install verification failed; previous installation restored: {failure}') from failure
        # After exchange, stage owns the old tree. Failure to clean it is reported
        # as already installed, never a reason to replay or claim no publication.
        if stage.exists():
            try:
                shutil.rmtree(stage)
            except OSError as error:
                keep_recovery = True
                raise DeploymentError(f'CLI installed at {output}; old-stage cleanup failed at {stage}; '
                                      f'lock retained at {lock}: {error}') from error
        stage = None
        return output
    finally:
        if not keep_recovery:
            failure = sys.exc_info()[1]
            try:
                if stage is not None and stage.exists():
                    shutil.rmtree(stage)
                shutil.rmtree(lock)
            except OSError as cleanup:
                state = f'deployment failed ({failure})' if failure is not None else f'CLI installed at {output}'
                raise DeploymentError(f'{state}; cleanup failed; inspect stage {stage} and lock {lock}: {cleanup}') from cleanup


def parser():
    result = argparse.ArgumentParser(description=__doc__)
    result.add_argument('--output', required=True, type=Path, help='New managed installation directory')
    result.add_argument('--update', action='store_true', help='Atomically replace an intact managed installation')
    result.add_argument('--release', action='store_true')
    result.add_argument('--offline', action='store_true')
    result.add_argument('--target-dir', type=Path, default=DEFAULT_TARGET)
    result.add_argument('--features', action='append', default=[], help='Explicit feature names declared by the CLI Cargo metadata')
    result.add_argument('--no-default-features', action='store_true')
    return result


def main(argv=None):
    args = parser().parse_args(argv)
    try:
        platform = platform_name()
        # Refuse obvious destructive/foreign targets before spending build time.
        output = args.output.expanduser().absolute()
        if output.exists() or output.is_symlink():
            if not args.update:
                raise DeploymentError('--output must be new unless --update is explicit')
            validate_install(output, platform)
        elif args.update:
            raise DeploymentError('--update requires an existing managed deployment')
        binary, helper, pin, build = build_artifacts(args, platform)
        installed = publish_install(output, binary_source=binary, helper_source=helper,
                                    helper_sha256=pin, build=build, platform=platform, update=args.update)
        print(installed)
        return 0
    except (DeploymentError, mac.PackagingError, OSError, ValueError, subprocess.CalledProcessError) as error:
        print(f'CLI deployment failed: {error}', file=sys.stderr)
        return 1


if __name__ == '__main__':
    sys.exit(main())
