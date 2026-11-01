//! 签名生成的可信声明解析边界。预检实现只返回已冷建索引中的实际来源。
use crate::*;

/// 仅冷扫描可生成的入口兼容证明；不能由调用方自报 compatible bool。
#[derive(Clone, Copy, Debug)]
pub struct EntrySignatureContract {
    first: Option<(usize, usize)>,
    compatible: bool,
}
impl EntrySignatureContract {
    /// 遍历真实、按原声明顺序排列的参数合同；调用前必须支付比较访问费用。
    pub fn check<'a>(mut contracts: impl Iterator<Item = &'a [PortDeclaration]>) -> Self {
        let first = contracts.next();
        let compatible = contracts.all(|parameters| Some(parameters) == first);
        Self {
            first: first.map(|p| (p.as_ptr() as usize, p.len())),
            compatible,
        }
    }
    /// first 来源由持原 immutable owner lease 的冷索引提供。
    pub fn resolve<'a>(
        &self,
        first: Option<&'a [PortDeclaration]>,
    ) -> Result<Option<&'a [PortDeclaration]>, DefinitionError> {
        if self.first != first.map(|p| (p.as_ptr() as usize, p.len())) {
            return Err(DefinitionError::InvalidDeclaration(
                "entry signature proof belongs to a different source".into(),
            ));
        }
        if !self.compatible {
            return Err(DefinitionError::InvalidDeclaration(
                "event entry has incompatible parameter contracts".into(),
            ));
        }
        Ok(first)
    }
}

/// 内部可信桥：实现必须从当前不可变作者 owner 的完整身份索引返回借用声明。
/// 不承载用户输入、不反序列化；不能以该接口跳过来源、权限或 root 失效检查。
/// typed_upper 只使用冷建索引实现，Definition 的直接实现仅供已预付语义准备。
#[doc(hidden)]
pub trait SignatureLookup {
    fn entry_parameters(
        &self,
        graph: GraphId,
        node: NodeId,
    ) -> Result<Option<&[PortDeclaration]>, DefinitionError>;
    fn interface(&self, id: ExportId) -> Option<&InterfaceDeclaration>;
    fn local(&self, graph: GraphId, id: LocalVariableId) -> Option<&LocalVariableDeclaration>;
    fn variable(&self, id: VariableId) -> Option<&VariableDeclaration>;
    fn binding(&self, id: BindingId) -> Option<&BindingDeclaration>;
    fn parameter(&self, graph: GraphId, id: PortId) -> Option<&PortDeclaration>;
    fn event(&self, id: EventId) -> Option<&EventDeclaration>;
    fn public_import(&self, id: ImportId) -> Option<&InterfaceImport>;
    fn type_declaration(&self, ty: PinType) -> Result<&TypeDeclaration, DefinitionError>;
    fn struct_field(
        &self,
        ty: PinType,
        field: FieldId,
    ) -> Result<&StructFieldDeclaration, DefinitionError>;
    fn has_enum_variant(&self, ty: PinType, variant: VariantId) -> Result<bool, DefinitionError>;
    fn library_callable(
        &self,
        property: &LibraryCallProperty,
    ) -> Result<
        (
            &LibraryImport,
            &function_library::CallableSpec,
            &function_library::ExactCallableRef,
        ),
        DefinitionError,
    >;
    fn variable_type(&self, variable: &VariableDeclaration) -> Result<PinType, DefinitionError> {
        if let AuthorValue::Binding(binding) = variable.default {
            let binding = self.binding(binding).ok_or_else(|| {
                DefinitionError::InvalidDeclaration(
                    "node symbol is missing or belongs to another definition".into(),
                )
            })?;
            Ok(match binding.kind {
                BindingKind::Resource => PinType::Resource,
                BindingKind::LocalTarget => PinType::Handle,
            })
        } else {
            Ok(variable.data_type)
        }
    }
}
impl SignatureLookup for BlueprintDefinition {
    fn entry_parameters(
        &self,
        graph: GraphId,
        node: NodeId,
    ) -> Result<Option<&[PortDeclaration]>, DefinitionError> {
        let events = self.events.iter().filter(|event| {
            event.entry == Some(node)
                || self.handlers.iter().any(|handler| {
                    handler.graph == graph && handler.entry == node && handler.event == event.id
                })
        });
        let proof =
            EntrySignatureContract::check(events.clone().map(|event| event.parameters.as_slice()));
        proof.resolve(
            events
                .into_iter()
                .next()
                .map(|event| event.parameters.as_slice()),
        )
    }
    fn interface(&self, id: ExportId) -> Option<&InterfaceDeclaration> {
        self.interfaces.iter().find(|v| v.id == id)
    }
    fn local(&self, graph: GraphId, id: LocalVariableId) -> Option<&LocalVariableDeclaration> {
        self.graphs
            .iter()
            .find(|g| g.id == graph)
            .and_then(|g| g.locals.iter().find(|v| v.id == id))
    }
    fn variable(&self, id: VariableId) -> Option<&VariableDeclaration> {
        self.variables.iter().find(|v| v.id == id)
    }
    fn binding(&self, id: BindingId) -> Option<&BindingDeclaration> {
        self.bindings.iter().find(|v| v.id == id)
    }
    fn parameter(&self, graph: GraphId, id: PortId) -> Option<&PortDeclaration> {
        self.handlers
            .iter()
            .filter(|h| h.graph == graph)
            .flat_map(|h| self.events.iter().filter(move |e| e.id == h.event))
            .flat_map(|e| &e.parameters)
            .chain(
                self.interfaces
                    .iter()
                    .filter(|i| i.graph == Some(graph))
                    .flat_map(|i| &i.inputs),
            )
            .find(|p| p.id == id)
    }
    fn event(&self, id: EventId) -> Option<&EventDeclaration> {
        self.events.iter().find(|v| v.id == id)
    }
    fn public_import(&self, id: ImportId) -> Option<&InterfaceImport> {
        self.imports.iter().find(|v| v.id == id)
    }
    fn type_declaration(&self, ty: PinType) -> Result<&TypeDeclaration, DefinitionError> {
        BlueprintDefinition::type_declaration(self, ty)
    }
    fn struct_field(
        &self,
        ty: PinType,
        field: FieldId,
    ) -> Result<&StructFieldDeclaration, DefinitionError> {
        if let TypeDeclarationKind::Struct { fields } =
            &BlueprintDefinition::type_declaration(self, ty)?.body
        {
            fields.iter().find(|v| v.id == field).ok_or_else(|| {
                DefinitionError::InvalidDeclaration(
                    "node symbol is missing or belongs to another definition".into(),
                )
            })
        } else {
            Err(DefinitionError::InvalidDeclaration(
                "node symbol is missing or belongs to another definition".into(),
            ))
        }
    }
    fn has_enum_variant(&self, ty: PinType, variant: VariantId) -> Result<bool, DefinitionError> {
        Ok(
            matches!(&BlueprintDefinition::type_declaration(self, ty)?.body, TypeDeclarationKind::Enum { variants } if variants.iter().any(|v| v.id == variant)),
        )
    }
    fn library_callable(
        &self,
        property: &LibraryCallProperty,
    ) -> Result<
        (
            &LibraryImport,
            &function_library::CallableSpec,
            &function_library::ExactCallableRef,
        ),
        DefinitionError,
    > {
        BlueprintDefinition::library_callable(self, property)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[cfg(target_arch = "wasm32")]
    wasm_bindgen_test::wasm_bindgen_test_configure!(run_in_browser);
    #[cfg_attr(not(target_arch = "wasm32"), test)]
    #[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
    fn entry_contract_proof_is_bound_to_actual_first_source() {
        let id = cell_id::CellId::from_bytes([2; 16]).unwrap();
        let a = vec![PortDeclaration {
            id: PortId::from_raw(id),
            name: "Value".into(),
            data_type: PinType::Number,
        }];
        let mut b = a.clone();
        let proof = EntrySignatureContract::check([a.as_slice(), b.as_slice()].into_iter());
        assert_eq!(proof.resolve(Some(&a)).unwrap(), Some(a.as_slice()));
        assert!(proof.resolve(Some(&b)).is_err());
        b[0].name = "Different".into();
        let proof = EntrySignatureContract::check([a.as_slice(), b.as_slice()].into_iter());
        assert!(proof.resolve(Some(&a)).is_err());
    }
}
