//! Conservative revision bridges for retained editor views after unrelated
//! author edits. Completion records only a small verified Diff ticket; Catalog
//! proof and projection cloning happen only on later tab activation.
use super::*;
use std::collections::BTreeSet;

const MAX_BRIDGES: usize = 256;

#[derive(Clone)]
pub(super) struct VerifiedAuthorRevision {
    project: ProjectId,
    changed_assets: BTreeSet<AssetId>,
    from: cell_project::ProjectRevision,
    to: cell_project::ProjectRevision,
}

impl ProjectController {
    pub(super) fn record_verified_author_edit(
        &mut self,
        result: &cell_project::ProjectCommandResult,
    ) {
        let changed_assets = if super::project_settings::settings_only_diff(&result.diff) {
            BTreeSet::new()
        } else if let Some(edits) = result.diff.author_edits_without_catalog_changes() {
            edits.keys().copied().collect()
        } else {
            return;
        };
        // Only an installed document edit advances an in-memory project
        // revision. A legacy session cursor alone cannot establish this edge.
        let installed_document_edit = result.status == ProjectCommandStatus::AcceptedInSession
            && self
                .session
                .as_ref()
                .is_some_and(|source| source.document_session().is_some())
            && result.diff.isolated_author_edit().is_some();
        if (!installed_document_edit && result.status != ProjectCommandStatus::Applied)
            || result.diff.to_revision != result.revision
        {
            return;
        }
        let Some(project) = self.current_project_id() else {
            return;
        };
        self.verified_author_revisions
            .push_back(VerifiedAuthorRevision {
                project,
                changed_assets,
                from: result.diff.from_revision,
                to: result.revision,
            });
        while self.verified_author_revisions.len() > MAX_BRIDGES {
            self.verified_author_revisions.pop_front();
        }
    }

    pub(super) fn verified_changed_assets(
        &self,
        project: ProjectId,
        from: cell_project::ProjectRevision,
        to: cell_project::ProjectRevision,
    ) -> Option<BTreeSet<AssetId>> {
        let mut revision = from;
        let mut changed_assets = BTreeSet::new();
        for _ in 0..MAX_BRIDGES {
            if revision == to {
                break;
            }
            let ticket = self
                .verified_author_revisions
                .iter()
                .find(|ticket| ticket.project == project && ticket.from == revision)?;
            if ticket.to.value() > to.value() {
                return None;
            }
            changed_assets.extend(ticket.changed_assets.iter().copied());
            revision = ticket.to;
        }
        (revision == to).then_some(changed_assets)
    }

    /// Reuse only a fully resident view whose author/resource closure is proven
    /// unaffected across every intervening project revision. Any unknown edge,
    /// changed resource Head or in-flight load falls back to the normal reader.
    pub(super) fn try_rebase_retained_scene(
        &mut self,
        scene_asset: AssetId,
        current: &ProjectExplorerSnapshot,
    ) -> bool {
        let Some(snapshot) = self.scene.cached_snapshots.get(&scene_asset).cloned() else {
            return false;
        };
        let target_revision = cell_project::ProjectRevision::new(current.generation);
        if snapshot.project_revision == target_revision {
            return true;
        }
        let cached_plan = self.scene.cached_load_plans.get(&scene_asset);
        if snapshot.project != current.project_id
            || snapshot.scene_asset != scene_asset
            || snapshot.project_revision.value() > target_revision.value()
            || (snapshot.demand != cell_3d::display::ResourceDemand::FULL && cached_plan.is_none())
            || self.scene.pending.is_some()
            || self.scene.pending_read.is_some()
            || self.scene.load_plan.is_some()
            || self.scene.pending_payload
            || cached_plan.is_some_and(|plan| {
                !plan.is_complete()
                    || plan.snapshot().project != snapshot.project
                    || plan.snapshot().scene_asset != snapshot.scene_asset
                    || plan.snapshot().project_revision != snapshot.project_revision
                    || plan.snapshot().author_revision != snapshot.author_revision
                    || plan.snapshot().demand != snapshot.demand
                    || plan.snapshot().current_versions != snapshot.current_versions
                    || plan.snapshot().residency_generation != snapshot.residency_generation
            })
        {
            return false;
        }

        let Some(changed_assets) = self.verified_changed_assets(
            current.project_id,
            snapshot.project_revision,
            target_revision,
        ) else {
            return false;
        };

        let Some(session) = self.session.as_ref() else {
            return false;
        };
        let Ok(catalog) = session.current_catalog() else {
            return false;
        };
        if catalog.project_id != current.project_id
            || !session.current_explorer_snapshot().is_ok_and(|latest| {
                latest.project_id == current.project_id && latest.generation == current.generation
            })
            || changed_assets.iter().any(|asset| {
                catalog.assets.get(asset).is_none_or(|record| {
                    record.id != *asset
                        || !(matches!(record.kind, AssetKind::Blueprint | AssetKind::Scene)
                            || matches!(&record.kind, AssetKind::Custom(kind) if kind == "ui"))
                })
            })
            || snapshot.current_versions.iter().any(|(asset, version)| {
                catalog
                    .assets
                    .get(asset)
                    .is_none_or(|record| record.current_revision != Some(version.revision))
            })
        {
            return false;
        }
        // Catalog edges point source -> target. Walk reverse dependants of
        // every changed author asset to reject indirect Scene/resource consumers.
        let affected = dependent_closure(changed_assets, &catalog.dependencies);
        if affected.contains(&scene_asset)
            || snapshot
                .current_versions
                .keys()
                .any(|asset| affected.contains(asset))
        {
            return false;
        }

        let rebased_plan = if let Some(plan) = cached_plan {
            let mut plan = plan.clone();
            if plan
                .rebase_unrelated_project_revision(target_revision, catalog)
                .is_err()
            {
                return false;
            }
            Some(plan)
        } else {
            None
        };
        let rebased = Arc::new(if let Some(plan) = &rebased_plan {
            plan.snapshot().clone()
        } else {
            let mut rebased = (*snapshot).clone();
            rebased.project_revision = target_revision;
            rebased
        });
        self.scene
            .cached_snapshots
            .insert(scene_asset, rebased.clone());
        if self
            .scene
            .snapshot
            .as_ref()
            .is_some_and(|active| active.scene_asset == scene_asset)
        {
            self.scene.snapshot = Some(rebased);
        }
        if let Some(plan) = rebased_plan {
            self.scene.cached_load_plans.insert(scene_asset, plan);
        } else {
            // FULL demand has no additional payload roles to request.
            self.scene.cached_load_plans.remove(&scene_asset);
        }
        true
    }
}

pub(super) fn dependent_closure(
    changed: BTreeSet<AssetId>,
    dependencies: &[db::DependencyEdge],
) -> BTreeSet<AssetId> {
    let mut reverse = BTreeMap::<AssetId, Vec<AssetId>>::new();
    for edge in dependencies {
        reverse.entry(edge.target).or_default().push(edge.source);
    }
    let mut affected = changed.clone();
    let mut frontier = VecDeque::from_iter(changed);
    while let Some(target) = frontier.pop_front() {
        if let Some(sources) = reverse.get(&target) {
            for source in sources {
                if affected.insert(*source) {
                    frontier.push_back(*source);
                }
            }
        }
    }
    affected
}

#[cfg(all(test, not(target_arch = "wasm32")))]
mod tests {
    use super::*;

    #[test]
    fn composite_author_receipt_bridges_all_changed_assets_but_catalog_change_does_not() {
        let (_dir, mut controller) = super::super::tests::controller_fixture("CompositeBridge");
        let project = controller.current_project_id().unwrap();
        let first = AssetId::from_bytes(1_u128.to_be_bytes()).unwrap();
        let second = AssetId::from_bytes(2_u128.to_be_bytes()).unwrap();
        let changes = vec![
            cell_project::ProjectChange::Semantic {
                asset: first,
                diff: Default::default(),
                before_author_revision: Some(3),
                after_author_revision: Some(4),
            },
            cell_project::ProjectChange::Semantic {
                asset: second,
                diff: Default::default(),
                before_author_revision: Some(6),
                after_author_revision: Some(5),
            },
            cell_project::ProjectChange::WorkingCopyChanged {
                asset: first,
                dirty: true,
            },
            cell_project::ProjectChange::WorkingCopyChanged {
                asset: second,
                dirty: false,
            },
        ];
        let make_receipt = |changes| cell_project::ProjectCommandResult {
            command_id: cell_project::ProjectCommandId::from_bytes([1; 16]).unwrap(),
            status: ProjectCommandStatus::Applied,
            revision: cell_project::ProjectRevision::new(9),
            diff: cell_project::ProjectDiff {
                from_revision: cell_project::ProjectRevision::new(8),
                to_revision: cell_project::ProjectRevision::new(9),
                changes,
                history: Default::default(),
            },
            history: Default::default(),
            diagnostics: Vec::new(),
        };
        controller.record_verified_author_edit(&make_receipt(changes.clone()));
        assert_eq!(
            controller.verified_changed_assets(
                project,
                cell_project::ProjectRevision::new(8),
                cell_project::ProjectRevision::new(9)
            ),
            Some(BTreeSet::from([first, second]))
        );
        let count = controller.verified_author_revisions.len();
        let mut with_dependency = changes;
        with_dependency.push(cell_project::ProjectChange::AssetDependenciesChanged {
            asset: first,
            before: Vec::new(),
            after: Vec::new(),
        });
        controller.record_verified_author_edit(&make_receipt(with_dependency));
        assert_eq!(controller.verified_author_revisions.len(), count);
    }

    #[test]
    fn dependency_closure_rejects_indirect_scene_consumers() {
        let asset = |id: u128| AssetId::from_bytes(id.to_be_bytes()).unwrap();
        let blueprint = asset(1);
        let material = asset(2);
        let scene = asset(3);
        let unrelated = asset(4);
        let edge = |source, target| db::DependencyEdge {
            source,
            target,
            pinned_revision: None,
            role: "test".into(),
        };
        let affected = dependent_closure(
            BTreeSet::from([blueprint]),
            &[
                edge(material, blueprint),
                edge(scene, material),
                edge(unrelated, asset(5)),
            ],
        );
        assert!(affected.contains(&scene));
        assert!(affected.contains(&material));
        assert!(!affected.contains(&unrelated));
    }
}
