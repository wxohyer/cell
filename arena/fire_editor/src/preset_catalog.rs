//! 原生预设目录。构建时打包本地数据和图片，桌面应用可独立运行。

use anyhow::{Context, Result};
use eui::{ListItem, UiTextureAtlas};
use image::{ImageFormat, imageops::FilterType};

/// 原始场景和天空随桌面应用打包。
pub(crate) const STAGE_ASSETS: cell_fire_lab::native_stage::Assets =
    cell_fire_lab::native_stage::Assets {
        stages: include_bytes!("../assets/fire-pro/native/stages.glb"),
        daylight: include_bytes!("../assets/fire-pro/assets/daylight-sky-BNdoVM2F.bin"),
    };

pub(crate) const CAMPFIRE: &str = "campfire";

pub(crate) struct Preset {
    pub key: &'static str,
    pub name: &'static str,
    pub json: &'static str,
    thumbnail: &'static [u8],
}

macro_rules! preset {
    ($key:literal, $name:literal) => {
        Preset {
            key: $key,
            name: $name,
            json: include_str!(concat!("../assets/fire-pro/presets/", $key, ".json")),
            thumbnail: include_bytes!(concat!("../assets/fire-pro/thumbnails/", $key, ".png")),
        }
    };
}

pub(crate) const PRESETS: [Preset; 12] = [
    preset!("small-flame", "小火苗"),
    preset!("campfire", "营火"),
    preset!("flaming-letters", "火焰文字"),
    preset!("fireplace", "壁炉"),
    preset!("industrial-smoke", "烟囱"),
    preset!("magical-fire", "彩色火焰"),
    preset!("delayed-ignition", "延迟点火"),
    preset!("projectiles", "火球轨迹"),
    preset!("flamethrower", "喷射火焰"),
    preset!("fire-tornado", "火焰龙卷"),
    preset!("fuel-fireball", "燃料火球"),
    preset!("moving-emitter", "移动球体"),
];

pub(crate) fn find(key: &str) -> Option<&'static Preset> {
    PRESETS.iter().find(|preset| preset.key == key)
}

pub(crate) fn list_items(atlas: &mut UiTextureAtlas) -> Result<Vec<ListItem>> {
    PRESETS
        .iter()
        .map(|preset| {
            let pixels = image::load_from_memory_with_format(preset.thumbnail, ImageFormat::Png)
                .with_context(|| format!("读取预设缩略图 {}", preset.key))?
                .resize_to_fill(104, 76, FilterType::Triangle)
                .to_rgba8();
            let thumbnail = atlas
                .try_insert_icon_rgba8(104, 76, pixels.as_raw())
                .with_context(|| format!("登记预设缩略图 {}", preset.key))?;
            Ok(ListItem::new(preset.name)
                .with_key(preset.key)
                .with_thumbnail(thumbnail))
        })
        .collect()
}
