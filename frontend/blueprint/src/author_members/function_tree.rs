//! 函数树和声明页共享签名草稿、类型目录与语义请求构造。
use super::*;

impl BlueprintAuthorForm {
    fn original_function(&self) -> Option<&Draft> {
        if self.layout != FormLayout::MemberFunction {
            return None;
        }
        self.choices
            .get(self.selected.checked_sub(1)?)
            .map(|(_, draft)| draft)
    }

    // Use the original visibility: marking a private draft as public should not
    // lock its ports until that change has been accepted.
    pub(crate) fn public_function_signature(&self) -> bool {
        self.original_function()
            .is_some_and(|draft| draft.visibility == InterfaceVisibility::Public)
    }

    pub(crate) fn unchanged_member_function(&self) -> bool {
        self.original_function() == Some(&self.draft)
    }

    pub(crate) fn edit_member_function(
        context: DeclarationContext,
        definition: Arc<BlueprintDefinition>,
        id: ExportId,
        theme: &Theme,
    ) -> Result<(WidgetRef, Self), String> {
        if definition.id != context.definition {
            return Err("函数所属蓝图已改变".into());
        }
        let (root, mut form) = Self::new_member_function(context, definition, theme);
        form.select_member(&AuthorMemberSelection {
            context,
            category: MemberCategory::Function,
            target: Some(behavior::member_ref(
                context.asset.into_raw(),
                context.definition,
                "interfaces",
                id,
            )),
            graph: None,
        })?;
        Ok((root, form))
    }

    pub(crate) fn function_purity_request(
        &mut self,
        pure: bool,
    ) -> Result<AuthorMemberRequest, String> {
        if self.draft.target.is_none() || self.category != MemberCategory::Function {
            return Err("请先选择要修改的函数".into());
        }
        self.draft.pure = pure;
        self.request(false)
    }

    pub(crate) fn append_member_row(&mut self, output: bool) -> Result<(), String> {
        let rows = if output {
            &mut self.draft.outputs
        } else {
            &mut self.draft.inputs
        };
        if rows.len() >= 256 {
            return Err("成员最多 256 项".into());
        }
        let mut index = rows.len() + 1;
        let mut default_name = format!("value{index}");
        if self.layout == FormLayout::MemberFunction {
            while rows.iter().any(|row| row.name == default_name) {
                index += 1;
                default_name = format!("value{index}");
            }
        }
        rows.push(RowDraft {
            name: default_name,
            ty: self.draft.ty,
            reference: None,
        });
        self.dirty = true;
        Ok(())
    }
}
