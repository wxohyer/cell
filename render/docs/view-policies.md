# 视图显示策略

`cell_3d::display` 定义临时显示请求，`render::three_d::ResolvedRenderPlan` 在能力和预算约束内解析。
执行时钟属于 runtime，解析器没有执行状态输入；切显示策略不得启动、暂停或停止逻辑。
用途、着色、直接光源、IBL、背景与质量分别表示。`LightingSource::None` 表示无直接光，
不改写现有 PBR 的低强度环境项；工作室双灯与 IBL 分别开关。

调用方可查询 requested、actual、demand 与 reasons。缺少的 Feature 必须降级并报告，不能以枚举或请求值
宣称已实现。当前 FlatColor 与[单主方向光阴影](directional-shadows.md)已实现，Bloom 仍受能力标记限制。
阴影实际生效状态还取决于主光、cast/receive 和视图预算，可查询 `view.shadow_status()`。
所有调用方直接提供 `DisplayRequest`；原 ShadingSettings/studio 转换入口及其迁移测试已删除。
UnlitTextured、SceneLit 与 FlatColor 的直接光、IBL 和阴影由当前请求独立表达。
`apply_to_view` 只应用已支持的着色/直接光/工作室配置，不修改作者 Material。

资源需求是显示派生合同，不替代完整 descriptor/身份验证。透明轮廓有必要的 alpha 例外。
`RenderPolicyBudget` 只限制视图尺寸；`ResolvedRenderPlan` 不再携带没有执行消费者的上传/解码额度。
实际上传与 CPU 准备由 Host 的 `FrameResourceLimits` / `FrameResourceBudget` 统一准入，
需要首帧 IBL 的计划通过 `apply_to_view_with_budget` 使用调用方的同一预算。
显示请求只表达当前已应用的能力，未接入调度的 `PerformancePolicy` 与未使用的
`ViewPresentationState` 已移除；可见性和运行时钟继续由现行 Host/运行会话拥有。
场景的显示预设 UI 在 R17 接入。独占运行工作区、完整设备账本与 Render Graph 是后续独立阶段。

见[实施计划](https://github.com/wxohyer/cell/blob/92fdd4a8417a2a6cf4fa816f6df1a68f6a500772/docs/development/render-pipeline-integration-plan.md)和[施工记录](https://github.com/wxohyer/cell/blob/92fdd4a8417a2a6cf4fa816f6df1a68f6a500772/docs/development/render-pipeline-integration-progress.md)。

## 按需数据准备

`SceneRenderSource::resource_demand` 声明宿主已准备的视觉数据，缺省 FULL 保持旧调用兼容。
GPU准备使用同一 `ResourceDemand::needs_texture` 规则选择驻留纹理；所有声明UV和精确引用仍验证。
材质缓存区分需求变体；视图要求超出准备集时，编码在修改目标前拒绝，不能用白图冒充已就绪PBR。
场景与资产读取器先授权完整descriptor图，再合并使用方需求，读取所需payload；有色透明度保留base alpha，
MatCap为RGB用途。GeometryOnly用于被替换材质的自定义工作室模型。

现有Scene默认保留BaseColor，只裁掉MR/normal/AO/emissive的无用数据；显式Edit Fast才采用FlatColor。
需求变化使用独立的读请求generation取消旧任务，在相同作者revision下也安装新显示快照；不会增加作品revision。
显示数据升级可以重新准备GPU资源，但不会重新采样同一时刻的动画/FX。渐进就绪、共享CPU解码与每帧上传分块仍在后续阶段。

正式资源快照可提供经过验证并带指纹的共享CPU几何/mip；renderer核对指纹后直接上传。
`geometry_cpu_cache_hits` / `texture_cpu_cache_hits` 与GPU缓存命中分开统计；CPU命中不代表GPU上传为零。
