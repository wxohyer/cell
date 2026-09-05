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

/// A validated, infallible in-place field update. Preparation must not mutate
/// the widget; applying must preserve its identity, children and editing state.
pub struct PreparedWidgetStyle {
    apply: Box<ApplyStyle>,
    state: Option<Box<dyn Any>>,
    chained: Option<(Box<PreparedWidgetStyle>, Box<PreparedWidgetStyle>)>,
}

impl PreparedWidgetStyle {
    pub fn new(apply: impl FnOnce(&mut dyn Widget) + 'static) -> Self {
        Self {
            apply: Box::new(apply),
            state: None,
            chained: None,
        }
    }

    /// Carries per-widget adapter state into the next successful update.
    pub fn with_state(mut self, state: impl Any) -> Self {
        self.state = Some(Box::new(state));
        self
    }

    pub(crate) fn apply(self, widget: &mut dyn Widget) -> Option<Box<dyn Any>> {
        if let Some((first, second)) = self.chained {
            return Some(Box::new((first.apply(widget), second.apply(widget))));
        }
        (self.apply)(widget);
        self.state
    }
}

#[derive(Clone)]
struct TypedStyleState<S> {
    value: S,
    explicitly_owned: bool,
}

/// Style validation and application registered by the widget's owner. The
/// declarative runtime never dispatches by concrete widget type.
#[derive(Clone)]
pub struct WidgetStyleAdapter {
    prepare: Arc<PrepareStyle>,
}

impl WidgetStyleAdapter {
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

    /// Receives state from the last committed update for this widget.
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

    /// Builds from the new theme baseline, then applies declared fields. A
    /// subsequent direct style mutation takes ownership of the complete style.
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

    /// Typed adapter with a field-aware setter that reports Paint/Layout itself.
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
                        // Composite styles may project into an existing inner input.
                        typed.apply_theme(&theme);
                    }),
                })
            }),
        }
    }

    /// Composes independently owned styles on the same widget. Both are
    /// prepared before either is applied.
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
            // State is assembled after application, since composed adapters may
            // themselves carry state produced by their validated patches.
            Ok(PreparedWidgetStyle {
                state: None,
                apply: Box::new(|_| {}),
                chained: Some((Box::new(first), Box::new(second))),
            })
        })
    }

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
