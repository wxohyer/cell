"""Shared guards for the fixed-camera RT3m run; no rendering on import."""
import copy
import hashlib
import json
import re
import subprocess
from pathlib import Path

ROOT = Path('/Volumes/App/codex/Cell-raytrace-qa/rt3m')
OIDN = Path('/Volumes/App/codex/Cell-raytrace-target/oidn/oidn-2.5.1.arm64.macos/lib/libOpenImageDenoise.2.5.1.dylib')


def require(condition, message):
    if not condition:
        raise RuntimeError(message)


def sha(path):
    digest = hashlib.sha256()
    with Path(path).open('rb') as stream:
        for block in iter(lambda: stream.read(1024 * 1024), b''):
            digest.update(block)
    return digest.hexdigest()


def read(path):
    return json.loads(Path(path).read_text())


def destination(relative):
    path = (ROOT / relative).resolve()
    require(path.is_relative_to(ROOT.resolve()), f'Output leaves canonical root: {path}')
    return path


def save(path, value, replace=False):
    path = Path(path)
    require(path.resolve().is_relative_to(ROOT.resolve()), f'Write leaves canonical root: {path}')
    payload = (json.dumps(value, indent=2, allow_nan=False) + '\n').encode()
    path.parent.mkdir(parents=True, exist_ok=True)
    if not replace:
        if path.exists():
            require(path.read_bytes() == payload, f'Refusing to replace different input: {path}')
        else:
            with path.open('xb') as stream:
                stream.write(payload)
    else:
        temporary = path.with_name(path.name + '.tmp')
        with temporary.open('xb') as stream:
            stream.write(payload)
        temporary.replace(path)


def repo_path(value):
    repo = Path(value).resolve()
    require((repo / 'arena/raytrace/src/snapshot.rs').is_file(), f'Explicit --repo is not Cell: {repo}')
    return repo


def git_info(repo):
    def git(*args):
        return subprocess.check_output(['git', '-c', 'core.fsmonitor=false', *args], cwd=repo, text=True).strip()
    return {'head': git('rev-parse', 'HEAD'), 'status': git('status', '--short')}


def validate_renderer(repo, snapshot):
    """Read current production source; never replace a snapshot's attestation."""
    def constant(path, name):
        values = re.findall(r'pub const ' + name + r'\s*:\s*&str\s*=\s*"([^"]+)"', path.read_text())
        require(len(values) == 1, f'Cannot locate {name} in {path}')
        return values[0]

    module = repo / 'render/src/pathtrace/mod.rs'
    def shader(name):
        match = re.search(r'const ' + name + r':\s*&str\s*=\s*concat!\((.*?)\);', module.read_text(), re.S)
        require(match is not None, f'Cannot locate {name}')
        paths = re.findall(r'include_str!\("([^"]+)"\)', match.group(1))
        require(bool(paths), f'No production source components for {name}')
        return hashlib.sha256(b''.join((module.parent / path).read_bytes() for path in paths)).hexdigest()

    expected = {
        'profile': constant(repo / 'arena/raytrace/src/snapshot.rs', 'RENDERER_PROFILE'),
        'prepared_input_profile': constant(repo / 'render/src/pathtrace/prepare.rs', 'PREPARED_INPUT_PROFILE'),
        'trace_shader_sha256': shader('INTEGRATOR_SOURCE'),
        'resolve_shader_sha256': shader('RESOLVE_SOURCE'),
    }
    require(snapshot['renderer'] == expected, 'Current production source does not match the unchanged renderer attestation')


def invariant(snapshot):
    result = copy.deepcopy(snapshot)
    result.pop('camera_selection')
    for key in ['position', 'target', 'up']:
        result['parameters']['camera'].pop(key)
    for key in ['samples_per_pixel', 'denoise']:
        result['parameters']['output'].pop(key)
    result['parameters']['trace'].pop('seed')
    return result


def validate_capture(relative, job, filtered=False):
    folder = destination(relative)
    meta = read(folder / 'metadata.json')
    require(meta['schema_id'] == 'cell.render_numeric_capture' and meta['schema_version'] == 2, f'Unexpected capture schema: {folder}')
    require(meta['complete'] and meta['image']['invalid_samples'] == 0, f'Incomplete or invalid capture: {folder}')
    require((meta['image']['width'], meta['image']['height']) == (128, 128), f'Unexpected capture size: {folder}')
    require(meta['requested_target_spp'] == job['spp'], f'Wrong target: {folder}')
    require(meta['actual_spp']['min'] == meta['actual_spp']['max'] == job['spp'], f'Wrong actual SPP: {folder}')
    require(meta['capture']['kind'] == ('oidn' if filtered else 'raw'), f'Wrong capture kind: {folder}')
    names = set()
    for payload in meta['files']:
        name = payload['path']
        require(Path(name).name == name and name not in names, f'Invalid capture payload name: {name}')
        names.add(name)
        path = folder / name
        require(path.stat().st_size == payload['bytes'] and sha(path) == payload['sha256'], f'Capture digest mismatch: {path}')
    require({'beauty-rgba.npy', 'albedo-rgb.npy', 'normal-rgb.npy', 'samples.npy', 'render-job-snapshot.json'} <= names, f'Missing capture payload: {folder}')
    require(read(folder / 'render-job-snapshot.json') == read(destination(job['recipe'])), f'Replayed recipe differs from requested strict input: {folder}')
    return meta
