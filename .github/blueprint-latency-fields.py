from pathlib import Path
root=Path('.')
p=root/'app/cell_editor/src/blueprint_actions.rs';s=p.read_text();s=s.replace('#[derive(Clone, Debug)]\npub enum BlueprintEditKind','#[derive(Clone, Debug, PartialEq)]\npub enum BlueprintEditKind');p.write_text(s)
p=root/'app/cell_editor/src/blueprint_surface.rs';s=p.read_text()
s=s.replace('const WIRE_SNAP_RADIUS:', '#[path = "blueprint_field_feedback.rs"]\nmod field_feedback;\nuse field_feedback::PendingField;\n\nconst WIRE_SNAP_RADIUS:',1)
s=s.replace('    pending_move: Option<PendingMove>,','    pending_move: Option<PendingMove>,\n    pending_field: Option<PendingField>,',1)
s=s.replace('''    fn clear_queued_edits(&mut self) {
        self.edits.clear();''','''    fn clear_queued_edits(&mut self) {
        self.edits.clear();
        if self.pending_field.as_ref().is_some_and(|p| !p.accepted) {
            self.pending_field = None;
            self.epoch = self.epoch.wrapping_add(1);
        }''',1)
s=s.replace('''        if document.is_none() || selected != s.selected {
            s.pending_move = None;''','''        if document.is_none() || selected != s.selected {
            s.pending_field = None;
            s.pending_move = None;''',1)
s=s.replace('''        if s.selected_nodes != nodes || s.selected != primary {
            s.selected_wire = None;''','''        if s.selected_nodes != nodes || s.selected != primary {
            s.pending_field = None;
            s.selected_wire = None;''',1)
s=s.replace('''        if self.selected != primary || self.selected_nodes != nodes {
            self.pending_move = None;''','''        if self.selected != primary || self.selected_nodes != nodes {
            self.pending_field = None;
            self.pending_move = None;''',1)
s=s.replace('''        let mut s = self.state.borrow_mut();
        if s.pending_move
            .is_some_and(|pending| pending.context != context)''','''        let mut s = self.state.borrow_mut();
        if s.pending_field.as_ref().is_some_and(|p| p.lease.context != context) {
            s.pending_field = None;
            s.epoch = s.epoch.wrapping_add(1);
        }
        if s.pending_move
            .is_some_and(|pending| pending.context != context)''',1)
s=s.replace('''    pub fn reject_submitted_move(&self) {
        let mut s = self.state.borrow_mut();''','''    pub fn reject_submitted_move(&self) {
        let mut s = self.state.borrow_mut();
        if s.pending_field.take().is_some() {
            s.pending_field = None;
            s.epoch = s.epoch.wrapping_add(1);
        }''',1)
# The take already clears the Option; match the reviewed file exactly.
s=s.replace('''        if s.pending_field.take().is_some() {
            s.pending_field = None;
            s.epoch''','''        if s.pending_field.take().is_some() {
            s.epoch''',1)
s=s.replace('''    pub fn move_submission_result(&self, action: &BlueprintEditAction, accepted: bool) {
        let mut s = self.state.borrow_mut();''','''    pub fn move_submission_result(&self, action: &BlueprintEditAction, accepted: bool) {
        let mut s = self.state.borrow_mut();
        if s.pending_field.as_ref().is_some_and(|p|
            p.lease.context == action.context && p.kind == action.kind) {
            if accepted {
                s.pending_field.as_mut().unwrap().accepted = true;
            } else {
                s.pending_field = None;
                s.epoch = s.epoch.wrapping_add(1);
            }
        }''',1)
needle='''        if s.context != context || s.read_only != read_only || s.busy != busy {'''
s=s.replace(needle,'''        if s.pending_field.as_ref().is_some_and(|p| read_only
            || s.selected != Some(p.lease.node)
            || context.is_some_and(|c| c.project != p.lease.context.project
                || c.asset != p.lease.context.asset)) {
            s.pending_field = None;
            s.epoch = s.epoch.wrapping_add(1);
        }
'''+needle,1)
s=s.replace('s.pending_move.is_some() {', '(s.pending_move.is_some() || s.pending_field.is_some()) {')
s=s.replace('&& s.pending_move.is_none()', '&& s.pending_move.is_none() && s.pending_field.is_none()')
s=s.replace('''        if source != action.source || s.context != Some(lease.context) || s.read_only || s.busy {''','''        if source != action.source || s.context != Some(lease.context) || s.read_only || s.busy
            || s.pending_field.is_some() {''',1)
start=s.index('        match parse_field(node, lease.field, &value) {')
end=s.index('        true\n    }',start)
old=s[start:end]
new=old.replace('''                s.edits.push(BlueprintEditAction {
                    context: lease.context,
                    kind,
                });''','''                if !field_feedback::unchanged(node, lease.field, &kind) {
                    s.queue_field(lease, value, kind);
                }''')
s=s[:start]+new+s[end:]
s=s.replace('''    field: Option<FieldLease>,
    field_inline:''','''    field: Option<FieldLease>,
    field_submitted: bool,
    field_inline:''',1)
s=s.replace('''            field: None,
            field_inline:''','''            field: None,
            field_submitted: false,
            field_inline:''',1)
s=s.replace('''        self.field = None;
        self.field_inline = None;''','''        self.field = None;
        self.field_submitted = false;
        self.field_input.set_read_only(false);
        self.field_inline = None;''',1)
s=s.replace('''    fn cancel_stale(&mut self) {
        if self.gesture''','''    fn cancel_stale(&mut self) {
        let keep_submitted_field = self.reconcile_submitted_field();
        if self.gesture''',1)
s=s.replace('''        if self.field.is_some_and(|f| {
            !self.editable(f.context)''','''        if !keep_submitted_field && self.field.is_some_and(|f| {
            !self.editable(f.context)''',1)
start=s.index('    fn commit_field(&mut self) -> bool {')
end=s.index('    fn validate_field_draft',start)
s=s[:start]+'''    fn commit_field(&mut self) -> bool {
        let Some(field) = self.field else { return true; };
        // Enter repeats and blur cannot resubmit an in-flight command.
        if self.field_submitted { return true; }
        if !self.editable(field.context) {
            self.cancel_field();
            return false;
        }
        let result = {
            let s = self.state.borrow();
            s.document.as_ref().and_then(|d| d.node(field.node))
                .ok_or_else(|| "节点已变化".to_owned())
                .and_then(|node| parse_field(node, field.field, self.field_input.text())
                    .map(|kind| {
                        let unchanged = field_feedback::unchanged(node, field.field, &kind);
                        (kind, unchanged)
                    }))
        };
        match result {
            Ok((kind, unchanged)) => {
                if !unchanged {
                    self.state.borrow_mut().queue_field(field,
                        self.field_input.text().to_owned(), kind);
                }
                if matches!(self.kind, Kind::Inspector) {
                    self.field_submitted = !unchanged;
                    self.field_input.set_read_only(!unchanged);
                } else {
                    // Canvas editors remain popovers; the shared feedback survives closing them.
                    self.cancel_field();
                }
                self.field_error = None;
                self.field_input.clear_error();
                self.dirty = true;
                true
            }
            Err(error) => {
                self.field_error = Some(error);
                self.field_input.set_error(self.field_error.clone().unwrap_or_default());
                self.dirty = true;
                false
            }
        }
    }

'''+s[end:]
s=s.replace('''                if !self.commit_field() {
                    ctx.request_focus_for(self.field_input.id());
                }''','''                if !self.commit_field() {
                    ctx.request_focus_for(self.field_input.id());
                } else {
                    self.cancel_field();
                }''',1)
s=s.replace('''            if ctx.phase() == UiEventPhase::Bubble {
                self.validate_field_draft();''','''            if ctx.phase() == UiEventPhase::Bubble {
                if !self.field_submitted { self.validate_field_draft(); }''',1)
s=s.replace('''f.node == n.id && f.field == *field && s.context == Some(f.context)''','''f.node == n.id && f.field == *field
                                    && (s.context == Some(f.context) || self.field_submitted)''',1)
s=s.replace('''                                text(r, rect.min + Vec2::new(4., 6.), value, 12.);''','''                                let value = s.pending_field.as_ref()
                                    .filter(|p| p.lease.node == n.id && p.lease.field == *field)
                                    .map_or(value.as_str(), |p| p.value.as_str());
                                text(r, rect.min + Vec2::new(4., 6.), value, 12.);''',1)
s=s.replace('''                    } else if self.gesture.is_none()
                        && release.is_none()''','''                    } else if self.gesture.is_none()
                        && s.pending_field.is_none()
                        && release.is_none()''',1)
needle='''                self.node_position(node),
                origin,
                scale,
            );
        }
    }

    fn draw_cached_node_move'''
s=s.replace(needle,'''                self.node_position(node),
                origin,
                scale,
            );
            let state = self.state.borrow();
            if let Some(pending) = state.pending_field.as_ref().filter(|p|
                p.lease.node == node.id && matches!(p.lease.field, Field::Value | Field::PrintText)) {
                BlueprintPaint::draw_value_label(renderer, node, self.node_position(node),
                    origin, scale, &pending.value);
            }
        }
    }

    fn draw_cached_node_move''',1)
p.write_text(s)
p=root/'app/cell_editor/src/blueprint_paint.rs';s=p.read_text()
start=s.index('        if let Some(pill) = Self::value_rect(node, position, origin, scale) {',s.index('&node.title'))
end=s.index('        Self::draw_pins_with_connectivity(',start)
block=s[start:end].replace('&node.property.display_value()', 'label')
s=s[:start]+'''        Self::draw_value_label(renderer, node, position, origin, scale,
            &node.property.display_value());

'''+s[end:]
pos=s.index('    pub fn value_rect(')
s=s[:pos]+'''    pub(super) fn draw_value_label(
        renderer: &mut Renderer,
        node: &BlueprintNode,
        position: Vec2,
        origin: Vec2,
        scale: f32,
        label: &str,
    ) {
'''+block+'''    }

'''+s[pos:]
p.write_text(s)
