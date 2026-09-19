from pathlib import Path
import hashlib
import sys

# Temporary transport for an exact, reviewed patch. The validation job removes
# this script and its workflow before publishing the tested implementation.
path = Path('app/cell_editor/src/blueprint_surface.rs')
hook = '\n#[cfg(test)]\n#[path = "blueprint_pending_move_selection_tests.rs"]\nmod pending_move_selection_tests;\n'
text = path.read_text()
if text.endswith(hook):
    text = text[:-len(hook)]
def blob_sha(text):
    data = text.encode()
    return hashlib.sha1(b'blob ' + str(len(data)).encode() + b'\0' + data).hexdigest()
assert blob_sha(text) == '49130347f5c0638a4c7a7254d5af86fab233cfdd', 'Unexpected Blueprint source baseline'
if '--tests-only' in sys.argv:
    path.write_text(text + hook)
    raise SystemExit(0)

def replace(old, new):
    global text
    assert text.count(old) == 1, ('Expected one exact source anchor', old)
    text = text.replace(old, new, 1)

replace('impl State {\n    fn select_target', '''impl State {
    /// Selection owns an unsubmitted gesture, not an already accepted command.
    /// Keep accepted presentation until author delivery or terminal rejection.
    fn cancel_unsubmitted_move(&mut self) {
        let Some(pending) = self.pending_move.filter(|pending| !pending.accepted) else {
            return;
        };
        // A cancelled preview must not leave its action queued for later dispatch.
        // Other action kinds and other identities are not cancelled here.
        self.edits.retain(|action| {
            action.context != pending.context
                || !matches!(&action.kind, BlueprintEditKind::Move { node, position }
                    if *node == pending.node && *position == pending.position)
        });
        self.pending_move = None;
    }

    fn select_target''')
replace('''            self.pending_field = None;
            self.pending_move = None;
            self.field_select = None;''', '''            self.pending_field = None;
            self.cancel_unsubmitted_move();
            self.field_select = None;''')
replace('''        if document.is_none() {
            s.pending_wire = None;
        }''', '''        if document.is_none() {
            s.pending_wire = None;
            s.pending_move = None;
        }''')
replace('''        if document.is_none() || selected != s.selected {
            s.pending_field = None;
            s.pending_move = None;
            s.field_select = None;
        }''', '''        if document.is_none() || selected != s.selected {
            s.pending_field = None;
            s.cancel_unsubmitted_move();
            s.field_select = None;
        }''')
replace('''            s.selected = primary;
            s.pending_move = None;
            s.field_select = None;''', '''            s.selected = primary;
            s.cancel_unsubmitted_move();
            s.field_select = None;''')
replace('''            if s.selected != Some(node) {
                s.pending_move = None;
            }
            s.selected = Some(node);''', '''            if s.selected != Some(node) || s.selected_nodes.as_slice() != [node] {
                s.cancel_unsubmitted_move();
            }
            s.selected = Some(node);''')
replace('''                if s.selected != Some(document.nodes[index].id) {
                    s.pending_move = None;
                }
                s.selected = Some(document.nodes[index].id);''', '''                if s.selected != Some(document.nodes[index].id)
                    || s.selected_nodes.as_slice() != [document.nodes[index].id]
                {
                    s.cancel_unsubmitted_move();
                }
                s.selected = Some(document.nodes[index].id);''')
path.write_text(text + hook)

# Keep the previous same-selection integration regression and add a separate
# accepted-move/selection race using the real CellEditor and ProjectSession.
p = Path('app/cell_editor/src/ui/blueprint_tests.rs')
t = p.read_text()
assert blob_sha(t) == '3588b5f731677ae9b909143205a9f42e195d2123', 'Unexpected integration test baseline'
start = t.index('#[test]\nfn node_release_keeps_its_pose_through_real_host_busy_and_snapshot_delivery()')
end = t.index('\n#[test]', start + 8)
original = t[start:end]
new = original.replace('node_release_keeps_its_pose_through_real_host_busy_and_snapshot_delivery', 'accepted_move_keeps_pose_when_real_host_selects_another_node')
new = new.replace('    let node = create_node(&mut app, NodeTemplate::PrintString);', '''    let other = create_node(&mut app, NodeTemplate::Float);
    edit(&mut app, BlueprintEditKind::Move {
        node: other,
        position: Vec2::new(500., 300.),
    });
    let node = create_node(&mut app, NodeTemplate::PrintString);''')
new = new.replace('    for _ in 0..4 {\n        app.refresh_scene_ui();', '''    let selected = app.project_controller.blueprint_select_node(Some(other));
    assert!(selected.error_code.is_none());
    app.apply_project_outcome(selected);
    for _ in 0..4 {
        app.refresh_scene_ui();
        assert_eq!(app.project_controller.blueprint_selected_node(), Some(other));''')
new = new.replace('    let snapshot = app.project_controller.blueprint_snapshot().unwrap();\n    assert_eq!(snapshot.document.node(node).unwrap().position, displayed);', '''    assert_eq!(app.project_controller.blueprint_selected_node(), Some(other));
    let snapshot = app.project_controller.blueprint_snapshot().unwrap();
    assert_eq!(snapshot.document.node(node).unwrap().position, displayed);''')
assert new != original
p.write_text(t[:end] + '\n' + new + t[end:])

p = Path('docs/development/blueprint-node-editing-ux.md')
t = p.read_text()
assert '## 已受理移动与选择切换' not in t
p.write_text(t + '''\n\n## 已受理移动与选择切换

节点释放后，尚未受理的移动与已经受理的移动采用不同生命周期：选择切换取消前者时，
同时移除匹配的排队动作；已受理的 `PendingMove` 则继续绑定原项目、文档和节点，
不因画布点击、层级鼠标/键盘选择、选择同步、多选或聚焦另一个节点而清除。
正式作者快照交接、明确失败、关闭文档、项目/文档身份或权限失效仍沿用原清理路径。
这只是提交期间的位置投影，不提前修改作者文档、Revision 或 Undo，也不重新发送命令。

回归覆盖：移动 A → 受理 → 选择 B → 延迟交付并逐帧核对 A 的位置、命中矩形和连线端点
→ 交付新快照且维持 B 的选择。另检查未受理队列取消、拒绝恢复、身份/权限失效以及
真实 CellEditor/ProjectSession 的一次移动确认和 Undo。该修复不改变整图回读、渲染缓存
粒度或事务性能；无窗口测试不代替 macOS/Web 实际窗口验收。
''')
print('Applied five selection-path fixes plus regression and documentation updates')
