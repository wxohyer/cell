from pathlib import Path
import sys, hashlib, json
source, target = map(Path, sys.argv[1:3])
if target.exists():
    raise SystemExit('refuse to replace an existing test artifact')
def leb(stream):
    raw = bytearray(); value = 0; shift = 0
    while True:
        data = stream.read(1)
        if not data: raise ValueError('truncated LEB')
        byte = data[0]; raw.append(byte); value |= (byte & 127) << shift; shift += 7
        if byte < 128: return value, bytes(raw)
        if shift > 35: raise ValueError('section length overflow')
records = []
with source.open('rb') as src, target.open('xb') as dst:
    header = src.read(8)
    assert header == b'\0asm\x01\0\0\0'
    dst.write(header)
    while True:
        tag = src.read(1)
        if not tag: break
        length, raw = leb(src); start = src.tell(); name = None
        if tag == b'\0':
            size, _ = leb(src); name = src.read(size).decode('utf8')
        drop = name is not None and name.startswith('.debug_')
        records.append({'section': tag[0], 'name': name, 'bytes': length, 'removed': drop})
        src.seek(start)
        if drop: src.seek(length, 1)
        else:
            dst.write(tag + raw); left = length
            while left:
                part = src.read(min(left, 1048576))
                if not part: raise ValueError('truncated section')
                dst.write(part); left -= len(part)
def sha(path):
    h=hashlib.sha256()
    with path.open('rb') as f:
        for chunk in iter(lambda: f.read(1048576), b''): h.update(chunk)
    return h.hexdigest()
receipt={'source':str(source),'source_bytes':source.stat().st_size,'source_sha256':sha(source),'copy':str(target),'copy_bytes':target.stat().st_size,'copy_sha256':sha(target),'sections':records,'note':'Only debug custom sections removed; code/imports/data/test records preserved. This is the App test binary, never a resealed guest.'}
target.with_suffix('.strip-receipt.json').write_text(json.dumps(receipt,indent=2)+'\n')
print(json.dumps({k:v for k,v in receipt.items() if k!='sections'},indent=2))
