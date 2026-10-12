#!/usr/bin/env python3
import pathlib,json,struct,sys,subprocess,tempfile
sys.dont_write_bytecode=True
source=pathlib.Path(__file__).resolve().parent
import argparse,shutil
parser=argparse.ArgumentParser();parser.add_argument('--out',type=pathlib.Path,required=True);args=parser.parse_args();r=args.out.resolve()
if not r.is_relative_to('/Volumes/App/codex'):raise SystemExit('output must be under /Volumes/App/codex')
r.mkdir(parents=True,exist_ok=False)
for name in ['matrix.json','reference.json','gates.json','input.u32le','independent_reference.py','check_capture.py']:shutil.copy2(source/name,r/name)
import independent_reference as o
rows=json.loads((r/'matrix.json').read_text());refs=json.loads((r/'reference.json').read_text());g=json.loads((r/'gates.json').read_text())
def bits(x):return struct.unpack('<I',struct.pack('<f',x))[0]
words=[]
for row,ref in zip(rows,refs):
 sd=tuple(o.f32(v) for v in ref['sample']['direction']);a,e,wo=row['alpha'],row['eta'],row['wo'];bins=ref['sample_bins_f64'];trans=row['selector']>=bins
 ev=(0.,0.) if row['delta'] else o.evaluate(wo,sd,e,a)
 null=(not trans and sd[2]<=0.)or(trans and sd[2]>=0.)
 if null:sp=weight=0.
 elif row['delta']:
  R,T,_,_=o.fresnel(e,wo[2]);q=((1<<24)-bins if trans else bins)/(1<<24);sp=q;weight=(T/(e*e)if trans else R)/q
 else:sp=ev[1];weight=ev[0]*abs(sd[2])/sp if sp else 0.
 words += [*[bits(v)for v in ref['eval']],*[bits(v)for v in ref['macro_F']],*[bits(v)for v in sd],bits(sp),bits(weight),int(trans),int(row['delta']),0,bins,0,0,0,*[bits(v)for v in ev],0,0]
raw=struct.pack('<'+'I'*len(words),*words);(r/'synthetic-capture.u32le').write_bytes(raw)
subprocess.run([sys.executable,str(r/'check_capture.py'),'--raw',str(r/'synthetic-capture.u32le'),'--output',str(r/'synthetic-check.json')],check=True)
# Demonstrate checker rejects real, named mutations in a meaningful nonzero row.
idx=next(i for i,ref in enumerate(refs)if ref['eval'][0]>0.)
mutations={'point_f_times_1_01':(idx*20,bits(refs[idx]['eval'][0]*1.01)),'fault_marker':(11,32),'flipped_delta_flag':(10,1-words[10]),'macro_fresnel_wrong':(3,bits(.1))}
results=[]
for name,(word,value)in mutations.items():
 changed=words[:];changed[word]=value;f=r/(name+'.u32le');f.write_bytes(struct.pack('<'+'I'*len(changed),*changed));out=r/(name+'.json')
 p=subprocess.run([sys.executable,str(r/'check_capture.py'),'--raw',str(f),'--output',str(out)],capture_output=True,text=True);assert p.returncode!=0,name;results.append({'mutation':name,'rejected':True,'errors_count':json.loads(out.read_text())['errors_count']})
(r/'checker-selfcheck.json').write_text(json.dumps({'synthetic_pass':True,'mutations':results,'warning':'synthetic capture is checker selfcheck, never GPU evidence'},indent=2)+'\n')
print(json.dumps(results,indent=2))
