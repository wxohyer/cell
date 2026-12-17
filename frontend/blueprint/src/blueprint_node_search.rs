//! 画布搜索弹层：标准输入框和按钮，只排版本绑定的 Create，不持有作者正文。
use super::*;
use crate::blueprint_availability::INPUT_EVENT_CREATE;
use blueprint_editor::{
    BlueprintInput, BlueprintKey, NodeTemplate, PinDefinition, PinType,
    author_commands::ConnectedBinding,
};
use eui::{Button, ButtonKind, OverlayWidget, TextInput, WidgetExt};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Candidate {
    Template(NodeTemplate),
    Pin(NodeTemplate, &'static str),
    HostCall(blueprint::HostOperation),
    Variable(usize),
    InputEvent,
}

fn host_operation_template(op: blueprint::HostOperation) -> NodeTemplate {
    match op.kind() {
        blueprint::HostOperationKind::Query => NodeTemplate::HostQuery,
        blueprint::HostOperationKind::Command => NodeTemplate::HostCommand,
        blueprint::HostOperationKind::Task => NodeTemplate::HostTask,
    }
}

fn object_kind_label(kind: blueprint::ObjectKind) -> &'static str {
    use blueprint::ObjectKind::*;
    match kind {
        UiInstance => "UI 实例",
        UiWidget => "UI 控件",
        SceneInstance => "场景实例",
        PrefabInstance => "预制体实例",
        Entity => "实体",
        Component => "组件",
        Animator => "动画控制器",
        AudioSource => "音频源",
        EffectInstance => "特效实例",
        EffectAnchor => "特效锚点",
        EffectEmitter => "粒子发射器",
        EffectParticleSystem => "粒子系统",
        EffectFireSimulation => "烟火模拟",
        EffectFireEmitter => "烟火发射器",
    }
}

pub(crate) fn host_operation_label(op: blueprint::HostOperation) -> &'static str {
    use blueprint::HostOperation::*;
    match op {
        EffectPlayAudio => "播放声音",
        EffectPauseAudio => "暂停声音",
        EffectStopAudio => "停止声音",
        EffectSeekAudio => "从指定秒数播放声音",
        EffectSetAudioVolume => "设置声音音量",
        EffectSetAudioLooping => "设置声音循环",
        EffectPlay => "播放特效 · Play",
        EffectPause => "暂停特效 · Pause",
        EffectStop => "停止特效 · Stop",
        EffectRestart => "重播特效 · Restart",
        EffectSetAnchorTransform => "设置锚点变换 · Set Anchor Transform",
        EffectSetAnchorPosition => "设置锚点位置 · Set Anchor Position",
        EffectAnchorClearOverrides => "清除锚点蓝图覆写 · Clear Overrides",
        EffectSetEmitterEnabled => "设置发射器开关 · Set Enabled",
        EffectSetEmitterRate => "设置发射速率 · Set Rate",
        EffectSetEmitterSize => "设置粒子大小倍率 · Set Size Scale",
        EffectSetEmitterSizeValue => "覆盖粒子大小 · Set Size",
        EffectSetEmitterTint => "设置粒子颜色 · Set Tint",
        EffectSetEmitterSpeed => "设置粒子初速度 · Set Speed",
        EffectSetEmitterVelocity => "设置粒子速度向量 · Set Velocity",
        EffectSetEmitterLifetime => "设置粒子生命周期 · Set Lifetime",
        EffectEmitterBurst => "单次爆发发射 · Emit Burst",
        EffectEmitterClearOverrides => "清除发射器蓝图覆写 · Clear Overrides",
        EffectSetParticleSystemEnabled => "设置粒子系统开关 · Set Enabled",
        EffectSetParticleSystemTimeScale => "设置时间倍率 · Set Time Scale",
        EffectSetParticleSystemWind => "设置系统风场 · Set Wind",
        EffectParticleSystemClearOverrides => "清除粒子系统蓝图覆写 · Clear Overrides",
        EffectSetFireSimulationEnabled => "设置烟火模拟开关 · Set Enabled",
        EffectSetFireSimulationWind => "设置烟火风场 · Set Wind",
        EffectSetFireSimulationBuoyancy => "设置热浮力 · Set Buoyancy",
        EffectSetFireSimulationVorticity => "设置涡度扰动 · Set Vorticity",
        EffectSetFireSimulationDissipation => "设置烟雾消散 · Set Dissipation",
        EffectSetFireSimulationIntensity => "设置火焰光照强度 · Set Intensity",
        EffectSetFireSimulationFlameColor => "设置火焰颜色 · Set Flame Color",
        EffectSetFireSimulationSmokeColor => "设置烟雾颜色 · Set Smoke Color",
        EffectSetFireSimulationBrightness => "设置火焰亮度 · Set Brightness",
        EffectSetFireSimulationLifespan => "设置火焰寿命 · Set Lifespan",
        EffectSetFireSimulationCooling => "设置火焰冷却率 · Set Cooling",
        EffectSetFireSimulationExpansionRate => "设置火焰膨胀率 · Set Expansion Rate",
        EffectSetFireSimulationSmokeRate => "设置烟雾生成速率 · Set Smoke Rate",
        EffectSetFireSimulationSmokeDensity => "设置烟雾密度 · Set Smoke Density",
        EffectFireSimulationReset => "重置烟火模拟 · Reset Simulation",
        EffectFireSimulationClearOverrides => "清除烟火模拟蓝图覆写 · Clear Overrides",
        EffectSetFireEmitterEnabled => "设置烟火发射器开关 · Set Enabled",
        EffectSetFireEmitterTemperature => "设置火焰温度 · Set Temperature",
        EffectSetFireEmitterFuelRate => "设置燃料注入速率 · Set Fuel Rate",
        EffectSetFireEmitterSmokeRate => "设置烟雾注入速率 · Set Smoke Rate",
        EffectSetFireEmitterVelocity => "设置喷射速度 · Set Velocity",
        EffectFireEmitterIgnite => "点火 · Ignite",
        EffectFireEmitterExtinguish => "熄灭 · Extinguish",
        EffectFireEmitterBurstFuel => "燃料爆发 · Burst Fuel",
        EffectFireEmitterClearOverrides => "清除烟火发射器蓝图覆写 · Clear Overrides",
        EffectGetParticleSystemName => "获取粒子系统名称 · Get Name",
        EffectGetParticleSystemEnabled => "获取粒子系统启用状态 · Get Enabled",
        EffectGetParticleSystemTimeScale => "获取时间倍率 · Get Time Scale",
        EffectGetParticleSystemWind => "获取风场 · Get Wind",
        EffectGetParticleSystemEmitterCount => "获取发射器数量 · Get Emitter Count",
        EffectGetParticleSystemOverridden => "获取粒子系统是否已覆写 · Get Overridden",
        EffectGetEmitterName => "获取发射器名称 · Get Name",
        EffectGetEmitterEnabled => "获取发射器启用状态 · Get Enabled",
        EffectGetEmitterRate => "获取发射速率 · Get Rate",
        EffectGetEmitterSize => "获取尺寸倍率 · Get Size",
        EffectGetEmitterTint => "获取色调 · Get Tint",
        EffectGetEmitterVelocity => "获取速度向量 · Get Velocity",
        EffectGetEmitterOverridden => "获取发射器是否已覆写 · Get Overridden",
        EffectGetEmitterPosition => "获取局部位置 · Get Position",
        EffectSetEmitterPosition => "设置局部位置 · Set Position",
        EffectGetEmitterScale => "获取局部缩放 · Get Scale",
        EffectSetEmitterScale => "设置局部缩放 · Set Scale",
        EffectGetEmitterAcceleration => "获取加速度 · Get Acceleration",
        EffectSetEmitterAcceleration => "设置加速度 · Set Acceleration",
        EffectGetEmitterConeDegrees => "获取锥角 · Get Cone Degrees",
        EffectSetEmitterConeDegrees => "设置锥角 · Set Cone Degrees",
        EffectGetEmitterPathRadius => "获取路径半径 · Get Path Radius",
        EffectSetEmitterPathRadius => "设置路径半径 · Set Path Radius",
        EffectGetEmitterFriction => "获取摩擦系数 · Get Friction",
        EffectSetEmitterFriction => "设置摩擦系数 · Set Friction",
        EffectGetEmitterRestitution => "获取弹性系数 · Get Restitution",
        EffectSetEmitterRestitution => "设置弹性系数 · Set Restitution",
        EffectGetEmitterCollisionResponse => "获取碰撞响应 · Get Collision Response",
        EffectSetEmitterCollisionResponse => "设置碰撞响应 · Set Collision Response",
        EffectGetEmitterBurstCount => "获取爆发数量 · Get Burst Count",
        EffectGetEmitterIsPath => "获取是否路径运动 · Get Is Path",
        EffectGetEmitterSizeValue => "获取尺寸值 · Get Size Value",
        EffectGetEmitterRotation => "获取旋转角度 · Get Rotation",
        EffectSetEmitterRotation => "设置旋转角度 · Set Rotation",
        EffectGetEmitterIntensity => "获取输出强度 · Get Intensity",
        EffectSetEmitterIntensity => "设置输出强度 · Set Intensity",
        EffectGetEmitterSpeed => "获取速度范围 · Get Speed",
        EffectGetEmitterLifetime => "获取寿命范围 · Get Lifetime",
        EffectGetEmitterWindow => "获取发射时间窗 · Get Window",
        EffectGetEmitterBurst => "获取爆发 · Get Burst",
        EffectSampleEmitterAppearance => "采样粒子外观 · Sample Appearance",
        EffectSetFireSimulationHeatRate => "设置热量生成率 · Set Heat Rate",
        EffectSetFireSimulationOpacity => "设置火焰消光 · Set Opacity",
        EffectSetFireSimulationTemperature => "设置火焰色温 · Set Temperature",
        EffectSetFireSimulationSootGlow => "设置烟炱辉光 · Set Soot Glow",
        EffectSetFireSimulationScattering => "设置烟雾散射 · Set Scattering",
        EffectSetFireSimulationShadowDensity => "设置阴影密度 · Set Shadow Density",
        EffectSetFireSimulationSmokeWeight => "设置烟雾重量 · Set Smoke Weight",
        EffectSetFireSimulationDamping => "设置速度阻尼 · Set Damping",
        EffectSetFireSimulationFuelEnabled => "设置燃料开关 · Set Fuel Enabled",
        EffectSetFireSimulationIgnitionHeat => "设置点火热量 · Set Ignition Heat",
        EffectSetFireSimulationBurnRate => "设置燃烧速率 · Set Burn Rate",
        EffectSetFireSimulationIlluminateScene => "设置照亮场景 · Set Illuminate Scene",
        EffectSetFireEmitterPosition => "设置发射器局部位置 · Set Position",
        EffectSetFireEmitterRotation => "设置发射器旋转角度 · Set Rotation",
        EffectSetFireEmitterRadius => "设置发射器半径 · Set Radius",
        EffectSetFireEmitterSize => "设置发射器尺寸 · Set Size",
        EffectSetFireEmitterPathProgress => "设置发射器路径进度 · Set Path Progress",
        EffectSetFireEmitterFlameRate => "设置火焰注入率 · Set Flame Rate",
        EffectGetFireSimulationState => "获取烟火模拟名称、开关、风场与覆写状态 · Get State",
        EffectGetFireSimulationFlame => {
            "获取火焰颜色、亮度、寿命、冷却、膨胀、产烟、消光、色温与辉光 · Get Flame"
        }
        EffectGetFireSimulationSmoke => "获取烟雾颜色、密度、消散、散射与阴影 · Get Smoke",
        EffectGetFireSimulationMotion => "获取烟火运动、浮力、重量、阻尼与涡度 · Get Motion",
        EffectGetFireSimulationFuel => "获取燃料开关、点火热量与燃烧速率 · Get Fuel",
        EffectGetFireSimulationLighting => "获取照亮场景与光照强度 · Get Lighting",
        EffectGetFireSimulationGrid => "获取烟火网格参数 · Get Grid",
        EffectGetFireSimulationRendering => "获取烟火渲染参数 · Get Rendering",
        EffectGetFireEmitterState => "获取发射器名称、开关、时窗、模式与覆写状态 · Get State",
        EffectGetFireEmitterShape => "获取发射器形状、位置、旋转、半径与尺寸 · Get Shape",
        EffectGetFireEmitterEmission => "获取火焰、温度、燃料、烟雾注入与喷射速度 · Get Emission",
        EffectGetFireEmitterBurst => "获取爆发半径、注入、速度与扰动 · Get Burst",
        UiSetText => "设置文本 · Set Text",
        UiGetText => "获取文本 · Get Text",
        UiSetValue => "设置数值 · Set Value",
        UiGetValue => "获取数值 · Get Value",
        UiSetVisible => "设置可见性 · Set Visible",
        UiSetEnabled => "设置可用性 · Set Enabled",
        UiFocus => "聚焦控件 · Focus",
        SceneGetTransform => "获取变换 · Get Transform",
        SceneSetTransform => "设置变换 · Set Transform",
        SceneSetActive => "设置激活状态 · Set Active",
        AnimatorPlay => "播放动画 · Play",
        AnimatorPause => "暂停动画 · Pause",
        AnimatorResume => "继续动画 · Resume",
        AnimatorStop => "停止动画 · Stop",
        AnimatorSeek => "跳转时间 · Seek",
        AnimatorSetSpeed => "设置倍速 · Set Speed",
        AnimatorSetLoop => "设置循环 · Set Loop",
        AnimatorGetPhase => "获取动画进度 · Get Phase",
        AudioPlay => "播放音频 · Play",
        AudioPlayOneShot => "单次播放音频 · Play OneShot",
        AudioPause => "暂停音频 · Pause",
        AudioResume => "继续音频 · Resume",
        AudioStop => "停止音频 · Stop",
        AudioSeek => "跳转进度 · Seek",
        AudioSetVolume => "设置音量 · Set Volume",
        AudioSetPitch => "设置音调 · Set Pitch",
        AudioFade => "淡入淡出 · Fade",
        AudioIsPlaying => "是否播放中 · Is Playing",
        AudioGetPosition => "获取播放位置 · Get Position",
        _ => op.identifier(),
    }
}

impl Candidate {
    fn pin(self) -> Option<&'static PinDefinition> {
        let Self::Pin(template, key) = self else {
            return None;
        };
        template.pins().iter().find(|p| p.id == key)
    }

    fn marker_type(self, search: &NodeSearch) -> Option<PinType> {
        match self {
            Self::Variable(index) => Some(search.variables.get(index)?.data_type),
            Self::Pin(..) => Some(self.pin()?.data_type),
            Self::HostCall(op) if op.is_effect_audio() => None,
            Self::HostCall(_) => Some(PinType::Object),
            Self::Template(template) => match search.wire {
                Some(wire) => (wire.promotion() == Some(template)).then_some(wire.ty),
                None => crate::blueprint_palette::template_result_type(template),
            },
            Self::InputEvent => None,
        }
    }

    fn matches(self, query: &str) -> bool {
        match self {
            Self::Template(template) => crate::blueprint_palette::matches(template, query),
            Self::Pin(template, _) => {
                let Some(pin) = self.pin() else { return false };
                let label = pin.label.to_lowercase();
                query.split_whitespace().all(|word| {
                    if matches!(word, "a" | "b") && matches!(label.as_str(), "a" | "b") {
                        return label == word;
                    }
                    crate::blueprint_palette::matches(template, word)
                        || label.contains(word)
                        || pin.id.as_ref() == word
                })
            }
            Self::HostCall(op) => {
                let label = host_operation_label(op).to_lowercase();
                let ident = op.identifier().to_lowercase();
                query.split_whitespace().all(|word| {
                    label.contains(word) || ident.contains(word)
                })
            }
            Self::Variable(_) => false,
            Self::InputEvent => {
                const ALIASES: &str = "输入事件 按键事件 按键 事件 输入 键盘 鼠标 按下 释放 松开 inputevent keyevent key event input keyboard mouse enter pressed released";
                query.split_whitespace().all(|word| ALIASES.contains(word))
            }
        }
    }

    fn caption(self, registry: &blueprint_editor::BlueprintNodeRegistry) -> String {
        match self {
            Self::Template(template) | Self::Pin(template, _) => {
                let label = &registry.definition(template).label;
                if label == template.title() {
                    label.clone()
                } else {
                    format!("{label} · {}", template.title())
                }
            }
            Self::HostCall(op) => host_operation_label(op).to_owned(),
            Self::Variable(_) => unreachable!("caption is scoped to the result list"),
            Self::InputEvent => "InputEvent · 输入事件".into(),
        }
    }

    pub(super) fn edit(self, position: Vec2) -> BlueprintEditKind {
        match self {
            Self::Template(template) => BlueprintEditKind::Create { template, position },
            Self::HostCall(operation) => BlueprintEditKind::CreateHostCall {
                operation,
                position,
            },
            Self::Pin(..) | Self::Variable(_) => {
                unreachable!("contextual result without lease")
            }
            Self::InputEvent => BlueprintEditKind::CreateInputEvent {
                input: BlueprintInput::Keyboard(BlueprintKey::Enter),
                position,
            },
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct SearchAdmission {
    template: bool,
    input_graph: bool,
    input_event: bool,
    connected: bool,
    host_connected: bool,
    effect_audio: bool,
    promote: bool,
}

impl State {
    /// 复用搜索的准入与命令。输入事件需要专用权限，不是普通 node_create。
    pub(super) fn quick_create_candidate(&self, template: NodeTemplate) -> Option<Candidate> {
        if template == NodeTemplate::InputEvent {
            self.node_search_admission()
                .input_event
                .then_some(Candidate::InputEvent)
        } else {
            self.operation_reason(NODE_CREATE)
                .is_none()
                .then_some(Candidate::Template(template))
        }
    }

    fn node_search_admission(&self) -> SearchAdmission {
        let input_graph = self.qualified_inspector_metadata().is_some_and(|metadata| {
            let GraphTarget::Definition { graph, .. } = metadata.context.graph;
            let definition = &metadata.definition;
            let on_event_canvas = definition.main_event_graph.map_or_else(
                || {
                    !definition
                        .interfaces
                        .iter()
                        .any(|interface| interface.graph == Some(graph))
                        && definition.graph(graph).is_some_and(|canvas| {
                            !canvas
                                .nodes
                                .iter()
                                .any(|node| node.template == NodeTemplate::FunctionEntry)
                        })
                },
                |main| graph == main,
            );
            on_event_canvas
                && self.availability.as_ref().is_none_or(|availability| {
                    availability.context == Some(metadata.context)
                        && availability.operations.contains_key(INPUT_EVENT_CREATE)
                })
        });
        SearchAdmission {
            template: self.operation_reason(NODE_CREATE).is_none(),
            connected: self.can_create_connected(),
            host_connected: self.can_connect_host(),
            effect_audio: self.operation_reason("behavior.host_node_create").is_none()
                && self
                    .qualified_inspector_metadata()
                    .and_then(|metadata| metadata.library_bindings.as_ref())
                    .is_some_and(|bindings| {
                        bindings.host_kind == blueprint_editor::LibraryHostKind::Effect
                    }),
            promote: self.operation_reason("behavior.variable_create").is_none(),
            input_graph,
            input_event: input_graph && self.operation_reason(INPUT_EVENT_CREATE).is_none(),
        }
    }

    pub(super) fn can_create_connected(&self) -> bool {
        self.availability
            .as_ref()
            .is_none_or(|a| a.connected_create)
            && self.operation_reason(NODE_CREATE).is_none()
            && self.operation_reason("blueprint.pin_connect").is_none()
    }

    pub(super) fn can_connect_host(&self) -> bool {
        self.operation_reason(blueprint_editor::behavior::graph_actions::OPERATION)
            .is_none()
            && self.operation_reason("behavior.host_node_create").is_none()
            && self.operation_reason("blueprint.pin_connect").is_none()
    }

    pub(super) fn wire_object_kind(
        &self,
        node: &BlueprintNode,
        index: usize,
    ) -> Option<blueprint::ObjectKind> {
        let pin = node.pin(index)?;
        if pin.direction != PinDirection::Output {
            return None;
        }
        if self.can_create_connected() {
            if pin.data_type != PinType::Object {
                return None;
            }
        } else if node.template != NodeTemplate::GetBinding || pin.data_type != PinType::Handle {
            return None;
        }
        match &node.property {
            blueprint_editor::NodeProperty::Binding(Some(id)) => {
                if pin.data_type == PinType::Handle
                    && let Some(bindings) = self
                        .qualified_inspector_metadata()
                        .and_then(|m| m.library_bindings.as_ref())
                {
                    if bindings.host_kind != blueprint_editor::LibraryHostKind::Effect {
                        return None;
                    }
                    return bindings.bindings.get(id).copied();
                }
                if self.widget_refs.binding_object_kinds_context != self.author.context {
                    return None;
                }
                self.widget_refs.binding_object_kinds.get(id).copied()
            }
            blueprint_editor::NodeProperty::HostCall(call) => {
                let operation = call.operation?;
                self.qualified_inspector_metadata()?
                    .host_specs
                    .iter()
                    .find(|s| s.operation == operation && s.version == call.version)?
                    .outputs
                    .iter()
                    .find(|p| p.name == pin.id.as_ref())?
                    .object_kind
            }
            _ => None,
        }
    }

    pub(super) fn can_open_node_search(&self) -> bool {
        let admission = self.node_search_admission();
        admission.template || admission.input_event || admission.effect_audio
    }
}

#[derive(Clone, Copy)]
struct WireSource {
    endpoint: PinEndpoint,
    direction: PinDirection,
    ty: PinType,
    object_kind: Option<blueprint::ObjectKind>,
}

impl WireSource {
    fn promotion(self) -> Option<NodeTemplate> {
        matches!(
            self.ty,
            PinType::Boolean
                | PinType::Integer
                | PinType::Number
                | PinType::String
                | PinType::Text
                | PinType::Name
                | PinType::Color
                | PinType::Vector
                | PinType::Object
        )
        .then_some(if self.direction == PinDirection::Input {
            NodeTemplate::GetVariable
        } else {
            NodeTemplate::SetVariable
        })
    }

    fn accepts(self, pin: &PinDefinition, state: &State) -> bool {
        let definition = state
            .qualified_inspector_metadata()
            .map(|m| m.definition.as_ref());
        let (target, source) = match (self.direction, pin.direction) {
            (PinDirection::Output, PinDirection::Input) => (pin.data_type, self.ty),
            (PinDirection::Input, PinDirection::Output) => (self.ty, pin.data_type),
            _ => return false,
        };
        wire_feedback::pin_types_compatible(definition, target, source)
    }

    fn results(self, template: NodeTemplate, state: &State, promote: bool) -> Vec<Candidate> {
        if promote && self.promotion() == Some(template) {
            return vec![Candidate::Template(template)];
        }
        // The catalog describes all possible Format Text arguments. Only the
        // pins present on a newly created node may be offered for connection.
        let sample = (template == NodeTemplate::FormatText)
            .then(|| BlueprintNode::new(self.endpoint.0, template, Vec2::ZERO));
        template
            .pins()
            .iter()
            .filter(|pin| self.accepts(pin, state))
            .filter(|pin| {
                sample.as_ref().is_none_or(|node| {
                    (0..node.pin_count()).any(|i| node.pin(i).is_some_and(|p| p.id == pin.id))
                })
            })
            .map(|pin| Candidate::Pin(template, pin.id.as_ref()))
            .collect()
    }

    fn offset(self, candidate: Candidate, state: &State) -> Option<Vec2> {
        if let Candidate::HostCall(op) = candidate {
            let y = match op.kind() {
                blueprint::HostOperationKind::Query => 40.,
                blueprint::HostOperationKind::Command | blueprint::HostOperationKind::Task => 62.,
            };
            return Some(Vec2::new(0., y));
        }
        let Candidate::Pin(template, _) = candidate else {
            return self
                .promotion()
                .filter(|t| candidate == Candidate::Template(*t))
                .map(BlueprintPaint::variable_data_offset);
        };
        let target = candidate.pin().filter(|p| self.accepts(p, state))?;
        // A transient geometry sample only. No ID is allocated or sent to Project.
        // Dynamic templates can shorten the pin list, so resolve by pin key.
        let sample = BlueprintNode::new(self.endpoint.0, template, Vec2::ZERO);
        let slot =
            (0..sample.pin_count()).find(|&i| sample.pin(i).is_some_and(|p| p.id == target.id))?;
        BlueprintPaint::pin_offset(&sample, slot)
    }
}

pub(super) struct NodeSearch {
    wire: Option<WireSource>,
    id: WidgetId,
    bounds: Rect,
    search: TextInput,
    buttons: Vec<Button>,
    candidates: Vec<Candidate>,
    variables: Vec<variable_access::VariableChoice>,
    admission: SearchAdmission,
    highlight: usize,
    start: usize,
    query: String,
    armed: Option<usize>,
    row_capture: bool,
    pub geometry: Option<CanvasGeometry>,
    point: Vec2,
    state: Rc<RefCell<State>>,
    dirty: bool,
    theme: eui::Theme,
}
impl CanvasGeometry {
    /// 节点库的空结果入口。仅在仍有效的原画布上打开搜索，不产生创建意图。
    pub(crate) fn search_from_palette(self, scene: &mut eui::UiScene, query: &str) {
        let input = scene.with_widget_mut(self.widget, |widget| {
            let view = widget.as_any_mut().downcast_mut::<View>()?;
            view.cancel_stale();
            if view.capture_gesture_geometry(self.context) != Some(self)
                || !view.state.borrow().can_open_node_search()
                || view.state.borrow().org.organization_layout.is_some()
                || view.interaction.gesture.is_some()
                || view.node_search.visible()
            {
                return None;
            }
            view.close_event_once_menu();
            view.org.organization_menu.set_visible(false);
            view.cancel_field();
            view.node_search
                .open(self, (self.bounds.min + self.bounds.max) * 0.5);
            view.node_search.search.set_text(query);
            view.node_search.sync_query();
            Some(view.node_search.input_id())
        });
        if let Some(input) = input.flatten() {
            scene.request_focus(input);
        }
    }
}

impl NodeSearch {
    pub fn new(state: Rc<RefCell<State>>) -> Self {
        let mut search = TextInput::new();
        search.set_allow_clear(true);
        search.set_placeholder("搜索添加节点…");
        Self {
            wire: None,
            id: WidgetId::new_v4(),
            bounds: Rect::from_min_max(Vec2::ZERO, Vec2::ZERO),
            search,
            buttons: Vec::new(),
            candidates: Vec::new(),
            variables: Vec::new(),
            admission: SearchAdmission::default(),
            highlight: 0,
            start: 0,
            query: String::new(),
            armed: None,
            row_capture: false,
            geometry: None,
            point: Vec2::ZERO,
            state,
            dirty: true,
            theme: eui::Theme::default(),
        }
    }
    pub fn open(&mut self, geometry: CanvasGeometry, screen: Vec2) {
        self.wire = None;
        self.search.set_placeholder("搜索添加节点…");
        self.geometry = Some(geometry);
        self.point = (screen - geometry.origin) / geometry.scale;
        self.search.set_text("");
        self.query.clear();
        self.highlight = 0;
        self.start = 0;
        self.armed = None;
        self.admission = self.state.borrow().node_search_admission();
        {
            let mut state = self.state.borrow_mut();
            state.node_search_open = true;
            state.epoch = state.epoch.wrapping_add(1);
        }
        self.rebuild();
        let width = 304f32.min(geometry.bounds.width()).max(1.);
        let height = 316f32.min(geometry.bounds.height()).max(1.);
        let min = Vec2::new(
            screen.x.clamp(
                geometry.bounds.min.x,
                (geometry.bounds.max.x - width).max(geometry.bounds.min.x),
            ),
            screen.y.clamp(
                geometry.bounds.min.y,
                (geometry.bounds.max.y - height).max(geometry.bounds.min.y),
            ),
        );
        self.layout(min, Vec2::new(width, height));
    }
    pub(super) fn restrict_to_pin(&mut self, node: &BlueprintNode, index: usize) {
        let (Some(id), Some(pin)) = (node.pin_id(index), node.pin(index)) else {
            self.close();
            return;
        };
        let object_kind = self.state.borrow().wire_object_kind(node, index);
        self.wire = Some(WireSource {
            endpoint: (node.id, id),
            direction: pin.direction,
            ty: pin.data_type,
            object_kind,
        });
        let placeholder = if let Some(kind) = object_kind {
            format!("{} · 搜索可用方法与属性…", object_kind_label(kind))
        } else {
            format!("{} · 搜索可连接节点…", pin.data_type.label())
        };
        self.search.set_placeholder(placeholder);
        self.rebuild();
    }
    pub fn close(&mut self) {
        self.wire = None;
        self.variables.clear();
        self.geometry = None;
        self.armed = None;
        self.row_capture = false;
        {
            let mut state = self.state.borrow_mut();
            state.node_search_open = false;
            state.epoch = state.epoch.wrapping_add(1);
        }
        self.dirty = true;
    }
    pub fn input_id(&self) -> WidgetId {
        self.search.id()
    }
    pub fn visible(&self) -> bool {
        self.geometry.is_some()
    }
    pub fn retains_admission(&self) -> bool {
        self.admission == self.state.borrow().node_search_admission()
    }
    fn rebuild(&mut self) {
        self.armed = None;
        let mut templates = NodeTemplate::ALL
            .into_iter()
            .filter(|t| {
                !matches!(
                    t,
                    NodeTemplate::FunctionEntry
                        | NodeTemplate::Return
                        | NodeTemplate::LibraryCall
                        | NodeTemplate::InputEvent
                )
            })
            .map(Candidate::Template);
        self.candidates = templates
            .next()
            .into_iter()
            .chain(self.admission.input_graph.then_some(Candidate::InputEvent))
            .chain(templates)
            .chain(
                blueprint::HostOperation::ALL
                    .into_iter()
                    .filter(|op| self.admission.effect_audio && op.is_effect_audio())
                    .map(Candidate::HostCall),
            )
            .flat_map(|candidate| match (self.wire, candidate) {
                (Some(wire), Candidate::Template(t)) if self.admission.connected => {
                    wire.results(t, &self.state.borrow(), self.admission.promote)
                }
                (Some(_), _) => vec![],
                (None, candidate) => vec![candidate],
            })
            .filter(|candidate| {
                candidate.matches(&self.query)
                    || (self.wire.is_some()
                        && matches!(
                            candidate,
                            Candidate::Template(
                                NodeTemplate::GetVariable | NodeTemplate::SetVariable
                            )
                        )
                        && "提升为实例变量 promote variable".contains(&self.query))
            })
            .collect();
        if let Some(wire) = self.wire {
            if let Some(kind) = wire.object_kind
                && (self.admission.connected || self.admission.host_connected)
            {
                let state = self.state.borrow();
                let specs: Vec<blueprint::HostOperationSpec> = state
                    .qualified_inspector_metadata()
                    .filter(|m| !m.host_specs.is_empty())
                    .map(|m| m.host_specs.clone())
                    .unwrap_or_else(blueprint::builtin_operation_specs);
                let host_candidates: Vec<Candidate> = specs
                    .iter()
                    .filter(|spec| {
                        spec.inputs.first().is_some_and(|p| {
                            (self.admission.connected || p.name == "target")
                                && p.object_kind == Some(kind)
                        })
                    })
                    .map(|spec| Candidate::HostCall(spec.operation))
                    .filter(|candidate| candidate.matches(&self.query))
                    .collect();
                drop(state);
                self.candidates.splice(0..0, host_candidates);
            }
            self.candidates.sort_by_key(|candidate| match candidate {
                Candidate::HostCall(_) => 0u8,
                Candidate::Template(NodeTemplate::GetVariable | NodeTemplate::SetVariable) => 1u8,
                _ => 2u8,
            });
        }
        self.variables =
            if self.admission.connected && (self.wire.is_some() || !self.query.is_empty()) {
                self.state.borrow().variable_choices(
                    &self.query,
                    self.wire.map(|w| (w.direction, w.ty)),
                    None,
                )
            } else {
                Vec::new()
            };
        if !self.variables.is_empty() {
            let start = if self.query.is_empty() {
                self.candidates.len().min(4)
            } else {
                0
            };
            self.candidates.splice(
                start..start,
                (0..self.variables.len()).map(Candidate::Variable),
            );
        }
        let registry = crate::blueprint_palette::search_registry();
        let function_graph = self
            .state
            .borrow()
            .author
            .document
            .as_ref()
            .is_some_and(|d| {
                d.nodes
                    .iter()
                    .any(|n| n.template == NodeTemplate::FunctionEntry)
            });
        self.buttons = self
            .candidates
            .iter()
            .map(|candidate| {
                let allowed = match candidate {
                    Candidate::Template(template) | Candidate::Pin(template, _) => {
                        self.admission.template
                            && !(function_graph
                                && matches!(
                                    template,
                                    NodeTemplate::BeginPlay | NodeTemplate::EventParameter
                                ))
                    }
                    Candidate::HostCall(op) if op.is_effect_audio() => {
                        self.admission.effect_audio && !function_graph
                    }
                    Candidate::HostCall(_) => {
                        self.admission.connected || self.admission.host_connected
                    }
                    Candidate::Variable(_) => self.admission.template,
                    Candidate::InputEvent => self.admission.input_event,
                };
                let mut caption = match (self.wire, candidate) {
                    (_, Candidate::Variable(index)) => self.variables[*index].caption.clone(),
                    (Some(wire), Candidate::Template(NodeTemplate::GetVariable)) => {
                        format!("提升为实例变量 · Get · {}", wire.ty.label())
                    }
                    (Some(wire), Candidate::Template(NodeTemplate::SetVariable)) => {
                        format!("提升为实例变量 · Set · {}（需连接执行线）", wire.ty.label())
                    }
                    (Some(_), Candidate::Pin(..)) => {
                        let mut title = candidate.caption(registry);
                        if let Some(pin) = candidate.pin() {
                            if !pin.label.is_empty() {
                                title.push_str(" · ");
                                title.push_str(&pin.label);
                            }
                            title.push_str(" · ");
                            title.push_str(pin.data_type.label());
                        }
                        title
                    }
                    _ => candidate.caption(registry),
                };
                if !allowed {
                    caption.push_str(" · 当前图不可用");
                }
                let mut b = Button::new(caption);
                b.set_icon_ref(match candidate {
                    Candidate::Variable(_) | Candidate::HostCall(_) => None,
                    Candidate::InputEvent => Some(cell_icons::builtin::editor::INPUT_KEYBOARD),
                    Candidate::Template(template) | Candidate::Pin(template, _) => {
                        crate::blueprint_paint::flow_control_icon(*template)
                    }
                });
                b.set_enabled(allowed);
                b.set_theme_style(|_, style| style.font_size = 13.);
                b.apply_theme(&self.theme);
                b
            })
            .collect();
        self.highlight = self.highlight.min(self.buttons.len().saturating_sub(1));
        if !self
            .buttons
            .get(self.highlight)
            .is_some_and(|b| b.is_enabled())
        {
            self.highlight = self
                .buttons
                .iter()
                .position(|b| b.is_enabled())
                .unwrap_or(0);
        }
        self.start = self.start.min(self.highlight);
        self.dirty = true;
        self.arrange();
    }
    fn scope(&self) -> String {
        let scope = if let Some(wire) = self.wire {
            format!("{} · 仅可连接的节点", wire.ty.label())
        } else if self.admission.connected {
            "节点及当前图变量".into()
        } else {
            "节点类型".into()
        };
        if self.buttons.is_empty() {
            format!("{scope} · 无匹配结果")
        } else {
            scope
        }
    }
    fn rows(&self) -> usize {
        ((self.bounds.height() - 96.) / 30.).floor().max(1.) as usize
    }
    fn arrange(&mut self) {
        // Widget::layout treats the supplied size as a cap. Give the input
        // and each result the same full-width hit area, including short labels.
        let origin = self.bounds.min;
        let width = (self.bounds.width() - 20.).max(0.);
        let slot = |top, height| {
            let min = origin + Vec2::new(10., top);
            Rect::from_min_max(min, min + Vec2::new(width, height))
        };
        self.search.arrange_in_slot(slot(10., 32.));
        let count = self.rows();
        for (index, b) in self.buttons.iter_mut().enumerate() {
            b.set_kind(if index == self.highlight {
                ButtonKind::Primary
            } else {
                ButtonKind::Text
            });
            if index >= self.start && index < self.start + count {
                b.arrange_in_slot(slot(68. + (index - self.start) as f32 * 30., 28.));
            }
        }
    }
    /// 标准文本控件可能消费Paste/AX编辑而不Bubble；统一从真实当前文字同步，重复通知不重建。
    fn sync_query(&mut self) -> bool {
        let query = self.search.text().to_lowercase();
        if query == self.query {
            return false;
        }
        self.query = query;
        self.highlight = 0;
        self.start = 0;
        self.rebuild();
        true
    }
    pub fn handle_action(&mut self, action: &UiAction) -> bool {
        if !self.visible() {
            return false;
        }
        if action.source == self.search.id() && action.kind == UiActionKind::ValueChanged {
            self.sync_query();
            return true;
        }
        if action.kind != UiActionKind::Activated {
            return false;
        }
        // 先同步再按稳定Button ID解析；旧列表的激活动作不得套用新列表index。
        self.sync_query();
        let Some(index) = self.buttons.iter().position(|b| b.id() == action.source) else {
            return false;
        };
        self.highlight = index;
        self.choose();
        true
    }
    fn choose(&mut self) {
        if self.sync_query() {
            return;
        }
        let Some(geometry) = self.geometry else {
            return;
        };
        if !self
            .buttons
            .get(self.highlight)
            .is_some_and(|b| b.is_enabled())
        {
            return;
        }
        let Some(candidate) = self.candidates.get(self.highlight).copied() else {
            return;
        };
        let mut s = self.state.borrow_mut();
        if s.viewport.geometry != Some(geometry) || self.admission != s.node_search_admission() {
            drop(s);
            self.close();
            return;
        }
        let choice = if let Candidate::Variable(index) = candidate {
            let Some(choice) = self.variables.get(index) else {
                return;
            };
            let live =
                s.variable_choices(&self.query, self.wire.map(|w| (w.direction, w.ty)), None);
            if !live.contains(choice) {
                drop(s);
                self.close();
                return;
            }
            Some(choice)
        } else {
            None
        };
        let kind = if let Some(wire) = self.wire {
            let (template, binding) = match candidate {
                Candidate::Pin(t, key) => (t, ConnectedBinding::Pin(key.to_owned())),
                Candidate::HostCall(op) => (
                    host_operation_template(op),
                    if self.admission.connected {
                        ConnectedBinding::HostOperation(op)
                    } else {
                        ConnectedBinding::HostTarget(op)
                    },
                ),
                Candidate::Variable(_) => {
                    let choice = choice.expect("validated variable result");
                    (
                        choice.template,
                        ConnectedBinding::Variable(choice.reference.clone()),
                    )
                }
                Candidate::Template(t) if self.admission.promote && wire.promotion() == Some(t) => {
                    (t, ConnectedBinding::FirstCompatible)
                }
                _ => return,
            };
            let (node, pin) = wire.endpoint;
            let allowed = self.admission.connected
                || (matches!(candidate, Candidate::HostCall(_)) && self.admission.host_connected);
            if !allowed
                || !s
                    .author
                    .document
                    .as_ref()
                    .and_then(|d| d.node(node))
                    .and_then(|n| n.pin_index(pin).and_then(|i| n.pin(i)))
                    .is_some_and(|p| (p.direction, p.data_type) == (wire.direction, wire.ty))
            {
                drop(s);
                self.close();
                return;
            }
            let Some(offset) = choice
                .map(|v| BlueprintPaint::variable_data_offset(v.template))
                .or_else(|| wire.offset(candidate, &s))
            else {
                drop(s);
                self.close();
                return;
            };
            BlueprintEditKind::CreateConnected {
                template,
                node,
                pin,
                position: self.point - offset,
                binding,
            }
        } else if let Some(choice) = choice {
            BlueprintEditKind::CreateVariableAccess {
                template: choice.template,
                variable: choice.reference.clone(),
                position: self.point,
            }
        } else {
            candidate.edit(self.point)
        };
        if let Some(reason) = s.operation_reason(operation_for_edit(&kind)) {
            s.ui_feedback.push(reason.clone());
            s.operation_feedback = Some((Some(geometry.context), reason));
        } else if s.author.context == Some(geometry.context) && !s.read_only && !s.busy {
            s.edits.push(BlueprintEditAction {
                context: geometry.context,
                kind,
            });
        }
        drop(s);
        self.close();
    }
}
impl Widget for NodeSearch {
    fn invalidation(&self) -> eui::WidgetInvalidation {
        if self.dirty || self.search.is_dirty() || self.buttons.iter().any(|b| b.is_dirty()) {
            eui::WidgetInvalidation::Layout
        } else {
            eui::WidgetInvalidation::Clean
        }
    }
    fn id(&self) -> WidgetId {
        self.id
    }
    fn bounds(&self) -> Rect {
        self.bounds
    }
    fn preferred_size(&self) -> Vec2 {
        self.bounds.size()
    }
    fn layout(&mut self, p: Vec2, size: Vec2) {
        self.bounds = Rect::from_min_max(p, p + size);
        self.arrange();
        self.dirty = true;
    }
    fn apply_theme(&mut self, theme: &eui::Theme) {
        self.theme = theme.clone();
        self.search.apply_theme(theme);
        for button in &mut self.buttons {
            button.apply_theme(theme);
        }
        self.dirty = true;
    }
    fn render(&self, r: &mut Renderer) {
        self.render_overlay(r);
    }
    fn visit_children(&self, v: &mut dyn FnMut(&dyn Widget)) {
        if self.visible() {
            v(&self.search);
            for b in self.buttons.iter().skip(self.start).take(self.rows()) {
                v(b);
            }
        }
    }
    fn visit_children_mut(&mut self, v: &mut dyn FnMut(&mut dyn Widget)) {
        if self.visible() {
            v(&mut self.search);
            let n = self.rows();
            for b in self.buttons.iter_mut().skip(self.start).take(n) {
                v(b);
            }
        }
    }
    fn handle_event(&mut self, ctx: &mut EventContext<'_>, event: &UiEvent) {
        if !self.visible() || ctx.current_target() != self.id {
            return;
        }
        if matches!(&event.kind, UiEventKind::Frame { .. }) {
            if self.sync_query() {
                ctx.request_layout();
            }
            return;
        }
        if !ctx.is_window_focused() {
            self.close();
            ctx.request_layout();
            return;
        }
        if matches!(ctx.phase(), UiEventPhase::Capture | UiEventPhase::Target) {
            self.sync_query();
            if let Some(wheel) = editor_input::wheel(event) {
                let step = (wheel.delta.y.abs() / 30.).ceil().max(1.) as usize;
                self.start = if wheel.delta.y > 0. {
                    self.start.saturating_sub(step)
                } else {
                    (self.start + step).min(self.buttons.len().saturating_sub(self.rows()))
                };
                self.armed = None;
                if self.highlight < self.start || self.highlight >= self.start + self.rows() {
                    self.highlight = self.start;
                }
                self.arrange();
                self.dirty = true;
                ctx.stop_propagation();
                ctx.request_layout();
                return;
            }
        }
        if matches!(ctx.phase(), UiEventPhase::Capture | UiEventPhase::Target) {
            if let Some(key) = editor_input::key(event) {
                let focused_row = self
                    .buttons
                    .iter()
                    .position(|button| button.id() == ctx.target());
                if let Some(index) = focused_row {
                    self.highlight = index;
                }
                match key {
                    editor_input::KeyIntent::Cancel => {
                        self.close();
                        ctx.stop_propagation();
                        ctx.request_layout();
                        return;
                    }
                    editor_input::KeyIntent::NavigateUp | editor_input::KeyIntent::NavigateDown
                        if !self.search.has_pending_composition() =>
                    {
                        if !self.buttons.is_empty() {
                            self.highlight = if key == editor_input::KeyIntent::NavigateUp {
                                (0..self.highlight)
                                    .rev()
                                    .find(|i| self.buttons[*i].is_enabled())
                                    .unwrap_or(self.highlight)
                            } else {
                                (self.highlight + 1..self.buttons.len())
                                    .find(|i| self.buttons[*i].is_enabled())
                                    .unwrap_or(self.highlight)
                            };
                            if self.highlight < self.start {
                                self.start = self.highlight;
                            } else if self.highlight >= self.start + self.rows() {
                                self.start = self.highlight + 1 - self.rows();
                            }
                            self.arrange();
                            if focused_row.is_some() {
                                ctx.request_focus_for(self.buttons[self.highlight].id());
                            }
                        }
                        ctx.stop_propagation();
                        ctx.request_layout();
                        return;
                    }
                    editor_input::KeyIntent::Activate if focused_row.is_some() => {
                        self.choose();
                        ctx.stop_propagation();
                        ctx.request_layout();
                        return;
                    }
                    editor_input::KeyIntent::Confirm if !self.search.has_pending_composition() => {
                        self.choose();
                        ctx.stop_propagation();
                        ctx.request_layout();
                        return;
                    }
                    _ => {}
                }
            }
            if let Some(p) = editor_input::pointer(event) {
                if p.button == eui::PointerButton::Primary {
                    let row = (self.start..(self.start + self.rows()).min(self.buttons.len()))
                        .find(|i| {
                            self.buttons[*i].is_enabled()
                                && contains(self.buttons[*i].bounds(), p.position)
                        });
                    if p.phase == editor_input::PointerPhase::Begin && row.is_some() {
                        self.armed = row;
                        self.row_capture = true;
                        self.highlight = row.unwrap();
                        self.arrange();
                        ctx.capture_pointer();
                        ctx.stop_propagation();
                        ctx.request_paint();
                    } else if p.phase == editor_input::PointerPhase::End && self.row_capture {
                        self.row_capture = false;
                        let accepted = self.armed.take().is_some_and(|i| Some(i) == row);
                        if accepted {
                            self.choose();
                        }
                        ctx.release_pointer();
                        ctx.stop_propagation();
                        ctx.request_layout();
                    } else if p.phase == editor_input::PointerPhase::Cancel && self.row_capture {
                        self.row_capture = false;
                        self.armed = None;
                        ctx.release_pointer();
                    }
                }
            }
        }
        if ctx.phase() == UiEventPhase::Bubble && self.sync_query() {
            ctx.request_layout();
        }
    }
    fn mark_clean(&mut self) {
        self.dirty = false;
        self.search.mark_clean();
        for b in &mut self.buttons {
            b.mark_clean();
        }
    }
    fn as_any(&self) -> &dyn std::any::Any {
        self
    }
    fn as_any_mut(&mut self) -> &mut dyn std::any::Any {
        self
    }
    fn as_overlay(&self) -> Option<&dyn eui::OverlayWidget> {
        Some(self)
    }
    fn as_overlay_mut(&mut self) -> Option<&mut dyn eui::OverlayWidget> {
        Some(self)
    }
    fn as_clipboard(&self) -> Option<&dyn eui::ClipboardWidget> {
        Some(self)
    }
    fn as_clipboard_mut(&mut self) -> Option<&mut dyn eui::ClipboardWidget> {
        Some(self)
    }
    fn as_bounded_semantics(&self) -> Option<&dyn eui::BoundedSemanticsWidget> {
        Some(self)
    }
    fn as_bounded_semantics_mut(&mut self) -> Option<&mut dyn eui::BoundedSemanticsWidget> {
        Some(self)
    }
}

impl eui::OverlayWidget for NodeSearch {
    fn overlay_descriptor(&self) -> Option<eui::OverlayDescriptor> {
        self.visible().then(|| {
            let mut descriptor =
                eui::OverlayDescriptor::popup(eui::OverlayKind::CustomPopup, self.bounds);
            descriptor.focus_scope = true;
            descriptor.portal = true;
            descriptor.creates_stacking_context = true;
            descriptor
        })
    }
    fn dismiss_overlay(&mut self, _: eui::OverlayDismissReason) -> Option<eui::WidgetUpdate> {
        self.close();
        Some(eui::WidgetUpdate {
            layout_requested: true,
            ..Default::default()
        })
    }
    fn render_overlay(&self, r: &mut Renderer) {
        r.draw_rounded_rect(
            self.bounds,
            math::CornerRadii::same(7.),
            Some(self.theme.palette.elevated),
            Some(StrokeStyle::new(self.theme.palette.border, 1.)),
        );
        r.render_widget(&self.search);
        r.draw_text(
            self.bounds.min + Vec2::new(12., 47.),
            &self.scope(),
            self.theme.palette.muted,
            11.,
            Some((self.bounds.width() - 24.).max(0.)),
        );
        let palette = crate::blueprint_theme::BlueprintTypePalette::from_theme(&self.theme);
        for (candidate, button) in self
            .candidates
            .iter()
            .zip(&self.buttons)
            .skip(self.start)
            .take(self.rows())
        {
            r.render_widget(button);
            // The existing gutter keeps the marker off the selected button background.
            if let Some(ty) = candidate.marker_type(self) {
                let origin = button.bounds().min + Vec2::new(-7., 9.);
                r.draw_rounded_rect(
                    Rect::from_min_max(origin, origin + Vec2::new(4., 10.)),
                    math::CornerRadii::same(2.),
                    Some(palette.color(ty)),
                    None,
                );
            }
        }
        let text = if self.buttons.is_empty() {
            "Esc 取消"
        } else if self.wire.is_some() {
            "↑↓ 选择　Enter 创建并接线　Esc 取消"
        } else {
            "↑↓ 选择　Enter 添加　Esc 取消"
        };
        r.draw_text(
            Vec2::new(self.bounds.min.x + 12., self.bounds.max.y - 23.),
            text,
            self.theme.palette.muted,
            11.,
            Some((self.bounds.width() - 24.).max(0.)),
        );
    }
}

impl eui::ClipboardWidget for NodeSearch {
    fn descendant_clipboard_edited(&mut self, source: WidgetId) -> eui::WidgetUpdate {
        eui::WidgetUpdate {
            layout_requested: self.visible() && source == self.search.id() && self.sync_query(),
            ..Default::default()
        }
    }
}

impl eui::BoundedSemanticsWidget for NodeSearch {
    fn semantics(&self) -> eui::WidgetSemantics {
        eui::WidgetSemantics {
            role: eui::SemanticsRole::Dialog,
            label: Some(format!("添加节点 · {}", self.scope())),
            ..Default::default()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    const SIZE: Vec2 = Vec2::new(900., 650.);
    trait RectCenter {
        fn center(self) -> Vec2;
    }
    impl RectCenter for Rect {
        fn center(self) -> Vec2 {
            (self.min + self.max) * 0.5
        }
    }
    fn fixture() -> (BlueprintViews, eui::UiScene) {
        fixture_with(NodeTemplate::Float)
    }
    fn fixture_with(template: NodeTemplate) -> (BlueprintViews, eui::UiScene) {
        use cell_id::IdGeneratorExt;
        let mut graph = BlueprintEditor::new();
        graph.add_node(template, Vec2::new(40., 40.));
        let graph = Arc::new(graph);
        let views = BlueprintViews::new();
        let context = BlueprintEditContext {
            project: cell_id::SystemIdGenerator.generate(),
            asset: cell_id::SystemIdGenerator.generate(),
            graph: crate::test_support::current_graph(&graph),
            project_revision: cell_project::ProjectRevision::new(0),
            document_revision: 0,
        };
        views.sync(Some(graph), None, "search-test".into());
        views.set_edit_context(Some(context), false, false);
        let mut scene = eui::UiScene::new(View::new(Kind::Canvas, views.state.clone()));
        scene.update(SIZE, Default::default());
        scene
            .root()
            .as_any()
            .downcast_ref::<View>()
            .unwrap()
            .publish_geometry();
        (views, scene)
    }
    fn pointer(
        scene: &mut eui::UiScene,
        p: Vec2,
        kind: eui::PointerEventKind,
        button: eui::PointerButton,
    ) {
        scene.update_with_event(
            SIZE,
            eui::UiInput {
                pointer: Some(eui::PointerState {
                    position: p,
                    pressed: button == eui::PointerButton::Primary
                        && kind == eui::PointerEventKind::Down,
                    released: button == eui::PointerButton::Primary
                        && kind == eui::PointerEventKind::Up,
                }),
                pointer_pressed: button == eui::PointerButton::Primary
                    && kind == eui::PointerEventKind::Down,
                secondary_pointer_pressed: button == eui::PointerButton::Secondary
                    && kind == eui::PointerEventKind::Down,
                secondary_pointer_released: button == eui::PointerButton::Secondary
                    && kind == eui::PointerEventKind::Up,
                ..Default::default()
            },
            UiEventKind::Pointer(eui::PointerEvent {
                kind,
                button,
                position: p,
                pressed: kind == eui::PointerEventKind::Down,
                modifiers: Default::default(),
            }),
        );
    }
    fn open(scene: &mut eui::UiScene, p: Vec2) {
        pointer(
            scene,
            p,
            eui::PointerEventKind::Down,
            eui::PointerButton::Secondary,
        );
        pointer(
            scene,
            p,
            eui::PointerEventKind::Up,
            eui::PointerButton::Secondary,
        );
    }
    fn key(scene: &mut eui::UiScene, key: eui::UiKey) {
        scene.update_with_event(
            SIZE,
            Default::default(),
            UiEventKind::Key(eui::UiKeyEvent {
                key,
                repeat_count: 1,
                modifiers: Default::default(),
            }),
        );
    }
    fn query(scene: &mut eui::UiScene, text: &str) {
        scene.update_with_event(
            SIZE,
            Default::default(),
            UiEventKind::Text(eui::UiTextEvent { text: text.into() }),
        );
    }
    #[test]
    fn node_search_real_focus_filter_and_enter_queues_once_at_frozen_graph_position() {
        let (views, mut scene) = fixture();
        let point = Vec2::new(760., 520.);
        let geometry = views.canvas_geometry().unwrap();
        open(&mut scene, point);
        assert!(views.node_search_open());
        let input = scene
            .root()
            .as_any()
            .downcast_ref::<View>()
            .unwrap()
            .node_search
            .input_id();
        assert_eq!(scene.focused_widget(), Some(input));
        query(&mut scene, "浮点");
        let popup = &scene
            .root()
            .as_any()
            .downcast_ref::<View>()
            .unwrap()
            .node_search;
        assert!(
            popup
                .candidates
                .contains(&Candidate::Template(NodeTemplate::Float))
        );
        assert_eq!(popup.search.text(), "浮点");
        key(&mut scene, eui::UiKey::Enter);
        assert!(!views.node_search_open());
        let edits = views.take_edit_actions();
        assert_eq!(edits.len(), 1);
        assert!(
            matches!(edits[0].kind,BlueprintEditKind::Create{template:blueprint_editor::NodeTemplate::Float,position} if (position-(point-geometry.origin)/geometry.scale).length()<0.01)
        );
        key(&mut scene, eui::UiKey::Enter);
        assert!(views.take_edit_actions().is_empty());
    }
    #[test]
    fn print_queries_create_once_on_blank_canvas_or_only_connect_the_execution_input() {
        for text in ["打印", "打印字符串", "输出文本", "Print String"] {
            for from_wire in [false, true] {
                let (views, mut scene) = fixture_with(NodeTemplate::BeginPlay);
                let graph = views.state.borrow().author.document.clone().unwrap();
                let source = &graph.nodes[0];
                let end = Vec2::new(740., 520.);
                let template = NodeTemplate::PrintString;
                let expected = if from_wire {
                    let geometry = views.canvas_geometry().unwrap();
                    let start = scene
                        .root()
                        .as_any()
                        .downcast_ref::<View>()
                        .unwrap()
                        .pin_position(source, 0, geometry.origin, geometry.scale);
                    for (position, kind) in [
                        (start, eui::PointerEventKind::Down),
                        (end, eui::PointerEventKind::Move),
                        (end, eui::PointerEventKind::Up),
                    ] {
                        pointer(&mut scene, position, kind, eui::PointerButton::Primary);
                    }
                    Candidate::Pin(template, "exec")
                } else {
                    open(&mut scene, end);
                    Candidate::Template(template)
                };
                query(&mut scene, text);
                let popup = &scene
                    .root()
                    .as_any()
                    .downcast_ref::<View>()
                    .unwrap()
                    .node_search;
                assert_eq!(popup.candidates, [expected], "{text}");
                assert!(views.take_edit_actions().is_empty());
                key(&mut scene, eui::UiKey::Enter);
                let actions = views.take_edit_actions();
                assert_eq!(actions.len(), 1);
                match &actions[0].kind {
                    BlueprintEditKind::CreateConnected {
                        template: t,
                        node,
                        pin,
                        binding,
                        ..
                    } if from_wire => {
                        assert_eq!(
                            (*t, *node, Some(*pin)),
                            (template, source.id, source.pin_id(0))
                        );
                        assert_eq!(binding, &ConnectedBinding::Pin("exec".into()));
                    }
                    BlueprintEditKind::Create { template: t, .. } if !from_wire => {
                        assert_eq!(*t, template)
                    }
                    other => panic!("unexpected edit for {text}: {other:?}"),
                }
            }
        }
    }

    #[test]
    fn palette_jump_keeps_text_focus_and_scope_and_rejects_stale_geometry() {
        let (views, mut scene) = fixture();
        let geometry = views.canvas_geometry().unwrap();
        let mut stale = geometry;
        stale.lease = stale.lease.wrapping_add(1);
        stale.search_from_palette(&mut scene, "Count");
        assert!(!views.node_search_open());
        geometry.search_from_palette(&mut scene, "Count");
        scene.update(SIZE, Default::default());
        let popup = &scene
            .root()
            .as_any()
            .downcast_ref::<View>()
            .unwrap()
            .node_search;
        assert_eq!(scene.focused_widget(), Some(popup.input_id()));
        assert_eq!(popup.search.text(), "Count");
        assert!(popup.search.allow_clear());
        assert_eq!(popup.scope(), "节点及当前图变量 · 无匹配结果");
        key(&mut scene, eui::UiKey::Enter);
        assert!(views.node_search_open());
        key(&mut scene, eui::UiKey::Escape);
        assert!(!views.node_search_open());
        assert!(views.take_edit_actions().is_empty());
    }

    #[test]
    fn connected_search_uses_full_rows_before_and_after_filtering() {
        let (views, _scene) = fixture_with(NodeTemplate::BeginPlay);
        let graph = views.state.borrow().author.document.clone().unwrap();
        let mut popup = NodeSearch::new(views.state.clone());
        for width in [900., 260.] {
            let mut geometry = views.canvas_geometry().unwrap();
            geometry.bounds.max.x = geometry.bounds.min.x + width;
            let end = geometry.bounds.max - Vec2::new(2., 2.);
            popup.open(geometry, end);
            popup.restrict_to_pin(&graph.nodes[0], 0);
            assert_eq!(popup.bounds.max, geometry.bounds.max);
            assert_eq!(popup.bounds.width(), width.min(304.));
            for query in ["", "分支"] {
                popup.search.set_text(query);
                popup.sync_query();
                let field = popup.search.bounds();
                assert_eq!(field.width(), popup.bounds.width() - 20.);
                assert!(!popup.buttons.is_empty());
                for row in popup.buttons.iter().take(popup.rows()) {
                    assert_eq!(row.bounds().min.x, field.min.x);
                    assert_eq!(row.bounds().max.x, field.max.x);
                    assert!(row.bounds().max.y <= popup.bounds.max.y - 28.);
                }
            }
            popup.close();
        }
    }

    #[test]
    fn matching_port_uses_its_own_type_even_when_the_source_needs_conversion() {
        let (views, _scene) = fixture();
        let graph = views.state.borrow().author.document.clone().unwrap();
        let mut popup = NodeSearch::new(views.state.clone());
        popup.open(views.canvas_geometry().unwrap(), Vec2::new(320., 120.));
        popup.restrict_to_pin(&graph.nodes[0], 0);
        let value = Candidate::Pin(NodeTemplate::PrintString, "value");
        let duration = Candidate::Pin(NodeTemplate::PrintString, "duration");
        assert!(popup.candidates.contains(&value));
        assert!(popup.candidates.contains(&duration));
        assert_eq!(value.marker_type(&popup), Some(PinType::String));
        assert_eq!(duration.marker_type(&popup), Some(PinType::Number));
        assert_eq!(
            Candidate::Template(NodeTemplate::SetVariable).marker_type(&popup),
            Some(PinType::Number)
        );
        popup.search.set_text("print duration");
        assert!(popup.sync_query());
        assert_eq!(popup.candidates[popup.highlight], duration);
        let row = popup.buttons[popup.highlight].id();
        let mut font = eui::FontAtlas::default();
        for theme in [eui::Theme::light(), eui::Theme::default()] {
            popup.apply_theme(&theme);
            let mut renderer = Renderer::new(&mut font, None);
            popup.render_overlay(&mut renderer);
            let color = crate::blueprint_theme::BlueprintTypePalette::from_theme(&theme)
                .color(PinType::Number);
            let button = &popup.buttons[popup.highlight];
            assert_eq!(button.id(), row);
            assert_eq!(popup.search.text(), "print duration");
            assert!(
                renderer.into_mesh().vertices.iter().any(|vertex| {
                    vertex.color == color && vertex.pos.x < button.bounds().min.x
                })
            );
        }
    }

    #[test]
    fn operator_shortcuts_and_wire_targets_use_real_pin_offsets() {
        let (views, _) = fixture();
        let state = views.state.borrow();
        let node = &state.author.document.as_ref().unwrap().nodes[0];
        let wire = WireSource {
            endpoint: (node.id, node.pin_id(0).unwrap()),
            direction: PinDirection::Output,
            ty: PinType::Number,
            object_kind: None,
        };
        for (query, expected) in [
            ("加法", NodeTemplate::Add),
            ("*", NodeTemplate::Multiply),
            ("÷", NodeTemplate::Divide),
            ("−", NodeTemplate::Subtract),
        ] {
            let matches: Vec<_> = NodeTemplate::ALL
                .into_iter()
                .filter(|t| Candidate::Template(*t).matches(query))
                .collect();
            assert_eq!(matches, vec![expected]);
            assert_eq!(
                wire.offset(Candidate::Pin(expected, "a"), &state),
                Some(Vec2::new(0., 16.))
            );
            let reverse = WireSource {
                direction: PinDirection::Input,
                ..wire
            };
            assert_eq!(
                reverse.offset(Candidate::Pin(expected, "result"), &state),
                Some(Vec2::new(120., 30.))
            );
        }
        // Print String accepts number-to-text conversion before its optional duration.
        assert_eq!(
            wire.offset(Candidate::Pin(NodeTemplate::PrintString, "value"), &state),
            Some(Vec2::new(0., 72.))
        );
        assert_eq!(
            wire.offset(Candidate::Pin(NodeTemplate::Delay, "duration"), &state),
            Some(Vec2::new(0., 72.))
        );
        let duration = Candidate::Pin(NodeTemplate::PrintString, "duration");
        assert_eq!(wire.offset(duration, &state), Some(Vec2::new(0., 168.)));
        assert!(duration.matches("print duration"));
        assert!(Candidate::Pin(NodeTemplate::Subtract, "b").matches("- b"));
        assert!(!Candidate::Pin(NodeTemplate::Subtract, "a").matches("- b"));
        let string = WireSource {
            direction: PinDirection::Input,
            ty: PinType::String,
            ..wire
        };
        assert!(
            string
                .offset(Candidate::Pin(NodeTemplate::FormatText, "out"), &state)
                .is_some()
        );
    }

    #[test]
    fn wire_release_filters_search_and_queues_one_connected_edit() {
        for (query_text, expected) in [
            ("浮点 +", NodeTemplate::Add),
            ("- b", NodeTemplate::Subtract),
            ("print duration", NodeTemplate::PrintString),
            ("提升", NodeTemplate::SetVariable),
        ] {
            let (views, mut scene) = fixture();
            let graph = views.state.borrow().author.document.clone().unwrap();
            let source = &graph.nodes[0];
            let geometry = views.canvas_geometry().unwrap();
            let start = scene
                .root()
                .as_any()
                .downcast_ref::<View>()
                .unwrap()
                .pin_position(source, 0, geometry.origin, geometry.scale);
            let end = Vec2::new(540., 420.);
            pointer(
                &mut scene,
                start,
                eui::PointerEventKind::Down,
                eui::PointerButton::Primary,
            );
            pointer(
                &mut scene,
                end,
                eui::PointerEventKind::Move,
                eui::PointerButton::Primary,
            );
            pointer(
                &mut scene,
                end,
                eui::PointerEventKind::Up,
                eui::PointerButton::Primary,
            );
            assert!(views.node_search_open());
            assert!(views.take_edit_actions().is_empty());
            let popup = &scene
                .root()
                .as_any()
                .downcast_ref::<View>()
                .unwrap()
                .node_search;
            assert!(!popup.candidates.iter().any(|c| matches!(
                c,
                Candidate::Pin(NodeTemplate::Boolean | NodeTemplate::Branch, _)
            )));
            assert!(popup.candidates.iter().any(
                |c| matches!(c,Candidate::Template(t) | Candidate::Pin(t,_) if *t == expected)
            ));
            query(&mut scene, query_text);
            key(&mut scene, eui::UiKey::Enter);
            assert!(!views.node_search_open());
            let actions = views.take_edit_actions();
            let [
                BlueprintEditAction {
                    kind:
                        BlueprintEditKind::CreateConnected {
                            node,
                            pin,
                            template,
                            binding,
                            ..
                        },
                    ..
                },
            ] = actions.as_slice()
            else {
                panic!("missing connected edit: {actions:?}")
            };
            assert_eq!(
                (*node, Some(*pin), *template),
                (source.id, source.pin_id(0), expected)
            );
            if query_text == "- b" {
                assert_eq!(binding, &ConnectedBinding::Pin("b".into()));
            }
            if query_text == "print duration" {
                assert_eq!(binding, &ConnectedBinding::Pin("duration".into()));
            }
        }
    }

    #[test]
    fn variable_search_scopes_identical_names_and_connects_the_original_declaration() {
        use blueprint_editor::{
            AuthorValue, BlueprintDefinition, GraphDefinition, LocalVariableDeclaration,
            VariableDeclaration,
        };
        use cell_id::IdGeneratorExt;
        let (views, mut scene) = fixture();
        let context = views.state.borrow().author.context.unwrap();
        let graph = views.state.borrow().author.document.clone().unwrap();
        let GraphTarget::Definition {
            definition,
            graph: id,
        } = context.graph;
        let mut metadata = BlueprintDefinition::new(definition);
        let instance = cell_id::SystemIdGenerator.generate();
        let local = cell_id::SystemIdGenerator.generate();
        metadata.variables.push(VariableDeclaration {
            id: instance,
            name: "Speed".into(),
            data_type: PinType::Number,
            default: AuthorValue::Number(0.),
        });
        metadata.graphs.push(GraphDefinition {
            id,
            name: "Events".into(),
            data: graph.to_graph_data().unwrap(),
            locals: vec![LocalVariableDeclaration {
                id: local,
                name: "Speed".into(),
                data_type: PinType::Number,
                default: AuthorValue::Number(1.),
            }],
        });
        views.sync_author_snapshot(graph.clone(), context, None, String::new());
        views
            .set_author_metadata_source(context, Some(Arc::new(metadata)), vec![], None)
            .unwrap();
        scene.update(SIZE, Default::default());
        let end = Vec2::new(540., 420.);
        open(&mut scene, end);
        query(&mut scene, "get speed local");
        let popup = &scene
            .root()
            .as_any()
            .downcast_ref::<View>()
            .unwrap()
            .node_search;
        let candidate = popup.candidates[popup.highlight];
        assert_eq!(candidate.marker_type(popup), Some(PinType::Number));
        key(&mut scene, eui::UiKey::Enter);
        let expected = blueprint_editor::local_authoring::local_ref(
            context.asset.into_raw(),
            definition,
            id,
            local,
        );
        assert!(
            matches!(views.take_edit_actions().as_slice(),[BlueprintEditAction {kind: BlueprintEditKind::CreateVariableAccess {
            template:NodeTemplate::GetLocal, variable,..},..}] if *variable == expected)
        );
        scene.update(SIZE, Default::default());
        let source = &graph.nodes[0];
        let geometry = views.canvas_geometry().unwrap();
        let start = scene
            .root()
            .as_any()
            .downcast_ref::<View>()
            .unwrap()
            .pin_position(source, 0, geometry.origin, geometry.scale);
        for (point, kind) in [
            (start, eui::PointerEventKind::Down),
            (end, eui::PointerEventKind::Move),
            (end, eui::PointerEventKind::Up),
        ] {
            pointer(&mut scene, point, kind, eui::PointerButton::Primary);
        }
        assert!(views.node_search_open());
        query(&mut scene, "speed 实例");
        key(&mut scene, eui::UiKey::Enter);
        let expected = blueprint_editor::behavior::member_ref(
            context.asset.into_raw(),
            definition,
            "variables",
            instance,
        );
        assert!(
            matches!(views.take_edit_actions().as_slice(),[BlueprintEditAction {kind: BlueprintEditKind::CreateConnected {
            template:NodeTemplate::SetVariable, binding: ConnectedBinding::Variable(variable),pin,..},..}]
            if *variable==expected && Some(*pin)==source.pin_id(0))
        );
    }

    fn input_event_fixture(on_main: bool) -> (BlueprintViews, eui::UiScene, BlueprintEditContext) {
        use blueprint_editor::{BlueprintDefinition, GraphDefinition};
        use cell_id::IdGeneratorExt;

        let (views, scene) = fixture();
        let (context, graph) = {
            let state = views.state.borrow();
            (
                state.author.context.unwrap(),
                state.author.document.clone().unwrap(),
            )
        };
        let GraphTarget::Definition {
            definition,
            graph: graph_id,
        } = context.graph;
        let mut definition = BlueprintDefinition::new(definition);
        definition.graphs.push(GraphDefinition {
            id: graph_id,
            name: "Events".into(),
            locals: Vec::new(),
            data: graph.to_graph_data().unwrap(),
        });
        if !on_main {
            let main = cell_id::SystemIdGenerator.generate();
            definition.graphs.push(GraphDefinition {
                id: main,
                name: "Main".into(),
                locals: Vec::new(),
                data: Default::default(),
            });
            definition.main_event_graph = Some(main);
        }
        views.sync_author_snapshot(graph, context, None, String::new());
        views
            .set_author_metadata_source(context, Some(Arc::new(definition)), vec![], None)
            .unwrap();
        views.set_operation_availability(crate::blueprint_availability::BlueprintAvailability {
            context: Some(context),
            operations: [(
                INPUT_EVENT_CREATE.into(),
                crate::blueprint_availability::BlueprintOperationState {
                    enabled: true,
                    reason: None,
                },
            )]
            .into(),
            ..Default::default()
        });

        (views, scene, context)
    }

    #[test]
    fn effect_audio_search_creates_one_host_command_without_a_binding() {
        let (views, mut scene, context) = input_event_fixture(true);
        let definition = views
            .state
            .borrow()
            .qualified_inspector_metadata()
            .unwrap()
            .definition
            .clone();
        views
            .set_author_metadata_source(
                context,
                Some(definition),
                blueprint::builtin_operation_specs(),
                Some(blueprint_editor::inspector_schema::LibraryBindingContext {
                    host_kind: blueprint_editor::LibraryHostKind::Effect,
                    bindings: Default::default(),
                    public_ui_imports: Default::default(),
                }),
            )
            .unwrap();
        views.set_operation_availability(crate::blueprint_availability::BlueprintAvailability {
            context: Some(context),
            operations: [(
                "behavior.host_node_create".into(),
                crate::blueprint_availability::BlueprintOperationState {
                    enabled: true,
                    reason: None,
                },
            )]
            .into(),
            ..Default::default()
        });
        scene.update(SIZE, Default::default());
        open(&mut scene, Vec2::new(760., 520.));
        query(&mut scene, "播放声音");
        key(&mut scene, eui::UiKey::Enter);
        assert!(
            matches!(views.take_edit_actions().as_slice(),[BlueprintEditAction {
            context: accepted,
            kind: BlueprintEditKind::CreateHostCall { operation: blueprint::HostOperation::EffectPlayAudio, .. }
        }] if *accepted == context)
        );
    }

    #[test]
    fn node_search_adds_one_input_event_for_new_and_legacy_searches() {
        let (views, mut scene, context) = input_event_fixture(true);
        let point = Vec2::new(760., 520.);
        for query_text in ["InputEvent", "KeyEvent Pressed", "按键事件 释放"] {
            scene.update(SIZE, Default::default());
            let geometry = views.canvas_geometry().unwrap();
            open(&mut scene, point);
            assert!(views.node_search_open());
            query(&mut scene, query_text);
            key(&mut scene, eui::UiKey::Enter);
            assert!(!views.node_search_open());
            assert!(matches!(
                views.take_edit_actions().as_slice(),
                [BlueprintEditAction {
                    context: accepted,
                    kind: BlueprintEditKind::CreateInputEvent {
                        input: BlueprintInput::Keyboard(BlueprintKey::Enter),
                        position,
                    },
                }] if *accepted == context
                    && (*position - (point - geometry.origin) / geometry.scale).length() < 0.01
            ));
        }
    }
    #[test]
    fn input_event_quick_create_checks_graph_and_capability_on_both_edges() {
        use eui::PointerButton::Primary;
        use eui::PointerEventKind::{Down, Move, Up};

        let point = Vec2::new(760., 520.);
        let down = |views: &BlueprintViews, scene: &mut eui::UiScene| {
            views.set_quick_create_input(Some(NodeTemplate::InputEvent), false, false);
            pointer(scene, point, Down, Primary);
            views.set_quick_create_input(None, false, false);
            assert!(views.take_edit_actions().is_empty());
        };
        let (views, mut scene, context) = input_event_fixture(true);
        scene.update(SIZE, Default::default());
        let geometry = views.canvas_geometry().unwrap();
        // This host grants input_event_create but not generic node_create.
        down(&views, &mut scene);
        pointer(&mut scene, point, Up, Primary);
        assert!(matches!(
            views.take_edit_actions().as_slice(),
            [BlueprintEditAction {
                context: accepted,
                kind: BlueprintEditKind::CreateInputEvent {
                    input: BlueprintInput::Keyboard(BlueprintKey::Enter),
                    position,
                },
            }] if *accepted == context
                && (*position - (point - geometry.origin) / geometry.scale).length() < 0.01
        ));

        down(&views, &mut scene);
        pointer(&mut scene, point + Vec2::new(20., 0.), Move, Primary);
        pointer(&mut scene, point, Up, Primary);
        assert!(views.take_edit_actions().is_empty());

        down(&views, &mut scene);
        views.set_operation_availability(crate::blueprint_availability::BlueprintAvailability {
            context: Some(context),
            operations: [(
                NODE_CREATE.into(),
                crate::blueprint_availability::BlueprintOperationState {
                    enabled: true,
                    reason: None,
                },
            )]
            .into(),
            ..Default::default()
        });
        pointer(&mut scene, point, Up, Primary);
        assert!(views.take_edit_actions().is_empty());
        down(&views, &mut scene);
        pointer(&mut scene, point, Up, Primary);
        assert!(views.take_edit_actions().is_empty());

        let (other, mut scene, _) = input_event_fixture(false);
        scene.update(SIZE, Default::default());
        down(&other, &mut scene);
        pointer(&mut scene, point, Up, Primary);
        assert!(other.take_edit_actions().is_empty());
    }

    #[test]
    fn node_search_escape_outside_and_secondary_drag_cancel_without_author_actions() {
        let (views, mut scene) = fixture();
        let point = Vec2::new(760., 520.);
        open(&mut scene, point);
        query(&mut scene, "does-not-exist");
        assert!(
            scene
                .root()
                .as_any()
                .downcast_ref::<View>()
                .unwrap()
                .node_search
                .candidates
                .is_empty()
        );
        key(&mut scene, eui::UiKey::Enter);
        assert!(views.take_edit_actions().is_empty());
        key(&mut scene, eui::UiKey::Escape);
        assert!(!views.node_search_open(), "escape should dismiss");
        open(&mut scene, point);
        pointer(
            &mut scene,
            Vec2::new(5., 300.),
            eui::PointerEventKind::Down,
            eui::PointerButton::Primary,
        );
        assert!(!views.node_search_open(), "outside click should dismiss");
        pointer(
            &mut scene,
            Vec2::new(5., 300.),
            eui::PointerEventKind::Up,
            eui::PointerButton::Primary,
        );
        assert!(views.take_edit_actions().is_empty());
        pointer(
            &mut scene,
            point,
            eui::PointerEventKind::Down,
            eui::PointerButton::Secondary,
        );
        pointer(
            &mut scene,
            point + Vec2::new(30., 0.),
            eui::PointerEventKind::Move,
            eui::PointerButton::Secondary,
        );
        pointer(
            &mut scene,
            point + Vec2::new(30., 0.),
            eui::PointerEventKind::Up,
            eui::PointerButton::Secondary,
        );
        assert!(!views.node_search_open());
        assert!(views.take_edit_actions().is_empty());
    }
    #[test]
    fn node_search_retires_on_geometry_or_permission_change_and_reports_blocked_create() {
        let (views, mut scene) = fixture();
        let point = Vec2::new(760., 520.);
        open(&mut scene, point);
        assert!(views.node_search_open());
        scene
            .root_mut()
            .as_any_mut()
            .downcast_mut::<View>()
            .unwrap()
            .camera
            .pan += Vec2::new(20., 0.);
        scene.update(SIZE, Default::default());
        assert!(!views.node_search_open());
        let context = views.state.borrow().author.context;
        views.set_operation_availability(crate::blueprint_availability::BlueprintAvailability {
            layout_only_organization: false,
            connected_create: false,
            pending: false,
            context,
            blocked_reason: Some("项目为只读，无法编辑".into()),
            operations: Default::default(),
        });
        open(&mut scene, point);
        assert!(!views.node_search_open());
        assert!(views.operation_feedback().unwrap().contains("只读"));
        assert!(views.take_edit_actions().is_empty());
    }
    #[test]
    fn node_search_row_capture_does_not_steal_search_release_and_tab_enter_uses_focused_row() {
        let (views, mut scene) = fixture();
        let anchor = Vec2::new(760., 520.);
        open(&mut scene, anchor);
        query(&mut scene, "Float");
        let row = scene
            .root()
            .as_any()
            .downcast_ref::<View>()
            .unwrap()
            .node_search
            .buttons[0]
            .bounds()
            .center();
        pointer(
            &mut scene,
            row,
            eui::PointerEventKind::Down,
            eui::PointerButton::Primary,
        );
        pointer(
            &mut scene,
            Vec2::new(5., 300.),
            eui::PointerEventKind::Up,
            eui::PointerButton::Primary,
        );
        assert!(views.take_edit_actions().is_empty());
        let search = scene
            .root()
            .as_any()
            .downcast_ref::<View>()
            .unwrap()
            .node_search
            .search
            .bounds()
            .center();
        pointer(
            &mut scene,
            search,
            eui::PointerEventKind::Down,
            eui::PointerButton::Primary,
        );
        pointer(
            &mut scene,
            search,
            eui::PointerEventKind::Up,
            eui::PointerButton::Primary,
        );
        scene.update_with_event(
            SIZE,
            Default::default(),
            UiEventKind::Command(eui::UiCommandEvent {
                command: eui::UiCommand::SelectAll,
                text: None,
            }),
        );
        query(&mut scene, "Add");
        assert_eq!(
            scene
                .root()
                .as_any()
                .downcast_ref::<View>()
                .unwrap()
                .node_search
                .search
                .text(),
            "Add"
        );
        key(&mut scene, eui::UiKey::Escape);
        open(&mut scene, anchor);
        let (button, expected) = {
            let p = &scene
                .root()
                .as_any()
                .downcast_ref::<View>()
                .unwrap()
                .node_search;
            (p.buttons[1].id(), p.candidates[1])
        };
        scene.request_focus(button);
        scene.update(SIZE, Default::default());
        key(&mut scene, eui::UiKey::Enter);
        let actions = views.take_edit_actions();
        assert_eq!(actions.len(), 1);
        assert!(
            matches!(actions[0].kind,BlueprintEditKind::Create{template,..} if Candidate::Template(template)==expected)
        );
    }
    #[test]
    fn node_search_unknown_operations_are_blocked_without_retiring_accepted_preview() {
        let (views, mut scene) = fixture();
        let context = views.state.borrow().author.context.unwrap();
        let graph = views.state.borrow().author.document.clone().unwrap();
        let node = graph.nodes[0].id;
        let kind = BlueprintEditKind::Move {
            node,
            position: Vec2::new(150., 180.),
        };
        {
            let mut state = views.state.borrow_mut();
            let mut pending = PendingMove::from_kind(context, &kind).unwrap();
            pending.accepted = true;
            state.pending.pending_move = Some(pending);
            state.edits.push(BlueprintEditAction {
                context,
                kind: BlueprintEditKind::Clone {
                    node,
                    position: Vec2::ZERO,
                },
            });
        }
        views.set_operation_availability(crate::blueprint_availability::BlueprintAvailability {
            pending: false,
            context: Some(context),
            ..Default::default()
        });
        assert!(views.take_edit_actions().is_empty());
        assert!(
            views
                .state
                .borrow()
                .pending
                .pending_move
                .as_ref()
                .unwrap()
                .accepted
        );
        assert!(views.operation_feedback().unwrap().contains("不支持"));
        scene.update(SIZE, Default::default());
    }
    #[test]
    fn node_search_wheel_scrolls_candidates_without_pan_or_author_changes() {
        let (views, mut scene) = fixture();
        open(&mut scene, Vec2::new(760., 520.));
        let before = views.canvas_geometry();
        let point = scene
            .root()
            .as_any()
            .downcast_ref::<View>()
            .unwrap()
            .node_search
            .bounds()
            .center();
        scene.update_with_event(
            SIZE,
            Default::default(),
            UiEventKind::Wheel(eui::UiWheelEvent {
                position: point,
                delta: Vec2::new(0., -90.),
            }),
        );
        assert!(
            scene
                .root()
                .as_any()
                .downcast_ref::<View>()
                .unwrap()
                .node_search
                .start
                > 0
        );
        assert_eq!(views.canvas_geometry(), before);
        assert!(views.take_edit_actions().is_empty());
    }
    #[test]
    fn node_search_portal_render_entry_paints_surface_and_keeps_uppercase_query_focus_stable() {
        let (views, mut scene) = fixture();
        let marker = Color32::from_rgb(12, 47, 89);
        let mut theme = eui::Theme::light();
        theme.palette.elevated = marker;
        scene.set_theme(theme).unwrap();
        open(&mut scene, Vec2::new(760., 520.));
        query(&mut scene, "Float");
        let (row, template) = {
            let popup = &scene
                .root()
                .as_any()
                .downcast_ref::<View>()
                .unwrap()
                .node_search;
            (popup.buttons[0].id(), popup.candidates[0])
        };
        scene.request_focus(row);
        scene.update(SIZE, Default::default());
        assert_eq!(scene.focused_widget(), Some(row));
        let popup = &scene
            .root()
            .as_any()
            .downcast_ref::<View>()
            .unwrap()
            .node_search;
        let descriptor = popup.overlay_descriptor().unwrap();
        assert!(descriptor.portal && descriptor.focus_scope);
        let bounds = popup.bounds();
        let frame = scene.update(SIZE, Default::default());
        // 真正通过 UiScene 的全局 portal composition 验证面板几何，不只检查输入/可见标志。
        assert!(
            frame
                .mesh
                .vertices
                .iter()
                .any(|vertex| vertex.color == marker
                    && contains(
                        Rect::from_min_max(
                            bounds.min - Vec2::splat(2.),
                            bounds.max + Vec2::splat(2.)
                        ),
                        vertex.pos
                    )),
            "vertices={} theme={:?} font={:?} overlays={:?}",
            frame.mesh.vertices.len(),
            scene
                .root()
                .as_any()
                .downcast_ref::<View>()
                .unwrap()
                .node_search
                .theme
                .palette
                .elevated,
            scene.font_atlas().borrow().last_error(),
            scene.overlay_manager().entries()
        );
        key(&mut scene, eui::UiKey::Enter);
        let actions = views.take_edit_actions();
        assert!(
            matches!(actions[0].kind,BlueprintEditKind::Create{template:actual,..}if Candidate::Template(actual)==template)
        );
    }
    #[test]
    fn node_search_feedback_uses_exact_effective_owner_through_temporary_invalidation() {
        let (views, _scene) = fixture();
        let owner = views.state.borrow().author.context.unwrap();
        views.set_operation_feedback(Some(owner), Some("操作失败，请刷新后重试".into()));
        {
            let mut state = views.state.borrow_mut();
            state.author.context = None;
            state.author.author_context = Some(owner);
        }
        assert!(views.operation_feedback().is_some());
        let mut newer = owner;
        newer.document_revision += 1;
        views.state.borrow_mut().author.context = Some(newer);
        assert!(views.operation_feedback().is_none());
        views.set_operation_feedback(Some(newer), Some("当前图操作失败".into()));
        assert!(views.operation_feedback().is_some());
        assert!(views.take_edit_actions().is_empty());
    }
    #[test]
    fn node_search_clipboard_completion_filters_immediately_without_another_key() {
        let (views, mut scene) = fixture();
        open(&mut scene, Vec2::new(760., 520.));
        let frame = scene.update_with_event(
            SIZE,
            Default::default(),
            UiEventKind::Command(eui::UiCommandEvent {
                command: eui::UiCommand::Paste,
                text: None,
            }),
        );
        let request = frame
            .clipboard_requests
            .iter()
            .find(|r| r.operation == eui::ClipboardOperation::Paste)
            .expect("real clipboard request")
            .clone();
        scene.complete_clipboard(request.completion(Ok(Some("分支".into()))));
        let completed = scene.update(SIZE, Default::default());
        for action in &completed.actions {
            views.handle_node_search_action(action, &mut scene);
        }
        let popup = &scene
            .root()
            .as_any()
            .downcast_ref::<View>()
            .unwrap()
            .node_search;
        assert_eq!(popup.search.text(), "分支");
        assert_eq!(popup.query, "分支");
        assert_eq!(
            popup.candidates.first(),
            Some(&Candidate::Template(NodeTemplate::Branch))
        );
        for template in [NodeTemplate::SwitchOnInt, NodeTemplate::SwitchOnString] {
            let row = popup
                .candidates
                .iter()
                .position(|candidate| *candidate == Candidate::Template(template))
                .unwrap();
            assert_eq!(
                popup.buttons[row].icon_ref().cloned(),
                crate::blueprint_paint::flow_control_icon(template)
            );
        }
        assert!(views.take_edit_actions().is_empty());
        key(&mut scene, eui::UiKey::Enter);
        assert!(matches!(
            views.take_edit_actions().as_slice(),
            [BlueprintEditAction {
                kind: BlueprintEditKind::Create {
                    template: blueprint_editor::NodeTemplate::Branch,
                    ..
                },
                ..
            }]
        ));
    }
    #[test]
    fn node_search_same_frame_paste_enter_and_ax_set_value_use_current_query_once() {
        for source in 0..3 {
            let (views, mut scene) = fixture();
            open(&mut scene, Vec2::new(760., 520.));
            let input = scene
                .root()
                .as_any()
                .downcast_ref::<View>()
                .unwrap()
                .node_search
                .input_id();
            let mut runtime = eui::UiRuntime::new(scene);
            if source == 1 {
                runtime.perform_semantics_action(eui::SemanticsActionRequest {
                    target: input,
                    action: eui::SemanticsAction::SetValue("Float".into()),
                });
                let frame = runtime.update(SIZE);
                for action in &frame.actions {
                    views.handle_node_search_action(action, runtime.scene_mut());
                }
                assert_eq!(
                    runtime
                        .scene()
                        .root()
                        .as_any()
                        .downcast_ref::<View>()
                        .unwrap()
                        .node_search
                        .query,
                    "float"
                );
            }
            if source == 2 {
                let mut ime = input::UiInputCollector::default();
                ime.preedit_text("浮点", Some((0, 6)));
                runtime.update_with_input(SIZE, &ime.next_frame_with_delta(None, 0.));
                assert!(
                    runtime
                        .scene()
                        .root()
                        .as_any()
                        .downcast_ref::<View>()
                        .unwrap()
                        .node_search
                        .search
                        .has_pending_composition()
                );
                ime.commit_text("浮点");
                let committed =
                    runtime.update_with_input(SIZE, &ime.next_frame_with_delta(None, 0.));
                for action in &committed.actions {
                    views.handle_node_search_action(action, runtime.scene_mut());
                }
                assert_eq!(
                    runtime
                        .scene()
                        .root()
                        .as_any()
                        .downcast_ref::<View>()
                        .unwrap()
                        .node_search
                        .query,
                    "浮点"
                );
                assert!(views.take_edit_actions().is_empty());
            }
            let mut collector = input::UiInputCollector::default();
            if source == 0 {
                collector.clipboard_command(input::UiInputCommand::Paste, Some("Float".into()));
            }
            collector.key_input(input::UiInputKey::Enter, true, false);
            let frame = runtime.update_with_input(SIZE, &collector.next_frame_with_delta(None, 0.));
            for action in &frame.actions {
                views.handle_node_search_action(action, runtime.scene_mut());
            }
            let actions = views.take_edit_actions();
            assert_eq!(actions.len(), 1);
            assert!(matches!(
                actions[0].kind,
                BlueprintEditKind::Create {
                    template: blueprint_editor::NodeTemplate::Float,
                    ..
                }
            ));
        }
    }
    #[test]
    fn operation_error_keeps_accessibility_without_a_canvas_banner() {
        let (views, mut scene) = fixture();
        let context = views.operation_owner_context().unwrap();
        views.set_operation_availability(Default::default());
        views.invalidate_changed_views(&mut scene);
        let frame = scene.update(SIZE, Default::default());
        let bounds = scene.root().as_any().downcast_ref::<View>().unwrap().bounds;
        let band = Rect::from_min_max(
            Vec2::new(bounds.min.x + 8., bounds.max.y - 42.),
            bounds.max - Vec2::new(8., 8.),
        );
        let p = eui::Theme::dark().palette;
        let expanded = Rect::from_min_max(band.min - Vec2::splat(2.), band.max + Vec2::splat(2.));
        assert!(scene.root().semantics().description.is_none());
        assert!(
            !frame
                .mesh
                .glyphs
                .iter()
                .any(|g| g.min.y >= band.min.y && g.max.y <= band.max.y)
        );
        views.set_operation_feedback(Some(context), Some("无法连接：引脚类型不兼容".into()));
        views.invalidate_changed_views(&mut scene);
        let frame = scene.update(SIZE, Default::default());
        assert_eq!(
            scene.root().semantics().description.as_deref(),
            Some("无法连接：引脚类型不兼容")
        );
        assert!(!frame.mesh.vertices.iter().any(|v| v.color
            == eui::ThemePalette::blend(p.surface, p.danger, 0.07)
            && contains(expanded, v.pos)));
        assert!(
            !frame
                .mesh
                .glyphs
                .iter()
                .any(|g| g.color == p.danger && g.min.y >= band.min.y && g.max.y <= band.max.y)
        );
        views.set_operation_feedback(Some(context), None);
        views.invalidate_changed_views(&mut scene);
        let frame = scene.update(SIZE, Default::default());
        assert!(scene.root().semantics().description.is_none());
        assert!(
            !frame
                .mesh
                .glyphs
                .iter()
                .any(|g| g.min.y >= band.min.y && g.max.y <= band.max.y)
        );
        assert!(views.take_edit_actions().is_empty());
    }

    #[test]
    fn effect_binding_drag_searches_and_connects_without_standalone_creation() {
        use blueprint::HostOperation::EffectSetEmitterRate;
        check_effect_binding_drag(
            blueprint::ObjectKind::EffectEmitter,
            &[
                ("速率", EffectSetEmitterRate),
                ("rate", EffectSetEmitterRate),
            ],
        );
    }

    #[test]
    fn fire_simulation_binding_drag_connects_shading_and_solver_commands() {
        use blueprint::HostOperation::*;
        check_effect_binding_drag(
            blueprint::ObjectKind::EffectFireSimulation,
            &[
                ("火焰颜色", EffectSetFireSimulationFlameColor),
                ("smoke color", EffectSetFireSimulationSmokeColor),
                ("亮度", EffectSetFireSimulationBrightness),
                ("lifespan", EffectSetFireSimulationLifespan),
                ("冷却", EffectSetFireSimulationCooling),
                ("膨胀", EffectSetFireSimulationExpansionRate),
                ("smoke rate", EffectSetFireSimulationSmokeRate),
                ("烟雾密度", EffectSetFireSimulationSmokeDensity),
                ("消散", EffectSetFireSimulationDissipation),
                ("光照强度", EffectSetFireSimulationIntensity),
                ("获取火焰颜色", EffectGetFireSimulationFlame),
                ("设置火焰色温", EffectSetFireSimulationTemperature),
            ],
        );
    }

    #[test]
    fn emitter_and_particle_bindings_connect_property_reads_and_writes() {
        use blueprint::HostOperation::*;
        check_effect_binding_drag(
            blueprint::ObjectKind::EffectFireEmitter,
            &[
                ("获取发射器形状", EffectGetFireEmitterShape),
                ("设置发射器半径", EffectSetFireEmitterRadius),
                ("路径进度", EffectSetFireEmitterPathProgress),
                ("path progress", EffectSetFireEmitterPathProgress),
            ],
        );
        check_effect_binding_drag(
            blueprint::ObjectKind::EffectEmitter,
            &[
                ("获取局部位置", EffectGetEmitterPosition),
                ("设置输出强度", EffectSetEmitterIntensity),
            ],
        );
        check_effect_binding_drag(
            blueprint::ObjectKind::EffectParticleSystem,
            &[("获取时间倍率", EffectGetParticleSystemTimeScale)],
        );
    }

    fn check_effect_binding_drag(
        kind: blueprint::ObjectKind,
        cases: &[(&str, blueprint::HostOperation)],
    ) {
        use crate::blueprint_availability::{BlueprintAvailability, BlueprintOperationState};
        use cell_id::IdGeneratorExt;
        let (views, mut scene) = fixture();
        let binding_id = cell_id::SystemIdGenerator.generate();
        let node = {
            let mut state = views.state.borrow_mut();
            let doc = Arc::make_mut(state.author.document.as_mut().unwrap());
            let mut data = doc.to_graph_data().unwrap();
            let mut raw = blueprint_editor::NodeData::new(
                cell_id::SystemIdGenerator.generate(),
                NodeTemplate::GetBinding,
            );
            raw.property = blueprint_editor::NodeProperty::Binding(Some(binding_id));
            raw.dynamic_pins = vec![blueprint_editor::PinDefinition::new(
                "out",
                "绑定",
                PinType::Handle,
                PinDirection::Output,
            )];
            raw.pins = vec![cell_id::SystemIdGenerator.generate()];
            let id = raw.id;
            data.push_node(raw, [40., 260.]);
            *doc = BlueprintEditor::from_graph_data(&data).unwrap();
            doc.node(id).unwrap().clone()
        };
        let context = views.operation_owner_context();
        views.set_binding_object_kinds(context, [(binding_id, kind)].into());
        views.set_operation_availability(BlueprintAvailability {
            context,
            connected_create: false,
            operations: [
                NODE_CREATE,
                "blueprint.pin_connect",
                "behavior.host_node_create",
                "behavior.graph_actions",
            ]
            .into_iter()
            .map(|op| {
                (
                    op.into(),
                    BlueprintOperationState {
                        enabled: true,
                        reason: None,
                    },
                )
            })
            .collect(),
            ..Default::default()
        });
        for &(text, expected) in cases {
            scene.update(SIZE, Default::default());
            let geometry = views.canvas_geometry().unwrap();
            let start = scene
                .root()
                .as_any()
                .downcast_ref::<View>()
                .unwrap()
                .pin_position(&node, 0, geometry.origin, geometry.scale);
            let end = Vec2::new(670., 460.);
            for (position, kind) in [
                (start, eui::PointerEventKind::Down),
                (end, eui::PointerEventKind::Move),
                (end, eui::PointerEventKind::Up),
            ] {
                pointer(&mut scene, position, kind, eui::PointerButton::Primary);
            }
            assert!(views.node_search_open());
            let popup = &scene
                .root()
                .as_any()
                .downcast_ref::<View>()
                .unwrap()
                .node_search;
            assert!(popup.candidates.contains(&Candidate::HostCall(expected)));
            assert_eq!(
                popup.candidates.contains(&Candidate::HostCall(
                    blueprint::HostOperation::EffectFireEmitterIgnite
                )),
                kind == blueprint::ObjectKind::EffectFireEmitter
            );
            assert_eq!(scene.focused_widget(), Some(popup.input_id()));
            query(&mut scene, text);
            assert!(views.take_edit_actions().is_empty());
            key(&mut scene, eui::UiKey::Enter);
            assert!(matches!(
                views.take_edit_actions().as_slice(),
                [BlueprintEditAction {
                    kind: BlueprintEditKind::CreateConnected {
                        node: id,
                        pin,
                        binding: ConnectedBinding::HostTarget(operation),
                        ..
                    }, ..
                }] if *operation == expected && *id == node.id && Some(*pin) == node.pin_id(0)
            ));
        }
    }
    #[test]
    fn object_pin_drop_suggests_typed_effect_host_operations_and_emits_create_connected() {
        let (views, _scene) = fixture();
        let binding_id = blueprint_editor::BindingId::from_bytes([91u8; 16]).unwrap();
        let node = {
            let mut state = views.state.borrow_mut();
            let doc = std::sync::Arc::make_mut(state.author.document.as_mut().unwrap());
            let mut data = doc.to_graph_data().unwrap();
            let mut raw = blueprint_editor::NodeData::new(
                cell_id::IdGeneratorExt::generate(&mut cell_id::SystemIdGenerator),
                NodeTemplate::GetBinding,
            );
            raw.property = blueprint_editor::NodeProperty::Binding(Some(binding_id));
            raw.dynamic_pins = vec![blueprint_editor::PinDefinition::new(
                "value",
                "emitter_1",
                PinType::Object,
                PinDirection::Output,
            )];
            raw.pins = vec![cell_id::IdGeneratorExt::generate(&mut cell_id::SystemIdGenerator)];
            let id = raw.id;
            data.nodes.push(raw);
            *doc = BlueprintEditor::from_graph_data(&data).unwrap();
            doc.node(id).unwrap().clone()
        };
        let context = views.operation_owner_context();
        views.set_binding_object_kinds(
            context,
            std::collections::BTreeMap::from([(
                binding_id,
                blueprint::ObjectKind::EffectEmitter,
            )]),
        );
        let mut popup = NodeSearch::new(views.state.clone());
        popup.open(views.canvas_geometry().unwrap(), Vec2::new(260., 160.));
        popup.restrict_to_pin(&node, 0);

        assert!(
            popup
                .candidates
                .contains(&Candidate::HostCall(blueprint::HostOperation::EffectSetEmitterRate))
        );
        assert!(
            popup
                .candidates
                .contains(&Candidate::HostCall(blueprint::HostOperation::EffectEmitterBurst))
        );
        assert!(
            !popup
                .candidates
                .contains(&Candidate::HostCall(blueprint::HostOperation::EffectFireEmitterIgnite))
        );

        let (first_idx, first_op) = popup
            .candidates
            .iter()
            .enumerate()
            .find_map(|(i, c)| match *c {
                Candidate::HostCall(op) => Some((i, op)),
                _ => None,
            })
            .expect("expected typed EffectEmitter host operation candidate");
        assert_eq!(first_idx, 0, "typed host operations should sort to top");
        popup.highlight = first_idx;
        popup.choose();
        let actions = views.take_edit_actions();
        assert_eq!(actions.len(), 1);
        assert!(matches!(
            &actions[0].kind,
            BlueprintEditKind::CreateConnected {
                binding: blueprint_editor::author_commands::ConnectedBinding::HostOperation(op),
                ..
            } if *op == first_op
        ));
    }
}
