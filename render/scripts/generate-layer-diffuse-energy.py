"""Joint diffuse normalization for the scalar PBR clearcoat layer.

The three rough-base channels integrate (E, E-B, 1-E)*Tc over cosine.
The fourth integrates the smooth-base Schlick complement times Tc. Base/coat
alpha nodes match their existing tables. Source coefficients are the actual
f32 tables; products of the piecewise-linear directional functions integrate
exactly per interval. This models internal diffuse return, not specular return.
"""
import argparse
import importlib.util
import struct
from pathlib import Path
spec = importlib.util.spec_from_file_location('energy_format', Path(__file__).with_name('generate-bsdf-energy.py'))
formatter = importlib.util.module_from_spec(spec)
spec.loader.exec_module(formatter)
N = formatter.N
ROOT = Path(__file__).resolve().parents[1] / 'src/pathtrace'
TARGET = ROOT / 'bsdf_layer_diffuse_energy_data.rs'

def read_f32_table(path):
    # Rust shortest literals denote f32, not the f64 value of their text.
    return [struct.unpack("<4f", struct.pack("<4f", *row))
            for row in formatter.read_existing_table(path)]

def generate_table():
    import numpy as np
    base = np.array(read_f32_table(ROOT / 'bsdf_correlated_energy_data.rs'), dtype=np.float64).reshape(N,N,4)
    coat = np.array(read_f32_table(ROOT / 'bsdf_coat_fresnel_energy_data.rs'), dtype=np.float64).reshape(N,N,4)
    mu = np.geomspace(1e-6, 1., N)
    a, delta = mu[:-1], np.diff(mu)
    v0 = 1.-coat[:,:-1,1]
    vs = (coat[:,:-1,1]-coat[:,1:,1])/delta
    # Positive-node Gauss integrates the degree-seven smooth polynomial product.
    gx, gw = np.polynomial.legendre.leggauss(8)
    m = a[:,None]+delta[:,None]*(gx+1.)/2.
    complement = m*(5.+m*(-10.+m*(10.+m*(-5.+m))))
    smooth = np.sum((v0[:,:,None]+vs[:,:,None]*(m-a[:,None])) * (m*complement*delta[:,None]*gw), axis=(1,2))
    # The table's constant Tc extension below its first node is retained.
    smooth += (1.-coat[:,0,1]) * (10./3.*mu[0]**3-5.*mu[0]**4+4.*mu[0]**5-5./3.*mu[0]**6+2./7.*mu[0]**7)
    table = np.empty((N,N,4),dtype=np.float64)
    for row in range(N):
        functions = [base[row,:,0], base[row,:,0]-base[row,:,1], 1.-base[row,:,0]]
        for c,u in enumerate(functions):
            u0=u[:-1];us=np.diff(u)/delta
            A=u0*v0;B=u0*vs+us*v0;C=us*vs
            integral=A*(2*a*delta+delta**2)+B*(a*delta**2+2./3.*delta**3)+C*(2./3.*a*delta**3+.5*delta**4)
            table[row,:,c]=u[0]*(1.-coat[:,0,1])*mu[0]**2+np.sum(integral,axis=1)
        table[row,:,3]=smooth
    assert np.all(np.isfinite(table)) and np.all((table>=0)&(table<=1))
    return table

def main():
    p=argparse.ArgumentParser(description=__doc__);p.add_argument('--output',type=Path,default=TARGET);p.add_argument('--reemit',type=Path);args=p.parse_args()
    pixels=formatter.read_existing_table(args.reemit) if args.reemit else generate_table().reshape(-1,4)
    text=formatter.emit_table(pixels).replace('generate-bsdf-energy.py','generate-layer-diffuse-energy.py').replace('E(F=1), E(Schlick basis), their cosine-weighted hemisphere averages.','Joint cosine integrals (E*Tc, (E-B)*Tc, (1-E)*Tc, SchlickComplement*Tc).')
    args.output.write_text(text);print(f'{args.output}: {N*N*4*4} bytes')
if __name__=='__main__':main()
