# 视图显示策略

`cell_3d::display` 定义临时显示请求，`render::three_d::ResolvedRenderPlan` 在能力和预算约束内解析。
执行时钟属于 runtime，解析器没有执行状态输入；切显示策略不得启动、暂停或停止逻辑。
用途、着色、直接光源、IBL、背景、质量与性能策略分别表示。`LightingSource::None` 表示无直接光，
不改写现有 PBR 的低强度环境项；工作室双灯与 IBL 分别开关。

调用方可查询 requested、actual、demand 与 reasons。缺少的 Feature 必须降级并报告，不能以枚举或请求值
宣称已实现。当前 FlatColor、Shadow、Bloom 仍受能力标记限制；R06b 实现后才开放 FlatColor。
`legacy_request` 保留 BaseColor、Scene、MaterialPreview 的直接光设置，IBL 仍显式 opt-in。
`apply_to_view` 只应用已支持的着色/直接光/工作室配置，不修改作者 Material。

资源需求是显示派生合同，不替代完整 descriptor/身份验证。透明轮廓有必要的 alpha 例外。
R06 只建立合同；纹理需求在 R07 接入读取和准备；帧上传额度在 R13 执行，不能将解析出的数字称为已执行的硬预算。
场景的显示预设 UI 在 R17 接入。独占运行工作区、完整设备账本与 Render Graph 是后续独立阶段。

见[实施计划](../../docs/development/render-pipeline-integration-plan.md)和[施工记录](../../docs/development/render-pipeline-integration-progress.md)。
