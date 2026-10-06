#!/usr/bin/env python3
"""Check the current Cell envelope registry against its Rust owners and generated inventory.

This checks declarations, required headers, validators/constants, and coverage. The Rust codec
regressions prove rejection/roundtrip behavior; source inspection alone is not runtime evidence.
"""
from __future__ import annotations
import argparse
import json
import re
import subprocess
import tempfile
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
REGISTRY = ROOT / 'docs/architecture/format-baseline-registry.json'
GENERATION = 'cell-baseline-1'
STRUCT = re.compile(r'\bstruct\s+(\w+)[^{;]*\{([^}]+)', re.S)

def current_structs(path: Path):
    source = path.read_text()
    return {m[1]: m[2] for m in STRUCT.finditer(source) if re.search(r'\bformat_generation\s*:', m[2])}

def check(root=ROOT, registry_path=REGISTRY):
    registry = json.loads(registry_path.read_text())
    errors = []
    def require(condition, message):
        if not condition: errors.append(message)
    require(registry.get('format_generation') == GENERATION and registry.get('schema_id') == 'cell.format_registry' and registry.get('schema_version') == 1, 'registry identity/version drift')
    formats = registry['formats']
    ids = [row['schema_id'] for row in formats]
    require(len(ids) == len(set(ids)), 'duplicate format family ID')
    covered = set()
    for row in formats:
        key = row['schema_id']
        path = root / row['owner']
        require(path.is_file(), f'{key}: missing owner {row["owner"]}')
        if not path.is_file(): continue
        source = path.read_text()
        require(row['schema_version'] == 1, f'{key}: registry version is not the current baseline')
        typ = row.get('type')
        if typ:
            body = current_structs(path).get(typ)
            require(body is not None, f'{key}: missing generation-bearing type {typ}')
            if body is not None:
                covered.add((row['owner'], typ))
                require(re.search(r'\b'+row['version_field']+r'\s*:\s*u32\b', body) is not None, f'{key}: wrong version wire field')
                header = re.search(r'((?:#\[[^\]]+\]\s*)*)(?:pub\s+)?format_generation\s*:\s*String', body)
                require(header is not None and 'default' not in header[1], f'{key}: generation must be explicit without a Serde default')
                identity = row.get('identity_field')
                if identity: require(re.search(r'\b'+identity+r'\s*:\s*String\b', body) is not None, f'{key}: wrong identity wire field')
        if row.get('identity_field'):
            identity_source = (root / row.get('identity_source', row['owner'])).read_text()
            require('"'+key+'"' in identity_source, f'{key}: actual identity spelling absent from owner/codec')
        else:
            require(row.get('identity_mode') == 'fixed_role', f'{key}: no wire identity must have an explicit fixed role')
        const = row.get('version_constant')
        if const:
            const_source = (root / row.get('constant_source', row['owner'])).read_text()
            require(re.search(r'\bconst\s+'+const+r'\s*:\s*u32\s*=\s*1\s*;', const_source) is not None, f'{key}: actual version constant {const} drift')
        else:
            require(row.get('version_literal') == 1, f'{key}: missing version source')
            require(re.search(r'\b'+row['version_field']+r'\"?\s*(?::|!=|==)\s*1\b', source) is not None, f'{key}: actual literal version assignment/guard missing')
        for related in row.get('related_types', []):
            body = current_structs(root / related['owner']).get(related['type'])
            require(body is not None, f'{key}: missing related codec header {related}')
            covered.add((related['owner'], related['type']))
        for codec in row.get('codec_sources', []): require((root/codec).is_file(), f'{key}: missing codec {codec}')
    exclusions={(v['owner'],v['type']):v['reason'] for v in registry.get('non_envelope_version_types', [])}
    for (owner,typ),reason in exclusions.items():
        require(bool(reason.strip()), f'unexplained non-envelope version type: {owner}::{typ}')
        require(re.search(r'\bstruct\s+'+typ+r'\b', (root/owner).read_text()) is not None, f'stale non-envelope review: {owner}::{typ}')
    audit={(v['owner'],v['format']) for v in registry.get('codec_entrypoint_audit', [])}
    for row in formats: require((row['owner'],row['schema_id']) in audit, f'missing serialization-boundary review: {row["schema_id"]}')
    # Arena experiments remain excluded except explicit registered format owners
    # and codec helpers. Their new current envelopes receive the same checks;
    # unrelated experiment/report serializers do not become production formats.
    registered_codecs = {path for row in formats for path in [row['owner'], *row.get('codec_sources', [])]}
    def production_codec(rel, path):
        parts = Path(rel).parts
        return (path.is_file() and 'tests' not in parts and 'tests' not in path.name
                and 'examples' not in parts and not rel.startswith('examples/')
                and (not rel.startswith('arena/') or rel in registered_codecs))
    # Cover every production generation-bearing Rust envelope, including read-only projections of
    # an existing format. Tests and examples are consumers, never independent authority schemas.
    result = subprocess.run(['git','ls-files','-z','--cached','--others','--exclude-standard','--','*.rs'], cwd=root, capture_output=True, check=True)
    for raw in result.stdout.split(b'\0'):
        if not raw: continue
        rel = raw.decode(); path = root/rel
        if not production_codec(rel, path): continue
        text=path.read_text()
        for typ in current_structs(path): require((rel,typ) in covered, f'unregistered current envelope: {rel}::{typ}')
        for m in STRUCT.finditer(text):
            if re.search(r'\b(schema_version|schema|format_version|version|protocol)\s*:\s*u(?:8|16|32|64)',m[2]) and not re.search(r'\bformat_generation\s*:',m[2]):
                require((rel,m[1]) in exclusions, f'unreviewed bare versioned type/possible codec: {rel}::{m[1]}')
    reviewed={(v['owner'],v['function'],v['serde_call']):v['count'] for v in registry.get('serialization_boundary_audit',[])}
    observed={}
    for raw in result.stdout.split(b'\0'):
        if not raw: continue
        rel=raw.decode();path=root/rel
        if not production_codec(rel, path): continue
        text=path.read_text().split('#[cfg(test)]')[0]
        functions=list(re.finditer(r'\bfn\s+(\w+)',text))
        for m in re.finditer(r'\b(serde_json|ron)::(from_slice|from_str|from_value|to_vec|to_vec_pretty|to_string|to_string_pretty|to_value|to_writer|to_writer_pretty)\b',text):
            before=[f for f in functions if f.start()<m.start()]
            fn=before[-1][1] if before else '<module>'
            key=(rel,fn,m[1]+'::'+m[2]); observed[key]=observed.get(key,0)+1
    for key,count in observed.items(): require(reviewed.get(key)==count, f'unreviewed JSON serialization boundary/change: {key} ({count} calls)')
    for key in reviewed: require(key in observed, f'stale JSON serialization boundary review: {key}')
    # This is a reviewed call-site allowlist, not Rust data-flow proof. A new/changed Serde call
    # requires envelope/nested/third-party review; codec behavior is independently tested.
    # The public automation inventory must include this exact checked JSON, not a copied table.
    automation = (root/'app/cell_editor/src/format_registry.rs').read_text()
    require('include_str!' in automation and 'docs/architecture/format-baseline-registry.json' in automation, 'automation registry is not the shared source')
    schema = (root/'app/cell_editor/src/automation/schema.rs').read_text()
    require('crate::format_registry::current_inventory()' in schema, 'automation capabilities omit the shared registry')
    for source, name in [('db/src/lib.rs','CELL_FORMAT_GENERATION'),('three_d/src/lib.rs','FORMAT_GENERATION'),('blueprint_definition/src/attachment.rs','FORMAT_GENERATION'),('editor/ui/src/layout_document.rs','UI_FORMAT_GENERATION')]:
        text=(root/source).read_text()
        require(re.search(r'\bconst\s+'+name+r'\s*:\s*&str\s*=\s*"'+GENERATION+r'"\s*;',text) is not None, f'generation constant drift: {source}::{name}')
    return errors, len(formats), len(covered)

def negative_checks():
    current=json.loads(REGISTRY.read_text())
    cases=[('missing generation',lambda d:d.pop('format_generation')),
           ('wrong family',lambda d:d.update(schema_id='cell.scene')),
           ('unknown version',lambda d:d['formats'][0].update(schema_version=2)),
           ('wrong version field',lambda d:d['formats'][0].update(version_field='bogus_version')),
           ('fake constant',lambda d:d['formats'][0].update(version_constant='NOT_ACTUAL')),
           ('registered Arena header',lambda d:next(v for v in d['formats'] if v['schema_id']=='cell.render_job_snapshot').update(type='MissingSnapshotEnvelope')),
           ('registered Arena serialization',lambda d:d.update(serialization_boundary_audit=[v for v in d['serialization_boundary_audit'] if v['owner']!='arena/raytrace/src/snapshot.rs']))]
    for label,mutate in cases:
        changed=json.loads(json.dumps(current));mutate(changed)
        with tempfile.TemporaryDirectory() as directory:
            path=Path(directory)/'registry.json';path.write_text(json.dumps(changed))
            errors,_,_=check(registry_path=path)
            if not errors: raise AssertionError(f'registry negative check accepted {label}')
    print('Registry negative checks passed: missing generation, foreign family, unknown version, wrong wire field, fake constant, registered Arena header and serialization.')

def main():
    parser=argparse.ArgumentParser(description=__doc__);parser.add_argument('--check',action='store_true');parser.add_argument('--self-test',action='store_true');args=parser.parse_args()
    errors,count,types=check()
    if errors:
        print('\n'.join(errors));return 1
    if args.self_test: negative_checks()
    print(f'Current Cell baseline verified: {count} format families, {types} envelope/codec header types; explicit generation, current version and automation inventory agree.')
    return 0
if __name__=='__main__':raise SystemExit(main())
