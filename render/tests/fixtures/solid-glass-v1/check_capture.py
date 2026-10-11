#!/usr/bin/env python3
"""Strict independent actual-direction checker for solid dielectric 3/5 codec."""
import pathlib,json,struct,math,sys,argparse,hashlib
sys.dont_write_bytecode=True
import independent_reference as o
r=pathlib.Path(__file__).resolve().parent
p=argparse.ArgumentParser();p.add_argument('--raw',required=True);p.add_argument('--output',required=True);args=p.parse_args()
g=json.loads((r/'gates.json').read_text());rows=json.loads((r/'matrix.json').read_text());refs=json.loads((r/'reference.json').read_text())
raw=pathlib.Path(args.raw).read_bytes()
# Output header is optional only when producer explicitly saved pure row buffer;
# this is structural byte length disambiguation, not adaptive numeric semantics.
if len(raw)==16+len(rows)*80:
 header=struct.unpack('<4I',raw[:16]);assert header==(len(rows),3,5,g['codec_magic']),header;raw=raw[16:]
assert len(raw)==len(rows)*80,(len(raw),len(rows)*80)
errors=[];max_rel={};notes={'sample_nulls':0,'sample_reflections':0,'sample_transmissions':0,'delta_samples':0,'bins_differ_f64':0}
def near(i,name,actual,expected,direction=False):
 if not math.isfinite(actual):errors.append([i,name,'nonfinite',actual]);return
 if expected==0.:
  if actual!=0.:errors.append([i,name,'expected exact zero',actual])
  return
 gap=abs(actual-expected);rel=gap/abs(expected);max_rel[name]=max(max_rel.get(name,0.),rel)
 tol=g['direction_absolute'] if direction else g['absolute']+g['relative']*abs(expected)
 if gap>tol:errors.append([i,name,actual,expected,gap,tol])
def bf(w):return struct.unpack('<f',struct.pack('<I',w))[0]
for i,(row,ref) in enumerate(zip(rows,refs)):
 w=struct.unpack('<20I',raw[i*80:(i+1)*80]);f,pdf,R,T=map(bf,w[:4]);sd=tuple(map(bf,w[4:7]));sp=bf(w[7]);weight=bf(w[8]);trans,delv,fault=w[9:12];bins=w[12];af,ap=map(bf,w[16:18])
 a,e,wo,wi=[row[k] for k in ('alpha','eta','wo','wi')]
 for name,actual,expected in [('f',f,ref['eval'][0]),('pdf',pdf,ref['eval'][1]),('macro_R',R,ref['macro_F'][0]),('macro_T',T,ref['macro_F'][1])]:near(i,name,actual,expected)
 if fault!=0:errors.append([i,'fault',fault,0])
 if delv!=int(row['delta']):errors.append([i,'delta',delv,int(row['delta'])])
 expected_trans=row['selector']>=bins
 if trans!=int(expected_trans):errors.append([i,'selector actual PMF consistency',trans,int(expected_trans)])
 if bins>(1<<24):errors.append([i,'bins out of range',bins])
 gap=abs(bins-ref['sample_bins_f64'])
 if gap:notes['bins_differ_f64']+=1
 if gap>g['bins_vs_f64_absolute']:errors.append([i,'actual bins vs independent Fresnel',bins,ref['sample_bins_f64'],gap])
 for j in range(3):near(i,f'direction{j}',sd[j],ref['sample']['direction'][j],True)
 if not all(math.isfinite(v) for v in sd):continue
 if abs(sum(x*x for x in sd)-1.)>2**-14:errors.append([i,'sample direction norm',sum(x*x for x in sd)])
 # independently evaluate the actual GPU direction, preserving raw f32 input
 ev=(0.,0.) if row['delta'] else o.evaluate(wo,sd,e,a)
 near(i,'actual_direction_f',af,ev[0]);near(i,'actual_direction_pdf',ap,ev[1])
 null=(not expected_trans and sd[2]<=0.) or (expected_trans and sd[2]>=0.)
 if null:
  notes['sample_nulls']+=1;near(i,'null_pdf',sp,0.);near(i,'null_weight',weight,0.);continue
 if expected_trans:notes['sample_transmissions']+=1
 else:notes['sample_reflections']+=1
 if row['delta']:
  notes['delta_samples']+=1
  # Actual u24 bins are producer evidence; physical Fresnel is independently
  # recomputed from the exact input, not replaced by the PMF.
  RF,TF,ct,tir=o.fresnel(e,wo[2]);q=((1<<24)-bins if expected_trans else bins)/(1<<24)
  expected_w=(TF/(e*e) if expected_trans else RF)/q
  near(i,'delta_pdf',sp,q);near(i,'delta_weight',weight,expected_w)
 else:
  near(i,'sample_pdf',sp,ev[1]);expected_w=ev[0]*abs(sd[2])/ev[1] if ev[1]>0. else 0.
  near(i,'sample_weight',weight,expected_w)
 if any(w[k]!=0 for k in (13,14,15,18,19)):errors.append([i,'reserved output nonzero'])
result={'codec':'3 vec4 input / 5 vec4 output','rows':len(rows),'raw_sha256':hashlib.sha256(pathlib.Path(args.raw).read_bytes()).hexdigest(),'input_sha256':hashlib.sha256((r/'input.u32le').read_bytes()).hexdigest(),'errors_count':len(errors),'errors':errors,'maximum_relative_residuals':max_rel,'notes':notes,'gate_status':'pass' if not errors else 'fail','scope':'actual GPU helper values only; not full material ABI/medium/path or Cycles image proof'}
pathlib.Path(args.output).write_text(json.dumps(result,indent=2,allow_nan=False)+'\n');print(json.dumps({k:result[k] for k in ('rows','errors_count','gate_status','notes')},indent=2));sys.exit(bool(errors))
