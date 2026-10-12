#!/usr/bin/env python3
"""Read-only terminal evidence validation. Never launch/retry a renderer or edit artifacts.

Default: require all planned jobs terminal, then publish one fresh postvalidation.json.
--inspect-completed [--jobs ID,...]: inspect existing terminal artifacts, stdout only;
this never grants completion of the matrix and never publishes a result file.
Uses the same NumPy/Pillow runtime as metrics.py, without running that analyzer.
"""
import argparse
import copy
import hashlib
import json
import math
import statistics
import sys
from pathlib import Path
import numpy as np
from PIL import Image

Q = Path(__file__).resolve().parent
MATRIX = Q / 'matrix'
ORIGINAL = Q.parents[2] / 'v04'
COMMON_PLAN = Q.parent / 'common-reference-plan.json'
PAYLOADS = {'image.png', 'beauty-rgba.npy', 'albedo-rgb.npy', 'normal-rgb.npy', 'samples.npy'}
NUMERIC = PAYLOADS - {'image.png'}

class InvalidEvidence(Exception):
    pass

def require(ok, rule):
    if not ok:
        raise InvalidEvidence(rule)

def equal(actual, expected, rule):
    require(actual == expected, rule)

def read(path):
    return json.loads(path.read_text())

def sha(path):
    h = hashlib.sha256()
    with path.open('rb') as f:
        for chunk in iter(lambda: f.read(1024 * 1024), b''):
            h.update(chunk)
    return h.hexdigest()

def expected_job(original, budgets):
    job = copy.deepcopy(original)
    if job['phase'] == 'same_time':
        job['time_budget_seconds'] = budgets[job['fixture']]['seconds']
    return job

def expected_command(job, binary):
    folder = MATRIX / 'jobs' / job['id']
    command = [str(binary), *job['source_args'], '--out', str(folder/'image.png'),
               '--capture-npy', str(folder/'raw'), '--write-recipe', str(folder/'recipe.json'),
               '--performance-report', str(folder/'performance.json')]
    if job['phase'] == 'same_time':
        command += ['--comparison-seconds', str(job['time_budget_seconds'])]
    return command

def normalized_parameters(parameters):
    result = copy.deepcopy(parameters)
    result['trace'].pop('seed')
    result['output'].pop('samples_per_pixel')
    return result

def roi_from_reference(path):
    # Exact predeclared display-code edge rule; no metrics/renderer invocation.
    with Image.open(path) as image:
        require(image.size == (256,256), 'reference PNG dimensions')
        rgba = np.asarray(image.convert('RGBA'), dtype=np.float64) / 255.
    scalar = np.stack([np.einsum('ijk,k->ij',rgba[:,:,:3],[.2126,.7152,.0722]),rgba[:,:,3]],axis=2)
    h = np.max(np.abs(np.diff(scalar,axis=1)),axis=2)
    v = np.max(np.abs(np.diff(scalar,axis=0)),axis=2)
    mask = np.zeros((256,256),dtype=bool)
    mask[:,:-1] |= h > .10; mask[:,1:] |= h > .10
    mask[:-1] |= v > .10; mask[1:] |= v > .10
    for _ in range(2):
        pad = np.pad(mask,1)
        mask = np.logical_or.reduce([pad[y:y+256,x:x+256] for y in range(3) for x in range(3)])
    return mask

def validate_job(job, plan, qualified, abi_anchor):
    folder = MATRIX / 'jobs' / job['id']
    record = read(folder/'result.json')
    equal(record['status'], 'passed', 'terminal status is not passed')
    equal(record['exit_code'], 0, 'nonzero renderer exit')
    equal(record['job'], job, 'result.job differs from plan plus frozen timed budget')
    equal(read(folder/'started.json')['job'], job, 'started.job differs from planned request')
    command = expected_command(job, plan['binary'])
    equal(read(folder/'command.json'), command, 'command.json differs from exact plan request/output paths')
    report = read(folder/'performance.json')
    equal(report['argv'], command[1:], 'report.argv differs from command arguments (report intentionally excludes executable)')
    equal(report['schema_id'], 'cell.raytrace_headless_performance', 'report schema')
    equal(report['schema_version'], 1, 'report schema version')
    require(report['complete'], 'report artifact not marked complete')
    equal(report['buffer_layout']['requested'], job['abi'], 'requested ABI differs from plan')
    equal(report['buffer_layout']['resolved'], job['abi'], 'actual ABI differs from plan')
    equal(report['buffer_layout']['storage_buffer_count'], 4 if job['abi']=='compact4' else 8, 'actual ABI storage count')
    equal(report['adapter'], qualified['adapter'], 'adapter differs from qualification')
    equal(record['adapter'], report['adapter'], 'result.adapter differs from report')
    equal(record['identity'], report['identity'], 'result.identity differs from report')
    equal(record['actual_output'], report['actual_output'], 'result.actual_output differs from report')
    equal(record['wall_seconds'], report['wall_seconds'], 'result timing differs from report')
    equal(record['cpu_peak'], report['managed_cpu_budget'], 'result CPU managed peak differs from report')
    equal(record['gpu_peak'], report['managed_gpu_budget'], 'result GPU ledger peak differs from report')
    require(report['source_stages']['complete'] and report['source_stages']['inconsistent_events']==0
            and report['source_stages']['open_scopes']==0, 'source stages incomplete/inconsistent')
    require(report['host_batches']['valid'], 'host batch collector invalid')
    identity = report['identity']
    equal(identity['executable_path'], plan['binary'], 'executable path differs from sealed binary')
    anchor_identity = abi_anchor['identity']
    for key in ['prepared_input_profile','base_prepared_input_sha256','resolve_shader_sha256']:
        equal(identity[key], qualified['identity'][key], 'qualified identity mismatch: '+key)
    equal(identity['renderer_profile'], qualified['identity']['renderer_profile'], 'renderer algorithm/ABI profile differs from same-ABI qualification')
    equal(identity['trace_shader_sha256'], qualified['identity']['trace_shader_sha256'], 'shader differs from same-ABI qualification')
    equal(identity['trace_shader_sha256'], anchor_identity['trace_shader_sha256'], 'shader differs from same-ABI frozen performance anchor')
    equal(identity['input_recipe_path'], None, 'source matrix unexpectedly used external recipe')

    recipe_path = folder/'recipe.json'
    recipe = read(recipe_path)
    qualifier_recipe = read(Path(qualified['recipe']))
    for key in ['format_generation','schema_id','schema_version','model','environment','camera_selection','base_prepared_input_sha256']:
        equal(recipe[key], qualifier_recipe[key], 'source/scene/camera receipt mismatch: '+key)
    parameters = recipe['parameters']
    equal(normalized_parameters(parameters), normalized_parameters(qualified['parameters']), 'frozen parameters changed beyond declared seed/SPP')
    equal(parameters['trace']['seed'], job['seed'], 'frozen seed mismatch')
    equal(parameters['output']['samples_per_pixel'], job['spp'], 'frozen target SPP mismatch')
    equal(parameters['output']['size'], [256,256], 'frozen output size')
    equal(parameters, report['frozen_parameters'], 'report/recipe parameters differ')
    expected_renderer = {'profile':identity['renderer_profile'], 'prepared_input_profile':identity['prepared_input_profile'],
                         'trace_shader_sha256':identity['trace_shader_sha256'], 'resolve_shader_sha256':identity['resolve_shader_sha256']}
    equal(recipe['renderer'], expected_renderer, 'recipe/report shader identity differs')
    recipe_digest = sha(recipe_path)
    equal(recipe_digest, identity['frozen_recipe_sha256'], 'recipe bytes not sealed by report')
    equal(recipe['base_prepared_input_sha256'], identity['base_prepared_input_sha256'], 'prepared input digest differs')
    for source in [recipe['model'], recipe['environment']]:
        if source.get('kind') in ['glb','file']:
            path = Path(source['locator'])
            equal(path.stat().st_size, source['source_bytes'], 'source receipt byte count changed')
            equal(sha(path), source['source_sha256'], 'source receipt content changed')

    metadata_path = folder/'raw/metadata.json'
    metadata = read(metadata_path)
    equal(metadata['schema_id'], 'cell.render_numeric_capture', 'capture schema')
    equal(metadata['schema_version'], 2, 'capture version')
    require(metadata['complete'], 'capture manifest not complete')
    equal(metadata['recipe_file'], 'render-job-snapshot.json', 'unexpected capture recipe path')
    equal(metadata['capture']['kind'], 'raw', 'filtered capture entered raw matrix')
    equal(metadata['capture']['requested_denoise_profile'], 'off', 'capture denoise changed')
    equal(metadata['requested_target_spp'], job['spp'], 'capture requested target differs')
    equal(metadata['requested_display'], {'applied_to_npy':False, 'exposure_ev':parameters['output']['exposure_ev'],
         'profile':parameters['output']['display_profile']}, 'capture display identity differs')
    equal((folder/'raw/render-job-snapshot.json').read_bytes(), recipe_path.read_bytes(), 'capture snapshot differs from requested frozen snapshot')
    files = metadata['files']
    equal(len(files), 5, 'capture file manifest count')
    equal({f['path'] for f in files}, NUMERIC|{'render-job-snapshot.json'}, 'capture file manifest identity')
    shapes = {'beauty-rgba.npy':[256,256,4], 'samples.npy':[256,256,1],
              'albedo-rgb.npy':[256,256,3], 'normal-rgb.npy':[256,256,3]}
    payloads = {}
    for entry in files:
        name = entry['path']
        require(Path(name).name == name, 'unsafe capture filename')
        path = folder/'raw'/name
        equal(path.stat().st_size, entry['bytes'], 'capture payload size: '+name)
        digest = sha(path)
        equal(digest, entry['sha256'], 'capture payload hash: '+name)
        if name in NUMERIC:
            expected_dtype = '<u4' if name=='samples.npy' else '<f4'
            equal(entry['shape'], shapes[name], 'capture shape metadata: '+name)
            equal(entry['dtype'], expected_dtype, 'capture dtype metadata: '+name)
            data = np.load(path, mmap_mode='r', allow_pickle=False)
            equal(list(data.shape), shapes[name], 'actual NPY shape: '+name)
            require(data.dtype == np.dtype(expected_dtype), 'actual NPY dtype: '+name)
            require(np.isfinite(data).all(), 'nonfinite actual numeric payload: '+name)
            if name == 'samples.npy':
                count = int(data.flat[0]); require(count>0 and bool(np.all(data==count)), 'zero/nonuniform actual counts')
                equal(int(data.sum(dtype=np.uint64)), report['host_batches']['sample_pixels'], 'sample_pixels != sum(actual count)')
            payloads[name] = digest
    payloads['image.png'] = sha(folder/'image.png')
    equal(set(record['payload_sha256']), PAYLOADS, 'result payload set')
    equal(payloads, record['payload_sha256'], 'result payload hashes differ from actual files')
    with Image.open(folder/'image.png') as png:
        equal(png.size, (256,256), 'actual PNG dimensions')
    actual = report['actual_output']
    equal((actual['width'],actual['height']), (256,256), 'report dimensions')
    equal(actual['target_spp'], job['spp'], 'report frozen target mismatch')
    equal((actual['min_spp'],actual['max_spp'],actual['mean_spp']), (count,count,float(count)), 'report actual SPP differs from samples.npy')
    equal(metadata['actual_spp'], {'min':count,'max':count,'mean':float(count)}, 'capture actual SPP differs from samples.npy')
    equal(metadata['image']['width'], 256, 'capture width'); equal(metadata['image']['height'],256,'capture height')
    equal(actual['invalid_samples'],0,'report invalid samples'); equal(metadata['image']['invalid_samples'],0,'capture invalid samples')
    equal(metadata['image']['debug_mode'],0,'capture diagnostic mode'); equal(metadata['image']['background_mode'],4,'capture transparent background')
    equal(actual['png'],str(folder/'image.png'),'report PNG destination')
    if job['phase']=='same_time':
        comp=report['comparison'];require(comp is not None,'timed comparison report absent')
        equal(comp['requested_sampling_seconds'],job['time_budget_seconds'],'requested frozen time budget differs')
        equal(comp['target_complete'],actual['target_complete'],'comparison target_complete inconsistent')
        require(comp['frozen_target_unchanged'],'comparison changed target')
        if actual['target_complete']:
            equal(count,job['spp'],'target-first wrong actual SPP')
            equal(comp['stopped_snapshot_serial'],None,'target-first should not emit stop serial')
        else:
            require(count<job['spp'] and isinstance(comp['stopped_snapshot_serial'],int) and comp['stopped_snapshot_serial']>0,'paused comparison is not a drained partial-target whole sweep')
            require(comp['sampling_and_drain_seconds']>=comp['stop_at_sweep_seconds']>=job['time_budget_seconds'],'comparison clock/order mismatch')
            equal(report['wall_seconds']['sampling_to_target_and_final_readback'],None,'paused capture falsely reports target time')
    else:
        require(actual['target_complete'] and count==job['spp'],'normal matrix job is not full target')
        equal(report['comparison'],None,'normal job contains timed mode')
    if job['phase']=='performance' and job['conversion_applicable']:
        node=next(x for x in report['source_stages']['phases'] if x['phase']=='node_child')
        equal(node['ran'],job['mode']=='cold','paired cache actual conversion state')
        equal(node['successful'],1 if job['mode']=='cold' else 0,'paired cache conversion success count')
        if job['mode']=='warm':equal(node['completed_wall_seconds'],None,'warm conversion invented duration')
    # Identity comparison excludes output paths/timestamps; exact recipe digest captures all frozen inputs.
    return {'job_id':job['id'],'passed':True,'actual_spp':count,'target_complete':actual['target_complete'],
            'payload_sha256':payloads,'recipe_sha256':recipe_digest,'metadata_sha256':sha(metadata_path),
            'performance_sha256':sha(folder/'performance.json'),'command_sha256':sha(folder/'command.json'),
            'result_sha256':sha(folder/'result.json'),'identity':identity}

def cross_validate(plan,budgets,rows):
    pairs=[];abis=[];rois=[]
    for fixture in plan['qualified_fixtures']:
        medians={}
        for abi in plan['abis']:
            anchor=rows[f'perf-{fixture}-{abi}-cold-01']
            for repeat in range(1,6):
                left=rows[f'perf-{fixture}-{abi}-cold-{repeat:02}'];right=rows[f'perf-{fixture}-{abi}-warm-{repeat:02}']
                equal(left['identity'],right['identity'],'cold/warm full identity differs: '+left['job_id'])
                equal(left['recipe_sha256'],right['recipe_sha256'],'cold/warm recipe differs: '+left['job_id'])
                equal(left['payload_sha256'],right['payload_sha256'],'cold/warm payload differs: '+left['job_id'])
                equal(left['identity'],anchor['identity'],'repeated pair identity differs from fixed anchor')
                equal(left['payload_sha256'],anchor['payload_sha256'],'repeated pair payload differs from fixed anchor')
                pairs.append({'fixture':fixture,'abi':abi,'repeat':repeat,'identity_and_five_payloads_exact':True})
            values=[read(MATRIX/'jobs'/f'perf-{fixture}-{abi}-warm-{i:02}'/'performance.json')['wall_seconds']['sampling_to_target_and_final_readback'] for i in range(1,6)]
            medians[abi]=statistics.median(values)
        # Candidate perf medians are descriptive only. The old frozen windows are
        # checked byte-for-byte in main, never enlarged from these current timings.
        for abi in plan['abis']:
            equal(rows[f'perf-{fixture}-{abi}-cold-01']['payload_sha256'],
                  rows[f'quality-{fixture}-{abi}-16-81']['payload_sha256'],
                  'same16SPP seed81 performance/quality payload differs: '+fixture+'/'+abi)
        for spp in plan['spps']:
            for seed in plan['seeds']:
                a=rows[f'quality-{fixture}-compact4-{spp}-{seed}'];b=rows[f'quality-{fixture}-extended8-{spp}-{seed}']
                equal(a['payload_sha256'],b['payload_sha256'],'quality ABI payload mismatch: '+a['job_id'])
                abis.append({'fixture':fixture,'seed':seed,'spp':spp,'all_five_exact':True})
        a=rows[f'reference-{fixture}-compact4-1024-999'];b=rows[f'reference-{fixture}-extended8-1024-999']
        equal(a['payload_sha256'],b['payload_sha256'],'self-reference ABI payload mismatch: '+fixture)
        c4=roi_from_reference(MATRIX/'jobs'/a['job_id']/'image.png');e8=roi_from_reference(MATRIX/'jobs'/b['job_id']/'image.png')
        require(np.array_equal(c4,e8),'reference-defined ROI differs between ABIs: '+fixture)
        rois.append({'fixture':fixture,'reference_abi_all_five_exact':True,'mask_pixels':int(c4.sum()),
                     'mask_sha256':hashlib.sha256(c4.astype(np.uint8).tobytes()).hexdigest(),
                     'both_abi_masks_exact':True,'definition':'PNG display-code luma/alpha neighbour diff>.10;8-neighbour dilation twice'})
    return pairs,abis,rois

def main():
    ap=argparse.ArgumentParser(description=__doc__)
    ap.add_argument('--inspect-completed',action='store_true')
    ap.add_argument('--jobs',help='comma-separated completed IDs for read-only debugging, only with --inspect-completed')
    args=ap.parse_args()
    require(not args.jobs or args.inspect_completed,'--jobs requires inspection mode')
    plan=read(MATRIX/'plan.json');budgets=read(MATRIX/'time-budgets.json');inventory=read(Q/'qualification/inventory.json')
    equal(sha(Path(plan['binary'])),plan['binary_sha256'],'sealed renderer binary changed')
    equal(sha(Q/'matrix.py'),plan['script_sha256'],'running matrix script changed')
    equal(plan['seeds'],list(range(81,89)),'planned seed set changed');equal(plan['spps'],[16,64,256],'planned SPP set changed')
    equal(plan['abis'],['compact4','extended8'],'planned ABI set changed')
    equal(len(plan['jobs']),344,'planned matrix size changed')
    equal(set(budgets),set(plan['qualified_fixtures']),'time budget fixture set changed')
    equal((MATRIX/'time-budgets.json').read_bytes(), (ORIGINAL/'matrix/time-budgets.json').read_bytes(),
          'candidate windows differ from immutable V04 bytes')
    common_plan=read(COMMON_PLAN)
    equal(sha(Path(__file__)),common_plan['candidate_validator_sha256'],'candidate validator changed after predeclaration')
    equal(sha(Q.parent/'common-metrics.py'),common_plan['common_metrics_sha256'],'common metric source changed after predeclaration')
    original_plan=read(ORIGINAL/'matrix/plan.json')
    original_jobs={j['id']:j for j in original_plan['jobs']}
    equal(len(original_jobs),344,'original sealed plan size changed')
    for candidate_job in plan['jobs']:
        old=copy.deepcopy(original_jobs[candidate_job['id']]);new=copy.deepcopy(candidate_job)
        old.pop('cache',None);new.pop('cache',None)
        equal(new,old,'candidate planned source/seed/SPP/window request differs from original: '+candidate_job['id'])
    equal(sha(ORIGINAL/'qualification/inventory.json'),inventory['previous_inventory_sha256'],
          'original qualification archive changed')
    equal(inventory['binary_sha256'],plan['binary_sha256'],'qualification binary seal mismatch')
    supported=[x for x in inventory['records'] if x['status']=='supported']
    equal(len(supported),8,'expected four fixtures qualified in both ABIs')
    qualified={(x['fixture'],x['abi']):copy.deepcopy(x) for x in supported}
    equal(len(qualified),8,'duplicate qualification fixture/ABI')
    equal(list(dict.fromkeys(x['fixture'] for x in supported)),plan['qualified_fixtures'],'qualification fixture membership/order changed')
    equal(set(qualified),{(f,a) for f in plan['qualified_fixtures'] for a in plan['abis']},'qualification ABI coverage')
    equal(plan['unqualified_required_records'],[x for x in inventory['records'] if x['status']!='supported'],'unsupported original records changed or became green')
    require(not plan['overall_original_plan_complete'],'original complete scope falsely granted')
    equal(len(plan['unqualified_required_records']),3,'original unsupported count changed')
    old_qualified={x['fixture']:x for x in read(ORIGINAL/'qualification/inventory.json')['records'] if x['status']=='supported'}
    comparison=read(Q/'qualification/input-comparison.json')
    comparison_rows={(x['fixture'],x['abi']):x for x in comparison['rows']}
    equal(set(comparison_rows),set(qualified),'input comparison coverage')
    require(comparison['all_original_inputs_exact'] is True,'input comparison did not grant exact prepared input')
    for key,item in qualified.items():
        folder=Q/'qualification'/('-'.join(key))
        equal(read(folder/'result.json'),item,'qualification record/inventory mismatch')
        report=read(folder/'performance.json');recipe=read(folder/'recipe.json')
        command=read(folder/'command.json')
        equal(command[0],plan['binary'],'qualification executable changed')
        equal(report['argv'],command[1:],'qualification report/command mismatch')
        equal(command[1:1+len(item['source_args'])],item['source_args'],'qualification source argv mismatch')
        require(report['complete'] and report['actual_output']['target_complete'],'qualification incomplete')
        equal(report['buffer_layout']['resolved'],key[1],'qualification actual ABI')
        equal(report['buffer_layout']['requested'],key[1],'qualification requested ABI')
        equal(report['actual_output']['invalid_samples'],0,'qualification invalid samples')
        equal(report['identity']['executable_path'],plan['binary'],'qualification actual binary')
        equal(sha(folder/'recipe.json'),report['identity']['frozen_recipe_sha256'],'qualification recipe seal')
        equal(recipe['parameters'],report['frozen_parameters'],'qualification recipe/report parameters')
        item.update(identity=report['identity'],parameters=report['frozen_parameters'],adapter=report['adapter'],recipe=str(folder/'recipe.json'))
        old=old_qualified[key[0]];old_recipe=read(Path(old['recipe']))
        equal(item['identity']['base_prepared_input_sha256'],old['identity']['base_prepared_input_sha256'],'candidate prepared input changed from V04')
        equal(item['identity']['prepared_input_profile'],old['identity']['prepared_input_profile'],'candidate prepared input profile changed')
        equal(item['parameters'],old['parameters'],'qualification original camera/lighting/size/seed/SPP/display/bounces changed')
        for field in ['model','environment','camera_selection','base_prepared_input_sha256','format_generation','schema_id','schema_version']:
            a=copy.deepcopy(recipe[field]);b=copy.deepcopy(old_recipe[field])
            if field=='model':
                # The Node converter source SHA changed in V05a; its exact output,
                # source bytes/import snapshot/preparation profile must remain equal.
                a.pop('tool_sha256',None);b.pop('tool_sha256',None)
            equal(a,b,'original prepared/source receipt differs beyond explicit converter identity: '+field)
        proof=comparison_rows[key]
        equal(proof['base_prepared_input_sha256'],item['identity']['base_prepared_input_sha256'],'input comparison digest does not match actual qualification')
        require(proof['same_original_actual_prepared_input'] and proof['prepared_input_profile_unchanged'],'input comparison flags not exact')
    original_unavailable={x['fixture']:x for x in original_plan['unqualified_required_records']}
    for unavailable in plan['unqualified_required_records']:
        folder=Q/'qualification'/f"{unavailable['fixture']}-{unavailable['abi']}"
        equal(read(folder/'result.json'),unavailable,'unavailable qualification record/inventory mismatch')
        require(unavailable['status']!='supported' and unavailable['exit_code']!=0,'unavailable qualification incorrectly granted success')
        tail=(folder/'stdout.log').read_text()
        require('unsupported GLB extensions:' in tail,'original unavailable case lacks actual unsupported diagnostic')
        equal(unavailable['source_args'],original_unavailable[unavailable['fixture']]['source_args']+['--buffer-abi',unavailable['abi']],
              'original unavailable source request changed')
        require(not (folder/'performance.json').exists(),'failed qualification published a success performance report')
    ids=[j['id'] for j in plan['jobs']];equal(len(set(ids)),len(ids),'duplicate planned job ID')
    for fixture in plan['qualified_fixtures']:
        for abi in plan['abis']:
            jobs=[j for j in plan['jobs'] if j['fixture']==fixture and j['abi']==abi]
            equal(sum(j['phase']=='performance' for j in jobs),10,'performance group size')
            equal({(j['mode'],j['repeat']) for j in jobs if j['phase']=='performance'}, {(m,i) for m in ['cold','warm'] for i in range(1,6)},'paired repeat set')
            for repeat in range(1,6):
                pair=[j for j in jobs if j['phase']=='performance' and j['repeat']==repeat]
                expected_cache=str(MATRIX/'caches'/f'{fixture}-{abi}-{repeat:02}')
                require(all(j['cache']==expected_cache for j in pair),'cold/warm cache pair path changed')
                require(all(j['conversion_applicable']==('--glb' in j['source_args']) for j in pair),'cache applicability changed')
            equal({(j['spp'],j['seed']) for j in jobs if j['phase']=='quality'}, {(s,t) for s in [16,64,256] for t in range(81,89)},'quality group set')
            equal([(j['spp'],j['seed']) for j in jobs if j['phase']=='self_variance_reference'],[(1024,999)],'self-reference set')
            equal({(j['spp'],j['seed']) for j in jobs if j['phase']=='same_time'}, {(256,t) for t in range(81,89)},'timed group set')
    nonperformance_started=[read(MATRIX/'jobs'/j['id']/'started.json')['started_unix'] for j in plan['jobs']
                            if j['phase']!='performance' and (MATRIX/'jobs'/j['id']/'started.json').exists()]
    if nonperformance_started:
        require((MATRIX/'time-budgets.json').stat().st_mtime<=min(nonperformance_started),
                'time budgets modified after quality/reference/timed phase began')
    selected=set(args.jobs.split(',')) if args.jobs else None
    if selected:require(selected<=set(ids),'inspection contains unknown job ID')
    missing=[]
    for planned in plan['jobs']:
        terminal=MATRIX/'jobs'/planned['id']/'result.json'
        if not terminal.exists():
            missing.append(planned['id']);continue
        try:
            terminal_status=read(terminal).get('status')
        except (ValueError,OSError):
            # The running writer may have opened its new file but not closed it.
            missing.append(planned['id']);continue
        if terminal_status not in ['passed','failed','watchdog_timeout']:
            missing.append(planned['id'])
    if missing and not args.inspect_completed:
        print(json.dumps({'status':'pending','missing_terminal_count':len(missing),'first_missing':missing[:8],
                          'pass_granted':False,'result_file_written':False}));return 2
    rows={};errors=[]
    for original in plan['jobs']:
        if selected and original['id'] not in selected:continue
        path=MATRIX/'jobs'/original['id']/'result.json'
        if not path.exists():continue
        job=expected_job(original,budgets)
        try:
            anchor=read(MATRIX/'jobs'/f"perf-{job['fixture']}-{job['abi']}-cold-01"/'performance.json')
            rows[job['id']]=validate_job(job,plan,qualified[(job['fixture'],job['abi'])],anchor)
        except (InvalidEvidence,KeyError,ValueError,OSError,StopIteration) as error:
            errors.append({'job_id':job['id'],'rule':str(error),'type':type(error).__name__})
    if args.inspect_completed:
        print(json.dumps({'status':'inspection_only','checked':len(rows),'errors':errors,'remaining_terminal':len(missing),
                          'overall_pass_granted':False,'result_file_written':False},indent=2));return 1 if errors else 0
    pairs=[];abis=[];rois=[]
    if not errors:
        try:pairs,abis,rois=cross_validate(plan,budgets,rows)
        except (InvalidEvidence,KeyError,ValueError,OSError) as error:errors.append({'job_id':None,'rule':str(error),'type':type(error).__name__})
    result={'schema':'cell.rt0-v05p-candidate-matrix-postvalidation.v1','passed':not errors,'all_supported_jobs_terminal':not missing,
            'overall_original_scope_complete':False,'checked_jobs':len(rows),'planned_jobs':len(plan['jobs']),
            'plan_sha256':sha(MATRIX/'plan.json'),'time_budgets_sha256':sha(MATRIX/'time-budgets.json'),
            'qualification_sha256':sha(Q/'qualification/inventory.json'),'validator_sha256':sha(Path(__file__)),
            'original_metric_definitions_sha256':sha(ORIGINAL/'metric-definitions.json'),
            'common_metrics_source_sha256':sha(Q.parent/'common-metrics.py'),'common_reference_plan_sha256':sha(COMMON_PLAN),'original_validator_sha256':sha(ORIGINAL/'postvalidate.py'),
            'original_time_budgets_sha256':sha(ORIGINAL/'matrix/time-budgets.json'),
            'qualified_input_comparison_sha256':sha(Q/'qualification/input-comparison.json'),
            'time_windows_byte_exact_to_V04':True,'candidate_warm_medians_used_to_change_windows':False,
            'unsupported_original_records':plan['unqualified_required_records'],'errors':errors,'jobs':list(rows.values()),
            'all_cold_warm_pairs':pairs,'quality_abi_pairs':abis,'self_reference_and_ROI':rois,
            'scope':'Candidate artifact identity/ABI/request/raw/count/cache-pair validation with original V04 immutable windows and qualified prepared input equality. No rerender or threshold changes. Independent full-source bias reference remains missing;1024 seed999 self variance only;driver cache/VRAM/GUI latency not granted.'}
    destination=MATRIX/'postvalidation.json'
    with destination.open('x') as out:json.dump(result,out,indent=2,allow_nan=False);out.write('\n')
    print(json.dumps({'passed':result['passed'],'checked':len(rows),'errors':errors,'result':str(destination)}))
    return 0 if result['passed'] else 1

if __name__=='__main__':
    try:sys.exit(main())
    except (InvalidEvidence,KeyError,ValueError,OSError) as error:
        print(json.dumps({'status':'invalid_evidence','rule':str(error),'result_file_written':False}),file=sys.stderr);sys.exit(1)
