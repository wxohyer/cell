//! Transient, GPU-independent display requests. No execution clock or author state lives here.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ViewPurpose {
    SceneEdit,
    RunPreview,
    Player,
    ModelPreview,
    MaterialPreview,
    EffectPreview,
    Thumbnail,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ShadingMode {
    FlatColor,
    UnlitTextured,
    SceneLit,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LightingSource {
    None,
    Scene,
    StudioLights,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum QualityProfile {
    Low,
    Balanced,
    High,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PerformancePolicy {
    Interactive,
    QualityFirst,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ViewPresentationState {
    Visible,
    Covered,
    Suspended,
    Closed,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DisplayPreset {
    EditFast,
    EditPreview,
    RuntimeQuality,
    AssetStudio,
}

/// Visual payload roles, independent of descriptor/identity validation and simulation inputs.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct ResourceDemand {
    pub alpha_coverage: bool,
    pub base_color: bool,
    pub pbr_maps: bool,
    pub matcap: bool,
    pub studio_ibl: bool,
}
impl ResourceDemand {
    pub const FULL: Self = Self {
        alpha_coverage: true,
        base_color: true,
        pbr_maps: true,
        matcap: true,
        studio_ibl: true,
    };
    /// Alpha-bearing geometry still needs its base alpha map even if base RGB is not requested.
    pub fn needs_base_texture(self, alpha_coverage: bool) -> bool {
        self.base_color || (self.alpha_coverage && alpha_coverage)
    }
}
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct DisplayRequest {
    pub purpose: ViewPurpose,
    pub shading: ShadingMode,
    pub lighting: LightingSource,
    pub quality: QualityProfile,
    pub performance: PerformancePolicy,
    pub studio_ibl: bool,
    pub environment_background: bool,
    pub tone_mapping: bool,
    pub shadows: bool,
    pub bloom: bool,
    pub effects: bool,
    pub editor_overlay: bool,
    pub exposure: f32,
    /// View-only fixed studio light gain; authored scene light intensities are unchanged.
    pub studio_light_intensity: f32,
    pub environment_intensity: f32,
    pub environment_rotation_radians: f32,
}
impl DisplayRequest {
    pub fn preset(preset: DisplayPreset, purpose: ViewPurpose) -> Self {
        let fast = preset == DisplayPreset::EditFast;
        let studio = preset == DisplayPreset::AssetStudio;
        let runtime = preset == DisplayPreset::RuntimeQuality;
        Self {
            purpose,
            shading: if fast {
                ShadingMode::FlatColor
            } else {
                ShadingMode::SceneLit
            },
            lighting: if fast {
                LightingSource::None
            } else if studio {
                LightingSource::StudioLights
            } else {
                LightingSource::Scene
            },
            quality: if fast {
                QualityProfile::Low
            } else if runtime {
                QualityProfile::High
            } else {
                QualityProfile::Balanced
            },
            performance: if fast {
                PerformancePolicy::Interactive
            } else {
                PerformancePolicy::QualityFirst
            },
            studio_ibl: studio,
            environment_background: false,
            tone_mapping: !fast,
            shadows: !fast && !studio,
            bloom: false,
            effects: true,
            editor_overlay: purpose == ViewPurpose::SceneEdit,
            exposure: 1.,
            studio_light_intensity: 1.,
            environment_intensity: 1.,
            environment_rotation_radians: 0.,
        }
    }
}

impl Default for ResourceDemand {
    fn default() -> Self {
        Self::FULL
    }
}
impl ResourceDemand {
    pub const UNLIT: Self = Self {
        pbr_maps: false,
        studio_ibl: false,
        ..Self::FULL
    };
    pub const FLAT: Self = Self {
        alpha_coverage: true,
        base_color: false,
        pbr_maps: false,
        matcap: false,
        studio_ibl: false,
    };
    pub const GEOMETRY_ONLY: Self = Self {
        alpha_coverage: false,
        ..Self::FLAT
    };
    pub fn needs_texture(
        self,
        material: &crate::asset::MaterialAsset,
        usage: crate::asset::TextureUsage,
    ) -> bool {
        use crate::asset::{AlphaMode, MaterialModel, TextureUsage};
        match usage {
            TextureUsage::BaseColor => {
                !matches!(material.model, MaterialModel::MatCap { .. })
                    && self.needs_base_texture(material.alpha != AlphaMode::Opaque)
            }
            TextureUsage::MatCap => {
                self.matcap && matches!(material.model, MaterialModel::MatCap { .. })
            }
            _ => self.pbr_maps && matches!(material.model, MaterialModel::Pbr { .. }),
        }
    }
    pub fn covers(self, other: Self) -> bool {
        (!other.alpha_coverage || self.alpha_coverage)
            && (!other.base_color || self.base_color)
            && (!other.pbr_maps || self.pbr_maps)
            && (!other.matcap || self.matcap)
    }
}
