//! Node and edge portions of an already validated document. Global identity,
//! reachability, node/depth limits and the choice of dependency closure belong
//! to the owner of the immutable source. No method implicitly widens the scope.
use super::*;

/// Result of parsing a container's actual effective layout. Reuse this within
/// the same pass for all its real child edges, including a Grid's percentage basis.
#[derive(Clone, Copy)]
pub struct AuthoringParentLayout {
    kind: SlotParentKind,
    cell_size: Option<Vec2>,
}

impl WidgetFactoryRegistry {
    /// Validates a shallow projection of the actual element with the very same
    /// factory, XML overrides, style adapter and metadata rules as a full build.
    /// An absent result means this registration requires the full factory input.
    /// The caller supplies the actual number of children and validates every
    /// outgoing edge. Empty children here are a projection, never substitute widgets.
    pub fn validate_authoring_node(
        &self,
        element: &UiElement,
        child_count: usize,
        styles: &StyleSheet,
    ) -> Result<Option<AuthoringParentLayout>, DeclarativeError> {
        let contract = self
            .authoring_contract(&element.tag)
            .ok_or_else(|| Self::unavailable_widget_error(&element.tag))?;
        if !contract.local {
            return Ok(None);
        }
        let entry = self
            .local_registration(&element.tag)
            .ok_or_else(|| build_error(element, "missing certified local factory"))?;
        let entry = entry.as_ref();
        if !element.children.is_empty() {
            return Err(build_error(
                element,
                "expected a shallow authoring projection",
            ));
        }
        let theme = Theme::default();
        let (layout_element, style, _) =
            layout_validation::resolve_layout(element, styles, &theme, Some(&entry.descriptor))?;
        let kind = entry.layout.child_slot;
        layout_validation::validate_container_fields(&layout_element, &style, kind)?;
        let cell_size = if kind == SlotParentKind::Grid {
            layout_slots::nonnegative_vector(&layout_element, &style, "cell-size")?
        } else {
            None
        };
        crate::widgets::widget::text_measure::with_author_validation_font_context(|| {
            let mut builder = Builder::new(styles, self, &theme, None);
            if let Some(validate) = entry.local_fields {
                let (resolved, style, _) = builder.factory_inputs(element, child_count, entry)?;
                validate(&builder, &resolved, &style)?;
                parse_metadata(&resolved, &entry.descriptor, entry.binding)?;
                decorations::parse_node_decorations(&resolved, &style, &theme)?;
            } else if let Some(build) = &entry.local_build {
                builder.build_registered(element, child_count, entry, build)?;
            }
            if !builder.style_diagnostics.is_empty() {
                return Err(build_error(
                    element,
                    format!(
                        "UI validation diagnostics: styles={:?}",
                        builder.style_diagnostics
                    ),
                ));
            }
            Ok(Some(AuthoringParentLayout { kind, cell_size }))
        })
    }

    /// Checks the actual lowered edge head, including the XML-over-CSS source
    /// precedence, using the same Slot and Grid parsers as a full build.
    pub fn validate_authoring_edge(
        &self,
        parent: Option<AuthoringParentLayout>,
        child: &UiElement,
        styles: &StyleSheet,
    ) -> Result<(), DeclarativeError> {
        let layout = *self
            .layout_descriptor(&child.tag)
            .ok_or_else(|| Self::unavailable_widget_error(&child.tag))?;
        let (resolved, _, _) = layout_validation::resolve_layout(
            child,
            styles,
            &Theme::default(),
            self.descriptor_ref(&child.tag),
        )?;
        let slot =
            layout_validation::validate_incoming_slot(&resolved, parent.map(|p| p.kind), layout)?;
        if let Some(parent) = parent
            && parent.kind == SlotParentKind::Grid
        {
            layout_slots::validate_grid_indices(child)?;
            if let Some(ValidatedSlot::Overlay(slot)) = slot {
                layout_slots::validate_grid_slot_basis(&resolved, &slot, parent.cell_size)?;
            }
        }
        Ok(())
    }

    /// Region wrappers have their own CSS identity and cannot own a Slot.
    pub fn validate_authoring_region(
        &self,
        element: &UiElement,
        styles: &StyleSheet,
    ) -> Result<(), DeclarativeError> {
        let (resolved, _, _) =
            layout_validation::resolve_layout(element, styles, &Theme::default(), None)?;
        if resolved
            .attributes
            .keys()
            .any(|name| name.starts_with("slot-"))
        {
            return Err(build_error(
                element,
                "structural elements have no parent Slot",
            ));
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::declarative::AuthoringInputShape;

    // Test-only registered extension. The actual label is local to this crate,
    // while the registration uses only the public extension contract.
    impl AuthoringLeaf for Label {
        type Configuration = bool;
        fn parse(
            attributes: &BTreeMap<String, String>,
            _: &str,
            _: &ResolvedStyle,
        ) -> Result<bool, DeclarativeError> {
            match attributes.get("flag").map(String::as_str) {
                Some("yes") => Ok(true),
                Some("no") | None => Ok(false),
                _ => Err(DeclarativeError::Xml("invalid flag".into())),
            }
        }
        fn from_configuration(flag: bool) -> Result<Self, DeclarativeError> {
            Ok(Self::new(if flag { "yes" } else { "no" }))
        }
        fn factory_upper(_: u64) -> Option<AuthoringValidationUpper> {
            Some(AuthoringValidationUpper {
                staged_bytes: 2048,
                work_units: 8192,
            })
        }
    }

    #[test]
    fn fixed_leaf_and_full_build_share_parser_opaque_validator_never_grants_local_credit() {
        let mut registry = WidgetFactoryRegistry::new();
        let layout = WidgetLayoutDescriptor {
            capability: WidgetLayoutCapability::Slot,
            participation: Some(LayoutParticipation::Flow),
            ..Default::default()
        };
        registry
            .register_authoring_leaf::<Label>(WidgetDescriptor::custom("Sample"), layout)
            .unwrap();
        registry
            .register("Opaque", |_, _| {
                panic!("arbitrary factory is outside local scope")
            })
            .unwrap();
        registry
            .register_author_validator("Opaque", |_| {
                panic!("pure validator alone does not grant local scope")
            })
            .unwrap();
        let sheet = StyleSheet::default();
        for value in ["yes", "no", "invalid"] {
            let doc = UiDocument::parse(&format!("<Sample flag='{value}'/>")).unwrap();
            let local = registry
                .validate_authoring_node(&doc.root, 0, &sheet)
                .map(|v| v.is_some());
            assert_eq!(local.is_ok(), value != "invalid");
            assert_eq!(
                local.unwrap_or(false),
                doc.validate_authoring(&sheet, &registry).is_ok()
            );
        }
        assert_eq!(
            registry.authoring_contract("Sample").unwrap().widget_bytes,
            size_of::<Label>() as u64
        );
        let opaque = UiDocument::parse("<Opaque/>").unwrap();
        assert!(
            registry
                .validate_authoring_node(&opaque.root, 0, &sheet)
                .unwrap()
                .is_none()
        );
        let shape = sheet.authoring_shape().unwrap();
        assert!(
            registry
                .authoring_node_upper("Opaque", Default::default(), shape)
                .is_none()
        );
        assert!(
            registry
                .authoring_node_upper("Sample", Default::default(), shape)
                .is_some()
        );
        registry
            .register_author_validator("Sample", |_| Ok(()))
            .unwrap();
        assert!(!registry.authoring_contract("Sample").unwrap().local);
        assert!(
            registry
                .authoring_node_upper("Sample", Default::default(), shape)
                .is_none()
        );
    }

    #[test]
    fn unbounded_shape_does_not_wrap_or_run_factory() {
        let registry = WidgetFactoryRegistry::new();
        let sheet = StyleSheet::default().authoring_shape().unwrap();
        let shape = AuthoringInputShape {
            text_bytes: u64::MAX,
            ..Default::default()
        };
        assert!(
            registry
                .authoring_node_upper("Label", shape, sheet)
                .is_none()
        );
        let shape = AuthoringInputShape {
            formatted: true,
            ..Default::default()
        };
        assert!(
            registry
                .authoring_node_upper("Label", shape, sheet)
                .is_some()
        );
    }
}

#[cfg(test)]
mod field_source_tests {
    use super::*;

    #[test]
    fn typed_geometry_pays_the_same_extra_staging_without_entering_leaf_parsers() {
        let registry = WidgetFactoryRegistry::new();
        let sheet = StyleSheet::default().authoring_shape().unwrap();
        let edge = AuthoringInputShape {
            text_bytes: 900,
            attributes: 10,
            ..Default::default()
        };
        let mut staged = None;
        for tag in [
            "Label",
            "Slider",
            "TextInput",
            #[cfg(feature = "color-picker")]
            "ColorPicker",
            #[cfg(feature = "math-formula")]
            "MathFormula",
        ] {
            let start = AuthoringInputShape::widget(tag, 30, "").unwrap();
            let mut changed = start;
            changed.add_slot_fields(edge).unwrap();
            let before = registry.authoring_node_upper(tag, start, sheet).unwrap();
            let after = registry.authoring_node_upper(tag, changed, sheet).unwrap();
            let extra = after.staged_bytes - before.staged_bytes;
            assert!(extra > 0);
            assert_eq!(extra, *staged.get_or_insert(extra), "{tag}");
        }
    }

    #[test]
    fn parsed_and_raw_declarations_quote_matching_real_parser_fields() {
        let registry = WidgetFactoryRegistry::new();
        let css = "Label { font-family: 'A', B; padding: 4; }";
        let parsed = StyleSheet::parse(css).unwrap().authoring_shape().unwrap();
        let raw = StyleSheet::authoring_quote_parse_shape(
            "Label { FONT-F/*x*/AMILY: 'A', B; padding: 4; }",
        )
        .unwrap();
        assert_eq!(parsed.declarations.fields, raw.expanded_declarations.fields);
        let mut small = AuthoringInputShape::widget("Label", 5, "42").unwrap();
        let mut large = small;
        small.add_widget_attribute("format", "%.2f").unwrap();
        large.add_widget_attribute("format", "%.9000f").unwrap();
        let a = registry
            .authoring_node_upper("Label", small, parsed)
            .unwrap();
        let b = registry
            .authoring_node_upper("Label", large, parsed)
            .unwrap();
        assert!(b.staged_bytes > a.staged_bytes + 8998);
    }
}
