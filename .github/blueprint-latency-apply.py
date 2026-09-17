import hashlib, pathlib, subprocess, runpy
expected = {
'app/cell_editor/README.md':'576426c4feb11fdbdde9e391b038dbff3546fbf7c2e5d8d003cd60b7ddcd0f7a',
'app/cell_editor/docs/blueprint-property-latency.md':'293120b40f8db577474943654b37a289f4dd5b5f9a6104b9a71c4a6df3c8e7fe',
'app/cell_editor/src/blueprint_actions.rs':'e3e3d05d42161b2054c3a5ae34a26b283d0819294793e071595210274b4a82e4',
'app/cell_editor/src/blueprint_field_feedback.rs':'39b37892ebe279abe2395c94ecbbde3b240868519d5e987ae9501fdd456bb9a8',
'app/cell_editor/src/blueprint_paint.rs':'2c7898a2a633eb30c99191b8a3abc9fda008ebfa4ce1edc81477110666d2d860',
'app/cell_editor/src/blueprint_surface.rs':'309fe27cfa8f5648fc07098c4d793da0a0c8f0150b30ffe9ff4cb88eab2dcd67',
'app/cell_editor/src/editor_documents.rs':'004057185978ae2814e173826deccfe70ffa059640cdc8949c4c479bd7aca3cc',
'app/cell_editor/src/project_controller.rs':'197a4796876707a60bd9cba717e3afc0195e343c3c8d5d1183f66e22af131f71',
'app/cell_editor/src/project_controller/blueprint_author.rs':'db8e53e55cdb4155385c48d3fe7fd985b657cbd9777871a68a3eae0f9e7ecf00',
'app/cell_editor/src/project_controller/blueprint_edit_tests.rs':'382c5994949cd760d8d34776d601a6abe26b8b712dd7c27f51307b958cb0ab38',
'app/cell_editor/src/project_controller/blueprint_latency_tests.rs':'08e8e166cc52805b84f5fd5abb7497c5e66e2ee2db5b257a7728312f62b6a702',
'project/src/external.rs':'0e19f1093faafa7c415966b9b9bf61c08114ffe080a23031c1a8e730a899a9ca',
'project/src/external_hash_cache.rs':'3a49c6ba4731cce34a506be6b969272ca7c9c5f353ae50e9f3414417db45ad60'
}
new = {'app/cell_editor/docs/blueprint-property-latency.md','app/cell_editor/src/blueprint_field_feedback.rs','app/cell_editor/src/project_controller/blueprint_latency_tests.rs','project/src/external_hash_cache.rs'}
subprocess.run(['git','diff','--exit-code','64ed1fe814b21853cfd0d3b154c35a35caffd18c','HEAD','--',*sorted(set(expected)-new)],check=True)
for script in ['external','backend','fields']:
    runpy.run_path('.github/blueprint-latency-'+script+'.py')
p=pathlib.Path('app/cell_editor/src/project_controller/blueprint_edit_tests.rs')
p.write_text(p.read_text()+'\n#[path = "blueprint_latency_tests.rs"]\nmod latency;\n')
p=pathlib.Path('app/cell_editor/README.md')
p.write_text(p.read_text()+'\n蓝图属性提交的即时反馈、后台快照交接和 Desktop 外改检测缓存见\n[属性提交响应](docs/blueprint-property-latency.md)。\n')
for name, sha in expected.items():
    actual=hashlib.sha256(pathlib.Path(name).read_bytes()).hexdigest()
    assert actual==sha, (name,actual,sha)
print('All 13 reviewed output hashes match.')
# Rust filters use the module name, not its physical filename.
p=pathlib.Path('app/cell_editor/docs/blueprint-property-latency.md')
p.write_text(p.read_text().replace('--lib blueprint_field_feedback','--lib blueprint_surface::field_feedback'))
pathlib.Path('/tmp/blueprint-latency-files.txt').write_text('\n'.join(expected)+'\n')
