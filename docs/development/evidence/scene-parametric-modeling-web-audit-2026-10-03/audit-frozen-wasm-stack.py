#!/usr/bin/env python3
"""Read frozen Wasm headers/prologue instructions without changing its bytes."""
import hashlib
import json
from pathlib import Path
p = Path('/Volumes/App/Cell/app/cell_editor/dist/cell_editor-dbfc9df40620a0f9_bg.wasm')
b = p.read_bytes()
def unsigned(pos):
    value, shift = 0, 0
    while True:
        x = b[pos]; pos += 1; value |= (x & 127) << shift; shift += 7
        if x < 128: return value, pos
def signed(pos):
    value, shift = 0, 0
    while True:
        x = b[pos]; pos += 1; value |= (x & 127) << shift; shift += 7
        if x < 128: return value - (1 << shift) if x & 64 else value, pos
sections = {}; pos = 8
while pos < len(b):
    section = b[pos]; size, start = unsigned(pos + 1)
    sections.setdefault(section, []).append((start, start + size)); pos = start + size
count, pos = unsigned(sections[2][0][0]); function_imports = 0
for _ in range(count):
    size, pos = unsigned(pos); pos += size
    size, pos = unsigned(pos); pos += size
    kind = b[pos]; pos += 1
    if kind == 0:
        _, pos = unsigned(pos); function_imports += 1
    elif kind == 1:
        pos += 1; flags, pos = unsigned(pos); _, pos = unsigned(pos)
        if flags & 1: _, pos = unsigned(pos)
    elif kind == 2:
        flags, pos = unsigned(pos); _, pos = unsigned(pos)
        if flags & 1: _, pos = unsigned(pos)
    elif kind == 3: pos += 2
    else: raise ValueError('unexpected import kind')
_, pos = unsigned(sections[6][0][0]); assert b[pos:pos+3] == b'\x7f\x01\x41'
stack_pointer, _ = signed(pos+3)
_, pos = unsigned(sections[5][0][0]); _, pos = unsigned(pos); memory_pages, _ = unsigned(pos)
functions = {1578:'eui_winit::HostState<U>::new_with_app::async_poll', 25894:'eui_winit::HostState<U>::new::async_poll',7586:'eui_winit::web::WebHost<U>::resumed::async_poll'}
frames = []; count, pos = unsigned(sections[10][0][0])
for index in range(count):
    size, pos = unsigned(pos); end = pos + size
    if index+function_imports in functions:
        code = pos; locals_count, code = unsigned(code)
        for _ in range(locals_count): _, code = unsigned(code); code += 1
        assert b[code] == 0x23 and b[code+4] == 0x41
        frame_size, _ = signed(code+5)
        frames.append({'function_index':index+function_imports,'name':functions[index+function_imports],'prologue_offset':hex(code),'frame_bytes':frame_size,'first_85_instruction_bytes':b[code:code+85].hex()})
    pos = end
print(json.dumps({'artifact':str(p),'bytes':len(b),'sha256':hashlib.sha256(b).hexdigest(),'stack_pointer_global_0':stack_pointer,'memory_initial_pages':memory_pages,'function_import_count':function_imports,'frames':frames,'sum_of_three_nested_frames':sum(f['frame_bytes'] for f in frames),'minimum_deficit_bytes':sum(f['frame_bytes'] for f in frames)-stack_pointer,'first_browser_trap_offset':'0xea3046','first_trap_instruction_bytes':b[0xea3046:0xea3046+5].hex()},indent=2))
