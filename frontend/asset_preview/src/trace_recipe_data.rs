//! 可信 Host CPU 工厂交接的不可变渲染输入，不是 Project 权威。
use crate::render_recipe_data::{RecipePreviewEnvironmentKey, RecipePreviewKey};
use cell_3d::render_recipe::*;
use render::pathtrace::{
    input::TraceCamera,
    model_bridge::ConfiguredModelTraceInput,
    model_stage::stage_parameter_copy_upper_bytes,
    prepare::PreparedScene,
    recipe_input::{camera_at, trace_settings_at},
    recipe_plan::RecipeRenderPlan,
    tracer::{TraceImage, TraceSettings},
};
use std::{any::Any, sync::Arc};

#[cfg(not(target_arch = "wasm32"))]
pub type TraceRecipeKeepalive = Arc<dyn Any + Send + Sync>;
#[cfg(target_arch = "wasm32")]
pub type TraceRecipeKeepalive = Arc<dyn Any>;

/// 所有字段须来自 Host 同一个已准入不可变工厂结果。
/// 结构检查不能证明 PreparedScene 确实由 Configured 生成。
pub struct TraceRecipeHostInput {
    pub key: RecipePreviewKey,
    pub definition: Arc<AuthorRecipeDefinition>,
    pub configured: Arc<ConfiguredModelTraceInput>,
    pub prepared: Arc<PreparedScene>,
    pub render_plan: Option<Arc<RecipeRenderPlan>>,
    pub source_origin: [f64; 3],
    pub prepared_origin: [f64; 3],
    pub camera: TraceCamera,
    pub settings: TraceSettings,
    pub output: RecipeOutput,
    /// Host 已准入的输入/布局上界，不是剩余额度。
    pub retained_cpu_upper_bytes: u64,
    /// 总额中包含借用的调用方驻留 O，本 DTO 不拥有它。
    pub additional_old_trace_cpu_bytes: u64,
}
/// 保持 Host 工厂冻结输入与预算 owner 存活的不可变光追交接对象。
pub struct TraceRecipePreviewData {
    input: TraceRecipeHostInput,
    _keepalive: TraceRecipeKeepalive,
}
impl TraceRecipePreviewData {
    pub fn new_from_host(
        input: TraceRecipeHostInput,
        keepalive: TraceRecipeKeepalive,
    ) -> Result<Self, String> {
        let definition = &input.definition;
        let supports_stage = match definition.settings.stage {
            RecipeStage::None => true,
            RecipeStage::Parts { .. } => input.key.version.asset == input.key.model.asset,
            _ => false,
        };
        if !supports_stage
            || !matches!(
                definition.settings.lighting,
                RecipeLighting::Source | RecipeLighting::None | RecipeLighting::Lights { .. }
            )
        {
            return Err("Trace 配方暂不支持该展示台或灯组组合".into());
        }
        // 可信 Host 将参数临时空间计入完整输入布局准入。
        // 须在 validator 或 parameters() 克隆可变参数前检查结构上界。
        if input.retained_cpu_upper_bytes == 0 || input.retained_cpu_upper_bytes > 512 * 1024 * 1024
        {
            return Err("Trace 输入缺少有效的 Host CPU 准入上界".into());
        }
        let owned_upper = input
            .retained_cpu_upper_bytes
            .checked_sub(input.additional_old_trace_cpu_bytes)
            .filter(|owned| *owned > 0)
            .ok_or("Trace 输入借入旧存量超过有效保留上界")?;
        let light_bytes = render::pathtrace::recipe_lighting::author_lighting_copy_upper_bytes(
            &definition.settings.lighting,
        )? as u64;
        let stage_bytes = stage_parameter_copy_upper_bytes(&definition.settings.stage)? as u64;
        if light_bytes + stage_bytes > owned_upper {
            return Err("Trace 配方参数临时复制超过 Host CPU 上界".into());
        }
        definition.validate().map_err(|e| e.to_string())?;
        let RecipeSource::Model { model } = definition.source else {
            return Err("Trace 配方尚未绑定模型".into());
        };
        if model.asset != input.key.model.asset
            || model
                .revision
                .is_some_and(|pin| pin != input.key.model.revision)
            || input.configured.model() != input.key.model
        {
            return Err("Trace 配方模型表达与封闭输入不匹配".into());
        }
        match (&definition.environment, &input.key.environment) {
            // A model tab can supply an immutable panorama independently of its project.
            // The trusted host binds the digest to the same pixels it hands to the renderer.
            (
                RecipeEnvironment::Builtin {
                    profile: RecipeBuiltinEnvironment::NeutralStudio,
                },
                RecipePreviewEnvironmentKey::ModelViewport(_),
            ) if input.key.version.asset == input.key.model.asset => {}
            (RecipeEnvironment::None, RecipePreviewEnvironmentKey::Black) => {
                check_constant(&input, 0.)?
            }
            (
                RecipeEnvironment::Builtin {
                    profile: RecipeBuiltinEnvironment::NeutralStudio,
                },
                RecipePreviewEnvironmentKey::BuiltinNeutral,
            ) => check_constant(&input, 0.04)?,
            (
                RecipeEnvironment::Texture { texture, .. },
                RecipePreviewEnvironmentKey::Texture { version, .. },
            ) if texture.asset == version.asset
                && texture.revision.is_none_or(|pin| pin == version.revision) => {}
            _ => return Err("Trace 配方环境表达与封闭来源键不匹配".into()),
        }
        let environment = &input.configured.scene().environment;
        if environment.intensity != 1. || environment.rotation != 0. {
            return Err("Trace 输入环境必须保留强度1与旋转0，配方只映射一次".into());
        }
        if input.source_origin.map(f64::to_bits)
            != input.configured.source_origin().map(f64::to_bits)
            || input.prepared_origin.map(f64::to_bits) != input.prepared.origin().map(f64::to_bits)
        {
            return Err("Trace 输入 B/P 坐标原点不匹配".into());
        }
        if let Some(plan) = &input.render_plan {
            if !Arc::ptr_eq(plan.prepared(), &input.prepared) {
                return Err("Trace Recipe plan differs from its original prepared owner".into());
            }
            if !plan.matches_config(
                input.camera,
                input.settings,
                (input.output.size[0], input.output.size[1]),
                input.output.samples_per_pixel,
            ) || (plan.is_controlled() && input.output.batch_pixels != 4096)
            {
                return Err(
                    "Controlled Recipe view differs from the qualified runtime plan".into(),
                );
            }
        } else if input.prepared.requires_controlled_recipe_plan() {
            return Err("Controlled Recipe requires its opaque runtime plan".into());
        }
        let parameters = definition.settings.parameters();
        if camera_at(&parameters, input.source_origin, input.prepared_origin)? != input.camera
            || trace_settings_at(&parameters, input.source_origin, input.prepared_origin)?
                != input.settings
            || parameters.output != input.output
        {
            return Err("Trace 配方小参数与已准备视图不匹配".into());
        }
        // RenderJob 完成包含最终 CPU 图；GPU 工作前先拒绝不支持的回读尺寸，
        // 即使 denoise Off 也一样。
        TraceImage::readback_layout_bytes_with_catcher(
            input.output.size[0],
            input.output.size[1],
            input.settings.debug_mode,
            input.settings.shadow_catcher.is_some(),
        )?;
        Ok(Self {
            input,
            _keepalive: keepalive,
        })
    }
    pub fn key(&self) -> &RecipePreviewKey {
        &self.input.key
    }
    pub fn definition(&self) -> &Arc<AuthorRecipeDefinition> {
        &self.input.definition
    }
    pub fn configured(&self) -> &Arc<ConfiguredModelTraceInput> {
        &self.input.configured
    }
    pub fn prepared(&self) -> &Arc<PreparedScene> {
        &self.input.prepared
    }
    pub fn camera(&self) -> TraceCamera {
        self.input.camera
    }
    pub fn settings(&self) -> TraceSettings {
        self.input.settings
    }
    pub fn output(&self) -> &RecipeOutput {
        &self.input.output
    }
    pub fn source_origin(&self) -> [f64; 3] {
        self.input.source_origin
    }
    pub fn prepared_origin(&self) -> [f64; 3] {
        self.input.prepared_origin
    }
    pub fn retained_cpu_upper_bytes(&self) -> u64 {
        self.input.retained_cpu_upper_bytes
    }
    /// 自身持有输入的保守上界，排除借用调用方 O；不代表 RSS。
    pub fn retained_owned_cpu_upper_bytes(&self) -> u64 {
        self.input.retained_cpu_upper_bytes - self.input.additional_old_trace_cpu_bytes
    }
    pub fn controlled_plan(&self) -> Option<&Arc<RecipeRenderPlan>> {
        self.input
            .render_plan
            .as_ref()
            .filter(|plan| plan.is_controlled())
    }
    pub fn capability(&self) -> Result<(), String> {
        match self.input.output.denoise {
            RecipeDenoise::Off => render::pathtrace::validate_scene_settings(
                self.input.prepared.as_ref(),
                self.input.settings,
            ),
            _ => Err("此 Trace 预览阶段仅执行原始采样，尚未接入配方 OIDN 降噪".into()),
        }
    }
    pub(crate) fn same_definition(&self, other: &Self) -> bool {
        self.input.definition == other.input.definition
            && self
                .input
                .definition
                .settings
                .camera
                .origin
                .map(f64::to_bits)
                == other
                    .input
                    .definition
                    .settings
                    .camera
                    .origin
                    .map(f64::to_bits)
    }
    pub(crate) fn same_phase(&self, other: &Self) -> bool {
        Arc::ptr_eq(self.configured(), other.configured())
            && Arc::ptr_eq(self.prepared(), other.prepared())
            && self.key().version == other.key().version
            && self.key().baseline == other.key().baseline
            && self.key().lease == other.key().lease
            && self.key().model == other.key().model
            && self.key().environment == other.key().environment
            && self.definition().source == other.definition().source
            && self.definition().environment == other.definition().environment
            && self.definition().settings.stage == other.definition().settings.stage
            && self.definition().settings.lighting == other.definition().settings.lighting
    }
}
fn check_constant(input: &TraceRecipeHostInput, value: f32) -> Result<(), String> {
    let environment = &input.configured.scene().environment;
    if environment.width != 1
        || environment.height != 1
        || environment.pixels.as_slice() != [[value; 3]]
    {
        return Err("Trace 常量环境与来源键不匹配".into());
    }
    Ok(())
}
