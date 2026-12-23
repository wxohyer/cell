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

/// 携带静态非拥有上下文 `C` 的样式准备函数指针。
type StaticPrepareStyle<C> = fn(
    C,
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

#[cfg(test)]
mod registration_usage_tests {
    use super::*;
    use crate::{Label, LabelStyle};

    #[test]
    fn closed_registration_receipts_preserve_static_context_and_chained_callbacks() {
        fn prepare(
            value: &'static str,
            _: &dyn Widget,
            _: &ResolvedStyle,
            _: &Theme,
            _: Option<&dyn Any>,
        ) -> Result<PreparedWidgetStyle, DeclarativeError> {
            Ok(PreparedWidgetStyle::new(move |widget| {
                widget
                    .as_any_mut()
                    .downcast_mut::<Label>()
                    .unwrap()
                    .set_text(value)
            }))
        }
        let first = WidgetStyleAdapter::stateful_with_static_context("first", prepare);
        let second = WidgetStyleAdapter::stateful_with_static_context("second", prepare);
        let individual =
            first.registration_allocation().unwrap() + second.registration_allocation().unwrap();
        let chained = first.and(second);
        assert!(chained.registration_allocation().unwrap() > individual);
        let mut label = Label::new("original");
        let id = label.id();
        let patch = chained
            .prepare(&label, &ResolvedStyle::default(), &Theme::default(), None)
            .unwrap();
        assert_eq!(label.text(), "original");
        patch.apply(&mut label);
        assert_eq!(label.text(), "second");
        assert_eq!(label.id(), id);
    }

    #[test]
    fn typed_two_arc_and_zst_receipts_do_not_certify_opaque_captures() {
        let typed = WidgetStyleAdapter::typed(
            Label::style,
            Label::style_mut,
            |_, _| LabelStyle::default(),
            |_, _| Ok(()),
        );
        assert!(
            typed.registration_allocation().unwrap() > 2 * 2 * std::mem::size_of::<usize>() as u64
        );
        let zst = WidgetStyleAdapter::new(|_, _, _| Ok(PreparedWidgetStyle::new(|_| {})));
        assert!(zst.registration_allocation().is_some());
        let captured = String::from("owned opaque capture");
        let opaque = WidgetStyleAdapter::stateful(move |_, _, _, _| {
            let value = captured.clone();
            Ok(PreparedWidgetStyle::new(move |widget| {
                widget
                    .as_any_mut()
                    .downcast_mut::<Label>()
                    .unwrap()
                    .set_text(value)
            }))
        });
        assert!(opaque.registration_allocation().is_none());
        assert!(zst.and(opaque).registration_allocation().is_none());
    }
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
    // 仅构造capture的闭合分配；不表示执行prepare/apply回调不分配。
    registration_allocation: Option<u64>,
}

fn arc_allocation<T: ?Sized>(value: &T) -> Option<u64> {
    (std::mem::size_of_val(value) as u64)
        .checked_add(2 * std::mem::size_of::<usize>() as u64)?
        .checked_add(std::mem::align_of_val(value).saturating_sub(1) as u64)?
        .checked_add(32)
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
        let closed = std::mem::size_of_val(&prepare) == 0;
        let prepare =
            move |widget: &dyn Widget,
                  style: &ResolvedStyle,
                  theme: &Theme,
                  _: Option<&dyn Any>| prepare(widget, style, theme);
        let registration_allocation = closed.then(|| arc_allocation(&prepare)).flatten();
        Self {
            prepare: Arc::new(prepare),
            registration_allocation,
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
        let registration_allocation = (std::mem::size_of_val(&prepare) == 0)
            .then(|| arc_allocation(&prepare))
            .flatten();
        Self {
            prepare: Arc::new(prepare),
            registration_allocation,
        }
    }

    /// Copy的静态非拥有上下文与函数指针；只计本次外层Arc和inline capture。
    /// 不展开外部引用，也不为回调执行时的补丁/Widget/State分配授予任何信用。
    pub fn stateful_with_static_context<C: Copy + 'static>(
        context: C,
        prepare: StaticPrepareStyle<C>,
    ) -> Self {
        let prepare = move |widget: &dyn Widget,
                            style: &ResolvedStyle,
                            theme: &Theme,
                            previous: Option<&dyn Any>| {
            prepare(context, widget, style, theme, previous)
        };
        let registration_allocation = arc_allocation(&prepare);
        Self {
            prepare: Arc::new(prepare),
            registration_allocation,
        }
    }

    pub(super) fn registration_allocation(&self) -> Option<u64> {
        self.registration_allocation
    }

    /// 先按新主题建立基线，再覆盖已声明字段；后续直接修改 style 表示接管完整样式。
    pub fn typed<W: Widget, S: Clone + PartialEq + 'static>(
        get: fn(&W) -> &S,
        get_mut: fn(&mut W) -> &mut S,
        baseline: fn(&W, &Theme) -> S,
        parse: fn(&ResolvedStyle, &mut S) -> Result<(), DeclarativeError>,
    ) -> Self {
        Self::typed_with_setter_in(
            get,
            move |widget, style| *get_mut(widget) = style,
            baseline,
            parse,
            |_| false,
            true,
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
        let closed = std::mem::size_of_val(&set) == 0;
        Self::typed_with_setter_in(get, set, baseline, parse, owns_style, closed)
    }

    fn typed_with_setter_in<W: Widget, S: Clone + PartialEq + 'static>(
        get: fn(&W) -> &S,
        set: impl Fn(&mut W, S) + 'static,
        baseline: fn(&W, &Theme) -> S,
        parse: fn(&ResolvedStyle, &mut S) -> Result<(), DeclarativeError>,
        owns_style: fn(&W) -> bool,
        closed: bool,
    ) -> Self {
        let setter_allocation = closed.then(|| arc_allocation(&set)).flatten();
        let set = Arc::new(set);
        let prepare = move |widget: &dyn Widget,
                            style: &ResolvedStyle,
                            theme: &Theme,
                            previous: Option<&dyn Any>| {
            let typed =
                widget
                    .as_any()
                    .downcast_ref::<W>()
                    .ok_or_else(|| DeclarativeError::Build {
                        tag: std::any::type_name::<W>().into(),
                        message: "style adapter widget type mismatch".into(),
                    })?;
            let previous = previous.and_then(|value| value.downcast_ref::<TypedStyleState<S>>());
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
        };
        let registration_allocation =
            setter_allocation.and_then(|setter| setter.checked_add(arc_allocation(&prepare)?));
        Self {
            prepare: Arc::new(prepare),
            registration_allocation,
        }
    }

    /// 合并同一控件上各自拥有的样式；所有补丁均准备成功后才应用。
    pub fn and(self, other: Self) -> Self {
        let children = self
            .registration_allocation
            .zip(other.registration_allocation)
            .and_then(|(left, right)| left.checked_add(right));
        let mut result = Self::stateful(move |widget, style, theme, previous| {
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
        });
        result.registration_allocation = children
            .and_then(|children| children.checked_add(arc_allocation(result.prepare.as_ref())?));
        result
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
