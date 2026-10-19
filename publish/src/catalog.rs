//! Frozen external callable metadata; never grants or starts execution.
use crate::input::{FrozenAssetKey, FrozenRunInput};
use blueprint_editor::{LibraryCatalogEntry, LibraryPackageSource};
const MAX_PACKAGES: usize = 32;
const MAX_DESCRIPTORS: usize = 16 * 1024 * 1024;
const MAX_CATALOG_CALLABLES: usize = MAX_PACKAGES * 256;

#[doc(hidden)]
pub fn package_source(
    input: &FrozenRunInput,
    key: FrozenAssetKey,
) -> Result<LibraryPackageSource, String> {
    let asset = input.assets.get(&key).ok_or("函数包不在冻结闭包")?;
    let revision = key.pinned.ok_or("函数包来源必须固定确切版本")?;
    if asset.kind != blueprint_editor::function_package_kind()
        || asset.saved_revision != Some(revision)
        || asset.dirty
    {
        return Err("函数包的冻结资源身份或版本不匹配".into());
    }
    Ok(LibraryPackageSource {
        project: input.project.into_raw(),
        asset: key.asset.into_raw(),
        revision: revision.into_raw(),
    })
}

/// Static catalog projection only. No code is compiled or executed here, and
/// every external source is pinned to the actual frozen Project resource.
pub fn catalog_from_frozen(input: &FrozenRunInput) -> Result<Vec<LibraryCatalogEntry>, String> {
    let mut entries = Vec::new();
    let mut descriptors = 0usize;
    let mut packages = 0usize;
    for (key, asset) in &input.assets {
        if asset.kind != blueprint_editor::function_package_kind() {
            continue;
        }
        packages += 1;
        descriptors = descriptors
            .checked_add(asset.bytes.len())
            .ok_or("函数包描述预算溢出")?;
        if packages > MAX_PACKAGES || descriptors > MAX_DESCRIPTORS {
            return Err("运行函数包目录超过预算".into());
        }
        let source = package_source(input, *key)?;
        let document = blueprint_editor::decode_function_package_document(&asset.bytes)
            .map_err(|e| e.to_string())?;
        entries.extend(
            document
                .catalog_entries(source)
                .map_err(|e| e.to_string())?,
        );
        if entries.len() > MAX_CATALOG_CALLABLES {
            return Err("运行函数库合同数量超过预算".into());
        }
    }
    Ok(entries)
}
