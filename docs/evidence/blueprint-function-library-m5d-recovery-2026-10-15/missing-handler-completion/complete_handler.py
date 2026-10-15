from pathlib import Path
import sys,json,uuid,time
BASE=Path('/Volumes/App/codex/cell/blueprint-function-library/m5/upgrade/missing-formal-preparation')
sys.path.insert(0,str(BASE));import bridge_client as b
b.OUT=BASE/'handler-completion'
OLD='bpnode:01a13dc7-4ebd-7a70-81dc-e97f9af45cf7'
TASK='bpnode:01a13dc8-36d7-7801-84c5-5bc24769e862'
PRINT='bpnode:01a13dcb-5992-7032-bf5c-69b74cfaed6e'

def prepare(label,q,target,op,args):
    assert target['kind'] in next(x['target_kinds'] for x in q['schema']['operations'] if x['action']['operation']==op)
    p={'command':{'command':'apply_semantic_action','asset':b.ASSET,'request':{'request_id':'semreq:'+str(uuid.uuid4()),'target':target,'operation':op,'arguments':args,'expected_revision':q['document_revision'],'dry_run':False}},'label':'Missing source QA: '+label,'expected_revision':q['project_revision']}
    a=b.terminal(label+'-prepare','prepare',p)
    (b.OUT/(label+'.review.json')).write_text(json.dumps(a,ensure_ascii=False,indent=2)+'\n')
    records=b.check_review(label,a);assert len(records)==1
    return a,records[0]['source']['definition']

a=json.loads((b.OUT/'05-ensure-review.json').read_text())
d=b.check_review('06-final-ensure-review',a)[0]['source']['definition']
assert len(d['handlers'])==1;handler=d['handlers'][0];entry=handler['entry']
assert handler['host_event']=='blueprint.ready' and handler.get('target') is None and entry!=OLD
assert any(e['id']==handler['event'] and e.get('entry')==entry and e.get('host_event')=='blueprint.ready' and e['parameters']==[] for e in d['events'])
lib=d['library_imports'];assert len(lib)==1 and lib[0].get('package_source') is None
original_task=next(n for n in d['graphs'][0]['data']['nodes'] if n['id']==TASK)
original_print=next(n for n in d['graphs'][0]['data']['nodes'] if n['id']==PRINT)
assert len(d['graphs'][0]['data']['nodes'])==4 and len(d['graphs'][0]['data']['connections'])==3
(b.OUT/'06-formal-handler-selected.json').write_text(json.dumps({'handler':handler,'new_entry':entry,'old_unbound_begin':OLD,'library_imports':lib},ensure_ascii=False,indent=2)+'\n')
r=b.checked_apply('07-ensure',a);print('ensure',r['status'],r.get('from'),r.get('to'),flush=True)
time.sleep(1.0)
q=b.query('08-before-delete-old',b.ASSET)
old=next(n['reference'] for n in q['snapshot']['nodes'] if n['reference']['kind']=='blueprint.node' and n['reference']['identity']['path'].endswith('/'+OLD))
a,candidate=prepare('09-delete-old-bare-begin',q,old,'blueprint.node_delete',{})
g=candidate['graphs'][0]['data']
assert candidate['handlers']==[handler] and candidate['library_imports']==lib
assert {n['id'] for n in g['nodes']}=={entry,TASK,PRINT} and len(g['connections'])==2
assert next(n for n in g['nodes'] if n['id']==TASK)==original_task
assert next(n for n in g['nodes'] if n['id']==PRINT)==original_print
r=b.checked_apply('10-delete-old',a);print('delete old',r['status'],r.get('from'),r.get('to'),flush=True)
time.sleep(1.0)
q=b.query('11-before-reconnect',b.ASSET)
def pin(node_id,key,direction):
    matches=[n['reference'] for n in q['snapshot']['nodes'] if n['reference']['kind']=='blueprint.pin' and ('/nodes/'+node_id+'/pin/') in n['reference']['identity']['path'] and n['properties']['blueprint.port_key']['value']['value']==key and n['properties']['blueprint.port_direction']['value']['value']==direction]
    assert len(matches)==1;return matches[0]
from_pin=pin(entry,'then','output');to_pin=pin(TASK,'exec','input')
a,candidate=prepare('12-connect-formal-entry',q,from_pin,'blueprint.pin_connect',{'blueprint.target_pin':b.R(to_pin)})
g=candidate['graphs'][0]['data']
assert candidate['handlers']==[handler] and candidate['library_imports']==lib
assert {n['id'] for n in g['nodes']}=={entry,TASK,PRINT} and len(g['connections'])==3
assert next(n for n in g['nodes'] if n['id']==TASK)==original_task
assert next(n for n in g['nodes'] if n['id']==PRINT)==original_print
(b.OUT/'12-final-candidate-proof.json').write_text(json.dumps({'handler':handler,'event':next(e for e in candidate['events'] if e['id']==handler['event']),'new_entry':entry,'from_pin':from_pin,'to_pin':to_pin,'node_ids':[n['id'] for n in g['nodes']],'connections':g['connections'],'library_task_and_print_unchanged':True,'library_import_and_typed_overrides_unchanged':True},ensure_ascii=False,indent=2)+'\n')
r=b.checked_apply('13-connect-entry',a);print('reconnect',r['status'],r.get('from'),r.get('to'),flush=True)
time.sleep(1.0)
q=b.query('14-final-query',b.ASSET)
(b.OUT/'14-baseline-query.json').write_text(json.dumps(q,ensure_ascii=False,indent=2)+'\n')
print('final query',q['project_revision'],q['document_revision'],q['dirty'],flush=True)
for node in q['snapshot']['nodes']:
    if node['reference']['kind']=='blueprint.handler':print('handler node',json.dumps(node,ensure_ascii=False),flush=True)
