from pathlib import Path
p = Path('app/cell_editor/src/blueprint_surface.rs')
s = p.read_text()
s = s.replace('if self.gesture.is_some() && !self.gesture_valid() {', '''if self.gesture.is_some() && !self.gesture_valid() {
            #[cfg(test)]
            eprintln!("DRAG_CANCEL frozen={:?} current={:?} bounds={:?} context={:?} busy={} readonly={} pending={} selection={:?}", self.gesture_geometry, self.state.borrow().geometry, self.bounds, self.state.borrow().context, self.state.borrow().busy, self.state.borrow().read_only, self.state.borrow().pending_move.is_some(), self.gesture_selection);''')
p.write_text(s)
p = Path('app/cell_editor/src/blueprint_press_drag_tests.rs')
p.write_text(p.read_text() + r'''

#[test]
fn drag_admission_snapshot_probe() {
    for new_revision in [false, true] {
        for area in ["title", "value"] {
            let (views, mut runtime, graph, node) = fixture(true, 1.);
            let geometry = views.canvas_geometry().unwrap();
            let original = graph.node(node).unwrap().position;
            let start = if area == "value" { value_point(&views, &graph, node) }
                else { geometry.origin + (original + Vec2::new(60.,14.)) * geometry.scale };
            let mut context = views.state.borrow().context.unwrap();
            if new_revision {
                context.document_revision += 1;
                context.project_revision = cell_project::ProjectRevision::new(context.project_revision.value()+1);
            }
            views.set_edit_context(Some(context), false, false);
            views.sync_author_snapshot(Arc::new((*graph).clone()), context, Some(node), "delivery".into());
            eprintln!("ADMISSION_BEFORE new_revision={new_revision} area={area} geometry={:?}", views.canvas_geometry());
            let mut input = UiInputCollector::default();
            input.pointer_moved(start);
            input.primary_pressed();
            input.pointer_moved(start+Vec2::new(64.,32.));
            frame(&mut runtime, &mut input);
            eprintln!("ADMISSION_HELD new_revision={new_revision} area={area} gesture={} selected={:?}", view(&runtime).gesture.is_some(), views.state.borrow().selected);
            input.primary_released();
            frame(&mut runtime, &mut input);
            eprintln!("ADMISSION_RESULT new_revision={new_revision} area={area} edits={:?}", views.take_edit_actions());
        }
    }
}

#[test]
fn drag_admission_busy_press_probe() {
    let (views, mut runtime, graph, node) = fixture(true, 1.);
    let context = views.state.borrow().context.unwrap();
    let g = views.canvas_geometry().unwrap();
    let start = g.origin + (graph.node(node).unwrap().position+Vec2::new(60.,14.))*g.scale;
    views.set_edit_context(Some(context), false, true);
    let mut input = UiInputCollector::default();
    input.pointer_moved(start); input.primary_pressed(); frame(&mut runtime,&mut input);
    eprintln!("BUSY_PRESS selected={:?} gesture={}",views.state.borrow().selected, view(&runtime).gesture.is_some());
    views.set_edit_context(Some(context), false, false);
    input.pointer_moved(start+Vec2::new(64.,32.)); frame(&mut runtime,&mut input);
    eprintln!("BUSY_RESUMED gesture={}",view(&runtime).gesture.is_some());
    input.primary_released(); frame(&mut runtime,&mut input);
    eprintln!("BUSY_RESULT edits={:?}",views.take_edit_actions());
}
''')
p = Path('app/cell_editor/src/ui/blueprint_tests.rs')
p.write_text(p.read_text() + r'''

#[test]
fn drag_admission_host_delivery_probe() {
    let (_tmp, mut app, _) = fixture();
    let moved = create_node(&mut app, NodeTemplate::Add);
    let target = create_node(&mut app, NodeTemplate::Float);
    edit(&mut app, BlueprintEditKind::Move { node: target, position: Vec2::new(420.,180.) });
    let g = app.blueprint_views.canvas_geometry().unwrap();
    let original = app.project_controller.blueprint_snapshot().unwrap().document.node(target).unwrap().position;
    let start = g.origin + (original+Vec2::new(60.,14.))*g.scale;
    let context = app.project_controller.blueprint_edit_context().unwrap();
    app.apply_blueprint_action(BlueprintEditAction { context, kind: BlueprintEditKind::Move { node:moved,position:Vec2::new(80.,80.) } });
    let outcome = app.project_controller.complete_pending_for_test(Default::default());
    app.apply_project_outcome(outcome);
    eprintln!("HOST_DELIVERY geometry={:?}",app.blueprint_views.canvas_geometry());
    let mut collector=UiInputCollector::default();
    collector.pointer_moved(start); collector.primary_pressed(); collector.pointer_moved(start+Vec2::new(64.,32.));
    input(&mut app,&mut collector);
    eprintln!("HOST_HELD active={}",app.blueprint_views.has_active_interaction(app.declarative.runtime().scene()));
    collector.primary_released(); input(&mut app,&mut collector); settle(&mut app,None);
    let actual=app.project_controller.blueprint_snapshot().unwrap().document.node(target).unwrap().position;
    eprintln!("HOST_RESULT original={original:?} actual={actual:?}");
}
''')
