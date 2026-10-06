#!/usr/bin/env python3
"""RT4a bounded fixture, serial runner and schema-light report analysis. Stdlib only."""
import argparse
import ast
import hashlib
import json
import math
import os
import re
import shlex
import shutil
import signal
import statistics
import struct
import subprocess
import sys
import time
from pathlib import Path

ROOT = Path('/Volumes/App/codex/Cell-raytrace-qa/rt4a')
ROVER = Path('/Volumes/App/Github/3d-demo-data/models/nasa-m2020/Perseverance.glb')
HDR = Path('/Volumes/App/Github/3d-demo-data/hdri/aristea_wreck_puresky_1k.hdr')
FIXTURE = ROOT / 'fixtures/shared-icosphere-100.glb'
PAYLOADS = ('beauty-rgba.npy', 'albedo-rgb.npy', 'normal-rgb.npy', 'samples.npy')
COMMON = ['--size', '256', '--spp', '16', '--seed', '81', '--sampling', 'counter-hash-v1',
          '--denoise', 'false', '--denoise-prefilter', 'false', '--bounces', '6',
          '--tile', '262144', '--stage', 'none', '--background', 'transparent',
          '--display-profile', 'narkowicz-fit-srgb-v1', '--exposure', '0',
          '--normal-filter', 'renormalize-v1', '--mask-filter', 'mip-threshold-v1']


def require(test, message):
    if not test:
        raise RuntimeError(message)


def sha(path):
    result = hashlib.sha256()
    with Path(path).open('rb') as stream:
        for part in iter(lambda: stream.read(1024 * 1024), b''):
            result.update(part)
    return result.hexdigest()


def destination(path):
    path = Path(path).resolve()
    require(path.is_relative_to(ROOT.resolve()), f'Output escapes RT4a root: {path}')
    return path


def write_new(path, payload):
    path = destination(path)
    path.parent.mkdir(parents=True, exist_ok=True)
    with path.open('xb') as stream:
        stream.write(payload)
        stream.flush()
        os.fsync(stream.fileno())


def save(path, value):
    write_new(path, (json.dumps(value, indent=2, allow_nan=False) + '\n').encode())


def read(path):
    def invalid(value):
        raise ValueError(f'Nonfinite JSON: {value}')
    return json.loads(Path(path).read_text(), parse_constant=invalid)


def repo_info(path):
    path = Path(path).resolve(strict=True)
    require((path / 'arena/raytrace/src/bin/headless.rs').is_file(), 'Explicit --repo is not Cell')
    def git(*args):
        return subprocess.check_output(['git', '-c', 'core.fsmonitor=false', *args], cwd=path)
    return {'path': str(path), 'head': git('rev-parse', 'HEAD').decode().strip(),
            'status': git('status', '--short').decode(),
            'tracked_diff_sha256': hashlib.sha256(git('diff', 'HEAD', '--binary')).hexdigest()}


def unit(v):
    scale = math.sqrt(sum(x*x for x in v))
    return [x/scale for x in v]


def cross(a, b):
    return [a[1]*b[2]-a[2]*b[1], a[2]*b[0]-a[0]*b[2], a[0]*b[1]-a[1]*b[0]]


def fixture_bytes():
    golden = (1 + math.sqrt(5)) / 2
    positions = [unit(v) for v in [(-1,golden,0),(1,golden,0),(-1,-golden,0),(1,-golden,0),
        (0,-1,golden),(0,1,golden),(0,-1,-golden),(0,1,-golden),
        (golden,0,-1),(golden,0,1),(-golden,0,-1),(-golden,0,1)]]
    faces = [(0,11,5),(0,5,1),(0,1,7),(0,7,10),(0,10,11),(1,5,9),(5,11,4),
        (11,10,2),(10,7,6),(7,1,8),(3,9,4),(3,4,2),(3,2,6),(3,6,8),(3,8,9),
        (4,9,5),(2,4,11),(6,2,10),(8,6,7),(9,8,1)]
    for _ in range(3):
        cache = {}
        def midpoint(a,b):
            key = tuple(sorted((a,b)))
            if key not in cache:
                cache[key] = len(positions)
                positions.append(unit([(positions[a][k]+positions[b][k])*0.5 for k in range(3)]))
            return cache[key]
        refined = []
        for a,b,c in faces:
            ab,bc,ca = midpoint(a,b), midpoint(b,c), midpoint(c,a)
            refined.extend([(a,ab,ca),(b,bc,ab),(c,ca,bc),(ab,bc,ca)])
        faces = refined
    require(len(faces) == 1280 and len(positions) == 642, 'Unexpected icosphere topology')
    # Explicitly retain outward triangle orientation, sharing every index/normal.
    for a,b,c in faces:
        n = cross([positions[b][k]-positions[a][k] for k in range(3)],
                  [positions[c][k]-positions[a][k] for k in range(3)])
        require(sum(n[k]*positions[a][k] for k in range(3)) > 0, 'Inward fixture face')
    binary = bytearray(); views=[]; accessors=[]
    def accessor(values, code, components, kind):
        binary.extend(b'\0' * (-len(binary) % 4))
        start = len(binary)
        for value in values:
            binary.extend(struct.pack('<'+code*components, *value))
        view = len(views); views.append({'buffer':0,'byteOffset':start,'byteLength':len(binary)-start})
        result = {'bufferView':view,'componentType':5126 if code=='f' else 5123,
                  'count':len(values),'type':kind}
        if kind == 'VEC3':
            result['min'] = [min(x[k] for x in values) for k in range(3)]
            result['max'] = [max(x[k] for x in values) for k in range(3)]
        accessors.append(result); return len(accessors)-1
    pos = accessor([[0.7*x for x in p] for p in positions], 'f', 3, 'VEC3')
    normal = accessor(positions, 'f', 3, 'VEC3')
    index = accessor([[i] for face in faces for i in face], 'H', 1, 'SCALAR')
    nodes = [{'name':f'Shared sphere {z:02d}-{x:02d}','mesh':0,
              'translation':[(x-4.5)*2.3,0.,(z-4.5)*2.3]} for z in range(10) for x in range(10)]
    camera_position = [21.,24.,33.]
    back = unit(camera_position)
    right = unit(cross([0.,1.,0.],back))
    up = cross(back,right)
    matrix = [right[0],right[1],right[2],0.,up[0],up[1],up[2],0.,
              back[0],back[1],back[2],0.,*camera_position,1.]
    nodes.append({'name':'RT4a fixed camera','camera':0,'matrix':matrix})
    record = {'asset':{'version':'2.0','generator':'Cell RT4a bounded shared-icosphere fixture'},
        'scene':0,'scenes':[{'nodes':list(range(len(nodes)))}], 'nodes':nodes,
        'meshes':[{'name':'One shared 1280-triangle mesh','primitives':[{'attributes':{'POSITION':pos,'NORMAL':normal},'indices':index,'material':0}]}],
        'materials':[{'name':'Neutral fixture PBR','pbrMetallicRoughness':{'baseColorFactor':[.6,.6,.6,1.],'metallicFactor':.15,'roughnessFactor':.35}}],
        'cameras':[{'name':'RT4a fixed camera','type':'perspective','perspective':{'yfov':math.radians(40),'aspectRatio':1.,'znear':.01,'zfar':1000.}}],
        'buffers':[{'byteLength':len(binary)}],'bufferViews':views,'accessors':accessors}
    encoded = json.dumps(record,separators=(',',':'),allow_nan=False).encode()
    encoded += b' ' * (-len(encoded)%4); binary.extend(b'\0' * (-len(binary)%4))
    output = b'glTF' + struct.pack('<II',2,28+len(encoded)+len(binary))
    output += struct.pack('<II',len(encoded),0x4e4f534a) + encoded
    output += struct.pack('<II',len(binary),0x004e4942) + binary
    description = {'vertices':642,'unique_triangles':1280,'instances':100,
        'instanced_triangle_references':128000,'meshes':1,'materials':1,'textures':0,
        'extensions':[],'camera_node':100,'camera_position':camera_position,'camera_target':[0,0,0],
        'camera_matrix_column_major':matrix,'camera_yfov_degrees':40,'camera_aspect':1}
    return bytes(output), description


def prepare(args):
    info = repo_info(args.repo)
    payload, fixture = fixture_bytes()
    write_new(FIXTURE, payload)
    fixture.update({'path':str(FIXTURE.resolve()),'sha256':sha(FIXTURE),'bytes':FIXTURE.stat().st_size,
                    'repo_at_preparation':info,'scope':'Programmatic static GLB; no GPU/importer acceptance yet'})
    save(ROOT/'fixtures/shared-icosphere-100.json',fixture)
    print(json.dumps(fixture,indent=2))


def npy(path, expected_shape, dtype):
    raw = Path(path).read_bytes()
    require(raw[:8] == b'\x93NUMPY\x01\x00', f'Unexpected NPY encoding: {path}')
    n = struct.unpack_from('<H',raw,8)[0]
    header = ast.literal_eval(raw[10:10+n].decode().strip())
    require(header['descr']==dtype and not header['fortran_order'] and tuple(header['shape'])==expected_shape, f'NPY header mismatch: {path}')
    body = raw[10+n:]
    require(len(body)==math.prod(expected_shape)*4, f'NPY payload length mismatch: {path}')
    return body


def validate_job(job, command):
    folder = Path(job['directory']); capture = folder/'raw'
    metadata = read(capture/'metadata.json')
    require(metadata['schema_id']=='cell.render_numeric_capture' and metadata['schema_version']==2 and metadata['complete'], 'Incomplete or unknown numeric capture')
    require(metadata['image']['invalid_samples']==0 and metadata['image']['width']==metadata['image']['height']==256, 'Wrong dimensions/invalid shader samples')
    require(metadata['actual_spp']['min']==metadata['actual_spp']['max']==16 and metadata['capture']['kind']=='raw', 'Wrong sampling/processing')
    names = set(); sums = {}
    for entry in metadata['files']:
        name = entry['path']; require(Path(name).name==name and name not in names, 'Invalid payload filename')
        names.add(name); path = capture/name
        require(path.stat().st_size==entry['bytes'] and sha(path)==entry['sha256'], f'Payload digest mismatch: {path}')
        sums[name] = entry['sha256']
    require(set(PAYLOADS) <= names, 'Missing numeric channel')
    for name in PAYLOADS:
        channels = 4 if name.startswith('beauty') else (1 if name=='samples.npy' else 3)
        body = npy(capture/name,(256,256,channels),'<u4' if name=='samples.npy' else '<f4')
        if name=='samples.npy': require(all(x[0]==16 for x in struct.iter_unpack('<I',body)), 'Per-pixel SPP mismatch')
        else: require(all(math.isfinite(x[0]) for x in struct.iter_unpack('<f',body)), f'Nonfinite numeric payload: {name}')
    recipe = folder/'recipe.json'
    require(recipe.read_bytes()==(capture/'render-job-snapshot.json').read_bytes(), 'Capture/export recipe bytes differ')
    if '--recipe' in command:
        frozen = Path(command[command.index('--recipe')+1])
        require(recipe.read_bytes()==frozen.read_bytes(), 'Strict replay changed the frozen recipe bytes')
    report_shape = None
    if job['report']:
        report = read(folder/'performance.json')
        require(isinstance(report,dict) and report, 'Performance report is not a nonempty JSON object')
        if 'complete' in report: require(report['complete'] is True, 'Incomplete performance report')
        report_shape = {'schema_id':report.get('schema_id'),'schema_version':report.get('schema_version'),'profile':report.get('profile'),'top_level_keys':sorted(report)}
    return {'payload_sha256':sums,'recipe_sha256':sha(recipe),'png_sha256':sha(folder/'output.png'),
            'report_sha256':sha(folder/'performance.json') if job['report'] else None,
            'report_shape':report_shape,
            'cache_diagnostic_lines':[line for line in (folder/'stdout.txt').read_text(errors='replace').splitlines() if 'cache' in line.lower() or 'cached' in line.lower()]}


def make_plan(args):
    require(re.fullmatch('[a-z0-9][a-z0-9-]{0,63}',args.run_id), 'Use a short lowercase --run-id')
    require(args.timeout > 0, 'Timeout must be positive')
    repo = repo_info(args.repo)
    binary = Path(args.binary).resolve(strict=True); baseline = Path(args.baseline_binary).resolve(strict=True)
    for path in [binary,baseline]: require(path.is_file() and os.access(path,os.X_OK),f'Not executable: {path}')
    require(binary != baseline, 'Provide a separately frozen baseline executable')
    require(FIXTURE.is_file(), 'Run prepare once before planning')
    fixture = read(ROOT/'fixtures/shared-icosphere-100.json')
    require(sha(FIXTURE)==fixture['sha256'], 'Fixture content changed')
    batch = destination(ROOT/'runs'/args.run_id)
    sources = {name:{'original':str(path.resolve(strict=True)),'sha256':sha(path),'bytes':path.stat().st_size}
               for name,path in [('rover',ROVER),('hdr',HDR),('instances',FIXTURE)]}
    aliases = {'rover':str(batch/'inputs/rover.glb'),'instances':str(batch/'inputs/shared-icosphere-100.glb')}
    scene_args = {'cornell':['--scene','cornell','--lighting','original'],
        'rover':['--glb',aliases['rover'],'--source-scene','0','--texture-edge','512','--hdr',sources['hdr']['original'],'--lighting','light-box'],
        'instances':['--glb',aliases['instances'],'--source-scene','0','--texture-edge','512','--camera','100','--hdr',sources['hdr']['original'],'--lighting','light-box']}
    jobs=[]
    def add(name,scene,mode,exe,render_args,report,parity=False):
        folder=batch/'jobs'/name
        command=[str(exe),*render_args,'--timeout',str(args.timeout),'--out',str(folder/'output.png'),
            '--capture-npy',str(folder/'raw'),'--write-recipe',str(folder/'recipe.json')]
        if report: command+=['--performance-report',str(folder/'performance.json')]
        jobs.append({'id':name,'scene':scene,'mode':mode,'directory':str(folder),'report':report,'parity':parity,'command':command})
    add('parity-old-off','cornell','baseline-report-off',baseline,scene_args['cornell']+COMMON,False,True)
    parity_recipe=str(batch/'jobs/parity-old-off/recipe.json')
    add('parity-new-off','cornell','current-report-off',binary,['--recipe',parity_recipe],False,True)
    add('parity-new-on','cornell','current-report-on',binary,['--recipe',parity_recipe],True,True)
    for repeat in range(1,6):
        for scene in scene_args:
            add(f'{scene}-source-{repeat:02d}',scene,'source-resolution-fresh-process',binary,scene_args[scene]+COMMON,True)
    for repeat in range(1,6):
        for scene in scene_args:
            recipe=str(batch/f'jobs/{scene}-source-01/recipe.json')
            add(f'{scene}-replay-{repeat:02d}',scene,'strict-replay-fresh-process',binary,['--recipe',recipe],True)
    return {'schema':'cell-rt4a-baseline-plan-v1','canonical_root':str(ROOT.resolve()),'batch':str(batch),
        'runner_sha256':sha(Path(__file__).resolve()),'repo':repo,'binary':{'path':str(binary),'sha256':sha(binary)},'baseline':{'path':str(baseline),'sha256':sha(baseline)},
        'sources':sources,'source_aliases':aliases,'tmpdir':str(batch/'tmp'),'timeout':args.timeout,
        'cache_scope':'All processes are fresh. First source alias requests are new path-qualified derived-cache keys; no OS/GPU/driver cold-cache claim, no cache purge. Capture actual cache diagnostics. Builtin Cornell has no GLB conversion cache.',
        'report_scope':'Report schema is inventoried, not assumed; timing leaf fields are discovered only during analysis. Do not sum overlapping host-wall stages.',
        'jobs':jobs}


def run(args):
    plan=make_plan(args); repo=Path(plan['repo']['path']); batch=Path(plan['batch'])
    for job in plan['jobs']:
        print('cd '+shlex.quote(str(repo))+' && TMPDIR='+shlex.quote(plan['tmpdir'])+' '+shlex.join(job['command']),flush=True)
    if not args.execute:
        print(f'Dry plan: {len(plan["jobs"])} SERIAL jobs; use --execute to create new outputs and render.')
        return
    if batch.exists():
        require(args.resume,'Batch already exists: only explicit --resume may verify completed jobs')
        require(read(batch/'plan.json')==plan,'Resume provenance/plan changed; no run attempted')
    else:
        require(not args.resume,'Cannot resume a nonexistent batch')
        batch.mkdir(parents=True)
        save(batch/'plan.json',plan)
    lock=batch/'active.lock'
    with lock.open('x') as stream: stream.write(str(os.getpid())+'\n')
    try:
        Path(plan['tmpdir']).mkdir(exist_ok=True)
        for scene,path in plan['source_aliases'].items():
            target=destination(path); source=Path(plan['sources'][scene]['original'])
            if target.exists(): require(sha(target)==plan['sources'][scene]['sha256'],'Input alias changed')
            else:
                target.parent.mkdir(exist_ok=True)
                with source.open('rb') as src, target.open('xb') as dst: shutil.copyfileobj(src,dst,1024*1024)
                require(sha(target)==plan['sources'][scene]['sha256'],'Input alias copy mismatch')
        env=os.environ.copy(); env['TMPDIR']=plan['tmpdir']
        for job in plan['jobs']:
            folder=destination(job['directory']); command=job['command']
            if folder.exists():
                require(args.resume and (folder/'result.json').is_file(),f'Unknown/unrecorded job; NOT retried: {job["id"]}')
                record=read(folder/'result.json')
                require(record['status']=='complete' and record['command']==command,f'Unknown/failed job; NOT retried: {job["id"]}')
                require(validate_job(job,command)==record['outputs'],f'Completed job changed: {job["id"]}')
                print('Verified completed '+job['id'],flush=True)
                continue
            require(repo_info(repo)==plan['repo'],'Repo changed during batch')
            for name in ['binary','baseline']: require(sha(plan[name]['path'])==plan[name]['sha256'],'Executable changed during batch')
            for source in plan['sources'].values(): require(sha(source['original'])==source['sha256'],'Input changed during batch')
            folder.mkdir(parents=True)
            started={'command':command,'cwd':str(repo),'TMPDIR':env['TMPDIR'],'started_unix':time.time()}
            save(folder/'started.json',started)
            result={**started,'status':'running'}; began=time.monotonic(); process=None
            try:
                with (folder/'stdout.txt').open('xb') as log:
                    process=subprocess.Popen(command,cwd=repo,env=env,stdout=log,stderr=subprocess.STDOUT,start_new_session=True)
                    result['exit_code']=process.wait(timeout=args.timeout+60)
                    result['process_wall_seconds']=time.monotonic()-began
                require(result['exit_code']==0,f'Exit {result["exit_code"]}; see {folder}/stdout.txt')
                require(repo_info(repo)==plan['repo'],'Repo changed while rendering')
                require(sha(command[0])==plan['baseline' if job['id']=='parity-old-off' else 'binary']['sha256'],'Executable changed while rendering')
                result['outputs']=validate_job(job,command)
                if job['parity'] and job['id']!='parity-old-off':
                    reference=read(batch/'jobs/parity-old-off/result.json')['outputs']
                    for key in ['recipe_sha256','png_sha256']: require(result['outputs'][key]==reference[key],f'Parity failed: {key}')
                    for name in PAYLOADS: require(result['outputs']['payload_sha256'][name]==reference['payload_sha256'][name],f'Parity failed: {name}')
                result['status']='complete'
            except BaseException as error:
                if process is not None and process.poll() is None:
                    os.killpg(process.pid,signal.SIGTERM)
                    try: process.wait(timeout=10)
                    except subprocess.TimeoutExpired:
                        os.killpg(process.pid,signal.SIGKILL); process.wait()
                result['status']='failed_or_unknown'; result['error']=repr(error)
                raise
            finally:
                result.setdefault('process_wall_seconds',time.monotonic()-began)
                result['runner_wall_seconds_including_validation']=time.monotonic()-began
                save(folder/'result.json',result)
            print('Completed '+job['id'],flush=True)
    finally:
        lock.unlink(missing_ok=True)


def timing_leaves(value, path=(), scale=None):
    found={}
    if isinstance(value,dict):
        for key,child in value.items():
            factor=scale
            if key.endswith('seconds'): factor=0.001 if key.endswith('milliseconds') else 1.
            found.update(timing_leaves(child,path+(key,),factor))
    elif isinstance(value,(int,float)) and not isinstance(value,bool) and scale is not None:
        require(math.isfinite(value) and value>=0,'Invalid timing value')
        found['/'+ '/'.join(path)]=value*scale
    return found


def summarize(values):
    return {'n':len(values),'mean_seconds':statistics.mean(values),'p50_seconds':statistics.median(values),
            'min_seconds':min(values),'max_seconds':max(values),'range_seconds':max(values)-min(values)}


def analyze(args):
    batch=destination(args.batch); plan=read(batch/'plan.json')
    groups={}; hashes={}; incomplete=[]; reports=[]; parity={}
    for job in plan['jobs']:
        folder=Path(job['directory']); result_path=folder/'result.json'
        if not result_path.is_file(): incomplete.append({'id':job['id'],'status':'unknown_or_not_started'}); continue
        result=read(result_path)
        if result.get('status')!='complete': incomplete.append({'id':job['id'],'status':result.get('status')}); continue
        outputs=validate_job(job,job['command'])
        require(outputs==result['outputs'],f'Output changed: {job["id"]}')
        if job['parity']: parity[job['id']]=outputs; continue
        groups.setdefault((job['scene'],job['mode']),[]).append((job,result))
        hashes.setdefault(job['scene'],[]).append((job['id'],outputs))
        reports.append(read(folder/'performance.json'))
    consistency={}
    for scene,rows in hashes.items():
        channels={name:sorted({out['payload_sha256'][name] for _,out in rows}) for name in PAYLOADS}
        recipes=sorted({out['recipe_sha256'] for _,out in rows})
        pngs=sorted({out['png_sha256'] for _,out in rows})
        consistency[scene]={'jobs':[name for name,_ in rows],'identical_recipe_bytes':len(recipes)==1,
            'identical_numeric_payloads':all(len(v)==1 for v in channels.values()),'identical_png_bytes':len(pngs)==1,
            'recipe_sha256':recipes,'channel_sha256':channels,'png_sha256':pngs}
    summary=[]
    for (scene,mode),rows in groups.items():
        values={'/runner/process_wall_seconds':[result['process_wall_seconds'] for _,result in rows]}
        for job,result in rows:
            report=read(Path(job['directory'])/'performance.json')
            for name,value in timing_leaves(report).items(): values.setdefault(name,[]).append(value)
        summary.append({'scene':scene,'mode':mode,'five_repeats_complete':len(rows)==5,
            'timings':{name:summarize(series) for name,series in sorted(values.items())},
            'per_job_cache_diagnostics':{job['id']:result['outputs']['cache_diagnostic_lines'] for job,result in rows}})
    parity_ok=len(parity)==3 and all(
        value['png_sha256']==parity['parity-old-off']['png_sha256'] and value['recipe_sha256']==parity['parity-old-off']['recipe_sha256']
        and all(value['payload_sha256'][name]==parity['parity-old-off']['payload_sha256'][name] for name in PAYLOADS)
        for value in parity.values())
    output={'schema':'cell-rt4a-analysis-v1','batch':str(batch),'plan_sha256':sha(batch/'plan.json'),
        'complete':not incomplete,'incomplete':incomplete,'report_parity_pass':parity_ok,
        'scene_consistency':consistency,'groups':summary,
        'report_identities':[{key:report.get(key) for key in ('schema_id','schema_version','profile','stage_scope','limitations')} for report in reports[:1]],
        'limitations':['Host-wall stages can overlap; never sum them blindly. Process wall includes startup and report publication.',
            plan['cache_scope'],'Source-resolution group mixes first source alias conversion with later derived-cache hits; consult per-job diagnostics.',
            'No GUI p95, GPU timestamps, pure traversal/BVH timing, device-loss or cross-platform acceptance is inferred.',
            'Only this fixed size/SPP/seed and these sources are compared; no quality superiority is inferred.']}
    save(destination(args.out),output)
    print(json.dumps(output,indent=2))
    require(not incomplete and parity_ok and len(groups)==6 and all(len(rows)==5 for rows in groups.values()),'Incomplete baseline; analysis preserves available evidence')
    require(all(x['identical_recipe_bytes'] and x['identical_numeric_payloads'] and x['identical_png_bytes'] for x in consistency.values()),'Repeat output mismatch; investigate rather than relabel')


def main():
    parser=argparse.ArgumentParser(description=__doc__); sub=parser.add_subparsers(dest='action',required=True)
    p=sub.add_parser('prepare'); p.add_argument('--repo',required=True)
    p=sub.add_parser('run'); p.add_argument('--repo',required=True); p.add_argument('--binary',required=True)
    p.add_argument('--baseline-binary',required=True); p.add_argument('--run-id',required=True)
    p.add_argument('--timeout',type=int,default=900); p.add_argument('--execute',action='store_true'); p.add_argument('--resume',action='store_true')
    p=sub.add_parser('analyze'); p.add_argument('--batch',required=True); p.add_argument('--out',required=True)
    args=parser.parse_args(); {'prepare':prepare,'run':run,'analyze':analyze}[args.action](args)

if __name__=='__main__': main()
