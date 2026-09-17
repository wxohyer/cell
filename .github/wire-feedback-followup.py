from pathlib import Path
p=Path("app/cell_editor/src/blueprint_wire_hit_cache.rs")
s=p.read_text()
def change(old, new):
    global s
    assert s.count(old) == 1, old
    s=s.replace(old,new)
change("    wires: Vec<HitWire>,\n", "    wires: Vec<HitWire>,\n    last_query: Option<(Vec2, Option<WirePreview>, Option<(NodeId, usize)>)>,\n    #[cfg(test)]\n    pub queries: usize,\n")
change("        self.wires.clear();\n", "        self.wires.clear();\n        self.last_query = None;\n")
change("    pub(super) fn hit(&self, point: Vec2, preview: Option<WirePreview>) -> Option<(NodeId, usize)> {\n", """    pub(super) fn hit(&mut self, point: Vec2, preview: Option<WirePreview>) -> Option<(NodeId, usize)> {
        // Hover, Down and Up commonly ask about exactly the same pixel. Reuse the
        // query as well as its curves; a changed projection or pointer invalidates it.
        if let Some((previous, basis, result)) = self.last_query {
            if previous == point && basis == preview { return result; }
        }
        #[cfg(test)] { self.queries += 1; }
        let result = self.query(point, preview);
        self.last_query = Some((point, preview, result));
        result
    }
    fn query(&self, point: Vec2, preview: Option<WirePreview>) -> Option<(NodeId, usize)> {
""")
p.write_text(s)
p=Path("app/cell_editor/src/blueprint_wire_feedback_tests.rs");s=p.read_text()
change("fn failed_keyboard_disconnect_restores_wire_and_hit_target() {\n    let mut f=fixture(true);", "fn failed_keyboard_disconnect_restores_wire_and_hit_target() {\n    let f=fixture(true);")
change('curve rebuilds {}",start.elapsed(),cache.builds-before);', 'curve rebuilds {}; actual geometric queries {}",start.elapsed(),cache.builds-before,cache.queries);')
change('    assert_eq!(cache.builds,before);\n    assert!(cache.prepare(&graph,0.5,None));', '    assert_eq!(cache.builds,before);\n    assert_eq!(cache.queries, 1, "same-point hover/down/up reuse the same hit query");\n    let _=cache.hit(Vec2::new(301.,100.),None);\n    assert_eq!(cache.queries,2,"moving the pointer must query the current geometry");\n    assert!(cache.prepare(&graph,0.5,None));')
s += '\n#[test]\nfn memoized_hit_cannot_survive_a_disconnect_projection_or_a_new_snapshot() {\n    let f=fixture(true);let point=wire_point(&f);let (origin,scale)=view(&f).transform(&f.graph);\n    let point=point-origin;let mut cache=wire_hit_cache::WireHitCache::default();\n    assert!(cache.prepare(&f.graph,scale,None));\n    assert_eq!(cache.hit(point,None),Some((f.to,0)));\n    assert_eq!(cache.hit(point,None),Some((f.to,0)));assert_eq!(cache.queries,1);\n    let preview=Some(WirePreview::Disconnect {node:f.to,pin:0,direction:PinDirection::Input});\n    assert!(cache.hit(point,preview).is_none());assert_eq!(cache.queries,2);\n    assert_eq!(cache.hit(point,None),Some((f.to,0)));assert_eq!(cache.queries,3);\n    let mut graph=(*f.graph).clone();graph.disconnect_pin(f.to,0).unwrap();\n    assert!(cache.prepare(&Arc::new(graph),scale,None));assert!(cache.hit(point,None).is_none());\n    assert_eq!(cache.queries,4);\n}\n'
p.write_text(s)
p=Path("app/cell_editor/docs/blueprint-wire-feedback.md");s=p.read_text()
change('缓存沿用 4096 节点/16384 连线显示预算。', '同一点的悬停、按下、松开复用命中结果；移动指针、改变删除投影或作者快照时立即失效。\n缓存沿用 4096 节点/16384 连线显示预算。')
p.write_text(s)
p=Path("app/cell_editor/src/blueprint_surface.rs");s=p.read_text()
change('''        assert!(graph.connections.is_empty());
        pointer_event(&mut scene, a, PointerEventKind::Down, true);
        assert!(views.take_edit_actions().is_empty());
        pointer_event(&mut scene, a, PointerEventKind::Up, true);
        assert!(
            matches!(views.take_edit_actions()[0].kind, BlueprintEditKind::Disconnect { node,pin } if node==first && pin==graph.node(first).unwrap().pin_id(0).unwrap())
        );''', '''        assert!(graph.connections.is_empty());
        // A second write cannot overtake the connection that is not yet acknowledged.
        pointer_event(&mut scene, a, PointerEventKind::Down, true);
        pointer_event(&mut scene, a, PointerEventKind::Up, true);
        assert!(views.take_edit_actions().is_empty());
        views.move_submission_result(&actions[0], true);
        let mut connected = (*graph).clone();
        connected.connect(first, 0, second, 0).unwrap();
        let confirmed = BlueprintEditContext {
            project_revision: cell_project::ProjectRevision::new(actions[0].context.project_revision.value() + 1),
            document_revision: actions[0].context.document_revision + 1,
            ..actions[0].context
        };
        views.set_edit_context(Some(confirmed), false, false);
        views.sync_author_snapshot(Arc::new(connected), confirmed, Some(first), "confirmed connection".into());
        scene.update(Vec2::new(800., 600.), Default::default());
        scene.root().as_any().downcast_ref::<View>().unwrap().publish_geometry();
        pointer_event(&mut scene, a, PointerEventKind::Down, true);
        assert!(views.take_edit_actions().is_empty());
        pointer_event(&mut scene, a, PointerEventKind::Up, true);
        let actions = views.take_edit_actions();
        assert_eq!(actions.len(), 1);
        assert!(
            matches!(actions[0].kind, BlueprintEditKind::Disconnect { node,pin } if node==first && pin==graph.node(first).unwrap().pin_id(0).unwrap())
        );''')
p.write_text(s)
p=Path("app/cell_editor/src/blueprint_pan_cache.rs");s=p.read_text()
change("    pub fn prepare_selection(\n", "    #[cfg(test)]\n    pub fn prepare_selection(\n")
p.write_text(s)
