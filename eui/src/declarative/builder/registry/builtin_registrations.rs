use super::super::*;
use super::RegisteredFactory;
use super::layout_descriptors::builtin_descriptor;

impl WidgetFactoryRegistry {
    /// 一次登记内置 Widget 标签及兼容别名；数据条目和内容包装器由各父工厂专用解析。
    pub(super) fn register_builtins(&mut self) {
        use BindingProperty::{Checked, Selected, Text, Value};
        #[cfg(feature = "floating-window")]
        use UiActionKind::Moved;
        #[cfg(feature = "date-picker")]
        use UiActionKind::ViewChanged;
        use UiActionKind::{
            Activated, Cancelled, Cleared, Closed, Collapsed, Completed, Confirmed,
            ContextRequested, Decremented, Dismissed, EditCancelled, EditConfirmed, EditStarted,
            Expanded, Highlighted, Incremented, Opened, Pressed, Released, Resized,
            SelectionChanged, Submitted, ValueChanged,
        };
        use WidgetChildPolicy::{
            KeyedMultiple, Multiple, None as NoChildren, OptionalSingle, Single,
        };

        fn native_size<W: Widget>(
            _: for<'a> fn(
                &mut Builder<'a>,
                &UiElement,
                &[UiElement],
                &ResolvedStyle,
            ) -> Result<W, DeclarativeError>,
        ) -> u64 {
            std::mem::size_of::<W>() as u64
        }

        macro_rules! builtin {
            ($tag:literal, $binding:expr, $adapter:expr, $method:ident, $properties:expr, $actions:expr, $children:expr $(, $allocation:ident)?) => {
                self.add_builtin(
                    builtin_descriptor($tag, $binding, $properties, $actions, $children),
                    $adapter,
                    RegisteredFactory::Builtin(|builder, element, style| Ok(Box::new(builder.$method(element, style)?))),
                    native_size(|builder, element, _, style| builder.$method(element, style)),
                    builtin!(@allocation $($allocation)?),
                );
            };
            (@allocation) => {ParserAllocation::Opaque};
            (@allocation $kind:ident) => {ParserAllocation::$kind};
        }
        macro_rules! branch {
            ($tag:literal, $binding:expr, $adapter:expr, $method:ident, $properties:expr, $actions:expr, $children:expr $(, $allocation:ident)?) => {
                self.add_builtin(
                    builtin_descriptor($tag, $binding, $properties, $actions, $children),
                    $adapter,
                    RegisteredFactory::Branch(|builder, element, children, style| Ok(Box::new(builder.$method(element, children, style)?))),
                    native_size(|builder, element, children, style| builder.$method(element, children, style)),
                    builtin!(@allocation $($allocation)?),
                );
            };
        }

        let flow_properties = &["padding", "spacing", "row", "column", "size"];
        let size_box_properties = &[
            "padding",
            "width",
            "height",
            "min-width",
            "min-height",
            "max-width",
            "max-height",
        ];
        let frame_properties = &["padding", "outer-margin", "frame-role", "clip-content"];
        let badge_properties = &["count", "status", "text"];
        #[cfg(feature = "border-beam")]
        branch!(
            "BorderBeam",
            None,
            None,
            build_border_beam,
            border_beam::FIELDS,
            &[],
            Single,
            Beam
        );
        #[cfg(feature = "date-picker")]
        let date_picker_properties = &[
            "value",
            "format",
            "min-date",
            "max-date",
            "placeholder",
            "open",
            "allow-clear",
            "show-today",
            "need-confirm",
            "input-read-only",
            "disabled",
            "bind",
        ];
        let choice_properties = &[
            "value",
            "options",
            "searchable",
            "allow-clear",
            "disabled",
            "bind",
        ];

        branch!(
            "ApplicationLayerHost",
            None,
            None,
            build_application_layer_host,
            &[],
            &[],
            Multiple
        );

        branch!(
            "Visibility",
            None,
            None,
            build_visibility,
            &["state"],
            &[],
            Single,
            LayoutFields
        );
        branch!(
            "AnchorPanel",
            None,
            None,
            build_anchor_panel,
            &["padding"],
            &[],
            Multiple,
            LayoutFields
        );
        branch!(
            "OverlayPanel",
            None,
            None,
            build_overlay_panel,
            &["padding"],
            &[],
            Multiple,
            LayoutFields
        );

        branch!(
            "Panel",
            None,
            None,
            build_panel,
            flow_properties,
            &[],
            Multiple
        );
        branch!(
            "DockPanel",
            None,
            None,
            build_dock,
            flow_properties,
            &[],
            Multiple,
            LayoutFields
        );
        builtin!(
            "Splitter",
            None,
            None,
            build_splitter,
            &[
                "orientation",
                "lazy",
                "disabled",
                "collapse-icons",
                "semantics-label"
            ],
            &[
                EditStarted,
                Resized,
                Completed,
                EditConfirmed,
                EditCancelled,
                Collapsed,
                Expanded
            ],
            Multiple
        );
        branch!(
            "VBox",
            None,
            None,
            build_vbox,
            flow_properties,
            &[],
            Multiple,
            LayoutFields
        );
        branch!(
            "HBox",
            None,
            None,
            build_hbox,
            flow_properties,
            &[],
            Multiple,
            LayoutFields
        );
        branch!(
            "Column",
            None,
            None,
            build_vbox,
            flow_properties,
            &[],
            Multiple,
            LayoutFields
        );
        branch!(
            "Row",
            None,
            None,
            build_hbox,
            flow_properties,
            &[],
            Multiple,
            LayoutFields
        );
        branch!(
            "Stack",
            None,
            None,
            build_overlay_panel,
            &["padding"],
            &[],
            Multiple,
            LayoutFields
        );
        branch!(
            "WrapBox",
            None,
            None,
            build_wrap_box,
            &["padding", "spacing", "gap"],
            &[],
            Multiple,
            LayoutFields
        );
        branch!(
            "GridPanel",
            None,
            None,
            build_grid,
            &["padding", "spacing", "gap", "cell-size", "row", "column"],
            &[],
            Multiple,
            LayoutFields
        );
        branch!(
            "UniformGridPanel",
            None,
            None,
            build_uniform_grid,
            &[
                "padding",
                "spacing",
                "gap",
                "cell-size",
                "row",
                "column",
                "columns"
            ],
            &[],
            Multiple,
            LayoutFields
        );
        branch!(
            "SizeBox",
            None,
            None,
            build_size_box,
            size_box_properties,
            &[],
            OptionalSingle,
            LayoutFields
        );
        branch!(
            "Frame",
            None,
            None,
            build_frame,
            frame_properties,
            &[],
            Single,
            LayoutFields
        );
        branch!(
            "FrameContainer",
            None,
            None,
            build_frame,
            frame_properties,
            &[],
            Single,
            LayoutFields
        );
        #[cfg(feature = "retainer")]
        for tag in ["Retainer", "RetainerPanel"] {
            self.add_builtin(
                builtin_descriptor(tag, None, &["clip-content"], &[], Single),
                None,
                RegisteredFactory::Builtin(|builder, element, _| {
                    Ok(Box::new(builder.build_retainer(element)?))
                }),
                native_size(|builder, element, _, _| builder.build_retainer(element)),
                ParserAllocation::Opaque,
            );
        }
        branch!(
            "ScrollView",
            None,
            None,
            build_scroll_view,
            &[
                "padding",
                "horizontal-scroll",
                "vertical-scroll",
                "background"
            ],
            &[],
            Single,
            LayoutFields
        );
        branch!(
            "Canvas",
            None,
            None,
            build_canvas,
            &[
                "padding",
                "content-size",
                "view-origin",
                "zoom",
                "min-zoom",
                "max-zoom"
            ],
            &[],
            Multiple,
            LayoutFields
        );
        builtin!(
            "Button",
            Some(Text),
            Some(button_binding()),
            build_button,
            &[
                "text",
                "enabled",
                "disabled",
                "type",
                "bind",
                "on-click",
                "icon-ref",
                "size",
                "shape",
                "icon-placement",
                "loading",
                "danger",
                "ghost",
                "block",
                "semantics-label"
            ],
            &[Activated],
            NoChildren,
            TextFields
        );
        builtin!(
            "Checkbox",
            Some(Checked),
            Some(checkbox_binding()),
            build_checkbox,
            &["text", "checked", "indeterminate", "disabled", "bind"],
            &[ValueChanged],
            NoChildren,
            TextFields
        );
        builtin!(
            "RadioButton",
            Some(Checked),
            Some(radio_button_binding()),
            build_radio_button,
            &["text", "checked", "disabled", "bind"],
            &[SelectionChanged],
            NoChildren
        );
        builtin!(
            "RadioGroup",
            Some(Text),
            Some(radio_group_binding()),
            build_radio_group,
            &[
                "value",
                "bind",
                "disabled",
                "orientation",
                "option-type",
                "button-style",
                "size",
                "block",
                "semantics-label"
            ],
            &[SelectionChanged],
            KeyedMultiple
        );
        #[cfg(feature = "descriptions")]
        builtin!(
            "Descriptions",
            None,
            None,
            build_descriptions,
            &[
                "title",
                "column",
                "responsive-columns",
                "layout",
                "bordered",
                "colon",
                "size",
                "disabled"
            ],
            &[],
            KeyedMultiple
        );
        builtin!(
            "Tooltip",
            None,
            None,
            build_tooltip,
            &[
                "title",
                "content",
                "placement",
                "trigger",
                "enter-delay",
                "leave-delay",
                "arrow",
                "arrow-point-at-center",
                "auto-adjust-overflow",
                "open",
                "disabled"
            ],
            &[Opened, Closed],
            Single
        );
        builtin!(
            "Badge",
            Some(Value),
            Some(badge_binding()),
            build_badge,
            badge_properties,
            &[],
            OptionalSingle
        );
        builtin!(
            "BadgeRibbon",
            None,
            None,
            build_badge_ribbon,
            badge_properties,
            &[],
            Single
        );
        builtin!(
            "Label",
            Some(Text),
            Some(label_binding()),
            build_label,
            &["text"],
            &[],
            NoChildren,
            NumberFormat
        );
        builtin!(
            "Text",
            Some(Text),
            Some(text_binding()),
            build_text,
            &["text", "bind"],
            &[],
            NoChildren
        );
        #[cfg(feature = "math-formula")]
        builtin!(
            "MathFormula",
            Some(Text),
            Some(math_formula_binding()),
            build_math_formula,
            &["text", "math-style", "semantics-label", "bind"],
            &[],
            NoChildren,
            Formula
        );
        let mut typography_descriptor = builtin_descriptor(
            "Typography",
            Some(Text),
            &[
                "text",
                "variant",
                "level",
                "type",
                "disabled",
                "mark",
                "code",
                "keyboard",
                "underline",
                "delete",
                "strong",
                "italic",
                "copyable",
                "copy-text",
                "editable",
                "editing",
                "edit-max-length",
                "ellipsis",
                "ellipsis-rows",
                "expandable",
                "collapsible",
                "expanded",
                "suffix",
                "expand-symbol",
                "collapse-symbol",
                "bind",
            ],
            &[
                Completed,
                Opened,
                ValueChanged,
                Submitted,
                Cancelled,
                Expanded,
                Collapsed,
            ],
            NoChildren,
        );
        typography_descriptor.style_properties.extend(
            [
                "color",
                "line-height",
                "margin-top",
                "margin-bottom",
                "mark-background",
                "code-background",
                "code-border-color",
            ]
            .into_iter()
            .map(str::to_owned),
        );
        self.add_builtin(
            typography_descriptor,
            Some(typography_binding()),
            RegisteredFactory::Builtin(|builder, element, style| {
                Ok(Box::new(builder.build_typography(element, style)?))
            }),
            native_size(|builder, element, _, style| builder.build_typography(element, style)),
            ParserAllocation::TextFields,
        );
        builtin!(
            "Icon",
            Some(BindingProperty::IconRef),
            Some(icon_binding()),
            build_icon,
            &[
                "text",
                "symbol",
                "icon-ref",
                "svg-path",
                "view-box",
                "svg-mode",
                "bind",
                "bind-property"
            ],
            &[],
            NoChildren
        );
        self.registrations
            .get_mut("Icon")
            .expect("Icon was just registered")
            .descriptor
            .style_properties
            .extend(["size", "icon-size"].map(str::to_owned));
        builtin!(
            "Image",
            None,
            None,
            build_image,
            &["source", "fit"],
            &[],
            NoChildren
        );
        builtin!(
            "Divider",
            None,
            None,
            build_divider,
            &["orientation"],
            &[],
            NoChildren
        );
        builtin!(
            "Alert",
            None,
            None,
            build_alert,
            &["kind", "title", "description", "show-icon", "closable", "open"],
            &[Dismissed],
            NoChildren
        );
        builtin!(
            "Tag",
            None,
            None,
            build_tag,
            &["tone", "text", "bordered", "closable", "clickable", "selected"],
            &[Activated, Dismissed],
            NoChildren
        );
        builtin!(
            "Empty",
            None,
            None,
            build_empty,
            &["title", "description"],
            &[],
            OptionalSingle
        );
        builtin!(
            "Spinner",
            None,
            None,
            build_spinner,
            &["size", "label", "spinning"],
            &[],
            NoChildren
        );
        builtin!(
            "Form",
            None,
            None,
            build_form,
            &["layout", "label-width"],
            &[],
            KeyedMultiple
        );
        builtin!(
            "RichText",
            None,
            None,
            build_rich_text,
            &["text"],
            &[],
            NoChildren
        );
        builtin!(
            "ProgressBar",
            Some(Value),
            Some(progress_bar_binding()),
            build_progress_bar,
            &[
                "value",
                "min",
                "max",
                "bind",
                "type",
                "status",
                "size",
                "show-info",
                "info-text",
                "success-percent",
                "success-color",
                "stroke-color",
                "stroke-colors",
                "stroke-gradient",
                "stroke-width",
                "stroke-linecap",
                "info-placement",
                "info-align",
                "steps",
                "step-gap",
                "gap-degree",
                "gap-placement",
                "gap-position",
                "animate",
            ],
            &[],
            NoChildren,
            TextFields
        );
        builtin!(
            "InputNumber",
            Some(Value),
            Some(input_number_binding()),
            build_input_number,
            &[
                "prefix",
                "suffix",
                "format",
                "value",
                "min",
                "max",
                "step",
                "disabled",
                "drag-to-adjust",
                "read-only",
                "error",
                "bind"
            ],
            &[
                EditStarted,
                ValueChanged,
                Incremented,
                Decremented,
                Submitted,
                EditConfirmed,
                EditCancelled
            ],
            NoChildren,
            NumberFormat
        );
        builtin!(
            "TextInput",
            Some(Text),
            Some(text_input_binding()),
            build_text_input,
            &[
                "text",
                "placeholder",
                "multiline",
                "disabled",
                "read-only",
                "password",
                "submit-on-blur",
                "error",
                "size",
                "variant",
                "status",
                "prefix",
                "suffix",
                "prefix-icon",
                "suffix-icon",
                "allow-clear",
                "show-count",
                "max-length",
                "count-max",
                "count-mode",
                "password-reveal",
                "password-visible",
                "bind"
            ],
            &[ValueChanged, Submitted, Cleared],
            NoChildren,
            TextFields
        );
        builtin!(
            "AutoComplete",
            Some(Text),
            Some(auto_complete_binding()),
            build_auto_complete,
            &[
                "text",
                "placeholder",
                "disabled",
                "open",
                "loading",
                "select-on-enter",
                "bind"
            ],
            &[Opened, Closed, ValueChanged, SelectionChanged, Submitted],
            KeyedMultiple
        );
        #[cfg(feature = "time-picker")]
        builtin!(
            "TimePicker",
            Some(Text),
            Some(time_picker_binding()),
            build_time_picker,
            &[
                "value",
                "format",
                "placeholder",
                "hour-step",
                "minute-step",
                "second-step",
                "use-12-hours",
                "allow-clear",
                "show-now",
                "need-confirm",
                "open",
                "disabled",
                "input-read-only",
                "change-on-scroll",
                "hide-disabled-options",
                "disabled-hours",
                "disabled-minutes",
                "disabled-seconds",
                "placement",
                "prefix",
                "prefix-icon",
                "suffix-icon",
                "bind"
            ],
            &[Opened, Closed, ValueChanged, Cleared],
            NoChildren,
            Time
        );
        #[cfg(feature = "date-picker")]
        builtin!(
            "DatePicker",
            Some(Text),
            Some(date_picker_binding()),
            build_date_picker,
            date_picker_properties,
            &[Opened, Closed, ValueChanged, Cleared, ViewChanged],
            NoChildren
        );
        builtin!(
            "Select",
            Some(Text),
            Some(select_binding()),
            build_select,
            choice_properties,
            &[Opened, Closed, ValueChanged, SelectionChanged],
            KeyedMultiple
        );
        #[cfg(feature = "color-picker")]
        builtin!(
            "ColorPicker",
            Some(Text),
            Some(color_picker_binding()),
            build_color_picker,
            &[
                "value",
                "format",
                "mode",
                "size",
                "trigger",
                "placement",
                "arrow",
                "presets",
                "preset-groups",
                "allow-clear",
                "disabled-alpha",
                "disabled-format",
                "show-text",
                "inline-palette",
                "open",
                "disabled",
                "bind",
            ],
            &[
                Opened,
                Closed,
                Cleared,
                SelectionChanged,
                EditStarted,
                ValueChanged,
                Completed,
                EditConfirmed,
                EditCancelled
            ],
            NoChildren,
            Palette
        );
        builtin!(
            "Message",
            None,
            None,
            build_message,
            &["kind", "text", "duration", "closable", "max-count"],
            &[Opened, Closed],
            NoChildren
        );
        builtin!(
            "Popover",
            None,
            None,
            build_popover,
            &["text", "open"],
            &[Closed],
            NoChildren
        );
        builtin!(
            "Popconfirm",
            None,
            None,
            build_popconfirm,
            &["text", "confirm-text", "cancel-text", "open"],
            &[Confirmed, Cancelled, Closed],
            NoChildren
        );
        builtin!(
            "Drawer",
            None,
            None,
            build_drawer,
            &[
                "title",
                "placement",
                "size",
                "open",
                "mask",
                "mask-closable",
                "keyboard",
                "closable",
                "mask-color",
                "content-padding",
                "header-height",
                "close-color",
                "close-hover-background"
            ],
            &[Closed],
            Single
        );
        builtin!(
            "Modal",
            Some(BindingProperty::Open),
            Some(modal_binding()),
            build_modal,
            &["open", "bind", "dismiss-on-background", "dismiss-on-escape"],
            &[Dismissed],
            Single
        );
        #[cfg(feature = "floating-window")]
        builtin!(
            "Window",
            None,
            None,
            build_window,
            &[
                "title",
                "subtitle",
                "open",
                "position",
                "size",
                "closable",
                "maximizable",
                "collapsible",
                "resizable",
                "horizontal-scroll",
                "vertical-scroll"
            ],
            &[Moved, Resized, Expanded, Collapsed, Closed],
            Multiple
        );
        builtin!(
            "Collapse",
            None,
            None,
            build_collapse,
            &["accordion", "icon-position", "trigger", "size"],
            &[Expanded, Collapsed],
            KeyedMultiple
        );
        builtin!(
            "Dropdown",
            None,
            None,
            build_dropdown,
            &["placement", "trigger", "open"],
            &[Opened, Closed, SelectionChanged],
            KeyedMultiple
        );
        builtin!(
            "ContextMenu",
            None,
            None,
            build_context_menu,
            &["open"],
            &[Highlighted, SelectionChanged, Dismissed],
            KeyedMultiple
        );
        builtin!(
            "Menu",
            None,
            None,
            build_menu,
            &["mode", "selectable", "selected-key"],
            &[Activated, SelectionChanged, Expanded, Collapsed],
            KeyedMultiple
        );
        builtin!(
            "ListView",
            None,
            None,
            build_list_view,
            &["selected", "disabled"],
            &[Highlighted, SelectionChanged, Activated],
            KeyedMultiple
        );
        builtin!(
            "TreeView",
            None,
            None,
            build_tree_view,
            &[],
            &[
                Activated,
                ContextRequested,
                SelectionChanged,
                Expanded,
                Collapsed,
            ],
            KeyedMultiple
        );
        #[cfg(feature = "inspector")]
        for tag in ["Inspector", "DetailsPanel"] {
            let mut descriptor = builtin_descriptor(
                tag,
                None,
                &[
                    "title",
                    "subtitle",
                    "empty-message",
                    "search",
                    "filter",
                    "show-advanced",
                    "locked",
                ],
                &[ValueChanged, Submitted, Expanded, Collapsed],
                KeyedMultiple,
            );
            descriptor.style_properties.extend(
                [
                    "min-size",
                    "header-height",
                    "category-height",
                    "row-height",
                    "row-spacing",
                    "label-width",
                    "description-height",
                    "action-button-size",
                    "header-background",
                    "category-background",
                    "row-background",
                    "title-color",
                    "label-color",
                    "value-color",
                    "muted-color",
                    "accent-color",
                ]
                .into_iter()
                .map(str::to_owned),
            );
            descriptor.style_properties.sort();
            descriptor.style_properties.dedup();
            self.add_builtin(
                descriptor,
                None,
                RegisteredFactory::Builtin(|builder, element, style| {
                    Ok(Box::new(builder.build_inspector(element, style)?))
                }),
                native_size(|builder, element, _, style| builder.build_inspector(element, style)),
                ParserAllocation::Opaque,
            );
        }
        let mut breadcrumb = builtin_descriptor(
            "Breadcrumb",
            None,
            &["enabled", "on-activate"],
            &[Activated],
            KeyedMultiple,
        );
        breadcrumb.style_properties = styles::supported_fields("Breadcrumb")
            .iter()
            .map(|field| (*field).to_owned())
            .collect();
        self.add_builtin(
            breadcrumb,
            None,
            RegisteredFactory::Builtin(|builder, element, style| {
                Ok(Box::new(builder.build_breadcrumb(element, style)?))
            }),
            native_size(|builder, element, _, style| builder.build_breadcrumb(element, style)),
            ParserAllocation::Opaque,
        );
        builtin!(
            "TabView",
            None,
            None,
            build_tab_view,
            &["selected", "selected-key", "tab-bar", "disabled"],
            &[SelectionChanged, crate::UiActionKind::CloseRequested],
            KeyedMultiple
        );
        builtin!(
            "SegmentedControl",
            Some(Selected),
            Some(segmented_binding()),
            build_segmented,
            &[
                "selected",
                "bind",
                "size",
                "orientation",
                "shape",
                "block",
                "disabled",
                "semantics-label"
            ],
            &[SelectionChanged],
            KeyedMultiple
        );
        builtin!(
            "Slider",
            Some(Value),
            Some(slider_binding()),
            build_slider,
            &[
                "value",
                "min",
                "max",
                "step",
                "disabled",
                "bind",
                "range",
                "range-start",
                "range-end",
                "orientation",
                "vertical",
                "reverse",
                "included",
                "draggable-track",
                "dots",
                "marks",
                "tooltip",
                "tooltip-format",
            ],
            &[
                Pressed,
                Released,
                EditStarted,
                EditConfirmed,
                EditCancelled,
                Completed,
                ValueChanged
            ],
            NoChildren,
            Marks
        );
        builtin!(
            "Switch",
            Some(Checked),
            Some(switch_binding()),
            build_switch,
            &[
                "checked",
                "disabled",
                "bind",
                "size",
                "loading",
                "read-only",
                "checked-text",
                "unchecked-text",
                "checked-icon",
                "unchecked-icon",
                "semantics-label"
            ],
            &[ValueChanged],
            NoChildren,
            TextFields
        );
    }
}
