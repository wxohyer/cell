//! Shared function picker reads through Project's authorized domain query.
use super::*;
use crate::project_controller::UiResourceAuthorContext;
use cell_project::{
    ProjectDomainQuery, ProjectDomainView, ProjectSessionPortError, task_host::ProjectTaskHost,
};
use std::sync::Arc;
use ui_editor::plot_authoring::PlotFunctionCatalog;

#[cfg(test)]
#[path = "plot_author_tests.rs"]
mod tests;

#[derive(Default)]
pub(super) struct PlotAuthorUi {
    pub(super) tasks: ProjectTaskHost<(
        UiResourceAuthorContext,
        u64,
        Result<ProjectDomainView, ProjectSessionPortError>,
    )>,
    context: Option<UiResourceAuthorContext>,
    sequence: u64,
    accepted: Option<u64>,
    failed: bool,
    retries: u16,
}
impl PlotAuthorUi {
    pub(super) fn reload(&mut self) -> Result<(), String> {
        self.sequence = self
            .sequence
            .checked_add(1)
            .ok_or("函数目录读取序号已耗尽")?;
        self.accepted = None;
        self.failed = false;
        self.retries = 0;
        Ok(())
    }
    pub(super) fn needs_frame(&self) -> bool {
        self.tasks.is_pending() || self.retries > 0 && !self.failed && self.accepted.is_none()
    }
    pub(super) fn valid_context(&self, token: u64) -> Option<UiResourceAuthorContext> {
        (self.accepted == Some(token))
            .then_some(self.context)
            .flatten()
    }
}
impl CellEditor {
    pub(super) fn poll_plot_author(&mut self) {
        let shared_plot = self
            .project_controller
            .ui_snapshot()
            .and_then(|snapshot| snapshot.document.as_ref())
            .is_some_and(|d| {
                d.attachment
                    .as_ref()
                    .is_some_and(|a| a.source.inline_definition().is_none())
                    && self
                        .project_controller
                        .ui_selected_node()
                        .is_some_and(|node| d.nodes.get(&node).is_some_and(|n| n.tag == "Plot"))
            });
        let current = if shared_plot {
            match self.project_controller.ui_resource_author_context_result() {
                Ok(context) => context,
                Err(error) if error.code() == cell_project::ProjectSessionErrorCode::Busy => return,
                Err(_) => None,
            }
        } else {
            None
        };
        if self.plot_author.context != current {
            self.plot_author.context = current;
            self.plot_author.accepted = None;
            self.plot_author.failed = false;
            self.plot_author.retries = 0;
            self.author_views.clear_plot_function_catalog();
        }
        if self
            .plot_author
            .accepted
            .is_some_and(|token| !self.author_views.has_plot_function_catalog(token))
        {
            self.plot_author.accepted = None;
        }
        if let Some(result) = self.plot_author.tasks.poll() {
            match result {
                Ok((context, sequence, result))
                    if current == Some(context) && sequence == self.plot_author.sequence =>
                {
                    match result {
                        Ok(view) => match self.accept_plot_catalog(context, sequence, view) {
                            Ok(()) => {
                                self.plot_author.accepted = Some(sequence);
                                self.plot_author.retries = 0;
                            }
                            Err(error) => {
                                self.plot_author.failed = true;
                                self.author_views.set_plot_catalog_error(error);
                            }
                        },
                        Err(error)
                            if error.code() == cell_project::ProjectSessionErrorCode::Busy
                                && self.plot_author.retries < 120 =>
                        {
                            self.plot_author.retries += 1;
                        }
                        Err(error) => {
                            self.plot_author.failed = true;
                            self.author_views.set_plot_catalog_error(error.to_string());
                        }
                    }
                }
                Ok(_) => {} // A retired read is consumed and never installed.
                Err(error) => {
                    self.plot_author.failed = true;
                    self.author_views.set_plot_catalog_error(error.to_string());
                }
            }
        }
        if let Some(context) = current
            && !self.plot_author.tasks.is_pending()
            && self.plot_author.accepted.is_none()
            && !self.plot_author.failed
        {
            let Some(sequence) = self.plot_author.sequence.checked_add(1) else {
                self.plot_author.failed = true;
                self.author_views
                    .set_plot_catalog_error("函数目录读取序号已耗尽".into());
                return;
            };
            let session = match self.project_controller.ui_resource_author_source(context) {
                Ok(session) => session,
                Err(error) => {
                    self.plot_author.failed = true;
                    self.author_views.set_plot_catalog_error(error);
                    return;
                }
            };
            self.plot_author.sequence = sequence;
            let mut query = ProjectDomainQuery::new(context.asset);
            query.query.scope = Some(ui_editor::UiProjectAdapter::widget_reference(
                context.asset,
                context.node,
            ));
            query.query.limit = Some(1);
            query.query.include_descendants = false;
            if let Err(error) = self.plot_author.tasks.dispatch(move || async move {
                let result = session.query_domain(query).await.and_then(|view| {
                    if session.author_cursor()? != context.edit_cursor {
                        return Err(cell_project::ProjectSessionPortError::new(
                            cell_project::ProjectSessionErrorCode::RevisionConflict,
                            "plot_function_catalog",
                            "函数目录读取后作者会话已变化",
                        ));
                    }
                    Ok(view)
                });
                (context, sequence, result)
            }) {
                self.plot_author.failed = true;
                self.author_views.set_plot_catalog_error(error.to_string());
            }
        }
    }
    fn accept_plot_catalog(
        &self,
        context: UiResourceAuthorContext,
        token: u64,
        view: ProjectDomainView,
    ) -> Result<(), String> {
        if view.project != context.project
            || view.asset != context.asset
            || view.project_revision != context.project_revision
            || view.document_revision != context.document_revision
            || view.snapshot.next_cursor.is_some()
            || view.snapshot.nodes.len() != 1
            || self.project_controller.ui_resource_author_context() != Some(context)
        {
            return Err("函数目录的完整作者来源已变化，请重新读取".into());
        }
        let node = &view.snapshot.nodes[0];
        if node.reference
            != ui_editor::UiProjectAdapter::widget_reference(context.asset, context.node)
        {
            return Err("函数目录目标与原 Plot 不符".into());
        }
        let property = node
            .properties
            .get(&"ui.plot_function_catalog".parse().unwrap())
            .ok_or("来源没有完整函数目录")?;
        if property.mutable
            || serde_json::to_vec(&property.value)
                .map_err(|e| e.to_string())?
                .len()
                > cell_project::DOMAIN_QUERY_MAX_BYTES
        {
            return Err("函数目录超出只读查询合同".into());
        }
        let catalog: PlotFunctionCatalog =
            serde_json::from_value(ui_resource_author::query_json(&property.value, 0, &mut 0)?)
                .map_err(|e| e.to_string())?;
        if catalog.target != context.node
            || catalog.functions.len() > 128
            || catalog.variables.len() > 1024
            || catalog.source_hash.is_none()
            || catalog.declaration_source.is_none()
        {
            return Err("共享函数目录缺少实际来源或超过预算".into());
        }
        if !self.author_views.set_plot_function_catalog(
            context.document_revision,
            token,
            Arc::new(catalog),
        ) {
            return Err("函数目录的 Inspector 目标已退休".into());
        }
        Ok(())
    }
}
