# 基础 PBR 参数作者操作验收

基线 `5b6e4d21`；仅 `scene_editor` 后端边界，不包含正在实施的 Inspector。

## 实现

正式操作 `material.pbr_parameters_set` 与共享 `prepare_material_action` 使用现有 ProjectSession。
精确身份、作者与项目版本、权限、完整 Diff、无变化零事务均由同一入口校验。
linear 参数保留 f64；不可精确表示的整数拒绝，emissive 可大于 1。
参数修改保留有序纹理绑定、精确 pin、像素 Blob、alpha 与双面。
请求在分配大 JSON 前限制语义树，并以有界计数 Writer 核对实际编码预算。

## 验证

- scene_editor 全包 185 项通过（最后预算及整数校验调整前）。
- 最终基础参数纯校验 5 项通过；其中新增整数精度回归。
- 真实 Desktop 项目事务 1 项通过；精确纹理 pin／像素保存重开 1 项通过。
- 最终 wasm32 编译、受影响文件 rustfmt、diff 检查通过；499 份 Markdown 检查通过。这里只证明共享后端编译。
- Draft 等价、实际 Native 控件、渲染结果与 Web 浏览器仍由后续 Inspector 阶段验收。

项目集成实际验证准备／丢弃计划不写、无变化零历史、确认一次事务、旧计划冲突、
Undo／Redo、保存、可写重开再编辑和只读拒绝。
现有 DesktopProjectSession 重开后 Undo／Redo 栈为空；本改动保持该既有边界，
不新增独立历史。保存正文、绑定 pin 与像素 Blob 重开一致。

完整原始日志与检查清单在 `/Volumes/App/codex/Cell-raytrace-qa/rt5/material-actions`。
后端审查发现整数转 f64 精度损失，已修复并新增回归。
本阶段尚无高级扩展，不能声明 feature-off 高级字段保存／重开通过。
