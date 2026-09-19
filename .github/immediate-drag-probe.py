from pathlib import Path
p=Path('app/cell_editor/src/blueprint_surface.rs')
s=p.read_text()
s=s.replace('if self.gesture.is_some() && !self.gesture_valid() {', '''if self.gesture.is_some() && !self.gesture_valid() {
            #[cfg(test)]
            eprintln!("DRAG_CANCEL gesture={:?} frozen={:?} current={:?} bounds={:?} selection={:?} current_selection={:?} context={:?} busy={} readonly={} pending={}", self.gesture, self.gesture_geometry, self.state.borrow().geometry, self.bounds, self.gesture_selection, self.state.borrow().selected_nodes, self.state.borrow().context, self.state.borrow().busy, self.state.borrow().read_only, self.state.borrow().pending_move.is_some());''')
p.write_text(s)
p=Path('app/cell_editor/src/ui/blueprint_tests.rs')
p.write_text(p.read_text()+r'''

#[test]
fn immediate_drag_probe_matrix() {
    for mode in 0..4 {
        for preselected in [false, true] {
            for pill in [false, true] {
                let (_tmp, mut app, _) = fixture();
                let other = create_node(&mut app, NodeTemplate::Add);
                let target = create_node(&mut app, NodeTemplate::Float);
                edit(&mut app, BlueprintEditKind::Move { node: target, position: Vec2::new(420., 180.) });
                let outcome = app.project_controller.blueprint_select_node(Some(if preselected { target } else { other }));
                settle(&mut app, Some(outcome));
                app.blueprint_views.fit_canvas(app.declarative.runtime_mut().scene_mut());
                let mut collector = UiInputCollector::default();
                input(&mut app, &mut collector);
                let geometry = app.blueprint_views.canvas_geometry().unwrap();
                let snapshot = app.project_controller.blueprint_snapshot().unwrap();
                let node = snapshot.document.node(target).unwrap();
                let original = node.position;
                let revision = snapshot.document_revision;
                let start = if pill {
                    let rect = crate::blueprint_paint::BlueprintPaint::value_rect(node, original, geometry.origin, geometry.scale).unwrap();
                    (rect.min+rect.max)*0.5
                } else { geometry.origin+(original+Vec2::new(60.,14.))*geometry.scale };
                let end = start+Vec2::new(64.,32.);
                eprintln!("PROBE_BEGIN mode={mode} preselected={preselected} pill={pill} original={original:?} start={start:?} geometry={geometry:?}");
                collector.pointer_moved(start);
                collector.primary_pressed();
                if mode==0 || mode==3 {
                    input(&mut app, &mut collector);
                    eprintln!("PROBE_DOWN active={} selected={:?} geometry={:?}", app.blueprint_views.has_active_interaction(app.declarative.runtime().scene()), app.project_controller.blueprint_selected_node(), app.blueprint_views.canvas_geometry());
                }
                if mode==3 { for _ in 0..4 { input(&mut app, &mut collector); } }
                collector.pointer_moved(end);
                if mode!=2 {
                    input(&mut app, &mut collector);
                    eprintln!("PROBE_MOVE active={} selected={:?} geometry={:?}", app.blueprint_views.has_active_interaction(app.declarative.runtime().scene()), app.project_controller.blueprint_selected_node(), app.blueprint_views.canvas_geometry());
                }
                collector.primary_released();
                input(&mut app, &mut collector);
                let pending=app.blueprint_views.submitted_move_for_test();
                settle(&mut app, None);
                let snapshot=app.project_controller.blueprint_snapshot().unwrap();
                let position=snapshot.document.node(target).unwrap().position;
                let expected=original+(end-start)/geometry.scale;
                eprintln!("PROBE_RESULT mode={mode} preselected={preselected} pill={pill} moved={} actual={position:?} expected={expected:?} revision_delta={} pending={pending:?}", (position-expected).length()<0.01, snapshot.document_revision-revision);
            }
        }
    }
}
''')
