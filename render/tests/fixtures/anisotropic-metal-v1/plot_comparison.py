"""Static scientific diagnostic; input values remain scene-linear.
Usage: python plot_comparison.py COMPARISON_JSON OUTPUT_PNG
Matplotlib/NumPy are task-local analysis dependencies.
"""
import json,sys
from pathlib import Path
import matplotlib
matplotlib.use('Agg')
import matplotlib.pyplot as plt
import numpy as np
d=json.loads(Path(sys.argv[1]).read_text());rows=d['rows'];x=np.arange(len(rows));fig,(ax,bx)=plt.subplots(1,2,figsize=(14,5),gridspec_kw={'width_ratios':[3,1]})
for offset,values,label,color in [(-.25,[r['cell_full_ms_mean']for r in rows],'Cell directional MS','#4384cd'),(0,[r['models']['GGX']['mean']for r in rows],'Cycles GGX SS','#dbaa4b'),(.25,[r['models']['MULTI_GGX']['mean']for r in rows],'Cycles Multi-GGX','#63a873')]:ax.bar(x+offset,values,.23,label=label,color=color)
ax.set_xticks(x,[r['case'].replace('_','\n')for r in rows],rotation=30,ha='right');ax.set_ylabel('Mean scene-linear radiance');ax.set_title('Matched plane / offset rectangle / F=1 / shared alpha axes');ax.legend(fontsize=9);ax.grid(axis='y',alpha=.2)
f=d['furnace'];vals=[sum(r['mean']for r in f['Cell_full_MS'])/len(f['Cell_full_MS']),f['cycles']['GGX']['mean'],f['cycles']['MULTI_GGX']['mean']];bx.bar(range(3),vals,color=['#4384cd','#dbaa4b','#63a873']);bx.axhline(1,color='#a34a4a',ls='--');bx.set_ylim(.94,1.005);bx.set_xticks(range(3),['Cell\nMS','Cycles\nGGX','Cycles\nMulti']);bx.set_title('White furnace / normal view');bx.grid(axis='y',alpha=.2)
for i,v in enumerate(vals):bx.text(i,v+.001,f'{v:.6f}',ha='center',fontsize=9)
fig.suptitle('Different MS models: absolute differences are diagnostic, not pixel-equivalence gates',fontsize=11);fig.tight_layout();fig.savefig(sys.argv[2],dpi=160)
