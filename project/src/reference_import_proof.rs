//! 通用导入的原始输入证明；领域正文及辅助块通过 RawBody 引用进入统一闭包。
//! 持久证明不恢复 ImportRun 授权；冷重建只能把它交给无发布权的图 planner。
use super::*;
use crate::{
    CandidateAssetKey, ImportAssetIdentity, ImportAssetTarget, ImportCandidateGraph,
    ImportPackageSavedImage, reference_format as refs,
};
use db::{AssetKind, AssetPath, AssetRevisionId, BlobId, ProjectId};

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct ImportProof {
    pub schema_version: u32,
    pub project: ProjectId,
    pub request_binding: BlobId,
    pub assets: Vec<AssetInput>,
    #[serde(deserialize_with = "required_option")]
    pub package_project: Option<ProjectId>,
    pub package_sources: BTreeMap<CandidateAssetKey, SourceIdentity>,
    pub package_saved_images: BTreeMap<CandidateAssetKey, Vec<SavedInput>>,
    pub staged: Vec<refs::ObjectRef>,
    pub allocation: BTreeMap<CandidateAssetKey, SourceIdentity>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct AssetInput {
    pub key: CandidateAssetKey,
    pub kind: AssetKind,
    pub path: AssetPath,
    pub display_name: String,
    pub tags: BTreeSet<String>,
    pub document: refs::ObjectRef,
    pub blobs: Vec<BlobInput>,
    pub bindings: BTreeMap<String, TargetInput>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct SavedInput {
    pub revision: AssetRevisionId,
    pub hash: BlobId,
    pub document: refs::ObjectRef,
    pub blobs: Vec<BlobInput>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct BlobInput {
    pub role: String,
    pub content: refs::ObjectRef,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", tag = "kind", deny_unknown_fields)]
pub(crate) enum TargetInput {
    Candidate {
        key: CandidateAssetKey,
        pinned: bool,
    },
    CandidateRevision {
        key: CandidateAssetKey,
        source_revision: AssetRevisionId,
    },
    Existing {
        identity: SourceIdentity,
    },
}

fn required_option<'de, D: serde::Deserializer<'de>, T: serde::Deserialize<'de>>(
    deserializer: D,
) -> Result<Option<T>, D::Error> {
    Option::<T>::deserialize(deserializer)
}

/// Proof 身份字段的 nullable key 必填；不能把缺失 revision 静默解释成 latest。
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct SourceIdentity {
    pub asset: db::AssetId,
    #[serde(deserialize_with = "required_option")]
    pub revision: Option<AssetRevisionId>,
}
impl From<ImportAssetIdentity> for SourceIdentity {
    fn from(value: ImportAssetIdentity) -> Self {
        Self {
            asset: value.asset,
            revision: value.revision,
        }
    }
}
impl From<SourceIdentity> for ImportAssetIdentity {
    fn from(value: SourceIdentity) -> Self {
        Self {
            asset: value.asset,
            revision: value.revision,
        }
    }
}

impl ImportProof {
    /// 只接受同一已验证 seal 的完整 blob 集合；输出仍需原图 planner 和来源证明。
    pub(crate) fn freeze(
        source: &ProjectResourceState,
        request: &ProjectSessionEditRequest,
        graph: &ImportCandidateGraph,
        seal: &crate::SealedImport,
        staged: &BTreeMap<BlobId, u64>,
        allocation: &BTreeMap<CandidateAssetKey, ImportAssetIdentity>,
        objects: &mut refs::ObjectBatch,
        budget: &mut refs::Budget,
    ) -> Result<(Self, refs::ObjectRef), ProjectCommandError> {
        let project = source.catalog.project_id;
        refs::require(
            source
                .catalog
                .assets
                .len()
                .checked_add(graph.assets.len())
                .is_some_and(|count| count <= refs::MAX_ACTIVE_AUTHORS)
                && source
                    .catalog
                    .assets
                    .len()
                    .checked_add(source.catalog.retired_assets.len())
                    .and_then(|count| count.checked_add(graph.assets.len()))
                    .is_some_and(|count| count <= refs::MAX_KNOWN_RESOURCE_IDENTITIES),
            "import proof source plus candidate identity limits",
        )?;
        reserve_graph(graph, staged.len(), budget)?;
        refs::require(
            graph.assets.len() <= refs::MAX_ACTIVE_AUTHORS
                && graph.assets.len() == allocation.len()
                && seal.blobs().len() == staged.len()
                && seal
                    .blobs()
                    .iter()
                    .all(|blob| staged.get(&blob.blob_id()) == Some(&blob.len())),
            "import proof complete seal/allocation inventory",
        )?;
        let mut assets = Vec::with_capacity(graph.assets.len());
        for input in &graph.assets {
            let document = raw_input(project, &input.document, objects, budget)?;
            let blobs = freeze_blobs(project, &input.blobs, seal, staged)?;
            let bindings = input
                .bindings
                .iter()
                .map(|(slot, target)| {
                    let target = match target {
                        ImportAssetTarget::Candidate { key, pinned } => TargetInput::Candidate {
                            key: key.clone(),
                            pinned: *pinned,
                        },
                        ImportAssetTarget::CandidateRevision {
                            key,
                            source_revision,
                        } => TargetInput::CandidateRevision {
                            key: key.clone(),
                            source_revision: *source_revision,
                        },
                        ImportAssetTarget::Existing(identity) => TargetInput::Existing {
                            identity: (*identity).into(),
                        },
                    };
                    (slot.clone(), target)
                })
                .collect();
            assets.push(AssetInput {
                key: input.key.clone(),
                kind: input.kind.clone(),
                path: input.path.clone(),
                display_name: input.display_name.clone(),
                tags: input.tags.clone(),
                document,
                blobs,
                bindings,
            });
        }
        let mut package_saved_images = BTreeMap::new();
        for (key, images) in &graph.package_saved_images {
            let mut saved = Vec::with_capacity(images.len());
            for image in images {
                saved.push(SavedInput {
                    revision: image.revision,
                    hash: image.hash,
                    document: raw_input(project, &image.document, objects, budget)?,
                    blobs: freeze_blobs(project, &image.blobs, seal, staged)?,
                });
            }
            package_saved_images.insert(key.clone(), saved);
        }
        let proof = Self {
            schema_version: 1,
            project,
            request_binding: refs::author_binding(request, budget)?,
            assets,
            package_project: graph.package_project,
            package_sources: graph
                .package_sources
                .iter()
                .map(|(key, value)| (key.clone(), (*value).into()))
                .collect(),
            package_saved_images,
            staged: staged
                .iter()
                .map(|(&digest, &length)| raw_reference(project, digest, length))
                .collect(),
            allocation: allocation
                .iter()
                .map(|(key, value)| (key.clone(), (*value).into()))
                .collect(),
        };
        proof.validate(project, request, budget)?;
        let reference = objects.put(project, refs::Role::ImportProof, &proof, budget)?;
        Ok((proof, reference))
    }

    pub(crate) fn validate(
        &self,
        project: ProjectId,
        request: &ProjectSessionEditRequest,
        budget: &mut refs::Budget,
    ) -> Result<(), ProjectCommandError> {
        self.reserve_reconstruction(budget)?;
        refs::require(
            self.schema_version == 1
                && self.project == project
                && self.request_binding == refs::author_binding(request, budget)?,
            "import proof original project/request",
        )?;
        refs::require(
            !self.assets.is_empty()
                && self.assets.len() <= refs::MAX_ACTIVE_AUTHORS
                && self.assets.len() == self.allocation.len()
                && self.staged.len() <= crate::IMPORT_GRAPH_REFERENCES,
            "import proof inventory bounds",
        )?;
        refs::require(
            self.staged
                .windows(2)
                .all(|pair| pair[0].digest < pair[1].digest),
            "import proof staged canonical order",
        )?;
        let mut descriptor_bytes = 0u64;
        let mut package_context_bytes = 0u64;
        for asset in &self.assets {
            budget.work(
                asset
                    .document
                    .length
                    .min(crate::IMPORT_DESCRIPTOR_BYTES as u64)
                    .saturating_add(1),
            )?;
            let raw = self.package_sources.contains_key(&asset.key)
                && crate::resource_package::is_opaque_package_kind(&asset.kind);
            if !raw {
                refs::require(
                    asset.document.length <= crate::IMPORT_DESCRIPTOR_BYTES as u64,
                    "import source descriptor length before read",
                )?;
                descriptor_bytes = descriptor_bytes
                    .checked_add(asset.document.length)
                    .ok_or_else(|| refs::budget("import source descriptor total"))?;
            }
            package_context_bytes = package_context_bytes
                .checked_add(asset.document.length)
                .ok_or_else(|| refs::budget("import source context total"))?;
        }
        refs::require(
            descriptor_bytes <= crate::IMPORT_GRAPH_DESCRIPTOR_BYTES as u64,
            "import original graph descriptor budget before read",
        )?;
        for (key, images) in &self.package_saved_images {
            let asset = self
                .assets
                .iter()
                .find(|asset| &asset.key == key)
                .ok_or_else(|| refs::invalid("import saved source unknown key"))?;
            let raw = crate::resource_package::is_opaque_package_kind(&asset.kind);
            for image in images {
                if !raw {
                    refs::require(
                        image.document.length <= crate::IMPORT_DESCRIPTOR_BYTES as u64,
                        "import historical descriptor length before read",
                    )?;
                }
                package_context_bytes = package_context_bytes
                    .checked_add(image.document.length)
                    .ok_or_else(|| refs::budget("import historical context total"))?;
            }
        }
        if self.package_project.is_some() {
            refs::require(
                package_context_bytes <= 64 << 20,
                "import exact package source context before read",
            )?;
        }
        let mut source_bytes = 0u64;
        let mut distinct = BTreeSet::new();
        let mut references = 0usize;
        for reference in self.content_references() {
            budget.work(1)?;
            reference.check(project, refs::Role::RawBody)?;
            distinct.insert((reference.role, reference.digest));
            references = references
                .checked_add(1)
                .ok_or_else(|| refs::budget("import proof reference count"))?;
            source_bytes = source_bytes
                .checked_add(reference.length)
                .ok_or_else(|| refs::budget("import proof source byte total"))?;
        }
        refs::require(distinct.len() <= 512, "import proof ledger fanout limit")?;
        refs::require(
            references <= crate::IMPORT_GRAPH_REFERENCES * 3
                && source_bytes <= 16 * 1024 * 1024 * 1024,
            "import proof content closure bounds",
        )?;
        refs::require(
            self.package_sources.is_empty() || self.package_sources.len() == self.assets.len(),
            "import proof package source coverage",
        )?;
        refs::require(
            self.package_project.is_some() || self.package_saved_images.is_empty(),
            "import proof saved images require package project",
        )?;
        let names = cell_id::NamespacedIdGenerator::new(*request.command.command_id.as_raw());
        let mut keys = BTreeSet::new();
        for asset in &self.assets {
            refs::require(
                keys.insert(&asset.key),
                "import proof duplicate candidate key",
            )?;
            let expected = ImportAssetIdentity {
                asset: names.derive(format!("import/asset/{}", asset.key.as_str())),
                revision: Some(names.derive(format!("import/revision/{}", asset.key.as_str()))),
            };
            refs::require(
                self.allocation.get(&asset.key) == Some(&expected.into()),
                "import proof deterministic original allocation",
            )?;
            self.validate_blobs(&asset.blobs, budget)?;
        }
        refs::require(
            self.package_sources.keys().all(|key| keys.contains(key))
                && self
                    .package_saved_images
                    .keys()
                    .all(|key| keys.contains(key) && self.package_sources.contains_key(key)),
            "import proof package keys are declared candidates",
        )?;
        for images in self.package_saved_images.values() {
            for image in images {
                refs::require(
                    image.hash == image.document.digest,
                    "import proof exact source image digest",
                )?;
                self.validate_blobs(&image.blobs, budget)?;
            }
        }
        let used: BTreeSet<_> = self
            .assets
            .iter()
            .flat_map(|asset| asset.blobs.iter())
            .chain(
                self.package_saved_images
                    .values()
                    .flatten()
                    .flat_map(|image| image.blobs.iter()),
            )
            .map(|blob| blob.content.digest)
            .collect();
        refs::require(
            used.len() == self.staged.len()
                && self.staged.iter().all(|entry| used.contains(&entry.digest)),
            "import proof exact used staged closure",
        )?;
        Ok(())
    }

    fn reserve_reconstruction(&self, budget: &mut refs::Budget) -> Result<(), ProjectCommandError> {
        // 已有typed proof只作借用编码扫描；克隆/集合/图输入分配前付本作业自己的费用。
        let bytes = refs::encode(self, refs::CONTROL_BYTES, budget)?;
        let upper = (bytes.len() as u64)
            .checked_mul(32)
            .and_then(|n| n.checked_add(65536))
            .ok_or_else(|| refs::budget("import proof reconstructed metadata"))?;
        budget.work(upper)?;
        budget.stage(upper)?;
        budget.resident(upper)
    }

    fn validate_blobs(
        &self,
        blobs: &[BlobInput],
        budget: &mut refs::Budget,
    ) -> Result<(), ProjectCommandError> {
        let mut roles = BTreeSet::new();
        for blob in blobs {
            budget.work((blob.role.len() + 1) as u64)?;
            refs::require(
                roles.insert(&blob.role),
                "import proof duplicate auxiliary role",
            )?;
            self.validate_blob(blob)?;
        }
        Ok(())
    }

    fn validate_blob(&self, blob: &BlobInput) -> Result<(), ProjectCommandError> {
        refs::require(
            blob.role != "content"
                && !blob.role.is_empty()
                && blob.role.len() <= 128
                && !blob.role.chars().any(char::is_control),
            "import proof auxiliary role",
        )?;
        refs::require(
            self.staged
                .binary_search_by_key(&blob.content.digest, |entry| entry.digest)
                .ok()
                .is_some_and(|index| self.staged[index] == blob.content),
            "import proof auxiliary complete staged member",
        )
    }

    /// 完整邻接集合供声明闭包、历史计费和保留共同使用；不能把 ImportProof 当作叶。
    pub(crate) fn content_references(&self) -> impl Iterator<Item = &refs::ObjectRef> {
        self.assets
            .iter()
            .flat_map(|asset| {
                std::iter::once(&asset.document).chain(asset.blobs.iter().map(|blob| &blob.content))
            })
            .chain(
                self.package_saved_images
                    .values()
                    .flatten()
                    .flat_map(|image| {
                        std::iter::once(&image.document)
                            .chain(image.blobs.iter().map(|blob| &blob.content))
                    }),
            )
            .chain(self.staged.iter())
    }

    /// 冷重建返回的是纯输入材料，不是可提交的 live ImportRun 或 seal。
    pub(super) async fn reconstruct<S: AsyncStorage>(
        &self,
        storage: &S,
        pending: &refs::ObjectBatch,
        request: &ProjectSessionEditRequest,
        budget: &mut refs::Budget,
    ) -> Result<super::import_staging::ReplayImportMaterial, ProjectCommandError> {
        self.validate(self.project, request, budget)?;
        self.reserve_reconstruction(budget)?;
        let staged: BTreeMap<_, _> = self
            .staged
            .iter()
            .map(|entry| (entry.digest, entry.length))
            .collect();
        let mut material =
            super::import_staging::ReplayImportMaterial::new(staged, request.command.command_id);
        let mut graph = ImportCandidateGraph {
            package_project: self.package_project,
            package_sources: self
                .package_sources
                .iter()
                .map(|(key, value)| (key.clone(), (*value).into()))
                .collect(),
            ..Default::default()
        };
        for asset in &self.assets {
            let document =
                refs::read_mixed_raw(storage, pending, &asset.document, self.project, budget)
                    .await?;
            let blobs = material.blobs(
                asset
                    .blobs
                    .iter()
                    .map(|blob| (&blob.role, blob.content.digest, blob.content.length)),
            )?;
            let bindings = asset
                .bindings
                .iter()
                .map(|(slot, target)| {
                    let target = match target {
                        TargetInput::Candidate { key, pinned } => ImportAssetTarget::Candidate {
                            key: key.clone(),
                            pinned: *pinned,
                        },
                        TargetInput::CandidateRevision {
                            key,
                            source_revision,
                        } => ImportAssetTarget::CandidateRevision {
                            key: key.clone(),
                            source_revision: *source_revision,
                        },
                        TargetInput::Existing { identity } => {
                            ImportAssetTarget::Existing((*identity).into())
                        }
                    };
                    (slot.clone(), target)
                })
                .collect();
            graph.assets.push(crate::ImportCandidateAsset {
                key: asset.key.clone(),
                kind: asset.kind.clone(),
                path: asset.path.clone(),
                display_name: asset.display_name.clone(),
                tags: asset.tags.clone(),
                document,
                blobs,
                bindings,
            });
        }
        for (key, images) in &self.package_saved_images {
            let mut saved = Vec::with_capacity(images.len());
            for image in images {
                saved.push(ImportPackageSavedImage {
                    revision: image.revision,
                    hash: image.hash,
                    document: refs::read_mixed_raw(
                        storage,
                        pending,
                        &image.document,
                        self.project,
                        budget,
                    )
                    .await?,
                    blobs: material.blobs(
                        image
                            .blobs
                            .iter()
                            .map(|blob| (&blob.role, blob.content.digest, blob.content.length)),
                    )?,
                });
            }
            graph.package_saved_images.insert(key.clone(), saved);
        }
        material.graph = graph;
        Ok(material)
    }
}

fn raw_reference(project: ProjectId, digest: BlobId, length: u64) -> refs::ObjectRef {
    refs::ObjectRef {
        role: refs::Role::RawBody,
        version: refs::VERSION,
        project,
        digest,
        length,
    }
}

fn raw_input(
    project: ProjectId,
    bytes: &[u8],
    objects: &mut refs::ObjectBatch,
    budget: &mut refs::Budget,
) -> Result<refs::ObjectRef, ProjectCommandError> {
    budget.work(bytes.len() as u64)?;
    budget.stage(bytes.len() as u64)?;
    budget.resident(bytes.len() as u64)?;
    objects.raw(project, Arc::from(bytes), budget)
}

fn freeze_blobs(
    project: ProjectId,
    blobs: &[crate::ImportCandidateBlob],
    seal: &crate::SealedImport,
    staged: &BTreeMap<BlobId, u64>,
) -> Result<Vec<BlobInput>, ProjectCommandError> {
    blobs
        .iter()
        .map(|blob| {
            refs::require(
                seal.contains(&blob.blob)
                    && staged.get(&blob.blob.blob_id()) == Some(&blob.blob.len()),
                "import proof foreign staged blob",
            )?;
            Ok(BlobInput {
                role: blob.role.clone(),
                content: raw_reference(project, blob.blob.blob_id(), blob.blob.len()),
            })
        })
        .collect()
}

/// 预付原始字符串、容器与已知 source bytes 的保守 native 上界；不按领域种类分支。
pub(super) fn reserve_graph(
    graph: &ImportCandidateGraph,
    staged: usize,
    budget: &mut refs::Budget,
) -> Result<(), ProjectCommandError> {
    let scan = (graph.assets.len() as u64)
        .checked_add(
            graph
                .package_saved_images
                .values()
                .map(|images| images.len() as u64)
                .sum::<u64>(),
        )
        .and_then(|n| n.checked_mul(1024))
        .and_then(|n| n.checked_add(4096))
        .ok_or_else(|| refs::budget("import proof initial shape scan"))?;
    budget.work(scan)?;
    let mut upper = 65536u64;
    let mut add = |bytes: usize| -> Result<(), ProjectCommandError> {
        upper = upper
            .checked_add(
                (bytes as u64)
                    .checked_mul(16)
                    .ok_or_else(|| refs::budget("import proof native bound"))?,
            )
            .ok_or_else(|| refs::budget("import proof native total"))?;
        Ok(())
    };
    for asset in &graph.assets {
        add(std::mem::size_of::<AssetInput>()
            + asset.key.as_str().len()
            + asset.path.as_str().len()
            + asset.display_name.len())?;
        if let AssetKind::Custom(kind) = &asset.kind {
            add(kind.len())?;
        }
        for tag in &asset.tags {
            add(std::mem::size_of::<String>() + tag.len())?;
        }
        for blob in &asset.blobs {
            add(std::mem::size_of::<BlobInput>() + blob.role.len())?;
        }
        for (slot, target) in &asset.bindings {
            add(std::mem::size_of::<(String, TargetInput)>()
                + slot.len()
                + match target {
                    ImportAssetTarget::Candidate { key, .. }
                    | ImportAssetTarget::CandidateRevision { key, .. } => key.as_str().len(),
                    _ => 0,
                })?;
        }
    }
    for (key, images) in &graph.package_saved_images {
        add(key.as_str().len())?;
        for image in images {
            add(std::mem::size_of::<SavedInput>())?;
            for blob in &image.blobs {
                add(std::mem::size_of::<BlobInput>() + blob.role.len())?;
            }
        }
    }
    add(staged
        .checked_mul(std::mem::size_of::<refs::ObjectRef>())
        .ok_or_else(|| refs::budget("import proof staged native count"))?)?;
    add(graph
        .package_sources
        .len()
        .checked_mul(std::mem::size_of::<(CandidateAssetKey, ImportAssetIdentity)>() + 512)
        .ok_or_else(|| refs::budget("import proof mapping native count"))?)?;
    budget.work(upper)?;
    budget.stage(upper)?;
    budget.resident(upper)
}
