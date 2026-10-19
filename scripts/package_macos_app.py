#!/usr/bin/env python3
"""Build and atomically publish a local macOS development .app (ad-hoc signed)."""
import argparse
import ctypes
import datetime
import hashlib
import json
import os
import plistlib
import re
import shutil
import stat
import subprocess
import sys
import tempfile
import time
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
APPS = {'cell_editor': ('Cell Editor', 'cell_editor_desktop'),
        'cell': ('Cell', 'cell')}
MANAGER = 'cell.package_macos_app'
BUILD_METADATA = Path('Contents/Resources/cell-dev-build.json')
# Native app packaging only: leave workspace Debug/perf and Web builds unchanged.
RELEASE_PROFILE_DEFAULTS = {
    'CARGO_PROFILE_RELEASE_DEBUG': '0',
    'CARGO_PROFILE_RELEASE_STRIP': 'symbols',
    'CARGO_PROFILE_RELEASE_LTO': 'thin',
    'CARGO_PROFILE_RELEASE_CODEGEN_UNITS': '1',
}


def build_environment(release, inherited=None):
    environment = dict(os.environ if inherited is None else inherited)
    if release:
        for key, value in RELEASE_PROFILE_DEFAULTS.items():
            environment.setdefault(key, value)
    return environment

FUNCTION_HELPER = Path('Contents/Helpers/cell-function-runner')
FUNCTION_MANIFEST = Path('Contents/Resources/cell-function-helper.json')


class PackagingError(ValueError):
    """A bundle cannot safely be created or updated."""


def parser():
    result = argparse.ArgumentParser(description=__doc__)
    result.add_argument('package', choices=APPS, nargs='?', default='cell_editor')
    result.add_argument('--release', action='store_true')
    result.add_argument('--offline', action='store_true', help='Use Cargo offline with --locked')
    result.add_argument('--update', action='store_true', help='Update a verified managed bundle')
    result.add_argument('--theme', choices=('dark', 'light'), default='light')
    result.add_argument('--output', type=Path, help='Parent output directory')
    result.add_argument('--bundle-id', help='Override the Bundle ID for an isolated QA app')
    result.add_argument('--project', type=Path, help='Existing .cell directory opened by official Startup')
    result.add_argument('--access', choices=('writable', 'read-only'), help='Startup project access')
    result.add_argument('--automation-write', action='store_true',
                        help='Explicitly enable local author writes for a writable Startup project')
    return result


def validate_options(args):
    bundle_id = args.bundle_id or 'dev.cell.' + args.package.replace('_', '-')
    if not re.fullmatch(r'[A-Za-z0-9-]+(?:\.[A-Za-z0-9-]+)+', bundle_id):
        raise PackagingError('--bundle-id must contain dot-separated ASCII identifier parts')
    if args.package == 'cell' and (args.project is not None or args.access or args.automation_write):
        raise PackagingError('--project, --access and --automation-write are only supported by Cell Editor')
    if args.access and args.project is None:
        raise PackagingError('--access requires --project')
    environment = {}
    if args.project is not None:
        project = args.project.expanduser().resolve(strict=True)
        if not project.is_dir() or project.suffix != '.cell':
            raise PackagingError('--project must be an existing .cell directory')
        environment = {'CELL_PROJECT_PATH': str(project),
                       'CELL_PROJECT_ACCESS': args.access or 'writable'}
    if args.automation_write:
        if args.project is None or args.access == 'read-only':
            raise PackagingError('--automation-write requires an existing writable --project')
        environment['CELL_EDITOR_AUTOMATION_WRITE'] = '1'
    return bundle_id, environment


def digest(path):
    value = hashlib.sha256()
    with path.open('rb') as source:
        for chunk in iter(lambda: source.read(1024 * 1024), b''):
            value.update(chunk)
    return value.hexdigest()


def checked_tree(root):
    """Reject links and special files before copying, hashing or signing a bundle."""
    if root.is_symlink() or not root.is_dir():
        raise PackagingError(f'{root} must be a real bundle directory, not a symlink')
    paths = [root]
    paths.extend(sorted(root.rglob('*')))
    for path in paths:
        mode = path.lstat().st_mode
        if not (stat.S_ISREG(mode) or stat.S_ISDIR(mode)):
            raise PackagingError(f'bundle contains a symlink or special file: {path}')
    return paths


def fingerprint(root):
    entries = []
    for path in checked_tree(root):
        info = path.lstat()
        entries.append((str(path.relative_to(root)), info.st_mode, info.st_mtime_ns,
                        info.st_size if path.is_file() else 0,
                        digest(path) if path.is_file() else None))
    return entries


def verify_signature(bundle):
    subprocess.run(['codesign', '--verify', '--strict', str(bundle)], check=True)


def prepare_function_helper(target, profile, *, offline=False):
    """Sign the nested helper BEFORE hashing it and building the App that pins it."""
    command = ['cargo', 'build', '--locked', '-p', 'cell_blueprint_function_wasm',
               '--no-default-features', '--features', 'native-process-profiles',
               '--bin', 'cell-function-runner']
    if offline:
        command.append('--offline')
    if profile == 'release':
        command.append('--release')
    subprocess.run(command, cwd=ROOT, check=True, env=build_environment(profile == 'release'))
    directory = target / 'function-helper-signed' / profile
    directory.mkdir(parents=True, exist_ok=True)
    helper = directory / 'cell-function-runner'
    shutil.copy2(target / profile / 'cell-function-runner', helper)
    subprocess.run(['codesign', '--force', '--sign', '-', str(helper)], check=True)
    verify_signature(helper)
    return helper, digest(helper)


def sign_bundle(bundle):
    subprocess.run(['codesign', '--force', '--sign', '-', str(bundle)], check=True)


def verify_previous_signature(bundle):
    # User-added resources need not occur in the old signature envelope. Verify
    # code and Info normally, then check the exact resources this script owns.
    subprocess.run(['codesign', '--verify', '--strict', '--ignore-resources', str(bundle)], check=True)
    envelope = plistlib.loads((bundle / 'Contents/_CodeSignature/CodeResources').read_bytes())
    if not isinstance(envelope, dict) or not isinstance(envelope.get('files2'), dict):
        raise PackagingError('bundle has an invalid resource signature envelope')
    managed = ['Resources/Cell.icns', str(BUILD_METADATA.relative_to('Contents'))]
    build = json.loads((bundle / BUILD_METADATA).read_text())
    expects_helper = 'native_function_helper' in build
    if expects_helper or (bundle / FUNCTION_MANIFEST).exists() or (bundle / FUNCTION_HELPER).exists():
        if not (bundle / FUNCTION_MANIFEST).is_file() or not (bundle / FUNCTION_HELPER).is_file():
            raise PackagingError('managed Native helper or manifest is missing')
        managed.append(str(FUNCTION_MANIFEST.relative_to('Contents')))
        verify_signature(bundle / FUNCTION_HELPER)
        manifest = json.loads((bundle / FUNCTION_MANIFEST).read_text())
        if (manifest.get('policy') != 1
                or manifest.get('relative_path') != '../Helpers/cell-function-runner'
                or manifest.get('sha256') != digest(bundle / FUNCTION_HELPER)
                or (expects_helper and build['native_function_helper'] != manifest)):
            raise PackagingError('managed Native helper differs from signed manifest')
    for relative in managed:
        record = envelope.get('files2', {}).get(relative, {})
        if not isinstance(record, dict) or record.get('hash2') != bytes.fromhex(digest(bundle / 'Contents' / relative)):
            raise PackagingError(f'managed resource differs from its signature: {relative}')


def validate_bundle(bundle, bundle_id, binary, source_root, verifier=verify_previous_signature):
    checked_tree(bundle)
    try:
        info = plistlib.loads((bundle / 'Contents/Info.plist').read_bytes())
        build = json.loads((bundle / BUILD_METADATA).read_text())
    except (OSError, ValueError, plistlib.InvalidFileException) as error:
        raise PackagingError(f'{bundle} is not a managed development bundle; create a new '
                             f'--output {source_root / "target/dev-app-bundles"}: {error}') from error
    if not isinstance(info, dict) or not isinstance(build, dict):
        raise PackagingError(f'{bundle} has invalid development metadata')
    if (info.get('CFBundleIdentifier') != bundle_id
            or info.get('CFBundleExecutable') != binary
            or info.get('CFBundlePackageType') != 'APPL'
            or build.get('managed_by') != MANAGER or build.get('schema_version') != 1
            or build.get('bundle_id') != bundle_id or build.get('executable') != binary
            or build.get('binary_hash_scope') != 'cargo-artifact-before-bundle-signing'
            or build.get('source_path') != str(source_root.resolve())):
        raise PackagingError(f'{bundle} has a foreign bundle identity or source checkout')
    executable = bundle / 'Contents/MacOS' / binary
    if not executable.is_file() or not os.access(executable, os.X_OK):
        raise PackagingError(f'managed executable is missing or not executable: {executable}')
    artifact_hash = build.get('source_binary_sha256')
    if not isinstance(artifact_hash, str) or not re.fullmatch(r'[0-9a-f]{64}', artifact_hash):
        raise PackagingError(f'{bundle} has no valid Cargo artifact identity')
    verifier(bundle)
    return fingerprint(bundle)


def managed_path(relative, binary):
    return relative in {
        Path('Contents/Info.plist'), Path('Contents/MacOS') / binary,
        Path('Contents/Resources/Cell.icns'), BUILD_METADATA, FUNCTION_HELPER, FUNCTION_MANIFEST,
    } or relative.parts[:2] == ('Contents', '_CodeSignature')


def copy_previous_bundle(bundle, stage, binary):
    paths = checked_tree(bundle)
    directories = []
    for path in paths:
        relative = path.relative_to(bundle)
        destination = stage / relative
        if path.is_dir():
            destination.mkdir(exist_ok=True)
            directories.append((path, destination))
        elif managed_path(relative, binary):
            shutil.copy2(path, destination)
        else:
            # Preserve user files, metadata and inode identity. Managed files are
            # copied instead: signing or replacement must never change the old bundle.
            os.link(path, destination)
    for source, destination in reversed(directories):
        shutil.copystat(source, destination)


def rename_bundle(source, destination, *, swap=False):
    """One filesystem publication: exclusive creation or atomic old/new exchange."""
    if sys.platform != 'darwin':
        raise PackagingError('atomic macOS bundle publication requires macOS')
    function = ctypes.CDLL(None, use_errno=True).renameatx_np
    function.argtypes = [ctypes.c_int, ctypes.c_char_p, ctypes.c_int,
                         ctypes.c_char_p, ctypes.c_uint]
    function.restype = ctypes.c_int
    # macOS SDK sys/stdio.h: RENAME_SWAP=2, RENAME_EXCL=4; sys/fcntl.h: AT_FDCWD=-2.
    if function(-2, os.fsencode(source), -2, os.fsencode(destination), 2 if swap else 4):
        error = ctypes.get_errno()
        raise OSError(error, os.strerror(error), str(destination))


def publish_bundle(bundle, *, binary_source, icon_source, info, build, update=False,
                   source_root=ROOT, signer=sign_bundle, verifier=verify_signature,
                   previous_verifier=verify_previous_signature,
                   helper_source=None, helper_sha256=None, helper_verifier=verify_signature):
    """Stage all managed files; failure before publication leaves the old app intact."""
    bundle = Path(bundle).absolute()
    parent = bundle.parent
    if parent.is_symlink():
        raise PackagingError('output parent must not be a symlink; use its real path')
    parent.mkdir(parents=True, exist_ok=True)
    binary = info['CFBundleExecutable']
    lock = parent / f'.{bundle.name}.package.lock'
    try:
        lock.mkdir()
    except FileExistsError as error:
        raise PackagingError(f'packaging lock already exists: {lock}') from error
    stage = None
    try:
        (lock / 'owner.json').write_text(json.dumps({'pid': os.getpid(), 'bundle': str(bundle)}))
        old = None
        if bundle.exists() or bundle.is_symlink():
            if not update:
                raise PackagingError(f'{bundle} already exists; use --update for a managed bundle')
            old = validate_bundle(bundle, info['CFBundleIdentifier'], binary, source_root, previous_verifier)
        stage = Path(tempfile.mkdtemp(prefix=f'.{bundle.name}.stage-', dir=parent))
        if old is not None:
            copy_previous_bundle(bundle, stage, binary)
        macos, resources = stage / 'Contents/MacOS', stage / 'Contents/Resources'
        macos.mkdir(parents=True, exist_ok=True)
        resources.mkdir(parents=True, exist_ok=True)
        if helper_source is not None:
            helper = stage / FUNCTION_HELPER
            helper.parent.mkdir(parents=True, exist_ok=True)
            shutil.copy2(helper_source, helper)
            helper_verifier(helper)
            if digest(helper) != helper_sha256:
                raise PackagingError('signed helper changed after App build manifest was pinned')
            manifest = {'policy': 1, 'relative_path': '../Helpers/cell-function-runner',
                        'sha256': helper_sha256}
            (stage / FUNCTION_MANIFEST).write_text(json.dumps(manifest, indent=2) + '\n')
            build = {**build, 'native_function_helper': manifest}
        shutil.copy2(binary_source, macos / binary)
        shutil.copy2(icon_source, resources / 'Cell.icns')
        (stage / 'Contents/Info.plist').write_bytes(plistlib.dumps(info))
        build = {**build, 'schema_version': 1, 'managed_by': MANAGER,
                 'source_path': str(source_root.resolve()),
                 'bundle_id': info['CFBundleIdentifier'], 'executable': binary,
                 'source_binary_sha256': digest(macos / binary),
                 'binary_hash_scope': 'cargo-artifact-before-bundle-signing',
                 'signing': 'ad-hoc'}
        metadata = stage / BUILD_METADATA
        metadata.write_text(json.dumps(build, indent=2, ensure_ascii=False) + '\n')
        signer(stage)
        # Updates preserve unrelated directory metadata, including the previous
        # app root's timestamp. Publish a fresh root modification time after all
        # nested writes so package-size observers can invalidate that aggregate.
        # Only staging changes; verification/publication failure keeps the old app.
        root_metadata = stage.stat()
        os.utime(stage, ns=(root_metadata.st_atime_ns, time.time_ns()))
        checked_tree(stage)
        verifier(stage)
        if old is not None:
            if fingerprint(bundle) != old:
                raise PackagingError('bundle changed during packaging; update was not published')
            rename_bundle(stage, bundle, swap=True)
        else:
            rename_bundle(stage, bundle)
        return bundle
    finally:
        if stage is not None and stage.exists():
            # After a successful swap this is the old tree; unrelated files remain
            # linked at their original paths inside the freshly published bundle.
            try:
                shutil.rmtree(stage)
            except OSError as error:
                print(f'Could not remove private packaging stage {stage}: {error}', file=sys.stderr)
        try:
            shutil.rmtree(lock)
        except OSError as error:
            print(f'Could not remove packaging lock {lock}: {error}', file=sys.stderr)


def main(argv=None):
    p = parser()
    args = p.parse_args(argv)
    if sys.platform != 'darwin':
        p.error('macOS packaging must run on macOS')
    try:
        bundle_id, environment = validate_options(args)
        os.environ.setdefault('CARGO_TARGET_DIR', '/Volumes/App/codex/cell/build-cache')
        metadata_command = ['cargo', 'metadata', '--locked', '--no-deps', '--format-version', '1']
        command = ['cargo', 'build', '--locked', '-p', args.package, '--bin', APPS[args.package][1]]
        if args.offline:
            metadata_command.append('--offline')
            command.append('--offline')
        if args.release:
            command.append('--release')
        cargo_environment = build_environment(args.release)
        metadata = json.loads(subprocess.check_output(metadata_command, cwd=ROOT, env=cargo_environment))
        target = Path(metadata['target_directory'])
        name, binary = APPS[args.package]
        output = args.output.expanduser() if args.output else Path('/Volumes/App/codex/cell/app-bundles')
        if output.is_symlink():
            raise PackagingError('--output must not be a symlink')
        bundle = output.resolve() / f'{name}.app'
        if bundle.exists() or bundle.is_symlink():
            if not args.update:
                raise PackagingError(f'{bundle} already exists; use --update for a managed bundle')
            validate_bundle(bundle, bundle_id, binary, ROOT)
        profile = 'release' if args.release else 'debug'
        helper, helper_sha256 = prepare_function_helper(target, profile, offline=args.offline)
        app_environment = {**cargo_environment, 'CELL_FUNCTION_HELPER_SHA256': helper_sha256}
        subprocess.run(command, cwd=ROOT, check=True, env=app_environment)
        version = next(item['version'] for item in metadata['packages'] if item['name'] == args.package)
        info = {'CFBundleName': name, 'CFBundleDisplayName': name,
                'CFBundleIdentifier': bundle_id, 'CFBundleExecutable': binary,
                'CFBundleIconFile': 'Cell.icns', 'CFBundlePackageType': 'APPL',
                'CFBundleVersion': version, 'CFBundleShortVersionString': version,
                'NSHighResolutionCapable': True}
        if environment:
            info['LSEnvironment'] = environment
        build = {'source_head': subprocess.check_output(
                    ['git', '-c', 'core.fsmonitor=false', 'rev-parse', 'HEAD'], cwd=ROOT, text=True).strip(),
                 'source_dirty': bool(subprocess.check_output(
                    ['git', '-c', 'core.fsmonitor=false', 'status', '--porcelain'], cwd=ROOT)),
                 'profile': 'release' if args.release else 'debug',
                 'built_at_utc': datetime.datetime.now(datetime.timezone.utc).isoformat(),
                 'startup_environment': environment}
        if args.release:
            build['cargo_release_overrides'] = {
                key: cargo_environment[key] for key in RELEASE_PROFILE_DEFAULTS}
        bundle = publish_bundle(bundle, binary_source=target / build['profile'] / binary,
                                icon_source=ROOT / f'icons/assets/app/generated/cell-icon-app-{args.theme}.icns',
                                info=info, build=build, update=args.update,
                                helper_source=helper, helper_sha256=helper_sha256)
        print(bundle)
        return 0
    except (PackagingError, OSError, subprocess.CalledProcessError, ValueError) as error:
        p.error(str(error))


if __name__ == '__main__':
    main()
