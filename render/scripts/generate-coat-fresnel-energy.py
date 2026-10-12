"""Deterministic exact dielectric Fresnel SS-GGX albedo for IOR 1.5 PBR coat.

E/R use uncorrelated Smith G1(incoming) under the existing VNDF proposal.
R integrates exact dielectric Fresnel at fixed admitted IOR 1.5. Nodes and decimal-to-f32 output contract
match the historical uncorrelated table; that table remains unchanged.
Use --output under /Volumes/App/codex for sampling/inspection artifacts.
"""
import argparse
import importlib.util
from pathlib import Path
spec = importlib.util.spec_from_file_location('energy_format', Path(__file__).with_name('generate-bsdf-energy.py'))
formatter = importlib.util.module_from_spec(spec)
spec.loader.exec_module(formatter)
N, SAMPLES = formatter.N, formatter.SAMPLES
TARGET = Path(__file__).resolve().parents[1] / 'src/pathtrace/bsdf_coat_fresnel_energy_data.rs'

def generate_table():
    import numpy as np

    u = (np.arange(SAMPLES, dtype=np.float64) + .5) / SAMPLES
    bits = np.arange(SAMPLES, dtype=np.uint32)
    rev = np.zeros(SAMPLES, dtype=np.uint32)
    for _ in range(16):
        rev = (rev << 1) | (bits & 1)
        bits >>= 1
    phi = 2 * np.pi * (rev.astype(np.float64) + .5) / SAMPLES
    disk_x, disk_y = np.sqrt(u) * np.cos(phi), np.sqrt(u) * np.sin(phi)
    mu = np.geomspace(1e-6, 1., N)
    alpha_nodes = np.geomspace(.001, 1., N)
    table = np.empty((N, N, 4), dtype=np.float64)
    for row in range(N):
        alpha = alpha_nodes[row]
        for col, cosine in enumerate(mu):
            cosine = max(cosine, 1e-6)  # one-sided limit, not a sampled zero cosine
            wo = np.array([np.sqrt(1-cosine*cosine), 0, cosine])
            v = np.array([alpha*wo[0], 0, wo[2]])
            v /= np.sqrt(np.sum(v*v))
            t1 = np.array([0., 1., 0.])
            t2 = np.cross(v, t1)
            y = (1-(1+v[2])/2)*np.sqrt(1-disk_x**2) + (1+v[2])/2*disk_y
            z = np.sqrt(np.maximum(0, 1-disk_x**2-y**2))
            h = disk_x[:, None]*t1 + y[:, None]*t2 + z[:, None]*v
            h[:, :2] *= alpha
            h /= np.sqrt(np.sum(h*h, axis=1))[:, None]
            voh = h[:, 0]*wo[0] + h[:, 2]*wo[2]
            wi = 2*voh[:, None]*h - wo
            nol = np.maximum(wi[:, 2], 0)
            t_i = np.sqrt(alpha*alpha+(1-alpha*alpha)*nol*nol)
            g = 2*nol/(nol+t_i)
            c = np.clip(voh, 0., 1.)
            # Air -> eta 1.5. No total internal reflection on this outer side.
            transmitted = np.sqrt(1.-(1.-c*c)/2.25)
            rs = (c-1.5*transmitted)/(c+1.5*transmitted)
            rp = (1.5*c-transmitted)/(1.5*c+transmitted)
            F = .5*(rs*rs+rp*rp)
            table[row, col, :2] = [np.mean(g), np.mean(g*F)]
        avg = table[row, 0, :2]*mu[0]**2
        for col in range(N-1):
            a, b = mu[col:col+2]
            slope = (table[row, col+1, :2]-table[row, col, :2])/(b-a)
            avg += table[row, col, :2]*(b*b-a*a) + 2*slope*((b**3-a**3)/3-a*(b*b-a*a)/2)
        table[row, :, 2:] = avg
    assert np.all(np.isfinite(table)) and np.all((table >= 0) & (table <= 1))

    return table


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--output', type=Path, default=TARGET)
    parser.add_argument('--reemit', type=Path)
    args = parser.parse_args()
    pixels = (formatter.read_existing_table(args.reemit) if args.reemit else generate_table().reshape(-1, 4))
    text = formatter.emit_table(pixels).replace('generate-bsdf-energy.py', 'generate-coat-fresnel-energy.py').replace('E(F=1), E(Schlick basis), their cosine-weighted hemisphere averages.', 'E(F=1), R(exact dielectric IOR=1.5), their cosine-weighted hemisphere averages.')
    args.output.write_text(text)
    print(f'{args.output}: {N*N*4*4} bytes; {SAMPLES} deterministic VNDF samples/node')
if __name__ == '__main__':
    main()
