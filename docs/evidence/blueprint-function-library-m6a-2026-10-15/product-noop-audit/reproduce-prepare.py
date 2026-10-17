from pathlib import Path
import subprocess,json,uuid
q=Path(__file__).parent;b='/Volumes/App/codex/cell/blueprint-function-library/build/debug/cell_editor_bridge'
instances=json.loads((q/'native-instances.json').read_text())['value']['instances'];matches=[x for x in instances if x['executable']=='/Volumes/App/codex/cell/blueprint-function-library/m6/a1/native-app/Cell Editor.app/Contents/MacOS/cell_editor_desktop'];assert len(matches)==1;instance=matches[0]['instance']
def rpc(label,method,body=None):
 if body is not None:(q/(label+'-request.json')).write_text(json.dumps(body,ensure_ascii=False,indent=2)+'\n')
 r=subprocess.run([b,'--instance',instance,method],input=None if body is None else json.dumps(body,ensure_ascii=False),text=True,capture_output=True)
 (q/(label+'.stdout')).write_text(r.stdout);(q/(label+'.stderr')).write_text(r.stderr);r.check_returncode();v=json.loads(r.stdout);(q/(label+'.json')).write_text(json.dumps(v,ensure_ascii=False,indent=2)+'\n');return v

def operation(label,method,body):
 v=rpc(label+'-start',method,body);key=v['value']['operation'];v=rpc(label+'-wait','wait',{'operation':key,'timeout_ms':30000});return v['value']['receipt']['result']
state=rpc('fresh-state-before','state');asset=state['value']['active_view']['asset']
x=operation('fresh-query-before','query',{'query':{'schema_version':1,'asset':asset,'query':{'scope':None,'kinds':[],'include_descendants':True,'cursor':None,'limit':None}}})
nodes=[n for n in x['snapshot']['nodes'] if n['kind']=='blueprint.library.call'];assert len(nodes)==1;n=nodes[0];assert n['properties']['blueprint.library_error_mode']['value']=={'kind':'text','value':'capture_business'}
request={'command':{'command':'apply_semantic_action','asset':x['asset'],'request':{'request_id':'semreq:'+str(uuid.uuid4()),'target':n['reference'],'operation':'blueprint.library_error_mode','arguments':{'blueprint.error_mode':{'kind':'text','value':'capture_business'}},'expected_revision':x['document_revision'],'dry_run':False}},'label':'readonly audit same-mode preparation; never apply','expected_revision':x['project_revision']}
p=operation('fresh-same-mode','prepare',request)
after=operation('fresh-query-after','query',{'query':{'schema_version':1,'asset':asset,'query':{'scope':None,'kinds':[],'include_descendants':True,'cursor':None,'limit':None}}})
summary={'instance':instance,'asset':asset,'before_document_revision':x['document_revision'],'after_document_revision':after['document_revision'],'before_project_revision':x['project_revision'],'after_project_revision':after['project_revision'],'same_snapshot':x['snapshot']==after['snapshot'],'prepared_review':p['review'],'applied':False}
(q/'fresh-reproduction-summary.json').write_text(json.dumps(summary,ensure_ascii=False,indent=2)+'\n');print(json.dumps(summary,ensure_ascii=False)[:3500])
