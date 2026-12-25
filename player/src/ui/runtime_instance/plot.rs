//! Plot presentation ports. Business views and numerical jobs belong to Host.
use super::*;
use cell_ui_eui::plot as projection;
impl<R: Clone> RuntimeUiInstance<R> {
    pub fn plot_projection_epoch(&self) -> u64 {
        self.source_generation
    }
    pub fn plot_visible(&self, mut node: UiNodeId) -> bool {
        fn parent<R>(p: &PreparedUiDocument<R>, node: UiNodeId) -> Option<UiNodeId> {
            p.parents
                .get(&node)
                .copied()
                .or_else(|| p.parts.iter().find_map(|p| parent(p, node)))
        }
        for _ in 0..=self.state.nodes.len() {
            if !self.state.is_visible(node).unwrap_or(false) {
                return false;
            }
            let Some(next) = parent(&self.prepared, node) else {
                return true;
            };
            node = next;
        }
        false
    }

    pub fn plot_configurations(
        &self,
    ) -> Result<BTreeMap<UiNodeId, projection::Configuration>, LayoutError> {
        fn visit<R: Clone>(
            p: &PreparedUiDocument<R>,
            out: &mut BTreeMap<UiNodeId, projection::Configuration>,
        ) -> Result<(), LayoutError> {
            fn walk<R>(
                p: &PreparedUiDocument<R>,
                e: &eui::UiElement,
                out: &mut BTreeMap<UiNodeId, projection::Configuration>,
            ) -> Result<(), LayoutError> {
                if e.tag == "Plot"
                    && let Some(node) = e.source_key.and_then(|k| p.sources.get(&k))
                {
                    out.insert(
                        *node,
                        projection::configuration(e).map_err(|e| error("runtime.plot", e))?,
                    );
                }
                for child in &e.children {
                    walk(p, child, out)?;
                }
                Ok(())
            }
            walk(p, &p.ir.root, out)?;
            for part in &p.parts {
                visit(part, out)?;
            }
            Ok(())
        }
        let mut out = BTreeMap::new();
        visit(&self.prepared, &mut out)?;
        Ok(out)
    }
    pub fn plot_static_annotations(
        &self,
    ) -> Result<BTreeMap<UiNodeId, Vec<projection::Annotation>>, LayoutError> {
        fn visit<R: Clone>(
            p: &PreparedUiDocument<R>,
            out: &mut BTreeMap<UiNodeId, Vec<projection::Annotation>>,
        ) -> Result<(), LayoutError> {
            fn walk<R>(
                p: &PreparedUiDocument<R>,
                e: &eui::UiElement,
                out: &mut BTreeMap<UiNodeId, Vec<projection::Annotation>>,
            ) -> Result<(), LayoutError> {
                if e.tag == "Plot"
                    && let Some(node) = e.source_key.and_then(|k| p.sources.get(&k))
                {
                    let items =
                        projection::static_annotations(e).map_err(|err| error("runtime.plot", err))?;
                    if !items.is_empty() {
                        out.insert(*node, items);
                    }
                }
                for child in &e.children {
                    walk(p, child, out)?;
                }
                Ok(())
            }
            walk(p, &p.ir.root, out)?;
            for part in &p.parts {
                visit(part, out)?;
            }
            Ok(())
        }
        let mut out = BTreeMap::new();
        visit(&self.prepared, &mut out)?;
        Ok(out)
    }

    pub fn plot_bindings(&self) -> Vec<cell_ui::plot::PlotCurveBinding> {
        fn visit<R>(p: &PreparedUiDocument<R>, out: &mut Vec<cell_ui::plot::PlotCurveBinding>) {
            out.extend(p.plot_curves.iter().cloned());
            for part in &p.parts {
                visit(part, out);
            }
        }
        let mut out = Vec::new();
        visit(&self.prepared, &mut out);
        out
    }
    pub fn plot_pixels(&self, node: UiNodeId) -> Option<Vec2> {
        let root = self.view_for_node(node)?;
        self.view_scene(root)?
            .with_widget(self.widget_for(node)?, projection::pixels)
            .flatten()
    }
    pub fn plot_view(&self, node: UiNodeId) -> Option<projection::View> {
        let root = self.view_for_node(node)?;
        self.view_scene(root)?
            .with_widget(self.widget_for(node)?, projection::view)
            .flatten()
    }
    pub fn project_plot<T>(
        &mut self,
        node: UiNodeId,
        apply: impl FnOnce(&mut dyn eui::Widget) -> Result<T, String>,
    ) -> Result<T, LayoutError> {
        let root = self
            .view_for_node(node)
            .ok_or_else(|| error("runtime.plot", "Plot has no view"))?;
        self.with_view(root, |d| {
            let id = d
                .widget_for(node)
                .ok_or_else(|| error("runtime.plot", "Plot missing"))?;
            let result = d
                .built
                .scene
                .with_widget_mut_preserving_structure(id, apply)
                .ok_or_else(|| error("runtime.plot", "Plot missing"))?
                .map_err(|e| error("runtime.plot", e))?;
            d.changed_paint();
            Ok(result)
        })
    }
}
