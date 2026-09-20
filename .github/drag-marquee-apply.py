from pathlib import Path
import base64, hashlib, json, lzma, subprocess, sys
ROOT = Path.cwd()
payload = ''.join(Path(f'.github/drag-marquee-payload.{i}').read_text().strip() for i in range(4))
patch = lzma.decompress(base64.b64decode(payload))
assert hashlib.sha256(patch).hexdigest() == 'a859da95a36f62b2ea957869d910766eef406b89af83da7849f7ff558ab5c640', 'transport digest mismatch'
text = patch.decode()
parts = [patch,Path('.github/drag-marquee-extra.patch').read_bytes(),Path('.github/drag-marquee-safety.patch').read_bytes()]
parts += [p.read_bytes() for p in sorted(Path('.github').glob('drag-marquee-fix-*.patch'))]
test_path = 'app/cell_editor/src/blueprint_pointer_intent_tests.rs'
surface = Path('app/cell_editor/src/blueprint_surface.rs')
module = '\n#[cfg(test)]\n#[path = "blueprint_pointer_intent_tests.rs"]\nmod pointer_intent_tests;\n'
allowed = sorted({line.split(' b/',1)[1] for part in parts for line in part.decode().splitlines() if line.startswith('diff --git ')})
Path('/tmp/drag-evidence').mkdir(exist_ok=True)
Path('/tmp/drag-evidence/allowed.json').write_text(json.dumps(allowed))
mode = sys.argv[1]
if mode == 'red':
    body = text.split(f'diff --git a/{test_path} b/{test_path}',1)[1].split('\ndiff --git ',1)[0]
    source = ''.join(line[1:]+'\n' for line in body.splitlines() if line.startswith('+') and not line.startswith('+++'))
    source = source.split('// GREEN_ONLY:',1)[0]
    assert 'busy_drag_regression' in source and 'marquee_regression' in source
    assert not Path(test_path).exists()
    Path(test_path).write_text(source)
    surface.write_text(surface.read_text()+module)
elif mode == 'apply':
    subprocess.run(['git','restore','--source=e904af85b95c1a52a59b808a36e79358d0829881','--',str(surface)],check=True)
    Path(test_path).unlink(missing_ok=True)
    for part in parts:
        subprocess.run(['git','apply','--check','-'],input=part,check=True)
        subprocess.run(['git','apply','-'],input=part,check=True)
    Path('/tmp/drag-evidence/reviewed.patch').write_bytes(b'\n'.join(parts))
elif mode == 'scope':
    changed = subprocess.check_output(['git','diff','--name-only','e904af85b95c1a52a59b808a36e79358d0829881']).decode().splitlines()
    extras = [p for p in changed if p not in allowed and not p.startswith('.github/drag-marquee-') and p not in ['.github/workflows/drag-marquee-audit.yml','.github/workflows/drag-marquee-validate.yml']]
    assert not extras, extras
elif mode == 'warnings':
    messages=[]
    for line in Path(sys.argv[2]).read_text().splitlines():
        try: record=json.loads(line)
        except ValueError: continue
        if record.get('reason')=='compiler-message' and record['message']['level'] in ('warning','error'):
            m=record['message']; messages.append({'package':record.get('package_id'),'level':m['level'],'code':m.get('code'),'text':m['message'],'spans':m['spans']})
    print(json.dumps(messages,ensure_ascii=False,indent=2))
    assert not messages, f'{len(messages)} compiler warning/error diagnostics remain'
else:
    raise SystemExit('unknown mode')
