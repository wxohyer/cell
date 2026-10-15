"""Actual loopback HTTP delivery check; no browser or guest execution."""
import subprocess, json, re, urllib.request, hashlib
from pathlib import Path
root=Path('/Volumes/App/codex/cell/blueprint-function-library');out=root/'m5';base=root/'m4d/d4c'
inventory=json.loads((out/'web-static-inventory.json').read_text())
log=open(out/'web-static-server-smoke.log','w')
proc=subprocess.Popen(['python3',str(base/'start-offline.py'),'--port','0'],stdout=subprocess.PIPE,stderr=log,text=True)
try:
 lines=[proc.stdout.readline().strip()for _ in range(3)]
 url=re.search(r'http://127\.0\.0\.1:\d+/',lines[1]).group();results=[]
 for item in inventory['files']:
  with urllib.request.urlopen(url+item['path'],timeout=30)as response:
   h=hashlib.sha256();size=0
   while True:
    data=response.read(1024*1024)
    if not data:break
    h.update(data);size+=len(data)
   headers={k.lower():v for k,v in response.headers.items()};status=response.status
  good=status==200 and size==item['bytes']and 'sha256:'+h.hexdigest()==item['sha256']and headers.get('cross-origin-opener-policy')=='same-origin'and headers.get('cross-origin-embedder-policy')=='require-corp'and headers.get('cross-origin-resource-policy')=='same-origin'and headers.get('cache-control')=='no-store'
  if item['path'].endswith('.wasm'):good=good and headers.get('content-type')=='application/wasm'
  if item['path'].endswith('.js'):good=good and headers.get('content-type')=='text/javascript'
  results.append({'path':item['path'],'status':status,'bytes':size,'sha256':'sha256:'+h.hexdigest(),'headers':headers,'passed':good})
 result={'status':'passed'if all(x['passed']for x in results)else'failed','scope':'actual launcher process on ephemeral loopback port; HTTP GET every static file; no browser/UI/guest, no external network requests','launcher':str(base/'start-offline.py'),'launcher_sha256':hashlib.sha256((base/'start-offline.py').read_bytes()).hexdigest(),'startup_output':lines,'requests':results,'process_cleanup':'terminated and waited in finally','previous_harness_issue':'first raw-header dict used Content-Type but HTTP response spelling was Content-type; both valid HTTP. First original evidence retained in *first-header-case.json/log. This checker compares names case-insensitively.'}
 (out/'web-static-server-smoke.json').write_text(json.dumps(result,ensure_ascii=False,indent=2)+'\n')
 print(json.dumps({'status':result['status'],'files':len(results),'url':url}))
 if result['status']!='passed':raise SystemExit(1)
finally:
 proc.terminate();proc.wait(timeout=10);log.close()
