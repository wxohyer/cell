#!/usr/bin/env python3
"""Isolated macOS/Linux SIGKILL and actual historical-reader acceptance. Never opens user projects."""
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


def old_open(binary, original, destination, expected):
    shutil.copytree(original, destination)
    # The original still has its real stale lease for recovery. This separate copy tests the
    # FORMAT gate, independent of historical lease-record versions and dead-process policies.
    (destination / '.cell/session.lock').unlink(missing_ok=True)
    before = tree(destination)
    result = run(binary, 'open', destination)
    assert result['accepted'] == expected, result
    if not expected:
        assert any(word in result.get('error', '').lower() for word in ['schema', 'version', 'format', 'missing field']), result
        assert tree(destination) == before, 'old rejected writer changed persistent data'
    return result


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--current', type=pathlib.Path, required=True)
    parser.add_argument('--old-v1', type=pathlib.Path, required=True)
    parser.add_argument('--old-head2', type=pathlib.Path, required=True)
    parser.add_argument('--old-head3', type=pathlib.Path, required=True)
    parser.add_argument('--output', type=pathlib.Path, required=True)
    args = parser.parse_args()
    binaries = {key: getattr(args, key).resolve(strict=True) for key in ['current', 'old_v1', 'old_head2', 'old_head3']}
    records = []
    started = time.monotonic()
    with tempfile.TemporaryDirectory(prefix='cell-process-acceptance-') as temporary:
        temp = pathlib.Path(temporary)
        legacy = temp / 'v1.cell'
        run(binaries['old_v1'], 'seed', legacy)
        assert run(binaries['old_v1'], 'open', legacy)['accepted']
        records.append({'case': 'v1-reader-positive-control', 'accepted': True})
        for epoch in [2, 3]:
            root = temp / f'head{epoch}.cell'
            run(binaries['current'], f'seed{epoch}', root)
            result = old_open(binaries[f'old_head{epoch}'], root, temp / f'positive{epoch}.cell', True)
            records.append({'case': f'head{epoch}-reader-positive-control', **result})
        result = old_open(binaries['old_head2'], temp / 'head3.cell', temp / 'head2-rejects3.cell', False)
        records.append({'case': 'head2-reader-rejects-author-epoch3', **result})
        cases = [('v1-fixed-barrier', legacy, 'recover', 'fixed-barrier:1', 'old_v1', False),
                 ('v1-published-head', legacy, 'recover', 'head:1', 'old_v1', False),
                 ('draft-staged-intent', temp / 'head3.cell', 'recover', 'draft-intent:1', 'old_head3', True),
                 ('draft-format-barrier', temp / 'head3.cell', 'recover', 'head:1', 'old_head3', False),
                 ('draft-reference-head', temp / 'head3.cell', 'recover', 'head:2', 'old_head3', False)]
        ready = temp / 'current.cell'
        shutil.copytree(temp / 'head3.cell', ready)
        baseline = run(binaries['current'], 'recover', ready)
        assert baseline['epoch'] == 4 and baseline['session_schema'] == 3
        for boundary in ['content:1', 'head:1', 'archive:1', 'remove-journal:1']:
            cases.append((f'save-{boundary.split(":")[0]}', ready, 'commit', boundary, 'old_head3', False))
        for name, source, mode, boundary, reader, accepts in cases:
            root = temp / f'{name}.cell'
            shutil.copytree(source, root)
            killed = kill_at(binaries['current'], mode, root, boundary, temp / f'{name}.marker')
            old = old_open(binaries[reader], root, temp / f'{name}-old-copy.cell', accepts)
            after = run(binaries['current'], 'recover', root)
            assert after['epoch'] == 4 and after['session_schema'] == 3, after
            if name.startswith('draft-'):
                assert after['content'] == 'saved baseline' and after['drafts'] == [{'bytes': 'dirty draft', 'dirty': True, 'revision': 7}], after
            if name.startswith('save-'):
                assert after['content'] == 'dirty draft' and all(not d['dirty'] for d in after['drafts']), after
            stable = tree(root)
            assert run(binaries['current'], 'recover', root) == after
            assert tree(root) == stable, 'second recovery changed durable project state'
            final_old = old_open(binaries[reader], root, temp / f'{name}-final-old.cell', False)
            records.append({'case': name, 'kill': killed, 'old_reader_at_boundary': old, 'recovered': after, 'old_reader_after_recovery': final_old, 'repeat_recovery_unchanged': True})
            print(f'{name}: SIGKILL, format gate, recovery and repeat passed', flush=True)
    result = {'schema_version': 1, 'platform': platform.platform(), 'seconds': time.monotonic() - started,
              'binaries': {key: {'path': str(path), 'sha256': digest(path)} for key, path in binaries.items()},
              'cases': records, 'notes': ['SIGKILL proves process termination recovery, not power-loss durability.', 'Historical-reader checks use separate copies without leases; originals retain dead-process leases for new-reader recovery.', 'The v1 source has no tracked lockfile; its probe uses an offline-generated lockfile. Other historical probes use their tracked locks.', 'Head 2/3 fixtures contain exact historical metadata shapes and saved plus dirty bytes; domain-specific conversion is separately covered by integration tests.']}
    with args.output.open('x', encoding='utf-8') as output:
        json.dump(result, output, ensure_ascii=False, indent=2)
        output.write('\n')


if __name__ == '__main__':
    main()
