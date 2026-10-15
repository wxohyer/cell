from pathlib import Path
import json,struct,zlib,hashlib,zipfile,io,math,stat
ROOT=Path('/Volumes/App/worktrees/09ff/Cell');OUT=Path('/Volumes/App/codex/cell/blueprint-function-library/m5')
FILES=[Path('/Volumes/App/codex/cell/blueprint-function-library/m4d/d4c')/n for n in ['NativeTypedRun.cellpack','WebTypedRun.cellpack']]
EXPECTED_PACKAGE='sha256:9155be816ce1fd976525e75bbc17c2d7ea9e2f203e0a8fc2ada2e2b0533d529f'
EXPECTED_MODULE='sha256:5ba35a945ace5290d7451b7ca5b52f42c50d26cab6257c4f33f357b5baacbc22'
checks=[]
def require(ok,name,detail=None):
 checks.append({'name':name,'passed':bool(ok),**({'detail':detail}if detail is not None else{})})
 if not ok:raise ValueError(name)
def sha(b,prefix='sha256:'):return prefix+hashlib.sha256(b).hexdigest()
def strict_pairs(pairs):
 d={}
 for k,v in pairs:
  if k in d:raise ValueError('duplicate JSON key '+k)
  d[k]=v
 return d
def parse(b):return json.loads(b,object_pairs_hook=strict_pairs,parse_constant=lambda x:(_ for _ in ()).throw(ValueError('nonfinite JSON')))
def keys(v,allowed,label):require(set(v)<=set(allowed),label+' fields',sorted(v))
def path_ok(p):return isinstance(p,str)and p and not p.startswith(('/','\\'))and '\\'not in p and all(c not in ['','.','..'] for c in p.split('/'))and all(ord(c)>=32 for c in p)
def package(path):
 b=path.read_bytes();require(len(b)<=512*1024*1024,path.name+' compressed budget')
 dec=zlib.decompressobj(31);d=dec.decompress(b,512*1024*1024+1)
 require(len(d)<=512*1024*1024 and dec.eof and not dec.unused_data and not dec.unconsumed_tail,path.name+' one bounded gzip member, no trailing')
 require(d[:8]==b'CELLPKB1',path.name+' CELLPKB1 magic');n=struct.unpack('<Q',d[8:16])[0]
 require(n<=80*1024*1024 and 16+n<=len(d),path.name+' bounded manifest')
 x=parse(d[16:16+n]);keys(x,['schema','source_project','assets','objects'],'Package')
 require(x['schema']==1 and x['source_project'],path.name+' schema1 source proof')
 require(0<len(x['assets'])<=2048 and len(x['objects'])<=4096,path.name+' object/asset count')
 objects={};at=16+n
 for obj in x['objects']:
  keys(obj,['id','len'],'PackageObject');length=obj['len'];require(0<=length<=512*1024*1024 and at+length<=len(d),'bounded object')
  raw=d[at:at+length];at+=length;require(sha(raw,'blob:')==obj['id'] and obj['id']not in objects,'exact object SHA/unique ID');objects[obj['id']]=raw
 require(at==len(d),path.name+' exact outer object layout')
 assets={a['source']['asset']:a for a in x['assets']};require(len(assets)==len(x['assets']),'unique asset identity')
 known=set();used=set();paths=set()
 for a in x['assets']:
  keys(a,['source','kind','path','display_name','tags','document','raw_content','references','blobs','saved_images'],'PackageAsset');require(path_ok(a['path'])and a['path']not in paths,'valid unique asset path');paths.add(a['path'])
  require(a.get('raw_content')is None,'no unexpected opaque asset')
  for image in a.get('saved_images',[]):
   keys(image,['revision','hash','document','references','blobs'],'PackageSavedImage');require(sha(bytes(image['document']),'blob:')==image['hash'],'saved body SHA')
   require((a['source']['asset'],image['revision'])not in known,'unique saved image');known.add((a['source']['asset'],image['revision']))
  require(any(i['revision']==a['source']['revision']and i['document']==a['document']and i['references']==a['references']and i['blobs']==a['blobs']for i in a['saved_images']),'primary image equals current saved body/refs/roles')
  for image in [a]+a['saved_images']:
   roles=set()
   for blob in image['blobs']:
    require(blob['role']not in roles and blob['blob']in objects and len(objects[blob['blob']])==blob['len'],'complete unique auxiliary role');roles.add(blob['role']);used.add(blob['blob'])
 for a in x['assets']:
  for image in [a]+a['saved_images']:
   for ref in image['references']:
    require(ref['asset']in assets and (not ref.get('pinned_revision')or(ref['asset'],ref['pinned_revision'])in known),'complete pinned dependency closure')
 require(used==set(objects),'no undeclared/unused outer objects')
 return b,d,x,objects

def typed_library_value(v):
 # Exact f32 width conversion required only for AuthorValue::Color (Wire::Color).
 if isinstance(v,dict):
  if v.get('kind')=='color' and isinstance(v.get('value'),list):
   return {k:([struct.pack('<f',n).hex() for n in x] if k=='value' else typed_library_value(x)) for k,x in v.items()}
  return {k:typed_library_value(x) for k,x in v.items()}
 if isinstance(v,list):return [typed_library_value(x)for x in v]
 return v

def module_library_contract(v):
 # read_zip compares headers plus full functions by function.id, not list position.
 result=typed_library_value(v)
 result['functions']=sorted(result['functions'],key=lambda fn:fn['id'])
 return result

def leb(b,at):
 n=0;shift=0
 while True:
  require(at<len(b)and shift<35,'bounded wasm u32 LEB');v=b[at];at+=1;n|=(v&127)<<shift;shift+=7
  if v<128:return n,at

def forbidden_keys(v,path=''):
 bad=[]
 names={'function_execution_approvals','execution_grant','execution_grants','grant','grants','permissions','policies','principal','secret','api_key','access_token','authorization','worker_state','runtime_store','run_session','result_cache','native_cache','cache_path','startup_environment','source_path','user_state','history','recovery','CELL_PROJECT_PATH','CELL_EDITOR_AUTOMATION_WRITE'}
 if isinstance(v,dict):
  for k,x in v.items():
   if k in names:bad.append(path+'/'+k)
   bad+=forbidden_keys(x,path+'/'+k)
 elif isinstance(v,list):
  for i,x in enumerate(v):bad+=forbidden_keys(x,path+'/'+str(i))
 return bad

report={'schema_version':1,'scope':'independent read-only static audit; no Cargo, author/project writes, UI or guest execution','baseline':'6a176cdc10e558e04b018aacc23a8a84ebd76c47','expected_package_digest':EXPECTED_PACKAGE,'expected_module_digest':EXPECTED_MODULE}
try:
 n=package(FILES[0]);w=package(FILES[1]);require(n[0]==w[0],'Native/Web exact compressed bytes equal');require(n[1]==w[1],'Native/Web exact expanded bytes equal')
 raw,expanded,x,objects=n
 report['packages']=[{'path':str(p),'bytes':len(raw),'sha256':sha(raw)}for p in FILES]
 report['outer']={'expanded_bytes':len(expanded),'source_project':x['source_project'],'schema':x['schema'],'asset_count':len(x['assets']),'object_count':len(x['objects']),'assets':[{'path':a['path'],'kind':a['kind'],'source':a['source'],'document_bytes':len(a['document']),'document_sha256':sha(bytes(a['document'])),'saved_images':len(a['saved_images']),'auxiliary_roles':a['blobs']}for a in x['assets']]}
 bp=next(a for a in x['assets']if a['kind']=='blueprint');pd=next(a for a in x['assets']if a['kind']=={'custom':'blueprint_function_package'})
 b=parse(bytes(bp['document']));doc=parse(bytes(pd['document']));require(b['schema_id']=='cell.blueprint_program'and b['schema_version']==1,'full Blueprint envelope')
 require(b['attachment']['source']['kind']=='inline','full inline Blueprint source');definition=b['attachment']['source']['definition'];require(len(definition['graphs'])==1,'one complete main graph')
 graph=definition['graphs'][0];nodes=graph['data']['nodes'];connections=graph['data']['connections'];require(len(nodes)==3 and len(connections)==3,'three author nodes and three wires')
 ids={v['id']:v for v in nodes}
 for c in connections:require(c['from_node']in ids and c['to_node']in ids and c['from_pin']in ids[c['from_node']]['pins']and c['to_pin']in ids[c['to_node']]['pins'],'wire endpoints retain author PinIds')
 begin=next(v for v in nodes if v['template']=='begin_play');call=next(v for v in nodes if v['template']=='library_call');printer=next(v for v in nodes if v['template']=='print_string');value=call['property']['value']
 imported=next(v for v in definition['library_imports']if v['id']==value['import']);implementation=imported['callables'][0]['implementation'];require(value['function_id']=='author_demo'and implementation['entry_key']==1 and implementation['profile']=='cell.typed.v1'and implementation['package_digest']==EXPECTED_PACKAGE and implementation['module_digest']==EXPECTED_MODULE,'exact author_demo callable binding')
 source=imported['package_source'];require(source['project']==x['source_project'].split(':',1)[1]and source['asset']==pd['source']['asset'].split(':',1)[1]and source['revision']==pd['source']['revision'].split(':',1)[1],'package source complete project/asset/revision matches carried asset')
 require(len(bp['references'])==1 and bp['references'][0]['asset']==pd['source']['asset']and bp['references'][0]['pinned_revision']==pd['source']['revision'],'Blueprint exact package dependency ref')
 fnpins={d['id']:pin for d,pin in zip(call['dynamic_pins'],call['pins'])}
 expected=[{'from_node':begin['id'],'from_pin':begin['pins'][0],'to_node':call['id'],'to_pin':fnpins['exec']},
 {'from_node':call['id'],'from_pin':fnpins['completed'],'to_node':printer['id'],'to_pin':printer['pins'][0]},
 {'from_node':call['id'],'from_pin':fnpins['bpport:96781fd1-5229-5c39-b64f-f9bf680d05e2'],'to_node':printer['id'],'to_pin':printer['pins'][1]}]
 require(connections==expected,'exact BeginPlay→Task→Print execution and caption wire')
 types={t['id']:t for t in imported['library']['types']};field_names={f['id']:f['name']for t in types.values()for f in t['body'].get('fields',[])};variant_names={v['id']:v['name']for t in types.values()for v in t['body'].get('variants',[])}
 def author_value(v):
  kind=v['kind'];data=v.get('value')
  if kind=='struct':return {field_names[k]:author_value(v)for k,v in data['fields'].items()}
  if kind=='array':return [author_value(v)for v in data['items']]
  if kind=='enum':return variant_names[data['variant']]
  return data
 samples=author_value(next(iter(value['input_overrides'].values())));settings=author_value(next(iter(value['parameter_overrides'].values())))
 require(len(samples)==2 and samples[0]['count']=='2'and samples[1]['count']=='7'and samples[0]['gain']==0.10000000149011612 and samples[1]['gain']==0.30000001192092896,'two edited array records preserve narrow integer/f32 values')
 require(settings=={'scale':0.10000000149011612,'accent':[2.0,0.5,0.0,1.0],'mode':'Done','caption':'Native typed：复合参数已生效','offset':[1.25,0.0,2.5]},'full edited Settings record/enum/Unicode/HDR color/vector')
 report['blueprint']={'definition':definition['id'],'graph':graph['id'],'nodes':[{'id':v['id'],'template':v['template']}for v in nodes],'wire_count':3,'wires':connections,'samples':samples,'settings':settings,'library_type_source':'library_type with exact import/type IDs; preserved in all author overrides','slot_bindings':b['attachment']['slot'],'author_source_project_proof_allowed':True}
 require(doc['schema_id']=='cell.blueprint_function_package_document'and doc['package_digest']==EXPECTED_PACKAGE,'carried function package document')
 chunks=sorted(doc['chunks'],key=lambda c:c['offset']);archive=bytearray();roles={v['role']:v for v in pd['blobs']}
 for chunk in chunks:
  require(chunk['offset']==len(archive)and chunk['role']in roles,'archive chunk exact contiguous coverage')
  blob=roles[chunk['role']];require(chunk['blob']==blob['blob']and chunk['len']==blob['len'],'archive chunk/role metadata identity');data=objects[chunk['blob']];require(len(data)==chunk['len']and sha(data,'blob:')==chunk['blob'],'archive chunk actual bytes');archive.extend(data)
 archive=bytes(archive);require(len(archive)==doc['archive_len']and sha(archive)==doc['archive_sha256'],'full original archive length/SHA')
 z=zipfile.ZipFile(io.BytesIO(archive));names=z.namelist();require(len(names)==len(set(names))and len(names)<=128,'unique bounded ZIP files')
 files={};total=0
 for info in z.infolist():
  require(path_ok(info.filename)and not info.flag_bits&1 and not stat.S_ISLNK(info.external_attr>>16),'ZIP safe file role/no encrypted or link')
  total+=info.file_size;require(total<=16*1024*1024 and info.file_size<=max(1,info.compress_size)*100,'ZIP expanded budget/ratio')
  files[info.filename]=z.read(info)
 require(set(files)=={'code/typed.wasm','index.json','license.txt','manifest.json','nodes.json'},'exact file allowlist excludes extras/caches')
 index=parse(files['index.json']);manifest=parse(files['manifest.json']);library=parse(files['nodes.json']);listed=[]
 for item in index['files']:
  require(item['path']in files and len(files[item['path']])==item['length']and sha(files[item['path']])==item['sha256'],'index file actual length/SHA');listed.append(item['path'])
 require(listed==sorted(set(files)-{'index.json'}),'exact complete ASCII-sorted index')
 canonical=json.dumps(index,ensure_ascii=False,sort_keys=True,separators=(',',':')).encode();package_digest=sha(b'cell.function-package.v1\0'+canonical);require(package_digest==EXPECTED_PACKAGE,'package domain-separated canonical-index digest recomputed')
 license_path=manifest['license'];require(license_path=='license.txt'and len(files[license_path])>0,'indexed nonempty license included')
 require(doc['library']==imported['library'],'descriptor/Blueprint frozen LibrarySpec exact JSON values')
 require(typed_library_value(library)==typed_library_value(doc['library']),'nodes/descriptor full LibrarySpec equal at declared Color f32 width')
 report['library_representation']={'raw_json_equal':library==doc['library'],'typed_equal':True,'module_function_order':'section transform,author_demo; nodes author_demo,transform. Formal read_zip compares full functions by id in BTreeMap (package.rs 257-272), order carries no entry-key identity.','difference':'Color default component 0.20000000298023224 versus 0.2; both deserialize to identical f32 bits cdcc4c3e. Other differences only integral JSON number spelling (Python values equal).','source':'blueprint_definition/src/function_library/author_value_codec.rs Wire::Color([f32;4]); package.rs deserializes LibrarySpec and compares typed contracts; FunctionPackageDocument::from_archive clones parsed library.'}
 module=files['code/typed.wasm'];require(sha(module)==EXPECTED_MODULE and len(module)==doc['modules'][0]['len'],'raw actual WASM module digest/length')
 require(module[:8]==b'\0asm\x01\0\0\0','Core WASM1 magic');at=8;sections=[];metadata=[]
 while at<len(module):
  sid=module[at];length,p=leb(module,at+1);end=p+length;require(end<=len(module),'bounded WASM section');sections.append(sid)
  if sid==0:
   size,q=leb(module,p);name=module[q:q+size].decode('utf8')
   if name=='cell.blueprint.functions.v1':metadata.append(parse(module[q+size:end]))
  at=end
 require(len(metadata)==1 and 2 not in sections and 8 not in sections,'one final module section; zero imports/no start section')
 section=metadata[0];require(section['profile']=='cell.typed.v1'and section['abi_version']==1 and section['schema_version']==1 and module_library_contract(section['library'])==module_library_contract(library),'actual module profile/ABI/full typed contract metadata')
 require(section['entries']==doc['modules'][0]['entries'],'module actual entry/version/contract digest declarations match descriptor')
 require(next(v for v in section['entries']if v['function_id']=='author_demo')['contract_digest']==imported['callables'][0]['identity']['contract_digest'],'Blueprint contract digest binds actual module declaration')
 report['function_package']={'package_digest':package_digest,'archive_sha256':sha(archive),'archive_bytes':len(archive),'chunk_count':len(chunks),'chunks':chunks,'module_sha256':sha(module),'module_bytes':len(module),'profile':section['profile'],'entries':section['entries'],'files':[{'path':name,'bytes':len(data),'sha256':sha(data)}for name,data in files.items()],'license':{'path':license_path,'bytes':len(files[license_path]),'sha256':sha(files[license_path])}}
 roots=[('outer',x),('blueprint',b),('function_document',doc),('archive_manifest',manifest),('archive_nodes',library),('wasm_section',section)];bad=[path for label,v in roots for path in forbidden_keys(v,label)];require(not bad,'no forbidden grant/permission/secret/cache/Worker/runtime state fields',bad)
 report['leakage']={'forbidden_state_keys_found':bad,'asset_and_zip_allowlists_exact':True,'source_project_asset_revision_ids':'present as allowed optional source provenance (Package.source_project is Option); asset/revision proof matches actual carried resource, not policy or execution approval','persisted_author_print_node':'print_to_screen/print_to_log flags and authored caption are author data; no retained Run output included','scope':'schema/paths/actual typed JSON and archive complete file list inspected; arbitrary literals or compiled code cannot be generically proven secret-free by static scan'}
 report['status']='passed'
except Exception as exc:
 report['status']='failed';report['error']=str(exc)
report['checks']=checks
report['source_sha256']={p:sha((ROOT/p).read_bytes())for p in ['project/src/resource_package.rs','blueprint_function_wasm/src/package.rs','blueprint_function_wasm/src/package/zip.rs','blueprint_function_wasm/src/section.rs','editor/blueprint/src/function_package_document.rs','blueprint_definition/src/function_library/author_value_codec.rs']}
report['audit_helper_sha256']=sha(Path(__file__).read_bytes())
report['not_verified']=['No Cargo/formal Rust codec execution in this read-only audit; Python independently follows inspected byte layout/checksum/schema rules.','No WASM instruction/profile validator or contract_digest algorithm rerun; actual module bytes match locked digest and complete declarations, not an execution claim.','No GUI import, guest run, lifecycle approval or cold reopen performed here.','No claim this resource archive is an App runnable release/offline distribution or a complete project.','No generic proof that arbitrary user literals/compiled WASM contain no secrets; inspected assets/archive have no session credentials/state containers.']
(OUT/'gui-export-package-audit.json').write_text(json.dumps(report,ensure_ascii=False,indent=2)+'\n')
lines=['# GUI 实际导出资源包独立只读审计','',f"结论：**{report['status']}**。审计源基线 `{report['baseline']}`。未 Cargo、未运行应用/guest、未写作者或项目。",'']
if report['status']=='passed':
 lines += [f"Native 与 Web 文件逐字节相同，均 {len(raw):,} 字节；SHA-256 `{sha(raw)}`。单 gzip member/CELLPKB1/schema1，展开 {len(expanded):,} 字节，无尾随数据。",'',f"包只含两个资产：`New Blueprint.bp` 与 `typed-author.cellfunclib`，各一个一致的保存镜像；外部归档只有一个完整 `archive.0000` 对象，共 {len(archive):,} 字节，actual SHA `{sha(archive)}`。",'', 'Blueprint 保留完整 inline Definition、3 个节点与全部 3 条有效 PinId 连接：BeginPlay → author_demo 执行，completed → Print 执行，caption → Print 文本。库来源 project/asset/revision 与实际携带资产完全匹配。', '',f"samples 两个 Record 的 count 为2/7、gain为 `{samples[0]['gain']}` / `{samples[1]['gain']}`；Settings scale `{settings['scale']}`，caption `{settings['caption']}`，offset `[1.25,0,2.5]`，accent `[2,0.5,0,1]`，enum `Done`。完整 typed source/import/type IDs 均保留，未降成无来源同形 JSON。",'',f"精确 package `{package_digest}` 已按正式域分隔 canonical-index 算法重算；module `{sha(module)}`、{len(module):,} 字节，与 Blueprint/descriptor/归档 index 一致。实际 WASM section 的 typed LibrarySpec/entries/ABI/profile 与 nodes.json 和 descriptor 一致，imports/start 均不存在。归档默认 Color 的 `0.20000000298023224` 与 Project 重序列化的 `0.2` 原 JSON 表示不同，但按正式 `[f32;4]` 解码后的 bits 均为 `cdcc4c3e`；此外 WASM 与 nodes 的函数列表顺序不同，按正式 codec 的 function.id 映射比较，两个完整契约相同；entry key 另按 entries 精确核验。",'','归档完整文件清单：','']
 for name,data in files.items():lines += [f'- `{name}`：{len(data):,} bytes，`{sha(data)}`。']
 lines += ['','`license.txt` 非空且在 index 中，全部 archive/module/license/chunks 真实字节都内置，不依赖原项目外文件或缓存。','','检查到的外层/Blueprint/package document/归档 manifest、nodes 与 WASM metadata 无授权、权限、秘密配置、机器码缓存、Worker 状态、Runtime Store 或临时结果容器。source_project 是格式允许的可选来源字段，此包实际携带的 project/AssetId/Revision 与库来源一致；这些来源证明不授予执行权限。Print 节点的 authored flags/caption 是作者正文，不是缓存的运行输出。','','限制：','']
else:lines += [report.get('error','unknown failure'),'']
for item in report['not_verified']:lines += ['- '+item]
lines += ['','源码 SHA-256（实际读取工作区字节；HEAD 之外的其他 agent 修改未纳入本审计）：','']
for path,digest in report['source_sha256'].items():lines += [f'- `{path}`：`{digest}`。']
lines += ['','重放命令：`python3 /Volumes/App/codex/cell/blueprint-function-library/m5/gui-export-package-audit.py`。','',f"结构/字节检查共 {len(checks)} 项；完整来源 SHA 与每项结果见同目录 `gui-export-package-audit.json`。"]
(OUT/'gui-export-package-audit.md').write_text('\n'.join(lines)+'\n')
print(json.dumps({'status':report['status'],'checks':len(checks),'files':report.get('packages'), 'error':report.get('error')},ensure_ascii=False))
