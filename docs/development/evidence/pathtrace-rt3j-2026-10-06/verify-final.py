import hashlib, json, subprocess, time
from pathlib import Path

q = Path(__file__).resolve().parent
root = q.parents[2]
binary = Path('/Volumes/App/Cell-RT3e-QA/cargo-target/debug/headless')
sha = lambda p: hashlib.sha256(p.read_bytes()).hexdigest()
records = []

def run(name, args, success=True):
    cmd = [str(binary), *args]
    start = time.monotonic()
    with (q / (name + '.log')).open('wb') as log:
        result = subprocess.run(cmd, cwd=root, stdout=log, stderr=subprocess.STDOUT)
    records.append(dict(name=name, command=cmd, binary_sha256=sha(binary), exit=result.returncode,
                        expected_success=success, wall_seconds=time.monotonic()-start))
    (q / 'final-runs.json').write_text(json.dumps(records, indent=2)+'\n')
    assert (result.returncode == 0) == success, name

for prior in json.loads((q / 'fixture-runs.json').read_text()):
    if prior['name'].endswith('-before'):
        continue
    name = prior['name'] + '-final'
    args = prior['command'][1:]
    for flag, value in [('--out', q/(name+'.png')), ('--write-recipe', q/(name+'.json')),
                        ('--capture-npy', q/name)]:
        args[args.index(flag)+1] = str(value)
    run(name, args)
    assert sha(q/(name+'.png')) == sha(q/(prior['name']+'.png'))
    for payload in (q/name).glob('*.npy'):
        assert sha(payload) == sha(q/prior['name']/payload.name), payload

run('strict-replay', ['--recipe', str(q/'cutout-base-final.json'), '--out', str(q/'strict-replay.png'),
                     '--capture-npy', str(q/'strict-replay'), '--write-recipe', str(q/'strict-replay.json')])
for suffix in ['.png', '.json']:
    assert sha(q/('strict-replay'+suffix)) == sha(q/('cutout-base-final'+suffix))
for payload in (q/'strict-replay').glob('*.npy'):
    assert sha(payload) == sha(q/'cutout-base-final'/payload.name)
run('reject-m27', ['--recipe', str(q/'cutout-before.json'), '--out', str(q/'reject-m27.png')], False)
run('reject-unknown-mask', ['--mask-filter','unknown-mask-filter', '--out', str(q/'reject-unknown-mask.png')], False)
assert not (q/'reject-m27.png').exists()
assert not (q/'reject-unknown-mask.png').exists()
(q/'final-verification.json').write_text(json.dumps(dict(
    binary_sha256=sha(binary), four_fixture_png_and_npy_equal_previous=True,
    strict_recipe_png_npy_json_identical=True, old_recipe_and_unknown_profile_rejected_without_output=True,
    metadata_manifests_valid=all(all(sha(q/name/f['path'])==f['sha256'] for f in
        json.loads((q/name/'metadata.json').read_text())['files']) for name in
        ['opaque-endpoint-mip-final','opaque-endpoint-base-final','cutout-mip-final','cutout-base-final','strict-replay'])
),indent=2)+'\n')
print('Four fixtures, strict replay, and two rejection checks passed.')
