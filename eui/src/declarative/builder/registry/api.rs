use super::super::*;
use super::layout_descriptors::{SLOT_FIELDS, builtin_layout_descriptor};
use super::{AuthorValidator, FactoryRegistration, RegisteredFactory};

impl WidgetFactoryRegistry {
    /// 创建包含当前构建已启用的 EUI 内置描述的注册表；未编译的可选控件不注册。
    pub fn new() -> Self {
        Self::default()
    }

    /// 按名称登记或替换已准备的图片句柄与尺寸，返回旧配置；不读取或上传图片字节。
    pub fn set_image_resource(
        &mut self,
        name: impl Into<String>,
        resource: DeclarativeImageResource,
    ) -> Option<DeclarativeImageResource> {
        self.images.insert(name.into(), resource)
    }

    /// 读取已登记图片资源的轻量描述；未知名称返回 None。
    pub fn image_resource(&self, name: &str) -> Option<DeclarativeImageResource> {
        self.images
            .get(name)
            .or_else(|| self.catalog.as_ref()?.images.get(name))
            .copied()
    }

    /// Registers one parser shared by full build and author validation.
    /// Replacing its style adapter or pure validator retires the local route.
    pub fn register_authoring_leaf<W: AuthoringLeaf>(
        &mut self,
        mut descriptor: WidgetDescriptor,
        layout: WidgetLayoutDescriptor,
    ) -> Result<(), DeclarativeError> {
        descriptor.builtin = false;
        self.validate_custom_descriptor(&descriptor, false)?;
        if descriptor.child_policy != WidgetChildPolicy::None
            || layout.child_topology != LayoutChildTopology::Widgets
        {
            return Err(DeclarativeError::InvalidWidgetDescriptor {
                tag: descriptor.tag,
                message: "authoring leaf must have no children".into(),
            });
        }
        let build = RegisteredFactory::FixedLeaf(|element, style| {
            W::parse(&element.attributes, &element.text, style)
                .and_then(W::from_configuration)
                .map(|widget| Box::new(widget) as WidgetRef)
        });
        self.registrations.insert(
            descriptor.tag.clone(),
            FactoryRegistration {
                build: build.clone(),
                local_build: Some(build),
                local_fields: None,
                widget_bytes: std::mem::size_of::<W>() as u64,
                parser_allocation: ParserAllocation::Opaque,
                leaf_upper: Some(W::factory_upper),
                descriptor,
                layout,
                style: None,
                binding: None,
                author_validator: Some(|element| {
                    W::parse(
                        &element.attributes,
                        &element.text,
                        &ResolvedStyle::default(),
                    )
                    .map(|_| ())
                }),
            },
        );
        Ok(())
    }

    /// Extra factory-owned bytes supplied by a constrained extension, excluding
    /// its box and generic style/binding/metadata costs. Other callbacks confer
    /// no bound through this route.
    pub fn authoring_leaf_allocation_upper(&self, tag: &str, input_text_bytes: u64) -> Option<u64> {
        Some((self.factory_cost(tag)?.leaf?)(input_text_bytes)?.staged_bytes)
    }

    /// 注册无绑定的自定义叶子工厂；重复标签或空标签在插入前拒绝。
    /// 容器和绑定控件须使用带相应描述及适配器的注册入口。
    pub fn register<F>(
        &mut self,
        tag: impl Into<String>,
        factory: F,
    ) -> Result<(), DeclarativeError>
    where
        F: Fn(&UiElement, &ResolvedStyle) -> Result<WidgetRef, DeclarativeError> + 'static,
    {
        let tag = tag.into();
        self.register_descriptor(WidgetDescriptor::custom(tag), factory)
    }

    /// 同时注册自定义工厂及供编辑器、校验器查询的合同。
    pub fn register_descriptor<F>(
        &mut self,
        mut descriptor: WidgetDescriptor,
        factory: F,
    ) -> Result<(), DeclarativeError>
    where
        F: Fn(&UiElement, &ResolvedStyle) -> Result<WidgetRef, DeclarativeError> + 'static,
    {
        let factory =
            move |_: &mut dyn WidgetBuildContext, element: &UiElement, style: &ResolvedStyle| {
                factory(element, style)
            };
        descriptor.builtin = false;
        self.validate_custom_descriptor(&descriptor, false)?;
        self.registrations.insert(
            descriptor.tag.clone(),
            FactoryRegistration {
                style: None,
                build: RegisteredFactory::Custom(Arc::new(factory)),
                local_build: None,
                local_fields: None,
                widget_bytes: 0,
                parser_allocation: ParserAllocation::Opaque,
                leaf_upper: None,
                descriptor,
                binding: None,
                layout: WidgetLayoutDescriptor::default(),
                author_validator: None,
            },
        );
        Ok(())
    }

    /// 注册自定义控件及完整双向绑定适配器。
    pub fn register_bindable_descriptor<F>(
        &mut self,
        mut descriptor: WidgetDescriptor,
        binding: WidgetBindingAdapter,
        factory: F,
    ) -> Result<(), DeclarativeError>
    where
        F: Fn(&UiElement, &ResolvedStyle) -> Result<WidgetRef, DeclarativeError> + 'static,
    {
        let factory =
            move |_: &mut dyn WidgetBuildContext, element: &UiElement, style: &ResolvedStyle| {
                factory(element, style)
            };
        descriptor.builtin = false;
        self.validate_custom_descriptor(&descriptor, true)?;
        self.registrations.insert(
            descriptor.tag.clone(),
            FactoryRegistration {
                style: None,
                build: RegisteredFactory::Custom(Arc::new(factory)),
                local_build: None,
                local_fields: None,
                widget_bytes: 0,
                parser_allocation: ParserAllocation::Opaque,
                leaf_upper: None,
                descriptor,
                binding: Some(binding),
                layout: WidgetLayoutDescriptor::default(),
                author_validator: None,
            },
        );
        Ok(())
    }

    /// 注册可递归构建子节点的自定义容器。
    pub fn register_composite_descriptor<F>(
        &mut self,
        descriptor: WidgetDescriptor,
        factory: F,
    ) -> Result<(), DeclarativeError>
    where
        F: Fn(
                &mut dyn WidgetBuildContext,
                &UiElement,
                &ResolvedStyle,
            ) -> Result<WidgetRef, DeclarativeError>
            + 'static,
    {
        self.register_composite(descriptor, None, factory)
    }

    /// 注册同时支持递归子节点和双向绑定的自定义容器。
    pub fn register_bindable_composite_descriptor<F>(
        &mut self,
        descriptor: WidgetDescriptor,
        binding: WidgetBindingAdapter,
        factory: F,
    ) -> Result<(), DeclarativeError>
    where
        F: Fn(
                &mut dyn WidgetBuildContext,
                &UiElement,
                &ResolvedStyle,
            ) -> Result<WidgetRef, DeclarativeError>
            + 'static,
    {
        self.register_composite(descriptor, Some(binding), factory)
    }

    /// 先校验描述与绑定合同，再一次插入组合工厂注册项；重复或无效合同不覆盖旧项。
    fn register_composite<F>(
        &mut self,
        mut descriptor: WidgetDescriptor,
        binding: Option<WidgetBindingAdapter>,
        factory: F,
    ) -> Result<(), DeclarativeError>
    where
        F: Fn(
                &mut dyn WidgetBuildContext,
                &UiElement,
                &ResolvedStyle,
            ) -> Result<WidgetRef, DeclarativeError>
            + 'static,
    {
        descriptor.builtin = false;
        self.validate_custom_descriptor(&descriptor, binding.is_some())?;
        self.registrations.insert(
            descriptor.tag.clone(),
            FactoryRegistration {
                style: None,
                build: RegisteredFactory::Custom(Arc::new(factory)),
                local_build: None,
                local_fields: None,
                widget_bytes: 0,
                parser_allocation: ParserAllocation::Opaque,
                leaf_upper: None,
                descriptor,
                binding,
                layout: WidgetLayoutDescriptor::default(),
                author_validator: None,
            },
        );
        Ok(())
    }

    /// 登记原地样式准备策略，主题更新不重复调用工厂。
    pub fn register_style_adapter(
        &mut self,
        tag: &str,
        adapter: WidgetStyleAdapter,
    ) -> Result<(), DeclarativeError> {
        let registration = self
            .registrations
            .get_mut(tag)
            .ok_or_else(|| Self::unavailable_widget_error(tag))?;
        registration.style = Some(adapter);
        // The new callback can inspect arbitrary widget state.
        registration.local_build = None;
        registration.local_fields = None;
        registration.leaf_upper = None;
        Ok(())
    }

    /// 查询标签是否由内置或自定义工厂注册。
    pub fn contains(&self, tag: &str) -> bool {
        self.descriptor_ref(tag).is_some()
    }

    /// 查询可选内置标签所需的功能，不论本次构建是否已经启用。
    /// 消费方可据此核对自己的能力开关；此查询不登记工厂或自动开启功能。
    pub fn optional_feature(tag: &str) -> Option<&'static str> {
        Self::optional_feature_state(tag).map(|(feature, _)| feature)
    }

    /// 查询因 EUI 编译功能关闭而不可用的内置标签；自定义注册仍由本实例决定。
    pub fn unavailable_feature(tag: &str) -> Option<&'static str> {
        Self::optional_feature_state(tag)
            .and_then(|(feature, enabled)| (!enabled).then_some(feature))
    }

    /// 集中维护标签、功能和本次编译状态，别名与调用方共享同一张映射。
    fn optional_feature_state(tag: &str) -> Option<(&'static str, bool)> {
        match tag {
            "Descriptions" => Some(("descriptions", cfg!(feature = "descriptions"))),
            "ColorPicker" => Some(("color-picker", cfg!(feature = "color-picker"))),
            "DatePicker" => Some(("date-picker", cfg!(feature = "date-picker"))),
            "TimePicker" => Some(("time-picker", cfg!(feature = "time-picker"))),
            "MathFormula" => Some(("math-formula", cfg!(feature = "math-formula"))),
            "Inspector" | "DetailsPanel" => Some(("inspector", cfg!(feature = "inspector"))),
            "Window" => Some(("floating-window", cfg!(feature = "floating-window"))),
            "Retainer" | "RetainerPanel" => Some(("retainer", cfg!(feature = "retainer"))),
            _ => None,
        }
    }

    /// 真实构建、作者验证和布局诊断共用的缺失控件错误。
    pub(in crate::declarative::builder) fn unavailable_widget_error(tag: &str) -> DeclarativeError {
        Self::unavailable_feature(tag).map_or_else(
            || DeclarativeError::UnknownWidget(tag.to_owned()),
            |feature| DeclarativeError::Build {
                tag: tag.to_owned(),
                message: format!("widget is not compiled; enable the eui/{feature} Cargo feature"),
            },
        )
    }

    /// 为自定义作者控件登记进程内纯属性校验，不构建控件或加载资源。
    /// 合同由代码注册，作者文档不能自行启用该校验资格。
    pub fn register_author_validator(
        &mut self,
        tag: &str,
        validate: fn(&UiElement) -> Result<(), DeclarativeError>,
    ) -> Result<(), DeclarativeError> {
        let entry = self
            .registrations
            .get_mut(tag)
            .ok_or_else(|| Self::unavailable_widget_error(tag))?;
        if entry.descriptor.builtin {
            return Err(DeclarativeError::InvalidWidgetDescriptor {
                tag: tag.to_owned(),
                message: "built-in author contracts cannot be replaced".into(),
            });
        }
        entry.author_validator = Some(validate);
        entry.local_build = None;
        entry.local_fields = None;
        entry.leaf_upper = None;
        Ok(())
    }

    /// 判断标签是否有内置或显式注册的纯作者合同；可运行工厂本身不授予此资格。
    pub fn supports_authoring(&self, tag: &str) -> bool {
        self.descriptor_ref(tag)
            .is_some_and(|d| d.builtin || self.author_validator(tag).is_some())
    }

    /// The same literal rendering hint used by XML and full widget builds.
    pub fn render_surface_policy(
        &self,
        element: &UiElement,
    ) -> Result<UiSurfacePolicy, DeclarativeError> {
        self.descriptor_ref(&element.tag)
            .ok_or_else(|| Self::unavailable_widget_error(&element.tag))?
            .render_surface_policy(element)
    }

    fn author_validator(&self, tag: &str) -> Option<AuthorValidator> {
        self.registrations
            .get(tag)
            .and_then(|e| e.author_validator)
            .or_else(|| self.catalog_entry(tag)?.author_validator)
    }

    pub(in crate::declarative::builder) fn default_author_style_check(tag: &str) -> bool {
        matches!(tag, "ContextMenu" | "ProgressBar")
    }

    pub(in crate::declarative::builder) fn clones_author_style(tag: &str) -> bool {
        if cfg!(feature = "descriptions") && tag == "Descriptions" {
            return false;
        }
        matches!(
            tag,
            "ContextMenu"
                | "TextInput"
                | "TimePicker"
                | "Switch"
                | "SegmentedControl"
                | "Splitter"
                | "ProgressBar"
                | "Descriptions"
        )
    }

    /// 执行自定义纯属性校验；内置控件沿用 EUI 校验器。
    pub fn validate_author_properties(&self, element: &UiElement) -> Result<(), DeclarativeError> {
        let descriptor = self
            .descriptor_ref(&element.tag)
            .ok_or_else(|| Self::unavailable_widget_error(&element.tag))?;
        descriptor.render_surface_policy(element)?;
        if let Some(validate) = self.author_validator(&element.tag) {
            return validate(element);
        }
        if descriptor.builtin {
            if element.tag == "ContextMenu" {
                builtins::validate_context_menu_properties(element)?;
            }

            #[cfg(feature = "descriptions")]
            if element.tag == "Descriptions" {
                builtins::descriptions_parameters(element, &ResolvedStyle::default())?;
            }
            if element.tag == "TextInput" {
                builtins::validate_text_input_properties(element)?;
                styles::text_input_size(element, &ResolvedStyle::default())?;
                styles::text_input_variant(element, &ResolvedStyle::default())?;
            }
            #[cfg(feature = "time-picker")]
            if element.tag == "TimePicker" {
                builtins::validate_time_picker_properties(element)?;
                styles::text_input_size(element, &ResolvedStyle::default())?;
                styles::text_input_variant(element, &ResolvedStyle::default())?;
                builtins::time_picker_status(element, &ResolvedStyle::default())?;
            }
            if element.tag == "Switch" {
                builtins::validate_switch_properties(element)?;
            }
            if element.tag == "SegmentedControl" {
                builtins::validate_segmented_properties(element)?;
            }
            if element.tag == "Splitter" {
                builtins::validate_splitter_properties(element)?;
            }
            if Self::default_author_style_check(&element.tag) {
                self.validate_author_style(element, &ResolvedStyle::default())?;
            }
            return Ok(());
        }
        Err(DeclarativeError::InvalidWidgetDescriptor {
            tag: element.tag.clone(),
            message: "custom widget has no pure author property contract".into(),
        })
    }

    /// 通过内置控件的纯作者合同校验有效样式值，复用运行解析器，不构建控件或加载字体。
    pub fn validate_author_style(
        &self,
        element: &UiElement,
        style: &ResolvedStyle,
    ) -> Result<(), DeclarativeError> {
        reject_surface_style(element, style)?;
        if !self.contains(&element.tag) && Self::unavailable_feature(&element.tag).is_some() {
            return Err(Self::unavailable_widget_error(&element.tag));
        }
        #[cfg(feature = "descriptions")]
        if element.tag == "Descriptions" {
            builtins::descriptions_parameters(element, style)?;
            let mut target = DescriptionsStyle::from_theme(&Theme::default());
            return styles::apply_descriptions_style(element, style, &mut target);
        }
        if Self::clones_author_style(&element.tag) {
            // 与构建器保持相同的 XML 覆盖 CSS 优先级和令牌解析规则。
            let theme = Theme::default();
            let mut resolved = style.clone();
            let mut element = element.clone();
            for name in styles::supported_fields(&element.tag) {
                if let Some(value) = element.attribute(name).map(str::to_owned) {
                    override_widget_attribute(&mut resolved, &element.tag, name, &value, &theme)?;
                    if let Some(value) = resolved.get(name) {
                        element.attributes.insert((*name).into(), value.into());
                    }
                }
            }
            if element.tag == "ContextMenu" {
                let mut target = crate::ContextMenuStyle::from_theme(&theme);
                styles::apply_context_menu_style(&element, &resolved, &mut target)?;
            } else if element.tag == "ProgressBar" {
                progress::validate(&element, &resolved)?;
            } else if element.tag == "Splitter" {
                styles::validate_splitter_style(&element, &resolved)?;
            } else if element.tag == "SegmentedControl" {
                styles::validate_segmented_style(&element, &resolved)?;
            } else if element.tag == "Switch" {
                styles::validate_switch_style(&element, &resolved)?;
            } else if element.tag == "TimePicker" {
                #[cfg(feature = "time-picker")]
                styles::validate_time_picker_style(&element, &resolved)?;
            } else {
                styles::validate_text_input_style(&element, &resolved)?;
            }
        }
        Ok(())
    }

    /// 查询指定已注册标签的完整声明式合同。
    pub fn descriptor(&self, tag: &str) -> Option<WidgetDescriptor> {
        self.descriptor_ref(tag).cloned()
    }

    pub fn descriptor_ref(&self, tag: &str) -> Option<&WidgetDescriptor> {
        self.registrations
            .get(tag)
            .map(|entry| &entry.descriptor)
            .or_else(|| self.catalog_entry(tag).map(|e| &e.descriptor))
    }

    pub fn authoring_contract(&self, tag: &str) -> Option<WidgetAuthoringContract> {
        self.registrations
            .get(tag)
            .map(FactoryRegistration::contract)
            .or_else(|| self.catalog_entry(tag).map(|e| e.contract))
    }

    /// 借用当前注册项检查原生工厂身份，不克隆描述、不构建控件或分配查询结果。
    /// wire节点的Builtin分类不替代此判断，自定义组合工厂仍返回false。
    pub fn is_builtin(&self, tag: &str) -> bool {
        if let Some(entry) = self.catalog_entry(tag) {
            return entry.descriptor.builtin && entry.full_code_is_builtin();
        }
        self.registrations.get(tag).is_some_and(|entry| {
            entry.descriptor.builtin
                && matches!(
                    &entry.build,
                    RegisteredFactory::Builtin(_) | RegisteredFactory::Branch(_)
                )
        })
    }

    /// 借用当前描述的clone分配投影；不创建描述副本或调用工厂。
    pub fn descriptor_clone_allocation(&self, tag: &str) -> Option<u64> {
        use std::mem::size_of;
        fn text(value: &str) -> Option<u64> {
            if value.is_empty() {
                Some(0)
            } else {
                (value.len() as u64).checked_add(32)
            }
        }
        fn vector<T>(len: usize) -> Option<u64> {
            if len == 0 {
                Some(0)
            } else {
                (len as u64)
                    .checked_mul(size_of::<T>() as u64)?
                    .checked_add(32)
            }
        }
        let d = self.descriptor_ref(tag)?;
        let mut bytes = text(&d.tag)?;
        // property_meta 条目只借用静态字符串，克隆仅复制 Vec 缓冲本身。
        bytes = bytes
            .checked_add(vector::<BindingProperty>(d.binding_properties.len())?)?
            .checked_add(vector::<String>(d.properties.len())?)?
            .checked_add(vector::<String>(d.style_properties.len())?)?
            .checked_add(vector::<WidgetPropertyMeta<'static>>(
                d.property_meta.len(),
            )?)?
            .checked_add(vector::<UiActionKind>(d.actions.len())?)?;
        for value in d.properties.iter().chain(&d.style_properties) {
            bytes = bytes.checked_add(text(value)?)?;
        }
        Some(bytes)
    }

    /// 新建代码注册表的受控构造分配投影，不调用工厂或回调、不克隆描述。
    /// 包含HashMap/Vec增长及当前String/Arc存储；调用者须是未删除/替换入参的
    /// 代码内注册配方，不推断任意Native调用方在登记前已丢弃的临时对象。
    /// 未知捕获或图片表不授予新的费用证明。
    pub fn registration_allocation_usage(&self) -> Option<(u64, u64)> {
        use std::mem::size_of;
        const _: () = assert!(!std::mem::needs_drop::<UiActionKind>());
        const _: () = assert!(!std::mem::needs_drop::<BindingProperty>());
        const _: () = assert!(!std::mem::needs_drop::<WidgetPropertyMeta<'static>>());
        fn text(value: &String) -> Option<u64> {
            if value.capacity() == 0 {
                Some(0)
            } else {
                (value.capacity() as u64).checked_add(32)
            }
        }
        fn vector<T>(capacity: usize) -> Option<u64> {
            if capacity == 0 {
                return Some(0);
            }
            // 构造的所有2倍growth累计容量<2*final，逐次allocation头单列。
            let grows = u64::from(usize::BITS - capacity.leading_zeros()) + 1;
            (capacity as u64)
                .checked_mul(2)?
                .checked_mul(size_of::<T>() as u64)?
                .checked_add(grows.checked_mul(32)?)?
                .checked_add(size_of::<Vec<T>>() as u64)
        }
        if !self.images.is_empty() || self.images.capacity() != 0 {
            return None;
        }
        let mut bytes = size_of::<Self>() as u64;
        let capacity = self.registrations.capacity();
        if capacity > 0 {
            // hashbrown有效capacity为raw buckets的7/8；小表分别3/7。
            let buckets = capacity.checked_add(1)?.checked_next_power_of_two()? as u64;
            let grows = u64::from(usize::BITS - (buckets as usize).leading_zeros()) + 1;
            let bucket = size_of::<(String, FactoryRegistration)>() as u64 + 1;
            bytes = bytes
                .checked_add(buckets.checked_mul(2)?.checked_mul(bucket)?)?
                .checked_add(grows.checked_mul(
                    16 + 32 + std::mem::align_of::<(String, FactoryRegistration)>() as u64,
                )?)?;
        }
        for (key, registration) in &self.registrations {
            let WidgetDescriptor {
                tag,
                default_binding: _,
                binding_properties,
                properties,
                style_properties,
                property_meta,
                actions,
                child_policy: _,
                builtin: _,
            } = &registration.descriptor;
            bytes = bytes
                .checked_add(text(key)?)?
                .checked_add(text(tag)?)?
                .checked_add(vector::<BindingProperty>(binding_properties.capacity())?)?
                .checked_add(vector::<String>(properties.capacity())?)?
                .checked_add(vector::<String>(style_properties.capacity())?)?
                .checked_add(vector::<WidgetPropertyMeta<'static>>(
                    property_meta.capacity(),
                )?)?
                .checked_add(vector::<UiActionKind>(actions.capacity())?)?;
            for value in properties.iter().chain(style_properties) {
                bytes = bytes.checked_add(text(value)?)?;
            }
            if let RegisteredFactory::Custom(factory) = &registration.build {
                if std::mem::size_of_val(factory.as_ref()) != 0
                    || std::mem::align_of_val(factory.as_ref()) > std::mem::align_of::<usize>()
                {
                    return None;
                }
                bytes = bytes.checked_add(2 * size_of::<usize>() as u64 + 32)?;
            }
            if let Some(style) = &registration.style {
                bytes = bytes.checked_add(style.registration_allocation()?)?;
            }
        }
        Some((bytes.checked_mul(4)?, bytes))
    }

    /// 无需构建控件即可查询其原地更新支持的样式字段。
    /// 内置控件与校验器共用允许列表，自定义工厂提供自己的描述合同。
    pub fn supported_style_fields(&self, tag: &str) -> Option<Vec<String>> {
        Some(
            self.supported_style_field_names(tag)?
                .map(str::to_owned)
                .collect(),
        )
    }
    /// Borrow the same resolved style allowlist when discovery only needs
    /// to visit or measure the field names.
    pub fn supported_style_field_names(&self, tag: &str) -> Option<impl Iterator<Item = &str>> {
        let d = self.descriptor_ref(tag)?;
        let (builtin, registered) = if d.builtin {
            (styles::supported_fields(tag), &[][..])
        } else {
            (&[][..], d.style_properties.as_slice())
        };
        Some(
            builtin
                .iter()
                .copied()
                .chain(registered.iter().map(String::as_str)),
        )
    }

    /// 按稳定标签顺序返回全部注册描述。
    pub fn descriptors(&self) -> Vec<WidgetDescriptor> {
        let mut descriptors = self.iter_descriptors().cloned().collect::<Vec<_>>();
        descriptors.sort_by(|left, right| left.tag.cmp(&right.tag));
        descriptors
    }

    /// 导出供 AI Agent 与校验工具使用的机器可读 JSON Schema 描述（覆盖标签、属性、绑定、样式、动作、子策略与 Slot 字段）。
    pub fn export_agent_schema_json(&self) -> serde_json::Value {
        let mut widgets = Vec::new();
        for descriptor in self.descriptors() {
            let layout = self.layout_descriptor(&descriptor.tag);
            let slot_fields = self
                .slot_fields(&descriptor.tag)
                .into_iter()
                .map(|field| {
                    serde_json::json!({
                        "name": field.name,
                        "value_type": format!("{:?}", field.value_type),
                        "units": field.units.iter().map(|u| format!("{u:?}")).collect::<Vec<_>>(),
                        "default_value": field.default_value,
                        "bindable": field.bindable,
                    })
                })
                .collect::<Vec<_>>();
            widgets.push(serde_json::json!({
                "tag": descriptor.tag,
                "builtin": descriptor.builtin,
                "child_policy": format!("{:?}", descriptor.child_policy),
                "default_binding": descriptor.default_binding.map(|p| format!("{p:?}")),
                "binding_properties": descriptor.binding_properties.iter().map(|p| format!("{p:?}")).collect::<Vec<_>>(),
                "properties": descriptor.properties,
                "style_properties": descriptor.style_properties,
                "actions": descriptor.actions.iter().map(|a| format!("{a:?}")).collect::<Vec<_>>(),
                "child_slot": layout.map(|l| format!("{:?}", l.child_slot)),
                "slot_fields": slot_fields,
            }));
        }
        serde_json::json!({
            "schema_version": 1,
            "widget_count": widgets.len(),
            "widgets": widgets,
        })
    }

    /// 导出紧凑的逐控件 Markdown 速查表，方便 Agent 低 Token 检索。
    pub fn export_agent_markdown(&self) -> String {
        let mut out = String::from(
            "# EUI 声明式控件速查表（自动生成）\n\n\
             | Tag | Child Policy | Default Binding | Props | Style Fields | Actions |\n\
             | --- | --- | --- | --- | --- | --- |\n",
        );
        for d in self.descriptors() {
            let binding = d
                .default_binding
                .map_or_else(|| "—".to_owned(), |p| format!("{p:?}"));
            let props = if d.properties.is_empty() {
                "—".to_owned()
            } else {
                d.properties.join(", ")
            };
            let styles = if d.style_properties.is_empty() {
                "—".to_owned()
            } else {
                d.style_properties.join(", ")
            };
            let actions = if d.actions.is_empty() {
                "—".to_owned()
            } else {
                d.actions
                    .iter()
                    .map(|a| format!("{a:?}"))
                    .collect::<Vec<_>>()
                    .join(", ")
            };
            out.push_str(&format!(
                "| `{}` | `{:?}` | `{binding}` | {props} | {styles} | {actions} |\n",
                d.tag, d.child_policy
            ));
        }
        out
    }

    /// 不实例化控件，直接查询已注册布局合同。
    pub fn layout_descriptor(&self, tag: &str) -> Option<&WidgetLayoutDescriptor> {
        self.registrations
            .get(tag)
            .map(|entry| &entry.layout)
            .or_else(|| self.catalog_entry(tag).map(|e| &e.layout))
    }

    /// 登记自定义工厂必须遵守的布局合同；内置合同与实现同步维护，此入口不允许修改。
    pub fn register_layout_descriptor(
        &mut self,
        tag: &str,
        descriptor: WidgetLayoutDescriptor,
    ) -> Result<(), DeclarativeError> {
        let entry = self
            .registrations
            .get_mut(tag)
            .ok_or_else(|| Self::unavailable_widget_error(tag))?;
        if entry.descriptor.builtin {
            return Err(DeclarativeError::InvalidWidgetDescriptor {
                tag: tag.to_owned(),
                message: "built-in layout contracts cannot be replaced".into(),
            });
        }
        entry.layout = descriptor;
        entry.local_build = None;
        entry.local_fields = None;
        entry.leaf_upper = None;
        Ok(())
    }

    /// 按稳定顺序返回该父容器的子节点可用字段。
    pub fn slot_fields(&self, parent_tag: &str) -> Vec<&'static SlotFieldDescriptor> {
        let Some(parent) = self.layout_descriptor(parent_tag) else {
            return Vec::new();
        };
        SLOT_FIELDS
            .iter()
            .filter(|field| field.parents.contains(&parent.child_slot))
            .collect()
    }

    /// Iterates borrowed descriptors without imposing UI palette order.
    pub fn iter_descriptors(&self) -> impl Iterator<Item = &WidgetDescriptor> {
        self.registrations
            .values()
            .map(|registration| &registration.descriptor)
            .chain(
                self.catalog
                    .iter()
                    .flat_map(|c| c.entries.values().map(|e| &e.descriptor)),
            )
    }

    /// 只读检查非空唯一标签、默认绑定成员关系及适配器一致性；不调用工厂。
    fn validate_custom_descriptor(
        &self,
        descriptor: &WidgetDescriptor,
        has_binding_adapter: bool,
    ) -> Result<(), DeclarativeError> {
        let invalid = |message: String| DeclarativeError::InvalidWidgetDescriptor {
            tag: descriptor.tag.clone(),
            message,
        };
        if descriptor.tag.trim().is_empty() {
            return Err(invalid("tag must not be empty".into()));
        }
        if self.registrations.contains_key(&descriptor.tag) {
            return Err(DeclarativeError::DuplicateWidgetDescriptor(
                descriptor.tag.clone(),
            ));
        }
        if let Some(default) = descriptor.default_binding
            && !descriptor.binding_properties.contains(&default)
        {
            return Err(invalid(
                "default_binding must be listed in binding_properties".into(),
            ));
        }
        descriptor.validate_property_meta(&[]).map_err(invalid)?;
        if descriptor.binding_properties.is_empty() == has_binding_adapter {
            return Err(invalid(if has_binding_adapter {
                "binding adapter requires at least one binding property".into()
            } else {
                "binding properties require register_bindable_descriptor".into()
            }));
        }
        Ok(())
    }

    /// 把内置工厂、描述、绑定、样式和布局合同登记为同一项，保持查询与构建入口一致。
    pub(super) fn add_builtin(
        &mut self,
        descriptor: WidgetDescriptor,
        binding: Option<WidgetBindingAdapter>,
        build: RegisteredFactory,
        widget_bytes: u64,
        parser_allocation: ParserAllocation,
    ) {
        // 内置描述的 style_properties 是影子列表，真实样式字段以
        // styles::supported_fields 为准；校验时并入后者避免误报。
        // 内置登记是代码内合同，错误只在 debug 构建中断言暴露。
        debug_assert!(
            descriptor
                .validate_property_meta(styles::supported_fields(&descriptor.tag))
                .is_ok(),
            "invalid builtin property_meta for {}",
            descriptor.tag
        );
        let layout = builtin_layout_descriptor(&descriptor);
        // These constructors parse their own fields before attaching the children.
        // Edge parsing is independently checked with the actual projected child.
        let local_build: Option<RegisteredFactory> =
            match (descriptor.child_policy, layout.child_slot) {
                (WidgetChildPolicy::None, _)
                | (
                    _,
                    SlotParentKind::Anchor
                    | SlotParentKind::Overlay
                    | SlotParentKind::HorizontalLinear
                    | SlotParentKind::VerticalLinear
                    | SlotParentKind::Grid
                    | SlotParentKind::Wrap
                    | SlotParentKind::Dock
                    | SlotParentKind::Canvas,
                ) => Some(build.clone()),
                _ if descriptor.tag == "Visibility" => {
                    Some(RegisteredFactory::Builtin(|builder, element, _| {
                        Ok(Box::new(builder.visibility_fields(element)?))
                    }))
                }
                _ if descriptor.tag == "ScrollView" => {
                    Some(RegisteredFactory::Builtin(|builder, element, style| {
                        Ok(Box::new(builder.scroll_fields(element, style)?))
                    }))
                }
                _ if descriptor.tag == "SizeBox" => Some(build.clone()),
                _ => None,
            };
        self.registrations.insert(
            descriptor.tag.clone(),
            FactoryRegistration {
                style: styles::adapter(&descriptor.tag),
                layout,
                local_build,
                local_fields: match descriptor.tag.as_str() {
                    "Frame" | "FrameContainer" => Some(|builder, element, style| {
                        let _mount = builder.frame_fields(element, style)?;
                        if element.tag == "Frame" && !style.sources().is_empty() {
                            frame_style::initial_style_fields(style)?;
                        }
                        Ok(())
                    }),
                    _ => None,
                },
                widget_bytes,
                parser_allocation,
                leaf_upper: None,
                author_validator: None,
                build,
                descriptor,
                binding,
            },
        );
    }
}
