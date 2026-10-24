#!/usr/bin/env python3
"""Check P1 source closure, or refresh it only after the coordinator freezes source.

Does not run Cargo, modify P0 evidence, update format allowlists, or claim runtime QA.
"""
import argparse
import hashlib
import json
from pathlib import Path
import subprocess

ROOT = Path(__file__).resolve().parent.parent
EVIDENCE = ROOT / 'docs/evidence/large-document-p1'


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--refresh-frozen', metavar='FREEZE_LABEL')
    args = parser.parse_args()
    errors = []
    p0 = subprocess.run(['git', 'diff', '--name-only', 'HEAD', '--',
                         'docs/evidence/large-document-p0/consumers.json',
                         'docs/evidence/large-document-p0/operations.json'],
                        cwd=ROOT, capture_output=True, text=True, check=True)
    if p0.stdout.strip():
        errors.append('P0 historical inventories changed: ' + p0.stdout.strip())
    pending = []
    documents = []
    for name in ['consumers', 'operations']:
        path = EVIDENCE / (name + '.json')
        data = json.loads(path.read_text())
        for item in data['source_closure']:
            source = ROOT / item['path']
            if not source.is_file():
                errors.append('Missing closure source: ' + item['path'])
                continue
            digest = hashlib.sha256(source.read_bytes()).hexdigest()
            if args.refresh_frozen:
                item['sha256'] = digest
                item.pop('status', None)
            elif item.get('sha256') != digest:
                pending.append(name + ': ' + item['path'])
        if name == 'consumers':
            ids = [item['id'] for item in data['consumers']]
            if len(ids) != len(set(ids)):
                errors.append('Duplicate consumer IDs')
            historical = json.loads((ROOT / 'docs/evidence/large-document-p0/consumers.json').read_text())
            if not {item['id'] for item in historical['consumers']} <= set(ids):
                errors.append('P0 consumer closure is incomplete')
            closure = {item['path'] for item in data['source_closure']}
            if any(item['path'] not in closure for consumer in data['consumers']
                   for item in consumer['evidence']):
                errors.append('Consumer evidence missing from source closure')
        if args.refresh_frozen:
            data['baseline']['snapshot'] = 'coordinator-frozen-working-tree'
            data['baseline']['freeze_label'] = args.refresh_frozen
            data['baseline']['source_head'] = subprocess.check_output(
                ['git', 'rev-parse', 'HEAD'], cwd=ROOT, text=True).strip()
        documents.append((path, data))
    if errors:
        print('\n'.join(errors))
        return 1
    if args.refresh_frozen:
        for path, data in documents:
            path.write_text(json.dumps(data, ensure_ascii=False, indent=2) + '\n')
        print('P1 frozen source fingerprints refreshed; runtime QA status unchanged.')
    elif pending:
        print('P1 source fingerprints pending final freeze:\n' + '\n'.join(pending))
        return 1
    else:
        print('P1 source closure matches; P0 historical inventories unchanged. No runtime QA claim.')
    return 0


if __name__ == '__main__':
    raise SystemExit(main())
