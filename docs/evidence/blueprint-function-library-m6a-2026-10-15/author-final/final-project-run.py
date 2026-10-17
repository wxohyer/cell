from pathlib import Path
import os,subprocess,hashlib,json,datetime,time
q=Path(__file__).parent;root=Path('/Volumes/App/worktrees/09ff/Cell')
owner=json.loads((q/'source-audit.json').read_text())
project=json.loads((q.parent/'project-noop/source-final.json').read_text())
files=sorted(set([r['path'] for r in owner['owned_source_files']]+list(project['source_sha256'])))
env=os.environ.copy();env.update(CARGO_HOME='/Volumes/App/codex/cell/blueprint-function-library/cargo-home',CARGO_TARGET_DIR='/Volumes/App/codex/cell/blueprint-function-library/build',TMPDIR='/Volumes/App/codex/cell/blueprint-function-library/m6/a1/tmp')
base=['cargo','test','--locked','--offline','-p','blueprint_editor','-p','ui_editor','-p','scene_editor']
features=['--features','blueprint_editor/memory-first-authoring,ui_editor/memory-first-authoring,scene_editor/memory-first-authoring']
runs=[('default',base+['--test','library_error_mode_authoring']),('memory',base+features+['--test','library_error_mode_authoring']),('chrome',base+features+['--target','wasm32-unknown-unknown','--test','library_error_mode_authoring','--','--include-ignored'])]
def source():return {f:hashlib.sha256((root/f).read_bytes()).hexdigest() for f in files}
for label,args in runs:
    name='final-project-'+label
    before=source();started=datetime.datetime.now(datetime.timezone.utc).isoformat();t=time.monotonic()
    (q/(name+'-source-before.json')).write_text(json.dumps(before,indent=2)+'\n')
    runenv=env.copy()
    if label=='chrome':runenv.update(CARGO_TARGET_WASM32_UNKNOWN_UNKNOWN_RUNNER='/Volumes/App/codex/Cell-raytrace-qa/rt5/browser-tools/wasm-cli/bin/wasm-bindgen-test-runner',CHROMEDRIVER='/Volumes/App/codex/Cell-raytrace-qa/rt5/browser-tools/chromedriver-mac-arm64/chromedriver',WASM_BINDGEN_USE_CHROME='1',WASM_BINDGEN_TEST_TIMEOUT='120')
    with (q/(name+'.log')).open('wb') as out:r=subprocess.run(args,cwd=root,env=runenv,stdout=out,stderr=subprocess.STDOUT)
    after=source();(q/(name+'-source-after.json')).write_text(json.dumps(after,indent=2)+'\n')
    meta={'argv':args,'environment':{k:v for k,v in runenv.items() if k in ['CARGO_HOME','CARGO_TARGET_DIR','TMPDIR','CARGO_TARGET_WASM32_UNKNOWN_UNKNOWN_RUNNER','CHROMEDRIVER','WASM_BINDGEN_USE_CHROME','WASM_BINDGEN_TEST_TIMEOUT']},'head':subprocess.check_output(['git','rev-parse','HEAD'],cwd=root,text=True).strip(),'started_utc':started,'elapsed_seconds':time.monotonic()-t,'exit':r.returncode,'source_equal':before==after,'source_count':len(files),'project_source_final_equal_before':all(before[k]==v for k,v in project['source_sha256'].items()),'project_source_final_equal_after':all(after[k]==v for k,v in project['source_sha256'].items()),'log_sha256':hashlib.sha256((q/(name+'.log')).read_bytes()).hexdigest()}
    (q/(name+'.json')).write_text(json.dumps(meta,ensure_ascii=False,indent=2)+'\n')
    print(json.dumps({'label':name,**meta},ensure_ascii=False),flush=True)
    if r.returncode or before!=after:raise SystemExit(r.returncode or 2)
