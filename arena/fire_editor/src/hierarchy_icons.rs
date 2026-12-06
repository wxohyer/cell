//! 层级树和顶部工具栏复用本地 Fire Pro 网页的 Lucide 路径。

use std::sync::Arc;

use cell_icons::{ColorMode, IconDescriptor, IconPack, IconRef, IconSource, SourceKind};

pub(crate) const BOX: IconRef = IconRef::from_static("fire-editor/hierarchy/box");
pub(crate) const FOLDER: IconRef = IconRef::from_static("fire-editor/hierarchy/folder");
pub(crate) const FLAME: IconRef = IconRef::from_static("fire-editor/hierarchy/flame");
pub(crate) const WIND: IconRef = IconRef::from_static("fire-editor/hierarchy/wind");

pub(crate) fn pack() -> IconPack {
    let sources: [(IconRef, &str, &[u8]); 13] = [
        (
            BOX,
            "box.svg",
            include_bytes!("../assets/hierarchy/box.svg"),
        ),
        (
            FOLDER,
            "folder.svg",
            include_bytes!("../assets/hierarchy/folder.svg"),
        ),
        (
            FLAME,
            "flame.svg",
            include_bytes!("../assets/hierarchy/flame.svg"),
        ),
        (
            WIND,
            "wind.svg",
            include_bytes!("../assets/hierarchy/wind.svg"),
        ),
        (
            IconRef::from_static("fire-editor/toolbar/undo-2"),
            "toolbar/undo-2.svg",
            include_bytes!("../assets/toolbar/undo-2.svg"),
        ),
        (
            IconRef::from_static("fire-editor/toolbar/redo-2"),
            "toolbar/redo-2.svg",
            include_bytes!("../assets/toolbar/redo-2.svg"),
        ),
        (
            IconRef::from_static("fire-editor/toolbar/move"),
            "toolbar/move.svg",
            include_bytes!("../assets/toolbar/move.svg"),
        ),
        (
            IconRef::from_static("fire-editor/toolbar/rotate-3d"),
            "toolbar/rotate-3d.svg",
            include_bytes!("../assets/toolbar/rotate-3d.svg"),
        ),
        (
            IconRef::from_static("fire-editor/toolbar/eye"),
            "toolbar/eye.svg",
            include_bytes!("../assets/toolbar/eye.svg"),
        ),
        (
            IconRef::from_static("fire-editor/toolbar/eye-off"),
            "toolbar/eye-off.svg",
            include_bytes!("../assets/toolbar/eye-off.svg"),
        ),
        (
            IconRef::from_static("fire-editor/toolbar/boxes"),
            "toolbar/boxes.svg",
            include_bytes!("../assets/toolbar/boxes.svg"),
        ),
        (
            IconRef::from_static("fire-editor/toolbar/lightbulb"),
            "toolbar/lightbulb.svg",
            include_bytes!("../assets/toolbar/lightbulb.svg"),
        ),
        (
            IconRef::from_static("fire-editor/toolbar/lightbulb-off"),
            "toolbar/lightbulb-off.svg",
            include_bytes!("../assets/toolbar/lightbulb-off.svg"),
        ),
    ];
    IconPack {
        namespace: "fire-editor".into(),
        icons: sources
            .into_iter()
            .map(|(key, path, bytes)| IconDescriptor {
                key,
                category: "hierarchy".into(),
                tags: Vec::new(),
                description: "Fire Pro 编辑器图标".into(),
                license: "ISC".into(),
                default_size: 15,
                color_mode: ColorMode::Symbolic,
                expected_view_box: Some([0.0, 0.0, 24.0, 24.0]),
                source: IconSource {
                    kind: SourceKind::Svg,
                    path: path.into(),
                    bytes: Arc::from(bytes),
                },
                variants: Vec::new(),
            })
            .collect(),
        aliases: Vec::new(),
    }
}
