# 粒子资源编辑浏览器（AssetView / `asset_preview`）UI 原型

- 状态：review
- 目标平台：macOS / Web（Cell Editor 桌面与浏览器工作台）
- 画布尺寸：1440 × 900（自适应响应式，支持最小 1200 × 720）
- 关联模块：`frontend/asset_preview`（`PreviewDocument::Effect` / `EditorKind::Effect`）
- 关联规范：`frontend/asset_preview/docs/effect-authoring.md`、`three_d/src/effects/mod.rs`
- 最后更新时间：2026-12-09

## 评审入口

在浏览器中直接打开同目录下的交互原型：

- [`particle-asset-view-prototype-v1.html`](particle-asset-view-prototype-v1.html)

## 原型覆盖范围

1. **三栏资产视图结构**：左侧 `effect-hierarchy` 层级树（搜索、显隐/Solo、层增删预算约束）+ 中央 3D 轨道视口与多轨时间轴 + 右侧上下文 `EffectAuthorInspector`。
2. **双模式切换**：顶部页签可在解析型多层粒子（`spark_engine.celleffect`）与实时烟火（`campfire.celleffect`）之间切换，验证两种互斥模式下的工具栏与表单显隐规则。
3. **实时联动与约束验证**：
   - 修改发射速率、锥角、初速度、重力、混合模式、尺寸/颜色曲线可实时驱动中央 3D 视口。
   - 切换为 `Once` 模式且粒子生命周期越过 `duration_ticks` 时触发内联截断校验，阻止非法 Apply。
   - 修改 `Resources` 贴图槽位时触发资源闭包变更提示，体现“应用后由 Host 重载快照”的边界。
