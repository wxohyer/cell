from pathlib import Path
# Applied only after the existing generators in the disposable audit worktree.
# Keep a minimal valid executable path for the existing Save contract. Float
# fields remain the only timed mutations. Actual Blueprint node count is N+2.
p=Path('editor/blueprint/examples/transaction_audit.rs')
t=p.read_text()
a='d.add_node(editor::NodeTemplate::BeginPlay,math::Vec2::new(-200.,0.));d.compile_runtime_graph().unwrap();'
b='let entry=d.add_node(editor::NodeTemplate::BeginPlay,math::Vec2::new(-400.,0.));let sink=d.add_node(editor::NodeTemplate::PrintString,math::Vec2::new(-200.,0.));d.connect(entry,0,sink,0).unwrap();d.compile_runtime_graph().unwrap();'
assert t.count(a)==1
t=t.replace(a,b)
p.write_text(t)
print('Blueprint fixture: N Float nodes plus BeginPlay -> PrintString; compile and Save guards preserved')
