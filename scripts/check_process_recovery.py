#!/usr/bin/env python3
"""Isolated macOS/Linux SIGKILL and current-baseline publication recovery acceptance. Never opens user projects."""
import argparse
import hashlib
import json
import pathlib
import platform
import shutil
import signal
import subprocess
import tempfile
import time


def digest(path):
    return hashlib.sha256(path.read_bytes()).hexdigest()


def tree(root):
    return {p.relative_to(root).as_posix(): digest(p) for p in root.rglob('*') if p.is_file() and p.relative_to(root).as_posix() != '.cell/session.lock'}


def run(binary, *args):
    result = subprocess.run([str(binary), *map(str, args)], capture_output=True, text=True, timeout=30)
    if result.returncode:
        raise RuntimeError(f'{binary.name}/{args}: {result.stderr}')
    return json.loads(result.stdout) if result.stdout.strip() else None


def kill_at(binary, mode, root, boundary, marker):
    started = time.monotonic()
    process = subprocess.Popen([str(binary), mode, str(root), boundary, str(marker)], stdout=subprocess.PIPE, stderr=subprocess.PIPE, text=True)
    try:
        while not marker.exists():
            if process.poll() is not None:
                out, err = process.communicate()
                raise RuntimeError(f'boundary not reached: {boundary}: {out} {err}')
            if time.monotonic() - started > 20:
                raise TimeoutError(f'boundary timeout: {boundary}')
            time.sleep(0.01)
        evidence = json.loads(marker.read_text())
        process.kill()
        out, err = process.communicate(timeout=10)
        assert process.returncode == -signal.SIGKILL, (process.returncode, out, err)
        evidence.update({'returncode': process.returncode, 'seconds_to_kill': time.monotonic() - started})
        return evidence
    finally:
        if process.poll() is None:
            process.kill()
            process.communicate(timeout=10)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--current', type=pathlib.Path, required=True)
    parser.add_argument('--output', type=pathlib.Path, required=True)
    args = parser.parse_args()
    binary = args.current.resolve(strict=True)
    records = []
    started = time.monotonic()
    with tempfile.TemporaryDirectory(prefix='cell-current-process-acceptance-') as temporary:
        temp = pathlib.Path(temporary)
        ready = temp / 'current.cell'
        run(binary, 'seed', ready)
        baseline = run(binary, 'recover', ready)
        assert baseline['epoch'] == 1 and baseline['session_schema'] == 1, baseline
        assert baseline['content'] == 'saved baseline'
        assert baseline['drafts'] == [{'bytes': 'dirty draft', 'dirty': True, 'revision': 7}]
        assert not (ready / '.cell/migrations').exists()
        for boundary in ['content:1', 'head:1', 'archive:1', 'remove-journal:1']:
            name = f'save-{boundary.split(":")[0]}'
            root = temp / f'{name}.cell'
            shutil.copytree(ready, root)
            killed = kill_at(binary, 'commit', root, boundary, temp / f'{name}.marker')
            after = run(binary, 'recover', root)
            assert after['epoch'] == 1 and after['session_schema'] == 1, after
            assert after['content'] == 'dirty draft' and all(not d['dirty'] for d in after['drafts']), after
            stable = tree(root)
            assert run(binary, 'recover', root) == after
            assert tree(root) == stable, 'second recovery changed durable project state'
            records.append({'case': name, 'kill': killed, 'recovered': after, 'repeat_recovery_unchanged': True})
            print(f'{name}: SIGKILL, current-format recovery and repeat passed', flush=True)
    result = {'format_generation': 'cell-baseline-1', 'schema_version': 1,
              'platform': platform.platform(), 'seconds': time.monotonic() - started,
              'binary': {'path': str(binary), 'sha256': digest(binary)},
              'cases': records, 'notes': ['SIGKILL proves process termination recovery, not power-loss durability.',
                  'Only fresh current-baseline projects are created; no historical project conversion occurs.',
                  'Fixtures contain saved plus dirty bytes; independent format-baseline tests cover zero-write rejection.']}
    with args.output.open('x', encoding='utf-8') as output:
        json.dump(result, output, ensure_ascii=False, indent=2)
        output.write('\n')


if __name__ == '__main__':
    main()
