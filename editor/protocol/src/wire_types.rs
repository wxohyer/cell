//! Canonical wire value types shared across `cell_editor_protocol`,
//! `cell_editor_host`, `cell_editor_cli`, and `cell_editor`.

use cell_blueprint_function::LibraryTarget;
use serde::{Deserialize, Serialize};
use std::path::PathBuf;

/// Fixed supported product publication profiles. Labels never grant runtime capabilities.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Serialize)]
pub enum PublicationProfile {
    #[default]
    #[serde(rename = "native.raster")]
    NativeRaster,
    #[serde(rename = "web.raster")]
    WebRaster,
}

impl<'de> Deserialize<'de> for PublicationProfile {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct ProfileString;
        impl<'de> serde::de::Visitor<'de> for ProfileString {
            type Value = PublicationProfile;
            fn expecting(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                formatter.write_str("a native.raster or web.raster profile string")
            }
            fn visit_str<E: serde::de::Error>(self, value: &str) -> Result<Self::Value, E> {
                value.parse().map_err(E::custom)
            }
        }
        deserializer.deserialize_str(ProfileString)
    }
}

impl PublicationProfile {
    pub const fn id(self) -> &'static str {
        match self {
            Self::NativeRaster => "native.raster",
            Self::WebRaster => "web.raster",
        }
    }
    pub const fn target(self) -> LibraryTarget {
        match self {
            Self::NativeRaster => LibraryTarget::Native,
            Self::WebRaster => LibraryTarget::Web,
        }
    }
    pub const fn from_target(target: LibraryTarget) -> Self {
        match target {
            LibraryTarget::Native => Self::NativeRaster,
            LibraryTarget::Web => Self::WebRaster,
        }
    }
}

impl std::str::FromStr for PublicationProfile {
    type Err = String;
    fn from_str(value: &str) -> Result<Self, Self::Err> {
        match value {
            "native.raster" => Ok(Self::NativeRaster),
            "web.raster" => Ok(Self::WebRaster),
            _ => Err("publication profile must be native.raster or web.raster".into()),
        }
    }
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Serialize)]
pub enum ResourcePackageSource {
    #[default]
    #[serde(rename = "author")]
    Author,
    #[serde(rename = "saved")]
    Saved,
}

impl<'de> Deserialize<'de> for ResourcePackageSource {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct SourceVisitor;
        impl<'de> serde::de::Visitor<'de> for SourceVisitor {
            type Value = ResourcePackageSource;
            fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                f.write_str("author or saved")
            }
            fn visit_str<E: serde::de::Error>(self, value: &str) -> Result<Self::Value, E> {
                match value {
                    "author" => Ok(ResourcePackageSource::Author),
                    "saved" => Ok(ResourcePackageSource::Saved),
                    _ => Err(E::unknown_variant(value, &["author", "saved"])),
                }
            }
        }
        deserializer.deserialize_str(SourceVisitor)
    }
}

/// Wire destination descriptor for native file delivery (`.cellapp` / `.cellpack`).
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct NativeOutputSpec {
    pub path: PathBuf,
    #[serde(default)]
    pub overwrite: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SceneAnimatorAccess {
    Read,
    Seek,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PublicNumberAccess {
    Read,
    Write,
}
