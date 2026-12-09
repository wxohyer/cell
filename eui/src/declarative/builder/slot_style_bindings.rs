//! 父容器拥有的主题补丁；绑定保存作者来源，不保存派生几何。
use super::layout_validation::ValidatedSlot;
use super::*;

/// 保存单个子节点的父 Slot 作者来源与主题绑定关系。
pub(super) struct SlotStyleBinding {
    pub parent: WidgetId,
    pub kind: SlotParentKind,
    pub sources: BTreeMap<String, StyleSource>,
    element: UiElement,
}

#[cfg(test)]
mod shallow_binding_tests {
    use super::*;
    #[test]
    fn slot_binding_keeps_full_non_slot_attributes_without_retaining_subtree_or_text() {
        let document=UiDocument::parse("<OverlayPanel><OverlayPanel id='child' text='author attribute text' slot-width='50%'><Label text='descendant'/></OverlayPanel></OverlayPanel>").unwrap();
        let output = document
            .build(&StyleSheet::default(), &WidgetFactoryRegistry::new())
            .unwrap();
        let child = output.id("child").unwrap();
        let stored = &output.slot_style_bindings.get(&child).unwrap().element;
        assert_eq!(stored.attribute("id"), Some("child"));
        assert_eq!(stored.attribute("text"), Some("author attribute text"));
        assert!(!stored.attributes.keys().any(|k| k.starts_with("slot-")));
        assert!(stored.children.is_empty() && stored.text.is_empty());
        assert_eq!(
            output.slot_style_source(child, "slot-width"),
            StyleSource::Literal("50%".into())
        );
        assert_eq!(document.root.children[0].children.len(), 1);
    }
}

/// 已校验的控件样式与父 Slot 补丁集合，供同一次主题更新统一应用。
pub(crate) struct PreparedThemeStyles {
    pub(super) widgets: Vec<(WidgetId, PreparedWidgetStyle)>,
    pub(super) slots: Vec<(WidgetId, PreparedWidgetStyle)>,
}

fn widget_layout(widget: &dyn Widget) -> WidgetLayoutDescriptor {
    WidgetLayoutDescriptor {
        capability: match widget.layout_support() {
            crate::LayoutSupport::Slot => WidgetLayoutCapability::Slot,
            crate::LayoutSupport::LegacyIntrinsic => WidgetLayoutCapability::LegacyIntrinsic,
        },
        participation: Some(widget.layout_participation()),
        ..Default::default()
    }
}

impl Builder<'_> {
    /// 先解析并校验实际挂载子控件的 Slot，再登记父身份与作者来源；不保存派生布局几何。
    pub(super) fn register_slot_style(
        &mut self,
        element: &UiElement,
        parent: WidgetId,
        child: &dyn Widget,
        kind: SlotParentKind,
    ) -> Result<(), DeclarativeError> {
        let (resolved, _, sources) = layout_validation::resolve_layout(
            element,
            self.styles,
            self.theme,
            self.factories.descriptor_ref(&element.tag),
        )?;
        layout_validation::validate_incoming_slot(&resolved, Some(kind), widget_layout(child))?;
        let mut element = UiElement {
            source_key: element.source_key,
            tag: element.tag.clone(),
            attributes: element.attributes.clone(),
            children: Vec::new(),
            text: String::new(),
        };
        // 仅为跨字段校验保留非 Slot 属性，例如旧 width 字段。
        element
            .attributes
            .retain(|name, _| !name.starts_with("slot-"));
        self.slot_style_bindings.insert(
            child.id(),
            SlotStyleBinding {
                parent,
                kind,
                sources,
                element,
            },
        );
        Ok(())
    }
}

impl BuildOutput {
    /// 子控件所属声明式 Slot 的父容器身份，与作者 ID 独立。
    pub fn slot_parent(&self, child: WidgetId) -> Option<WidgetId> {
        self.slot_style_bindings
            .get(&self.attachment_widget(child))
            .map(|binding| binding.parent)
    }

    /// 级联后的 CSS、行内或 XML 来源；主题准备成功或失败均保留。
    pub fn slot_style_source(&self, child: WidgetId, field: &str) -> StyleSource {
        self.slot_style_bindings
            .get(&self.attachment_widget(child))
            .and_then(|binding| binding.sources.get(field))
            .cloned()
            .unwrap_or_default()
    }

    /// Slot 主题更新失败诊断，每个绑定子节点最多一条；主题事务成功后清除。
    pub fn slot_style_diagnostics(&self) -> BTreeMap<WidgetId, String> {
        self.slot_style_diagnostics.borrow().clone()
    }

    /// 只读准备含主题令牌的父 Slot 补丁；逐子节点保留失败诊断，任一失败则不交付整组补丁。
    pub(super) fn prepare_slot_styles(
        &self,
        scene: &UiScene,
        theme: &Theme,
    ) -> Result<Vec<(WidgetId, PreparedWidgetStyle)>, DeclarativeError> {
        let mut patches = Vec::new();
        let mut first_error = None;
        for (&child, binding) in &self.slot_style_bindings {
            if !binding
                .sources
                .values()
                .any(|source| matches!(source, StyleSource::ThemeToken(_)))
            {
                continue;
            }
            let result = (|| {
                let style = ResolvedStyle::from_sources(binding.sources.clone(), theme)?;
                let mut element = binding.element.clone();
                element.attributes.extend(style.properties().clone());
                let Some(layout) = scene.with_widget(child, widget_layout) else {
                    return Ok(None);
                };
                let Some(slot) = layout_validation::validate_incoming_slot(
                    &element,
                    Some(binding.kind),
                    layout,
                )?
                else {
                    return Ok(None);
                };
                if binding.kind == SlotParentKind::Grid {
                    let cell_size = scene
                        .with_widget(binding.parent, |parent| {
                            if let Some(grid) = parent.as_any().downcast_ref::<GridPanel>() {
                                grid.cell_size()
                            } else if let Some(grid) =
                                parent.as_any().downcast_ref::<UniformGridPanel>()
                            {
                                grid.cell_size()
                            } else {
                                None
                            }
                        })
                        .flatten();
                    if let ValidatedSlot::Overlay(slot) = slot {
                        layout_slots::validate_grid_slot_basis(&element, &slot, cell_size)?;
                    }
                }
                Ok(scene
                    .with_widget(binding.parent, |parent| prepare_patch(parent, child, slot))
                    .flatten())
            })();
            match result {
                Ok(Some(patch)) => patches.push((binding.parent, patch)),
                Ok(None) => {}
                Err(error) => {
                    self.slot_style_diagnostics.borrow_mut().insert(
                        child,
                        format!("parent {:?}, child {:?}: {error}", binding.parent, child),
                    );
                    if first_error.is_none() {
                        first_error = Some(error);
                    }
                }
            }
        }
        match first_error {
            Some(error) => Err(error),
            None => Ok(patches),
        }
    }

    /// 向仍存在的父控件应用已准备 Slot 补丁并清除诊断；调用前须保证准备时的身份和拓扑未变。
    pub(super) fn apply_slot_styles(
        &mut self,
        scene: &mut UiScene,
        patches: Vec<(WidgetId, PreparedWidgetStyle)>,
    ) {
        for (parent, patch) in patches {
            scene.with_widget_mut_preserving_structure(parent, |widget| patch.apply(widget));
        }
        self.slot_style_diagnostics.borrow_mut().clear();
    }
}

/// 比较实际父 Slot，只有值变化时才准备原地 setter；未知父类型或不存在的子边不生成补丁。
fn prepare_patch(
    parent: &dyn Widget,
    child: WidgetId,
    slot: ValidatedSlot,
) -> Option<PreparedWidgetStyle> {
    macro_rules! patch {
        ($ty:ty, $slot:expr) => {{
            let value = $slot;
            let parent = parent.as_any().downcast_ref::<$ty>()?;
            let previous = parent.slot(child)?;
            if *previous == value {
                return None;
            }
            Some(PreparedWidgetStyle::new(move |parent| {
                // 准备阶段已检查同一子节点的实际能力与 Slot 解析；同步应用前控件拓扑不会改变。
                parent
                    .as_any_mut()
                    .downcast_mut::<$ty>()
                    .expect("prepared Slot parent")
                    .set_slot(child, value)
                    .expect("validated Slot patch");
            }))
        }};
    }
    match slot {
        ValidatedSlot::Anchor(slot) => patch!(crate::AnchorPanel, slot),
        ValidatedSlot::Overlay(slot) if parent.as_any().is::<GridPanel>() => {
            patch!(GridPanel, slot)
        }
        ValidatedSlot::Overlay(slot) if parent.as_any().is::<UniformGridPanel>() => {
            patch!(UniformGridPanel, slot)
        }
        ValidatedSlot::Overlay(slot) if parent.as_any().is::<DockPanel>() => {
            patch!(DockPanel, slot)
        }
        ValidatedSlot::Overlay(slot) => patch!(crate::OverlayPanel, slot),
        ValidatedSlot::Item(slot) => patch!(WrapBox, slot),
        ValidatedSlot::Canvas(slot) => patch!(Canvas, slot),
        ValidatedSlot::Linear(slot) if parent.as_any().is::<HBox>() => patch!(HBox, slot),
        ValidatedSlot::Linear(slot) => patch!(VBox, slot),
    }
}

#[cfg(test)]
#[path = "slot_style_bindings_tests.rs"]
mod tests;
