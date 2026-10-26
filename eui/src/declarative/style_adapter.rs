use std::{any::Any, sync::Arc};

use super::{DeclarativeError, ResolvedStyle};
use crate::{Theme, Widget};

type ApplyStyle = dyn FnOnce(&mut dyn Widget);
type PrepareStyle = dyn Fn(
    &dyn Widget,
    &ResolvedStyle,
    &Theme,
    Option<&dyn Any>,
) -> Result<PreparedWidgetStyle, DeclarativeError>;

/// 已完成校验的原地样式更新；准备阶段不得修改控件，应用阶段保留身份、子节点与编辑状态。
pub struct PreparedWidgetStyle {
    apply: Box<ApplyStyle>,
    state: Option<Box<dyn Any>>,
    chained: Option<(Box<PreparedWidgetStyle>, Box<PreparedWidgetStyle>)>,
}

impl PreparedWidgetStyle {
    /// 保存准备或应用回调，供声明式样式更新复用；回调必须遵守只读准备、保身份应用的协议。
    pub fn new(apply: impl FnOnce(&mut dyn Widget) + 'static) -> Self {
        Self {
            apply: Box::new(apply),
            state: None,
            chained: None,
        }
    }

    /// 把当前控件的适配状态传递给下一次成功更新。
    pub fn with_state(mut self, state: impl Any) -> Self {
        self.state = Some(Box::new(state));
        self
    }

    /// 消费一次性补丁并返回下一轮适配状态；组合补丁按登记顺序应用，目标身份与类型须保持有效。
    pub(crate) fn apply(self, widget: &mut dyn Widget) -> Option<Box<dyn Any>> {
        if let Some((first, second)) = self.chained {
            return Some(Box::new((first.apply(widget), second.apply(widget))));
        }
        (self.apply)(widget);
        self.state
    }
}

/// 类型化样式基线与完整覆盖标志，跟踪后续主题所有权。
#[derive(Clone)]
struct TypedStyleState<S> {
    value: S,
    explicitly_owned: bool,
}

/// 由控件所有者登记样式校验和应用策略，声明式运行层不按具体控件类型分派。
#[derive(Clone)]
pub struct WidgetStyleAdapter {
    prepare: Arc<PrepareStyle>,
}

impl WidgetStyleAdapter {
    /// 保存准备或应用回调，供声明式样式更新复用；回调必须遵守只读准备、保身份应用的协议。
    pub fn new(
        prepare: impl Fn(
            &dyn Widget,
            &ResolvedStyle,
            &Theme,
        ) -> Result<PreparedWidgetStyle, DeclarativeError>
        + 'static,
    ) -> Self {
        Self {
            prepare: Arc::new(move |widget, style, theme, _| prepare(widget, style, theme)),
        }
    }

    /// 接收该控件上一次成功应用的适配状态。
    pub fn stateful(
        prepare: impl Fn(
            &dyn Widget,
            &ResolvedStyle,
            &Theme,
            Option<&dyn Any>,
        ) -> Result<PreparedWidgetStyle, DeclarativeError>
        + 'static,
    ) -> Self {
        Self {
            prepare: Arc::new(prepare),
        }
    }

    /// 先按新主题建立基线，再覆盖已声明字段；后续直接修改 style 表示接管完整样式。
    pub fn typed<W: Widget, S: Clone + PartialEq + 'static>(
        get: fn(&W) -> &S,
        get_mut: fn(&mut W) -> &mut S,
        baseline: fn(&W, &Theme) -> S,
        parse: fn(&ResolvedStyle, &mut S) -> Result<(), DeclarativeError>,
    ) -> Self {
        Self::typed_with_setter(
            get,
            move |widget, style| *get_mut(widget) = style,
            baseline,
            parse,
            |_| false,
        )
    }

    /// 由类型化 setter 应用字段补丁，并准确标记 Paint 或 Layout 失效。
    pub fn typed_with_setter<W: Widget, S: Clone + PartialEq + 'static>(
        get: fn(&W) -> &S,
        set: impl Fn(&mut W, S) + 'static,
        baseline: fn(&W, &Theme) -> S,
        parse: fn(&ResolvedStyle, &mut S) -> Result<(), DeclarativeError>,
        owns_style: fn(&W) -> bool,
    ) -> Self {
        let set = Arc::new(set);
        Self {
            prepare: Arc::new(move |widget, style, theme, previous| {
                let typed =
                    widget
                        .as_any()
                        .downcast_ref::<W>()
                        .ok_or_else(|| DeclarativeError::Build {
                            tag: std::any::type_name::<W>().into(),
                            message: "style adapter widget type mismatch".into(),
                        })?;
                let previous =
                    previous.and_then(|value| value.downcast_ref::<TypedStyleState<S>>());
                let explicitly_owned = previous.is_some_and(|previous| {
                    previous.explicitly_owned || owns_style(typed) || get(typed) != &previous.value
                });
                let mut prepared = baseline(typed, theme);
                parse(style, &mut prepared)?;
                if explicitly_owned {
                    prepared = get(typed).clone();
                }
                let state = TypedStyleState {
                    value: prepared.clone(),
                    explicitly_owned,
                };
                let theme = *theme;
                let set = set.clone();
                Ok(PreparedWidgetStyle {
                    state: Some(Box::new(state)),
                    chained: None,
                    apply: Box::new(move |widget| {
                        let typed = widget
                            .as_any_mut()
                            .downcast_mut::<W>()
                            .expect("validated style target type");
                        set(typed, prepared);
                        // 组合样式可以投影到已有内部输入框，不必重建控件。
                        typed.apply_theme(&theme);
                    }),
                })
            }),
        }
    }

    /// 合并同一控件上各自拥有的样式；所有补丁均准备成功后才应用。
    pub fn and(self, other: Self) -> Self {
        Self::stateful(move |widget, style, theme, previous| {
            type States = (Option<Box<dyn Any>>, Option<Box<dyn Any>>);
            let previous = previous.and_then(|value| value.downcast_ref::<States>());
            let first = self.prepare(
                widget,
                style,
                theme,
                previous.and_then(|value| value.0.as_deref()),
            )?;
            let second = other.prepare(
                widget,
                style,
                theme,
                previous.and_then(|value| value.1.as_deref()),
            )?;
            // 应用后再组装适配状态，因为被组合的适配器也会在应用补丁时产生新状态。
            Ok(PreparedWidgetStyle {
                state: None,
                apply: Box::new(|_| {}),
                chained: Some((Box::new(first), Box::new(second))),
            })
        })
    }

    /// 调用只读准备策略生成一次性补丁；返回错误时不得修改控件，旧样式与编辑状态保持。
    pub(crate) fn prepare(
        &self,
        widget: &dyn Widget,
        style: &ResolvedStyle,
        theme: &Theme,
        previous: Option<&dyn Any>,
    ) -> Result<PreparedWidgetStyle, DeclarativeError> {
        (self.prepare)(widget, style, theme, previous)
    }
}
