import hashlib,json
from pathlib import Path
import numpy as np
q=Path(__file__).resolve().parent;rows={};h=lambda p:hashlib.sha256(p.read_bytes()).hexdigest()
for fixture in ['opaque-endpoint','cutout']:
 for mode in ['before','mip','base']:
  name=fixture+'-'+mode;p=q/name;a=np.load(p/'beauty-rgba.npy');alpha=a[:,:,3];center=alpha[16:112,16:112];meta=json.loads((p/'metadata.json').read_text());rows[name]={'shape':list(a.shape),'spp_min':int(np.load(p/'samples.npy').min()),'coverage_area':float(alpha.sum()),'center_min_alpha':float(center.min()),'center_mean_alpha':float(center.mean()),'center_max_alpha':float(center.max()),'png_sha256':h(p.with_suffix('.png')),'payload_hashes_valid':all(h(p/x['path'])==x['sha256'] for x in meta['files'])}
(q/'fixture-observations.json').write_text(json.dumps(rows,indent=2)+'\n');print(json.dumps(rows,indent=2))
