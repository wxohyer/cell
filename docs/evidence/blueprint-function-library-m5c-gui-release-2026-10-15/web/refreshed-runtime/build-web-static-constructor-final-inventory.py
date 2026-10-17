from pathlib import Path
from html.parser import HTMLParser
from urllib.parse import urlsplit, unquote
import base64, hashlib, json, re, subprocess, collections
ROOT=Path('/Volumes/App/worktrees/09ff/Cell')
OUT=Path('/Volumes/App/codex/cell/blueprint-function-library/m5')
DIST=Path('/Volumes/App/codex/cell/blueprint-function-library/m4d/d4c/web-dist')
BASE=DIST.parent
sha=lambda b:'sha256:'+hashlib.sha256(b).hexdigest()
files=[]
for path in sorted(DIST.rglob('*')):
 if path.is_file():
  raw=path.read_bytes();files.append({'path':path.relative_to(DIST).as_posix(),'bytes':len(raw),'sha256':sha(raw),'symlink':path.is_symlink()})
checks=[]
def check(name,passed,detail=None):
 checks.append({'name':name,'passed':bool(passed),**({'detail':detail}if detail is not None else{})})
 if not passed:raise RuntimeError(name)
refs=[]
class HTML(HTMLParser):
 def handle_starttag(self,tag,attrs):
  attrs=dict(attrs)
  for key in ['src','href']:
   if key in attrs:refs.append({'source':'index.html','kind':tag+'/'+key,'url':attrs[key],**({'integrity':attrs['integrity']}if 'integrity'in attrs else{})})
html=(DIST/'index.html').read_text();HTML().feed(html)
for url in re.findall(r'''(?:from\s*|module_or_path:\s*|url\()\s*["']([^"']+)["']''',html):refs.append({'source':'index.html','kind':'module/wasm/css','url':url})
jsfiles=[p for p in DIST.rglob('*.js')]
for path in jsfiles:
 text=path.read_text()
 for url in re.findall(r'''(?:from\s+|import\s*)["']([^"']+)["']''',text):refs.append({'source':path.relative_to(DIST).as_posix(),'kind':'static-import','url':url})
for ref in refs:
 parsed=urlsplit(ref['url']);check('local reference '+ref['source']+' → '+ref['url'],not parsed.scheme and not parsed.netloc)
 target=(DIST / ref['url'].lstrip('/'))if ref['url'].startswith('/')else(DIST/ref['source']).parent/ref['url']
 target=target.resolve();check('reference exists '+ref['url'],target.is_file()and target.is_relative_to(DIST))
 ref['resolved']=target.relative_to(DIST).as_posix()
 if 'integrity'in ref:
  algorithm,digest=ref['integrity'].split('-',1)
  check('SRI '+ref['url'],algorithm=='sha384'and base64.b64encode(hashlib.sha384(target.read_bytes()).digest()).decode()==digest)
source_pairs=[('blueprint_function_wasm/web/runner.js','cell-function-wasm/runner.js'),('blueprint_function_wasm/web/worker.js','cell-function-wasm/worker.js'),('app/cell_editor/web/function-tasks.js',next(f['path']for f in files if f['path'].endswith('/web/function-tasks.js')))]
source=[]
for src,dst in source_pairs:
 a=(ROOT/src).read_bytes();b=(DIST/dst).read_bytes();check('source/static exact '+src,a==b);source.append({'source':src,'static':dst,'source_sha256':sha(a),'static_sha256':sha(b),'equal':a==b})
for src in ['app/cell_editor/index.html','app/cell_editor/src/application_runtime_host/function_tasks/web.rs','blueprint_function_wasm/src/web.rs']:
 source.append({'source':src,'source_sha256':sha((ROOT/src).read_bytes()),'role':'build/composition source; not asserted byte-equal to generated output'})
runner=(DIST/'cell-function-wasm/runner.js').read_text();bridge=(DIST/source_pairs[2][1]).read_text();worker=(DIST/'cell-function-wasm/worker.js').read_text()
check('App dynamic runner same HTTP(S) origin enforced','url.origin !== location.origin' in bridge and '["http:", "https:"]' in bridge and 'import(url.href)'in bridge)
check('runner Worker and optional validator URLs same-origin guarded','this.#workerUrl = sameOriginUrl(workerUrl)'in runner and 'import(sameOriginUrl(validatorUrl))'in runner)
check('App injects linked Rust validator; no standalone pkg required','host.factory(bytes, digest)'in bridge and 'new WasmTaskExecutor({validator})'in bridge)
check('Worker has no import/fetch/external endpoint','fetch('not in worker and not re.search(r'\bimport\s*(?:\(|["\'{*])',worker)and not re.search(r'https?://|wss?://',worker))
external=[]
for path in [DIST/'index.html',*jsfiles]:
 for match in re.finditer(r'(?:https?|wss?)://[^\s"\'<>]+',path.read_text()):external.append({'source':path.relative_to(DIST).as_posix(),'url':match.group()})
check('no remote URLs in executable HTML/JS',not external,external)
check('11 complete runtime static files',len(files)==11)
check('no static symlinks',not any(f['symlink']for f in files))
wasm=next(DIST.glob('*_bg.wasm')).read_bytes();check('main Core WASM1',wasm[:8]==b'\x00asm\x01\x00\x00\x00')
def leb(b,p):
 n=0;s=0
 while True:
  v=b[p];p+=1;n|=(v&127)<<s;s+=7
  if v<128:return n,p
  if s>35:raise ValueError('u32 LEB overflow')
def string(b,p):
 n,p=leb(b,p);return b[p:p+n].decode(),p+n
def limits(b,p):
 flags,p=leb(b,p);_,p=leb(b,p)
 if flags&1:_,p=leb(b,p)
 return p
imports=[];p=8
while p<len(wasm):
 sid=wasm[p];ln,q=leb(wasm,p+1);end=q+ln
 if sid==2:
  count,q=leb(wasm,q)
  for _ in range(count):
   module,q=string(wasm,q);name,q=string(wasm,q);kind=wasm[q];q+=1;imports.append({'module':module,'name':name,'kind':kind})
   if kind==0:_,q=leb(wasm,q)
   elif kind==1:q=limits(wasm,q+1)
   elif kind==2:q=limits(wasm,q)
   elif kind==3:q+=2
   elif kind==4:q+=1;_,q=leb(wasm,q)
   else:raise ValueError('unknown import kind')
  check('bounded full WASM import section',q==end)
 p=end
network_names=[x for x in imports if re.search(r'fetch|XMLHttpRequest|WebSocket|EventSource|sendBeacon',x['name'],re.I)]
check('linked WASM has no remote network API import',not network_names,network_names)
hosts=collections.Counter(x.decode()for x in re.findall(rb'https?://([A-Za-z0-9_.:-]+)',wasm))
result={'schema_version':1,'status':'passed','scope':'read-only static runtime closure and local server delivery; no Cargo/UI/project writes/guest execution','baseline':subprocess.check_output(['git','rev-parse','HEAD'],cwd=ROOT,text=True).strip(),'dist':str(DIST),'file_count':len(files),'total_bytes':sum(f['bytes']for f in files),'files':files,'references':refs,'source_comparison':source,'dynamic_routes':[{'source':source_pairs[2][1],'url':'/cell-function-wasm/runner.js','mode':'dynamic import; current HTTP(S) origin only; document.baseURI; requires serving dist at origin root'},{'source':'cell-function-wasm/runner.js','url':'/cell-function-wasm/worker.js','mode':'new Worker(type=module), runner import.meta.url relative; same-origin guarded'},{'source':'cell-function-wasm/runner.js','url':'./pkg/cell_blueprint_function_wasm.js','mode':'optional standalone WasmTaskExecutor.create/probe API only; absent by design in App distribution; App constructor injects linked Rust validator'},{'source':next(p.name for p in DIST.glob('cell_editor-*.js')),'url':'cell_editor_bg.wasm','mode':'generated init() no-argument fallback only; absent unhashed name is not used: index.html supplies exact existing hashed WASM explicitly'}],'wasm_imports':imports,'remote_runtime_endpoints':external,'wasm_embedded_url_host_occurrences':dict(hosts),'wasm_url_interpretation':'www.w3.org and ns.adobe.com are embedded SVG/XMP namespaces; github.com diagnostic references. These strings are not fetch sites. HTML/JS closure has no remote URL, linked WASM import table has no network API imports. Not a general theorem about all future user-authored data.','requires':['Python 3 standard library for included launcher; keep process running','browser that supports the App WASM/WebGPU and module Worker APIs','HTTP loopback same origin with COOP same-origin and COEP require-corp','project/resource package inputs plus local browser project storage; .cellpack does not carry grants','external Internet may be disconnected while loopback HTTP is reachable'],'not_supported':['file:// startup','CDP Network.emulateNetworkConditions offline=true as offline acceptance: it blocks loopback Worker script fetch too','Service Worker/PWA installation or cache-only launch without local HTTP; no service worker supplied','whole project/OS/browser/graphics-driver portability or guest execution proved by static inventory'],'reported_negative_evidence':{'source':'root actual browser run; preserved artifacts independently read/hashed here','screenshot':{'path':str(BASE/'web-network-offline-first.jpg'),'sha256':sha((BASE/'web-network-offline-first.jpg').read_bytes())},'events':{'path':str(BASE/'web-network-offline-first-events.json'),'sha256':sha((BASE/'web-network-offline-first-events.json').read_bytes())},'observed_event':'GET http://127.0.0.1:18125/cell-function-wasm/worker.js followed by Network.loadingFailed canceled=true errorText=net::ERR_ABORTED','interpretation':'expected limit of browser forced-offline mode; screenshot/events are retained, not rewritten into successful offline evidence'},'commands':{'inventory':'python3 /Volumes/App/codex/cell/blueprint-function-library/m5/build-web-static-constructor-final-inventory.py','serve':'python3 /Volumes/App/codex/cell/blueprint-function-library/m4d/d4c/start-offline.py --port 18125','open':'http://127.0.0.1:18125/'},'checks':checks}
result['generated_helpers']={str(path):{'bytes':path.stat().st_size,'sha256':sha(path.read_bytes())}for path in [BASE/'start-offline.py',BASE/'OFFLINE-README.md',OUT/'build-web-static-constructor-final-inventory.py',OUT/'check-web-static-constructor-final-server.py']}
if (OUT/'web-static-constructor-final-smoke.json').exists():result['actual_http_smoke']={'path':str(OUT/'web-static-constructor-final-smoke.json'),'sha256':sha((OUT/'web-static-constructor-final-smoke.json').read_bytes()),'status':json.loads((OUT/'web-static-constructor-final-smoke.json').read_text())['status'],'scope':'launcher on ephemeral loopback; all11 actual GET responses match fileSHA + MIME + COOP/COEP/CORP, process terminated afterward'}

prior=json.loads((OUT/'web-static-inventory.json').read_text())
prior_paths=json.loads((OUT/'web-static-constructor-final-prior-evidence-sha.json').read_text())
for path,digest in prior_paths.items():check('prior evidence unchanged '+Path(path).name,sha(Path(path).read_bytes())=='sha256:'+digest)
prior_dist=BASE/'web-dist-query-fixed'
old_files=[]
for item in prior['files']:
 path=prior_dist/item['path'];actual=sha(path.read_bytes());check('archived previous static exact '+item['path'],actual==item['sha256']and path.stat().st_size==item['bytes']);old_files.append({'path':str(path),'sha256':actual,'bytes':path.stat().st_size})
unchanged=[]
for src,dst in source_pairs:
 old=next(x for x in prior['files']if x['path']==dst);now=next(x for x in files if x['path']==dst)
 check('runtime transport unchanged from previous '+dst,old['sha256']==now['sha256']);unchanged.append({'path':dst,'sha256':now['sha256'],'prior_and_final_equal':True})
result['product_identity']='final App constructor UI-contract rebuild; root supplied build context, independently measured static bytes (not rebuilt in this audit)'
result['prior_evidence']={'original_inventory':str(OUT/'web-static-inventory.json'),'original_smoke':str(OUT/'web-static-server-smoke.json'),'sha256':prior_paths,'archived_dist':str(prior_dist),'archived_files_exact':old_files,'prior_total_bytes':prior['total_bytes']}
result['unchanged_runtime_transport']=unchanged
result['bundle_changes']={'prior_main_wasm':next(x for x in prior['files']if x['path'].endswith('_bg.wasm')),'final_main_wasm':next(x for x in files if x['path'].endswith('_bg.wasm')),'final_main_js':next(x for x in files if x['path'].startswith('cell_editor-')and x['path'].endswith('.js')),'final_index':next(x for x in files if x['path']=='index.html'),'total_bytes_delta':result['total_bytes']-prior['total_bytes']}

(OUT/'web-static-constructor-final-inventory.json').write_text(json.dumps(result,ensure_ascii=False,indent=2)+'\n')
print(json.dumps({'status':result['status'],'files':len(files),'bytes':result['total_bytes'],'checks':len(checks),'wasm_imports':len(imports)},ensure_ascii=False))
