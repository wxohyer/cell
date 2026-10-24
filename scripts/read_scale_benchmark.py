#!/usr/bin/env python3
"""Prepare/validate the opt-in product read-scale experiment; never build or mutate projects.

`plan` creates strictly bounded configs, `native-one` invokes one prepared QA binary,
`aggregate` retains every raw sample and annotates Core/work/maintenance evidence.
Native B remains open after its report; close the actual app normally before the next run.
Web configs are served same-origin and loaded by ?read_scale_command= / ?read_scale_gui=.
"""
import argparse
import json
import math
import os
from pathlib import Path
import subprocess
import time

ROOT = Path('/Volumes/App/codex/cell-read-amplification-2026-10-24')
CONFIG = 'cell.qa.read-scale.config'
REPORT = 'cell.qa.read-scale.report'
PLAN = 'cell.qa.read-scale.plan'
SUMMARY = 'cell.qa.read-scale.summary'


def write_json(path, value):
    path.parent.mkdir(parents=True, exist_ok=True)
    path.write_text(json.dumps(value, ensure_ascii=False, indent=2) + '\n')


def rank(values, probability):
    if not values or any(not math.isfinite(value) for value in values):
        raise ValueError('nearest-rank requires every finite raw observation')
    return sorted(values)[math.ceil(probability * len(values)) - 1]


def plan(args):
    destination = ROOT / args.name
    if destination.exists():
        raise ValueError('plan destination already exists; do not overwrite retained evidence')
    entries = []
    # Per round both paths execute. AB/BA/BA/AB balances order across four rounds.
    for platform in ('native', 'web'):
        for round_number in range(1, 5):
            paths = ('A', 'B') if round_number in (1, 4) else ('B', 'A')
            scales = (32, 256, 1024) if round_number % 2 else (1024, 256, 32)
            for path in paths:
                for nodes in scales:
                    run_id = f'{platform}-r{round_number}-{path}-n{nodes}'
                    folder = destination / platform / run_id
                    config_path = folder / 'config.json'
                    output_path = folder / 'report.json'
                    config = dict(schema_id=CONFIG, schema_version=1, run_id=run_id,
                                  path=path, round=round_number, nodes=nodes,
                                  project_name='Read Scale',
                                  project_path=str(folder / 'ReadScale.cell') if platform == 'native' else None,
                                  output_path=str(output_path), samples=100, warmup=20,
                                  visual_hold_ms=args.visual_hold_ms if path == 'B' else 0)
                    write_json(config_path, config)
                    entries.append(dict(platform=platform, config=str(config_path),
                                        report=str(output_path), run_id=run_id,
                                        screenshot_initial=str(output_path)+'.initial.png' if path == 'B' else None,
                                        screenshot_final=str(output_path)+'.final.png' if path == 'B' else None))
    result = dict(schema_id=PLAN, schema_version=1, entries=entries,
                  path_order='AB/BA/BA/AB over four rounds; each path and N gets 100 samples per round',
                  scale_order='ascending on odd rounds, descending on even rounds',
                  policy='normal 5s/60s autosave, 250ms/32 recovery; 25 samples per capture; cold/save/next warm separate',
                  scope='node/structure payload growth with empty hidden text; no long hidden-text claim',
                  screenshot_policy='capture exact actual native window / Chrome visible page at initial and final status, outside samples')
    write_json(destination / 'plan.json', result)
    print(destination / 'plan.json')


def native_one(args):
    config_path = Path(args.config).resolve()
    config = json.loads(config_path.read_text())
    if config.get('schema_id') != CONFIG:
        raise ValueError('config schema differs')
    output = Path(config['output_path'])
    if output.exists():
        raise ValueError('retained report already exists; do not overwrite')
    binary = Path(args.binary).resolve()
    log_path = output.parent / 'process.log'
    with log_path.open('wb') as log:
        env = dict(os.environ)
        if config['path'] == 'B':
            env['CELL_READ_SCALE_GUI_CONFIG'] = str(config_path)
            argv = [str(binary)]
        else:
            argv = [str(binary), str(config_path)]
        process = subprocess.Popen(argv, stdout=log, stderr=subprocess.STDOUT, env=env)
        deadline = time.monotonic() + args.timeout
        while not output.exists():
            if process.poll() is not None:
                raise RuntimeError(f'process exited {process.returncode}; see {log_path}')
            if time.monotonic() > deadline:
                # Keep the owner alive. A timeout never authorizes dropping an accepted writer.
                raise RuntimeError(f'report timeout; original process {process.pid} remains alive; see {log_path}')
            time.sleep(0.1)
        report = json.loads(output.read_text())
        print(json.dumps(dict(pid=process.pid, report=str(output), complete=report.get('complete'),
                              action='close the real app normally after final screenshot' if config['path']=='B' else 'Command-only host finished'), ensure_ascii=False))
        if config['path'] == 'A':
            process.wait(timeout=15)
        if report.get('complete') is not True:
            raise RuntimeError('run retained an invalid/incomplete report')


def numeric_delta(before, after):
    if isinstance(before, dict) and isinstance(after, dict):
        return {key: numeric_delta(before[key], after[key]) for key in before if key in after}
    if isinstance(before, int) and isinstance(after, int):
        if after < before:
            raise ValueError('work counter regressed within a sample')
        return after - before
    return {'before': before, 'after': after}


def record_matches(record, command, correlations):
    return record.get('command_id') == command or record.get('correlation_id') in correlations


def annotate(report):
    samples = report.get('samples', [])
    if report.get('complete') is not True or len(samples) != 100 or report.get('invalid_samples'):
        raise ValueError('report did not retain exactly 100 valid complete samples')
    batches = report.get('batches', [])
    if len(batches) != 4:
        raise ValueError('expected four short captures')
    command_ids = set()
    for batch in batches:
        if batch.get('dropped') != 0:
            raise ValueError('Core dropped observations')
        observer = batch.get('ui_observer', {})
        if observer.get('observer_dropped') != 0:
            raise ValueError('UI observer dropped observations')
        if report['config']['path'] == 'B' and (observer.get('projection_pending') or observer.get('update_pending')):
            raise ValueError('UI capture has a pending endpoint')
    result = []
    for index, sample in enumerate(samples):
        if sample['index'] != index or not math.isfinite(sample['wall_ms']) or sample['wall_ms'] < 0:
            raise ValueError('sample index or duration differs')
        if not sample['allocation']['accounting_complete'] or not sample.get('root'):
            raise ValueError('allocation/root evidence incomplete')
        before, after = sample['from'], sample['to']
        if before['session'] != after['session'] or after['seq'] != before['seq'] + 1:
            raise ValueError('sample is not exactly one accepted edit')
        if report['config']['path']=='B':
            focus=sample.get('foreground_focus',{})
            if not all(focus.get(key) is True for key in ('at_dispatch','all_observed_pending_updates','at_endpoint_consumption')) or focus.get('observed_pending_updates',0)<1:
                raise ValueError('actual foreground focus evidence missing or lost during sample')
        command = sample['command_id']
        if command in command_ids:
            raise ValueError('CID was reused')
        command_ids.add(command)
        records = batches[index//25]['records']
        correlations = {r['correlation_id'] for r in records if r.get('command_id') == command and r.get('correlation_id') is not None}
        owned = [r for r in records if record_matches(r, command, correlations)]
        starts = [r for r in owned if r['stage'] == 'ui_command_dispatch']
        end_stage = 'ui_update_complete' if report['config']['path']=='B' else 'ui_receipt_consume'
        ends = [r for r in owned if r['stage'] == end_stage]
        if len(starts) != 1 or len(ends) != 1:
            raise ValueError(f'exact dispatch/end markers absent for {command}')
        end_ns = ends[0]['started_ns'] + ends[0]['elapsed_ns']
        start_ns = starts[0]['started_ns']
        if report['config']['path'] == 'B':
            # B's standard field validation precedes Core dispatch; extend back from
            # the exact endpoint using the wall duration frozen by that same hook.
            start_ns = min(start_ns, end_ns - round(sample['wall_ms'] * 1_000_000))
        overlapping = [r for r in records if r['started_ns'] <= end_ns and r['started_ns']+r['elapsed_ns'] >= start_ns]
        maintenance = [r for r in overlapping if r['stage'].startswith(('recovery_', 'save_')) or r['stage'] in ('ui_recovery_flush', 'ui_autosave')]
        full_requests = [r for r in overlapping if r['stage']=='document_materialize_request']
        actual_materialize = [r for r in overlapping if r['stage']=='document_materialize']
        result.append(dict(raw=sample, work_delta=numeric_delta(sample['work_before'], sample['work_after']),
                           core_window=dict(started_ns=start_ns, ended_ns=end_ns, scope='process_overlap_conservative_boundaries'),
                           core_owned_records=owned, core_overlapping_records=overlapping,
                           document_full_requests=len(full_requests), actual_materializations=len(actual_materialize),
                           maintenance_overlap=maintenance, polluted=bool(maintenance), query_counts='not_measured'))
    return result


def aggregate(args):
    manifest = json.loads(Path(args.plan).read_text())
    if manifest.get('schema_id') != PLAN:
        raise ValueError('plan schema differs')
    entries = [entry for entry in manifest['entries'] if args.platform in ('all', entry['platform'])]
    results = []
    signatures = {}
    histories = {}
    missing = []
    for entry in entries:
        path = Path(entry['report'])
        if not path.exists():
            missing.append(str(path)); continue
        report = json.loads(path.read_text())
        if report.get('schema_id') != REPORT or report.get('schema_version') != 1:
            raise ValueError(f'report schema differs: {path}')
        annotated = annotate(report)
        config = report['config']
        condition = (entry['platform'], config['path'], config['round'])
        history_signature = [sample['raw']['history'] for sample in annotated]
        # Full history DTO contains only lengths/flags, no persistent identities.
        parity_key = (entry['platform'], config['round'])
        if parity_key in histories and histories[parity_key] != history_signature:
            raise ValueError(f'A/B/N history differs at the same sample index: {path}')
        histories[parity_key] = history_signature
        visual_complete = config['path']=='A'
        if config['path']=='B':
            proofs = report.get('visible_proofs', [])
            if len(proofs)!=2 or proofs[0]['comparison_signature']!=proofs[1]['comparison_signature']:
                raise ValueError('initial/final actual visible geometry differs')
            sig = proofs[0]['comparison_signature']
            if condition in signatures and signatures[condition]!=sig:
                raise ValueError('cross-N window/pan/viewport/DPR/Inspector set differs')
            signatures[condition]=sig
            visible = [{k:v for k,v in node.items() if k!='source'} for node in proofs[0]['visible_nodes']]
            visible_key = condition + ('actual-visible-semantics',)
            if visible_key in signatures and signatures[visible_key]!=visible:
                raise ValueError('cross-N actual retained visible semantics differs')
            signatures[visible_key]=visible
            visual_complete = all(Path(entry[key]).is_file() for key in ('screenshot_initial','screenshot_final'))
        values = [item['raw']['wall_ms'] for item in annotated]
        results.append(dict(run_id=config['run_id'], platform=entry['platform'], path=config['path'], round=config['round'], nodes=config['nodes'],
                            n=len(values), method='nearest_rank', p50_ms=rank(values,.5), p95_ms=rank(values,.95), maximum_ms=max(values),
                            polluted_samples=sum(item['polluted'] for item in annotated), visual_evidence_present=visual_complete,
                            fixture=report['fixture'], samples=annotated, raw_report=str(path)))
    summary = dict(schema_id=SUMMARY, schema_version=1, plan=str(Path(args.plan).resolve()),
                   complete=not missing and len(results)==len(entries) and all(r['visual_evidence_present'] for r in results),
                   measurement_complete=not missing and len(results)==len(entries), missing=missing, runs=results,
                   query_counts='not_measured', scope=manifest['scope'],
                   visual_limit='Screenshot file presence requires independent visual review; structural and file checks do not certify pixels',
                   attribution='B includes standard field validation/lowering, normal Inspector/selection/preview and diagnostics. Do not subtract B-A as a pure query cost.')
    output = Path(args.output) if args.output else Path(args.plan).parent / f'summary-{args.platform}.json'
    if not output.resolve().is_relative_to(ROOT):
        raise ValueError('summary output must remain in task artifact root')
    write_json(output, summary)
    print(output)
    if not summary['complete']:
        raise SystemExit(2)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    commands = parser.add_subparsers(dest='command',required=True)
    p = commands.add_parser('plan'); p.add_argument('--name',required=True); p.add_argument('--visual-hold-ms',type=int,default=15000); p.set_defaults(function=plan)
    p = commands.add_parser('native-one'); p.add_argument('--config',required=True); p.add_argument('--binary',required=True); p.add_argument('--timeout',type=int,default=600); p.set_defaults(function=native_one)
    p = commands.add_parser('aggregate'); p.add_argument('--plan',required=True); p.add_argument('--platform',choices=['native','web','all'],default='all'); p.add_argument('--output'); p.set_defaults(function=aggregate)
    args=parser.parse_args()
    if args.command=='plan' and (not args.name or any(c not in 'abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789-_' for c in args.name)):
        parser.error('plan name must be a simple task directory label')
    args.function(args)

if __name__=='__main__':
    main()
