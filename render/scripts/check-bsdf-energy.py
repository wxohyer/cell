"""Independent f64 NDF quadrature vs the production VNDF-generated LUT.

Run with a NumPy Python. Gauss-Legendre polar quadrature uses the analytic
GGX projected-NDF CDF, not production VNDF sampling. Uniform azimuth trapezoids.
The exact white-furnace reference is one, not another high-SPP render.
"""
from pathlib import Path
import argparse, json, re
import numpy as np

parser = argparse.ArgumentParser()
parser.add_argument('--out', type=Path, required=True)
parser.add_argument('--polar', type=int, default=512)
parser.add_argument('--azimuth', type=int, default=2048)
parser.add_argument('--pair', type=float, nargs=2, help='roughness cosine; convergence check')
args = parser.parse_args()
path = Path(__file__).resolve().parents[1] / 'src/pathtrace/bsdf_energy_data.rs'
rows = re.findall(r'^\s*\[([^\]]+)\],$', path.read_text(), re.M)
N = int(np.sqrt(len(rows)))
table = np.array([[float(v) for v in row.split(',')] for row in rows]).reshape(N, N, 4)

nodes, weights = np.polynomial.legendre.leggauss(args.polar)
q, weight = (nodes[:, None]+1)/2, weights[:, None]/2
phi = 2*np.pi*(np.arange(args.azimuth)[None, :]+.5)/args.azimuth
cp, sp = np.cos(phi), np.sin(phi)
mu_nodes = np.geomspace(1e-6, 1., N)
def lookup(rough, mu):
    row = np.log2(max(rough*rough,.001)/.001)/np.log2(1000)*(N-1); r = min(int(row), N-2)
    col = np.log2(max(mu,1e-6)/1e-6)/np.log2(1e6)*(N-1); c = min(int(col), N-2)
    t = np.clip((mu-mu_nodes[c])/(mu_nodes[c+1]-mu_nodes[c]), 0, 1)
    return (1-(row-r))*((1-t)*table[r,c]+t*table[r,c+1])+(row-r)*((1-t)*table[r+1,c]+t*table[r+1,c+1])

def ndf_integral(rough, mu):
    alpha = max(rough*rough, .001)
    hz = np.sqrt((1-q)/(1+(alpha*alpha-1)*q))
    hx = np.sqrt(np.maximum(0,1-hz*hz))*cp
    voh = np.sqrt(1-mu*mu)*hx+mu*hz
    nol = 2*voh*hz-mu
    gi = np.where(nol>0, 2*np.maximum(nol,0)/(np.maximum(nol,0)+np.sqrt(alpha*alpha+(1-alpha*alpha)*nol*nol)), 0)
    gv = 2*mu/(mu+np.sqrt(alpha*alpha+(1-alpha*alpha)*mu*mu))
    ratio = np.where((voh>0)&(nol>0), gv*gi*voh/(mu*hz), 0)
    return np.array([np.sum(weight*ratio)/args.azimuth, np.sum(weight*ratio*np.clip(1-voh,0,1)**5)/args.azimuth])

def old_diffuse(mu):
    # Integral of (1-F(wo.h))/pi under cosine hemisphere sampling, alpha-independent.
    nz = (nodes[:,None]+1)/2
    nx = np.sqrt(1-nz*nz)*cp
    wo_dot_wi = np.sqrt(1-mu*mu)*nx+mu*nz
    voh = np.sqrt(np.maximum(0,(1+wo_dot_wi)/2))
    return np.sum(weight*2*nz*(1-(.04+.96*(1-voh)**5)))/args.azimuth

cases = []
for rough in ([args.pair[0]] if args.pair else [.032,.046875,.078125,.109375,.140625,.203125,.3,.453125,.6,.703125,.859375,1.]):
    for mu in ([args.pair[1]] if args.pair else [.0002,.0007,.001,.002,.003,.007,.01,.02,.05,.1,.3,.5,1.]):
        actual = ndf_integral(rough,mu)
        e = lookup(rough,mu)
        before_conductor = actual[0]
        before_dielectric = .04*actual[0]+.96*actual[1]+old_diffuse(mu)
        after_conductor = 1+actual[0]-e[0]
        after_dielectric = 1+.04*(actual[0]-e[0])+.96*(actual[1]-e[1])
        cases.append({'roughness':rough,'cosine':mu,'actual_single_unit_and_schlick':actual.tolist(),
                      'lut':e.tolist(),'unit_lut_error':float(actual[0]-e[0]),
                      'schlick_lut_error':float(actual[1]-e[1]),
                      'before_white_conductor':float(before_conductor),'before_white_dielectric':float(before_dielectric),
                      'after_white_conductor':float(after_conductor),'after_white_dielectric':float(after_dielectric)})
result = {'method':f'f64 independent GGX projected-NDF CDF; {args.polar}-point Gauss-Legendre polar, {args.azimuth} uniform azimuth; uncorrelated Smith G1*G1. No production VNDF proposal or GPU implementation. Exact lossless white reference=1. LUT one-sided grazing node1e-6.',
          'cases':cases, 'max_abs_unit_error':max(abs(c['unit_lut_error']) for c in cases),
          'max_abs_schlick_error':max(abs(c['schlick_lut_error']) for c in cases),
          'worst_unit_case':max(cases,key=lambda c:abs(c['unit_lut_error'])),
          'worst_before_dielectric':max(cases,key=lambda c:c['before_white_dielectric'])}
args.out.write_text(json.dumps(result, indent=2)+'\n')
print(json.dumps({k:v for k,v in result.items() if k!='cases'},indent=2))
