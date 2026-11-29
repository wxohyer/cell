//! Domain-driven projection for a visible Inspector. Rows are addressed before their values are read.
use std::collections::{BTreeMap, BTreeSet};

use eui::WidgetId;

/// Mounted editor identity. A revision or a displayed label is not part of the identity.
#[derive(Clone, Debug, Eq, PartialEq, Ord, PartialOrd)]
pub struct RowKey<T> {
    pub view: WidgetId,
    pub targets: Vec<T>,
    pub field: String,
    pub variant: String,
}

impl<T: Ord> RowKey<T> {
    pub fn new(
        view: WidgetId,
        targets: impl IntoIterator<Item = T>,
        field: impl Into<String>,
        variant: impl Into<String>,
    ) -> Self {
        let mut targets: Vec<_> = targets.into_iter().collect();
        targets.sort();
        targets.dedup();
        Self {
            view,
            targets,
            field: field.into(),
            variant: variant.into(),
        }
    }
}

/// Dependencies may include other fields, permissions, or option sources of the current subject.
pub struct RowSpec<K, F> {
    pub key: K,
    pub dependencies: Vec<F>,
}

/// The domain chooses a typed presentation value, including any visible diagnostics or editability.
#[derive(Clone, Debug, PartialEq)]
pub struct RowState<V> {
    pub value: V,
}

pub trait InspectorDomain {
    type Key: Ord + Clone;
    type Dependency: Ord + Clone;
    type Value: PartialEq;
    fn read_row(&self, key: &Self::Key) -> Option<RowState<Self::Value>>;
}

pub enum InspectorChange<'a, F> {
    Fields(&'a [F]),
    AllVisible,
}

/// Work attributed to one projection. Reading a field and changing a widget are distinct operations.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct InspectorProjectionWork {
    pub reads: usize,
    pub changed: usize,
}

/// The domain view owns its read lease. The controller retains only visible presentation values.
pub struct InspectorController<D: InspectorDomain> {
    subscribers: BTreeMap<D::Dependency, Vec<D::Key>>,
    visible: BTreeMap<D::Key, Option<RowState<D::Value>>>,
}

impl<D: InspectorDomain> Default for InspectorController<D> {
    fn default() -> Self {
        Self {
            subscribers: BTreeMap::new(),
            visible: BTreeMap::new(),
        }
    }
}

impl<D: InspectorDomain> InspectorController<D> {
    /// Install a *structural* projection after the corresponding rows have mounted successfully.
    /// Removing a row also releases its last projection. Reopening reads its current value.
    pub fn set_rows(&mut self, specs: &[RowSpec<D::Key, D::Dependency>]) {
        self.subscribers.clear();
        let mut existing = std::mem::take(&mut self.visible);
        for spec in specs {
            self.visible
                .insert(spec.key.clone(), existing.remove(&spec.key).flatten());
            for dependency in &spec.dependencies {
                self.subscribers
                    .entry(dependency.clone())
                    .or_default()
                    .push(spec.key.clone());
            }
        }
    }

    /// Only the field subscribers enter domain code; duplicate causes in one change are coalesced.
    pub fn refresh(
        &mut self,
        domain: &D,
        change: InspectorChange<'_, D::Dependency>,
        apply: impl FnMut(&D::Key, &RowState<D::Value>),
    ) -> InspectorProjectionWork {
        self.refresh_from(domain, change, apply)
    }

    /// Project through a borrowed view with the same row and dependency types.
    pub fn refresh_from<S>(
        &mut self,
        domain: &S,
        change: InspectorChange<'_, D::Dependency>,
        mut apply: impl FnMut(&D::Key, &RowState<D::Value>),
    ) -> InspectorProjectionWork
    where
        S: InspectorDomain<Key = D::Key, Dependency = D::Dependency, Value = D::Value>,
    {
        let mut work = InspectorProjectionWork::default();
        match change {
            InspectorChange::AllVisible => {
                for (key, last) in &mut self.visible {
                    project(domain, key, last, &mut apply, &mut work);
                }
            }
            InspectorChange::Fields(fields) => {
                let candidates: BTreeSet<_> = fields
                    .iter()
                    .filter_map(|field| self.subscribers.get(field))
                    .flatten()
                    .collect();
                for key in candidates {
                    let last = self
                        .visible
                        .get_mut(key)
                        .expect("subscriptions installed with visible rows");
                    project(domain, key, last, &mut apply, &mut work);
                }
            }
        }
        work
    }
}

fn project<D: InspectorDomain>(
    domain: &D,
    key: &D::Key,
    last: &mut Option<RowState<D::Value>>,
    apply: &mut impl FnMut(&D::Key, &RowState<D::Value>),
    work: &mut InspectorProjectionWork,
) {
    work.reads += 1;
    let value = domain.read_row(key);
    if *last != value {
        if let Some(state) = &value {
            apply(key, state);
            work.changed += 1;
        }
        *last = value;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;

    struct Values {
        x: Cell<i32>,
        y: Cell<i32>,
    }
    impl InspectorDomain for Values {
        type Key = &'static str;
        type Dependency = &'static str;
        type Value = i32;
        fn read_row(&self, key: &&str) -> Option<RowState<i32>> {
            Some(RowState {
                value: match *key {
                    "X" => self.x.get(),
                    "Y" => self.y.get(),
                    _ => return None,
                },
            })
        }
    }

    #[test]
    fn collapsed_rows_do_no_work_and_visible_dependencies_are_deduplicated() {
        let values = Values {
            x: Cell::new(10),
            y: Cell::new(42),
        };
        let mut controller = InspectorController::default();
        let changes = ["x", "x"];
        let mut written = Vec::new();
        let mut record =
            |key: &&str, state: &RowState<i32>| written.push((key.to_string(), state.value));
        assert_eq!(
            controller
                .refresh(&values, InspectorChange::Fields(&changes), &mut record)
                .reads,
            0
        );
        controller.set_rows(&[
            RowSpec {
                key: "X",
                dependencies: vec!["x", "permissions"],
            },
            RowSpec {
                key: "Y",
                dependencies: vec!["y", "permissions"],
            },
        ]);
        assert_eq!(
            controller
                .refresh(&values, InspectorChange::AllVisible, &mut record)
                .changed,
            2
        );
        values.x.set(17);
        assert_eq!(
            controller.refresh(&values, InspectorChange::Fields(&changes), &mut record),
            InspectorProjectionWork {
                reads: 1,
                changed: 1
            }
        );
        assert_eq!(
            controller.refresh(
                &values,
                InspectorChange::Fields(&["permissions", "x"]),
                &mut record
            ),
            InspectorProjectionWork {
                reads: 2,
                changed: 0
            }
        );
        controller.set_rows(&[]);
        values.x.set(21);
        assert_eq!(
            controller
                .refresh(&values, InspectorChange::Fields(&changes), &mut record)
                .reads,
            0
        );
        controller.set_rows(&[RowSpec {
            key: "X",
            dependencies: vec!["x"],
        }]);
        assert_eq!(
            controller
                .refresh(&values, InspectorChange::AllVisible, &mut record)
                .changed,
            1
        );
        assert_eq!(
            written,
            [
                ("X".into(), 10),
                ("Y".into(), 42),
                ("X".into(), 17),
                ("X".into(), 21)
            ]
        );
    }
}
