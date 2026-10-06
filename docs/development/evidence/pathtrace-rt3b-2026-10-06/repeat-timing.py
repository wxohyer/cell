from pathlib import Path
import subprocess,json,time,re,hashlib
runs=json.loads(Path('/private/tmp/cell-raytrace-rt3b-quality-runs.json').read_text())
root=Path('/private/tmp/cell-raytrace-ca75-captures-20261006/rt3b-prefilter-quality/timing-repeat');root.mkdir()
result={'scope':'16SPP cold process repetitions after all builds/tests/quality renders completed; same frozen binary and parameters; captures disabled; each PNG hash must match the corresponding quality run.', 'runs':[]}
for entry in runs['runs']:
    if entry['spp']!=16:continue
    command=entry['command'];args=command[:]
    for key in ['--capture-npy','--capture-filtered-npy']:
        i=args.index(key);del args[i:i+2]
    png=root/(entry['label']+'.png');args[args.index('--out')+1]=str(png)
    start=time.perf_counter();p=subprocess.run(['/usr/bin/time','-l']+args,capture_output=True,text=True)
    r={'label':entry['label'],'mode':entry['mode'],'spp':16,'seed':entry['seed'],'command':args,'exit_code':p.returncode,'wall_seconds':time.perf_counter()-start,'stdout':p.stdout,'stderr':p.stderr}
    rss=re.search(r'(\d+)\s+maximum resident set size',p.stderr);r['rss_bytes']=int(rss[1])
    m=re.search(r'auxiliary_passes=(\d+) auxiliary_seconds=([\d.]+) beauty_seconds=([\d.]+)',p.stderr);r['oidn']={'auxiliary_passes':int(m[1]),'auxiliary_seconds':float(m[2]),'beauty_seconds':float(m[3])}
    assert p.returncode==0
    r['png_sha256']=hashlib.sha256(png.read_bytes()).hexdigest();assert r['png_sha256']==entry['png_sha256']
    result['runs'].append(r);Path('/private/tmp/cell-raytrace-rt3b-timing-repeat.json').write_text(json.dumps(result,indent=2)+'\n')
    print(r['label'],round(r['wall_seconds'],3),r['rss_bytes'],r['oidn'],flush=True)
