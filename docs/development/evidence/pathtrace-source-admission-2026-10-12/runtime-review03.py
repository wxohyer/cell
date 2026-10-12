from pathlib import Path
import json,hashlib,struct,re,sys,math
q=Path(__file__).parent
sys.path.insert(0,'/Volumes/App/codex/Cell-raytrace-qa/cycles-reference-01')
from read_exr import decode
sha=lambda p:hashlib.sha256(Path(p).read_bytes()).hexdigest()
f=json.loads((q/'final-source-01.json').read_text()); assert all(sha(p)==v for p,v in f.items())
seal=json.loads((q/'binary-01.json').read_text());assert sha(seal['path'])==seal['sha256']
g=json.loads((q/'gpu-results-01.json').read_text());assert len(g)==3
logs={}
for row in g:
 assert row['exit_code']==0 and row['actual_one_test_pass']
 log=q/(row['name']+'-01.log');assert sha(log)==row['log_sha256'];txt=log.read_text()
 assert len(re.findall(r'test result: ok\. 1 passed; 0 failed; 0 ignored;',txt))==1
 logs[row['name']]={'path':str(log),'sha256':sha(log),'actual_one_test_pass':True}
# Historical 96-byte storage reprojected independently onto every old 80-byte field.
root=Path('/Volumes/App/codex/Cell-raytrace-qa/rt6/clearcoat-render/neutral-legacy32/v06a1-01'); hist=[]
for abi in ['Compact4','Extended8']:
 for case in range(4):
  old=root/f'{abi}-{case}-old.bin'; current=root/f'{abi}-{case}-current.bin';wire=root/f'{abi}-{case}-current-storage96.bin'
  w=wire.read_bytes();assert len(w)%96==0
  projected=b''.join(w[i:i+80]for i in range(0,len(w),96))
  assert projected==current.read_bytes()==old.read_bytes(),(abi,case)
  counts=[struct.unpack_from('<4I',projected,i+16)for i in range(0,len(projected),80)]
  hist.append({'abi':abi,'case':case,'pixel_records':len(w)//96,'storage_stride':96,'legacy_stride':80,'raw_fields_bitwise_equal':True,'different_bytes':0,'maximum_ulp':0,'sample_count_values':sorted(set(c[0]for c in counts)),'epoch_values':sorted(set(c[1] for c in counts)),'invalid_count_sum':sum(c[2] for c in counts),'flags_values':sorted(set(c[3] for c in counts)),'old_sha256':sha(old),'current_fields_sha256':sha(current),'wire_sha256':sha(wire)})
# Independent uncompressed FLOAT decoder; original preregistered mirror 64SPP gate.
pre=json.loads((q/'mirror/mirror-preregistered.json').read_text()); gate=pre['gate']
gate_path=Path('/Volumes/App/codex/Cell-raytrace-qa/cycles-reference-02-mirror/pre-reference-gates-01.json');assert sha(gate_path)==pre['gate_sha256']
assert gate['reference_and_Cell_max_abs_gate']==3e-7 and gate['size']==[64,64] and gate['spp']==64
project=Path(pre['identity']['project']); actual={str(p.relative_to(project)):sha(p)for p in sorted(project.rglob('*'))if p.is_file()};assert actual==pre['source_project_files']
prior=json.loads((q.parent/'v05p/mirror-observed-02/current-mirror-proof.json').read_text());prior_sha={r['abi']:r['image_sha256']for r in prior['rows']}
mirrors=[]
for abi in ['compact4','extended8']:
 out=q/'mirror'/f'mirror-{abi}-01';data=decode(out/'image.exr');report=json.loads((out/'report.json').read_text())
 assert [data['width'],data['height']]==gate['size']
 err=max(abs(p[c]-gate['expected_RGB'][c])for p in data['pixels']for c in range(3))
 assert err<=3e-7 and all(p[3]==1 and all(math.isfinite(v) and v >= 0 for v in p) for p in data['pixels'])
 assert report['completed_spp']==report['min_spp']==report['max_spp']==64 and report['invalid_samples']==0 and report['gpu_pending_frames']==0 and report['gpu_validation_verified']
 assert report['actual_abi']==report['requested_abi']==abi and report['display_transform_applied'] is False
 assert sha(out/'image.exr')==report['image_sha256']==prior_sha[abi]
 mirrors.append({'abi':abi,'pixels_checked':len(data['pixels']),'max_abs':err,'original_gate':3e-7,'spp':64,'image_sha256':sha(out/'image.exr'),'same_as_v05p':True,'report_sha256':sha(out/'report.json')})
assert mirrors[0]['image_sha256']==mirrors[1]['image_sha256']
# Parse only the five fresh source dirs explicitly printed by this exact execution.
txt=(q/'emissive-gpu-01.log').read_text(); fixtures=re.findall(r'formal-emissive ([a-z0-9-]+): fixture=(\S+) project=',txt);assert len(fixtures)==5
endpoint=[]
f32bits=lambda v: struct.unpack('<I',struct.pack('<f',v))[0]
for label,name in fixtures:
 path=Path(name);glb=path/'source.glb';raw=glb.read_bytes();magic,version,length=struct.unpack_from('<III',raw);assert magic==0x46546c67 and version==2 and length==len(raw)
 jslen,jstype=struct.unpack_from('<II',raw,12);assert jstype==0x4e4f534a;source=json.loads(raw[20:20+jslen]);material=source['materials'][0]
 factor=material['emissiveFactor'];strength=material['extensions']['KHR_materials_emissive_strength'].get('emissiveStrength',1)
 expected=[f32bits(v*strength)for v in factor]+[f32bits(1.)]
 evidence=json.loads((path/'endpoint-evidence.json').read_text());assert len(evidence)==2
 pair=[]
 for row in evidence:
  abi=row['abi'];assert abi in ['compact4','extended8'] and row['case']==label
  report_path=Path(row['report_path']);assert report_path.parent==path/abi
  image=report_path.parent/'image.exr';report=json.loads(report_path.read_text());data=decode(image)
  assert data['width']==data['height']==16 and len(data['pixels'])==256
  assert all([f32bits(v)for v in p]==expected for p in data['pixels']),(label,abi)
  assert row['expected_rgba_f32_bits']==expected and row['maximum_endpoint_ulp']==0
  assert sha(image)==row['image_sha256']==report['image_sha256'];assert row['source_sha256']=='blob:'+sha(glb)
  assert report['gpu_backend']=='Metal' and report['requested_abi']==report['actual_abi']==abi
  assert report['completed_spp']==report['min_spp']==report['max_spp']==1 and report['mean_spp']==1 and report['invalid_samples']==0 and report['gpu_pending_frames']==0
  assert report['gpu_validation_verified'] and report['gpu_error_scopes_verified']==['validation','out_of_memory','internal']
  assert report['display_transform_applied'] is False and report['image_color_space']=='scene-linear-rec709' and report['image_alpha_encoding']=='associated'
  pair.append(sha(image));endpoint.append({'case':label,'abi':abi,'pixels_checked':256,'maximum_ulp':0,'independent_expected_rgba_bits':expected,'source_factor':factor,'source_strength':strength,'source_glb_sha256':sha(glb),'image_sha256':sha(image),'report_sha256':sha(report_path),'directory':str(path),'spp':1,'invalid_samples':0,'pending_frames':0})
 assert pair[0]==pair[1]
assert sum(x['pixels_checked']for x in endpoint)==2560
# Actual pending/cancel/admission/error tests reached terminal; original assertions kept in source.
pendingtxt=(q/'pending-cancel-gpu-01.log').read_text();assert 'cli_render_shared_job_gpu_png_two_abis_and_pending_cancel ... ok' in pendingtxt
result={'schema':'cell.v06a1.independent-runtime-review.v2','read_only_postprocessing':True,'reviewer_gpu_or_cargo_executed':False,'source12_rs_exact':True,'diagnostic_index_correction':{'previous_artifacts_preserved':True,'previous_review':'runtime-review02','count_layout':['sample','epoch','invalid','flags'],'old_error':'invalid_count_sum selected count[1] epoch','correct_field':'invalid_count_sum selects count[2] invalid','raw_bitwise_equality_affected':False},'binary':seal,'gpu_terminal_logs':logs,'history_pairs':hist,'history_pair_count':8,'history_projected_fields_all_equal':True,'mirror':mirrors,'mirror_project_files_unchanged':True,'mirror_preregistered_gate_sha256':pre['gate_sha256'],'mirror_original_analytic_not_whole_bias_proof':True,'emissive_endpoints':endpoint,'emissive_pixels_checked':2560,'emissive_gpu_jobs':10,'endpoint_zero_ulp':True,'pending_cancel_original_gpu_test_passed':True,'decoder':{'path':'/Volumes/App/codex/Cell-raytrace-qa/cycles-reference-01/read_exr.py','sha256':sha('/Volumes/App/codex/Cell-raytrace-qa/cycles-reference-01/read_exr.py')},'limits':['Pure posthoc reads/calculation only, no new GPU execution','64SPP normal mirror and singleSPP emission are bounded analytic endpoints, not fullbias/quality proof','FullVeach/RT5/RT0-RT9 notgranted','11 RendererManaged Missing inclProvider/catalog/publicescape/nativecallback/SDK tails remain open'],'source_drift_after_review':[p for p,v in f.items()if sha(p)!=v]}
assert not result['source_drift_after_review']
(q/'runtime-review03.json').write_text(json.dumps(result,ensure_ascii=False,indent=2)+'\n')
(q/'runtime-review03.md').write_text('''# V06a.1 原运行门的独立后处理复核

本次只读取Root实际完成的原件和日志；不运行Cargo/GPU，不编辑源码。保留runtime-review02原件，本03只修正历史诊断取下标：count依次为sample/epoch/invalid/flags，invalid_count_sum使用count[2]；02误取count[1] epoch。8对全部80字节逐byte等价不受该诊断字段错误影响。

- final-source12个Rust文件SHA与当前源精确相同；正式CLI封存binary SHA重算一致。
- Root历史/emissive/pendingcancel三项各实际1test通过、exit0，原日志SHA一致。
- 历史2 ABI×4 case共8对：独立按每96byte存储record前80byte重投影，全部等于当前80字段文件及旧kernel原件，0不同byte/0 ULP；不是忽略count/guides字段的beauty比较。
- 原64²/64SPP正常镜面：两ABI共8192pixel重算maxAbs=2.384185793236071e-8≤原3e-7；alpha=1/finite/invalid0/pending0/validation=true。完整EXR两ABI字节一致且与V05P observed02 SHA相同，源project全部文件仍与preregister逐SHA一致。
- 本轮日志明确打印的5个fresh GLB fixture×两ABI，共10EXR/2560pixel：从真实GLB重新解读factor与默认/显式strength，独立f64乘积再窄一次f32，逐RGBA bits全部0 ULP。SourceGLB/SHA、图像/报告SHA、实际ABI/Metal、三scope、min/max/mean/completed1SPP、invalid0/pending0全部一致。两ABI各case全EXR字节相同。
- 实际pendingcancel/admission/error回归保持原源码断言并已终态通过；后处理不再模拟取消或制造时序。

完整数据、原件路径、hash、samplecount值与报告检查见同名JSON。原独立uncompressed FLOAT EXR reader与Rust test decoder不同实现，reader SHA记录。

这些是正常镜面/直接发光源的限定解析端点和原历史字段回归；单SPP不替代64mirror/8seed/16–64–256质量门，不授完整Veach、RT5或全RT0–RT9。11项managed CPU Missing和Windows/Linux/Web实际运行仍独立开放。\n''')
print(json.dumps({'history_pairs':8,'endpoints':2560,'mirror_max_abs':mirrors[0]['max_abs'],'source_drift':result['source_drift_after_review'],'review_sha256':sha(q/'runtime-review03.json')}))
