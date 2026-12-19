//! ResourceCatalog 当前闭合字段树的克隆上界。这里只遍历借用值，不分配估计对象。
//! 原 JSON×16 上界仍独立保留为 fallback；编码 cap 和 work 仍由调用方先支付。
use std::{collections::BTreeMap, mem::size_of};

// PolicySet的唯一私有容器是rules；其字段由permission crate维护。尺寸/对齐改变
// 强制重新核对该闭合树，而非默默漏掉新私有存储。
const _: () = assert!(
    size_of::<cell_permission::PolicySet>()
        == size_of::<BTreeMap<cell_permission::PolicyId, cell_permission::PolicyRule>>()
);
const _: () = assert!(
    std::mem::align_of::<cell_permission::PolicySet>()
        == std::mem::align_of::<BTreeMap<cell_permission::PolicyId, cell_permission::PolicyRule>>()
);

use crate::reference_format::native_allocation::Native;

impl Native {
    fn assets(&mut self, records: &BTreeMap<db::AssetId, db::AssetRecord>) -> Option<()> {
        self.tree::<db::AssetId, db::AssetRecord>(records.len())?;
        for record in records.values() {
            let db::AssetRecord {
                id: _,
                kind,
                path,
                display_name,
                tags,
                current_revision: _,
                created_at: _,
                updated_at: _,
            } = record;
            match kind {
                db::AssetKind::Custom(value) => self.text(value)?,
                db::AssetKind::Document
                | db::AssetKind::Blueprint
                | db::AssetKind::Scene
                | db::AssetKind::Prefab
                | db::AssetKind::Effect
                | db::AssetKind::Model
                | db::AssetKind::Material
                | db::AssetKind::Texture
                | db::AssetKind::Animation
                | db::AssetKind::Audio
                | db::AssetKind::Font
                | db::AssetKind::Image
                | db::AssetKind::Presentation
                | db::AssetKind::Binary => {}
            }
            self.text(path.as_str())?;
            self.text(display_name)?;
            self.tree::<String, ()>(tags.len())?;
            for tag in tags {
                self.text(tag)?;
            }
        }
        Some(())
    }
}

pub(super) fn clone_bound(catalog: &db::ResourceCatalog) -> Option<u64> {
    let db::ResourceCatalog {
        schema_version: _,
        project_id: _,
        project_name,
        project_metadata,
        project_manifest_hash: _,
        created_at: _,
        updated_at: _,
        assets,
        retired_assets,
        revisions,
        dependencies,
        checkpoints,
        policies,
    } = catalog;
    let mut native = Native((size_of::<db::ResourceCatalog>() as u64).checked_add(4096)?);
    native.text(project_name)?;
    if let Some(metadata) = project_metadata {
        let db::ProjectSettingsMetadata {
            author,
            description,
            version,
            icon,
            raytracing_enabled: _,
        } = metadata;
        for value in [author, description, version, icon] {
            native.text(value)?;
        }
    }
    native.assets(assets)?;
    native.assets(retired_assets)?;
    native.tree::<db::AssetRevisionId, db::AssetRevision>(revisions.len())?;
    for revision in revisions.values() {
        let db::AssetRevision {
            id: _,
            asset_id: _,
            parent: _,
            author: _,
            created_at: _,
            message,
            blobs,
        } = revision;
        native.text(message)?;
        native.vector::<db::BlobReference>(blobs.len())?;
        for blob in blobs {
            let db::BlobReference {
                role,
                blob: _,
                len: _,
            } = blob;
            native.text(role)?;
        }
    }
    native.vector::<db::DependencyEdge>(dependencies.len())?;
    for edge in dependencies {
        let db::DependencyEdge {
            source: _,
            target: _,
            pinned_revision: _,
            role,
        } = edge;
        native.text(role)?;
    }
    native.tree::<db::ProjectCheckpointId, db::ProjectCheckpoint>(checkpoints.len())?;
    for checkpoint in checkpoints.values() {
        let db::ProjectCheckpoint {
            id: _,
            created_at: _,
            author: _,
            message,
            revisions,
        } = checkpoint;
        native.text(message)?;
        native.tree::<db::AssetId, db::AssetRevisionId>(revisions.len())?;
    }
    // PolicySet 当前唯一堆字段是 rules，公开rules()完整遍历该map。
    native
        .tree::<cell_permission::PolicyId, cell_permission::PolicyRule>(policies.rules().count())?;
    for policy in policies.rules() {
        let cell_permission::PolicyRule {
            id: _,
            subject,
            capability,
            scope,
            effect: _,
            conditions,
        } = policy;
        match subject {
            cell_permission::SubjectSelector::Anyone
            | cell_permission::SubjectSelector::Principal(_)
            | cell_permission::SubjectSelector::Role(_)
            | cell_permission::SubjectSelector::Group(_) => {}
        }
        native.text(capability.as_str())?;
        native.vector::<String>(scope.depth())?;
        for segment in scope.segments() {
            native.text(segment)?;
        }
        native.vector::<cell_permission::ClaimRequirement>(conditions.len())?;
        for condition in conditions {
            let cell_permission::ClaimRequirement { key, value } = condition;
            native.text(key)?;
            native.text(value)?;
        }
    }
    Some(native.0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::reference_format as refs;
    use cell_id::{IdGeneratorExt, SequenceIdGenerator};

    fn fixture() -> db::ResourceCatalog {
        let mut ids = SequenceIdGenerator::new(0x716df000);
        let mut c = db::ResourceCatalog::new(ids.generate(), "native closed tree");
        c.project_metadata = Some(db::ProjectSettingsMetadata {
            author: "author".into(),
            description: "description".into(),
            version: "version".into(),
            icon: "cube".into(),
            raytracing_enabled: true,
        });
        let owner = ids.generate();
        let record = db::AssetRecord {
            id: owner,
            kind: db::AssetKind::Custom("custom".into()),
            path: db::AssetPath::new("folder/item.bin").unwrap(),
            display_name: "name".into(),
            tags: ["tag".into()].into(),
            current_revision: None,
            created_at: c.created_at,
            updated_at: c.updated_at,
        };
        c.assets.insert(owner, record.clone());
        let retired = ids.generate();
        let mut r = record;
        r.id = retired;
        r.path = db::AssetPath::new("retired.bin").unwrap();
        c.retired_assets.insert(retired, r);
        let revision = ids.generate();
        c.revisions.insert(
            revision,
            db::AssetRevision {
                id: revision,
                asset_id: owner,
                parent: None,
                author: ids.generate(),
                created_at: c.created_at,
                message: "revision".into(),
                blobs: vec![db::BlobReference {
                    role: "content".into(),
                    blob: db::BlobId::for_bytes(b"body"),
                    len: 4,
                }],
            },
        );
        c.dependencies.push(db::DependencyEdge {
            source: owner,
            target: retired,
            pinned_revision: Some(revision),
            role: "dependency".into(),
        });
        let checkpoint = ids.generate();
        c.checkpoints.insert(
            checkpoint,
            db::ProjectCheckpoint {
                id: checkpoint,
                created_at: c.created_at,
                author: ids.generate(),
                message: "checkpoint".into(),
                revisions: BTreeMap::from([(owner, revision)]),
            },
        );
        c.policies
            .insert(
                cell_permission::PolicyRule::new(
                    ids.generate(),
                    cell_permission::SubjectSelector::Principal(ids.generate()),
                    cell_permission::CapabilityId::new("asset.edit").unwrap(),
                    cell_permission::ScopePath::parse("project/asset/item").unwrap(),
                    cell_permission::Effect::Allow,
                )
                .requiring_claim(cell_permission::ClaimRequirement::equals("claim", "value")),
            )
            .unwrap();
        c
    }
    fn rule(c: &mut db::ResourceCatalog, update: impl FnOnce(&mut cell_permission::PolicyRule)) {
        let mut value = c.policies.rules().next().unwrap().clone();
        c.policies.remove(value.id);
        update(&mut value);
        c.policies.insert(value).unwrap();
    }

    #[test]
    fn closed_catalog_native_bound_covers_every_heap_field_and_keeps_original_guards() {
        let base = fixture();
        let initial = clone_bound(&base).unwrap();
        let mutations: &[fn(&mut db::ResourceCatalog)] = &[
            |c| c.project_name.push_str(&"长名字".repeat(128)),
            |c| {
                c.project_metadata
                    .as_mut()
                    .unwrap()
                    .author
                    .push_str(&"author".repeat(128))
            },
            |c| {
                c.project_metadata
                    .as_mut()
                    .unwrap()
                    .description
                    .push_str(&"description".repeat(128))
            },
            |c| {
                c.project_metadata
                    .as_mut()
                    .unwrap()
                    .version
                    .push_str(&"version".repeat(128))
            },
            |c| {
                c.project_metadata
                    .as_mut()
                    .unwrap()
                    .icon
                    .push_str(&"icon".repeat(128))
            },
            |c| {
                if let db::AssetKind::Custom(v) = &mut c.assets.values_mut().next().unwrap().kind {
                    v.push_str(&"x".repeat(100));
                }
            },
            |c| {
                c.assets.values_mut().next().unwrap().path =
                    db::AssetPath::new(format!("{}/item.bin", "p".repeat(900))).unwrap()
            },
            |c| {
                c.assets
                    .values_mut()
                    .next()
                    .unwrap()
                    .display_name
                    .push_str(&"name".repeat(128))
            },
            |c| {
                let tags = &mut c.assets.values_mut().next().unwrap().tags;
                let old = tags.pop_first().unwrap();
                tags.insert(old + &"tag".repeat(128));
            },
            |c| {
                c.retired_assets
                    .values_mut()
                    .next()
                    .unwrap()
                    .display_name
                    .push_str(&"retired".repeat(128))
            },
            |c| {
                c.revisions
                    .values_mut()
                    .next()
                    .unwrap()
                    .message
                    .push_str(&"message".repeat(128))
            },
            |c| {
                c.revisions.values_mut().next().unwrap().blobs[0]
                    .role
                    .push_str(&"role".repeat(128))
            },
            |c| c.dependencies[0].role.push_str(&"dependency".repeat(128)),
            |c| {
                c.checkpoints
                    .values_mut()
                    .next()
                    .unwrap()
                    .message
                    .push_str(&"checkpoint".repeat(128))
            },
            |c| {
                rule(c, |r| {
                    r.capability =
                        cell_permission::CapabilityId::new("asset.long_capability_name".repeat(16))
                            .unwrap()
                })
            },
            |c| {
                rule(c, |r| {
                    r.scope = r.scope.child("long_scope_segment".repeat(32)).unwrap()
                })
            },
            |c| rule(c, |r| r.conditions[0].key.push_str(&"key".repeat(128))),
            |c| rule(c, |r| r.conditions[0].value.push_str(&"value".repeat(128))),
        ];
        for mutate in mutations {
            let mut c = base.clone();
            mutate(&mut c);
            assert!(
                clone_bound(&c).unwrap() > initial,
                "a cloned heap field was omitted"
            );
        }
        let mut larger = base.clone();
        let mut ids = SequenceIdGenerator::new(0x716df800);
        for _ in 0..64 {
            let mut r = base.revisions.values().next().unwrap().clone();
            r.id = ids.generate();
            let mut blob = r.blobs[0].clone();
            blob.role = "extra-role".repeat(128);
            r.blobs.push(blob);
            larger.revisions.insert(r.id, r);
            let cp = larger.checkpoints.values_mut().next().unwrap();
            cp.revisions.insert(ids.generate(), ids.generate());
            larger
                .assets
                .values_mut()
                .next()
                .unwrap()
                .tags
                .insert(format!("tag-{}", ids.generate::<db::AssetId>()));
        }
        assert!(clone_bound(&larger).unwrap() > initial);
        let before_spare = clone_bound(&larger);
        larger.project_name.reserve(65_536);
        larger.dependencies.reserve(4096);
        assert_eq!(
            clone_bound(&larger),
            before_spare,
            "Clone uses len rather than source spare capacity"
        );
        let original = larger.clone();
        let mut zero = refs::Budget::cold();
        let limit = zero.remaining_allowance();
        super::super::reserve_catalog_copy(&larger, 0, &mut zero).unwrap();
        assert_eq!(zero.remaining_allowance().resident, limit.resident);
        let mut decoded = refs::Budget::cold();
        let mut cloned = refs::Budget::cold();
        super::super::reserve_decoded_catalog_native(&larger, &mut decoded).unwrap();
        super::super::reserve_catalog_copy(&larger, 1, &mut cloned).unwrap();
        assert_eq!(
            decoded.remaining_allowance().work,
            cloned.remaining_allowance().work
        );
        assert_eq!(
            decoded.remaining_allowance().logical_io,
            cloned.remaining_allowance().logical_io
        );
        assert!(cloned.remaining_allowance().resident > decoded.remaining_allowance().resident);
        assert_eq!(larger, original);
        let mut budget = refs::Budget::cold();
        let mut exhausted = budget.take_allowance(0, 0, 0, 0, 0).unwrap();
        assert!(super::super::reserve_catalog_copy(&larger, 1, &mut exhausted).is_err());
        assert!(
            super::super::reserve_catalog_copy(&larger, u64::MAX, &mut refs::Budget::cold())
                .is_err()
        );
        assert_eq!(larger, original);
        assert!(Native(u64::MAX).text("x").is_none());
        assert!(
            Native(u64::MAX)
                .tree::<db::AssetId, db::AssetRecord>(usize::MAX)
                .is_none()
        );
        assert!(
            Native(u64::MAX)
                .vector::<db::AssetRecord>(usize::MAX)
                .is_none()
        );
        let mut empty = Native(0);
        empty.tree::<db::AssetId, db::AssetRecord>(0).unwrap();
        assert_eq!(empty.0, 0);
    }
}
