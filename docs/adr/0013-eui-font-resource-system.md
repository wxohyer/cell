# ADR-0013：EUI 统一字体资源系统

- 状态：Accepted
- 日期：2026-08-19

## 背景

EUI 曾由 `FontAtlas::default()` 直接嵌入 SimSun，并由各应用重复 `include_bytes!` 同一
文件。字体注册、匹配、文本布局、栅格化和 atlas 缓存集中在一个类型中；Widget 的布局
测量还使用独立静态 atlas，可能与 Scene 的实际绘制字体不同。

## 决策

1. `FontDatabase` 管理 face 和来源，`FontManager` 管理字体族、语义角色和 fallback。
2. Desktop 系统字体通过字体族查询发现，不在 Cell 源码中保存系统字体路径。
3. 解析顺序为应用显式字体、系统 UI、系统 fallback、Cell 内置 fallback。
4. SimSun 保留为最终内置 fallback，不再是唯一默认字体来源。
5. Scene 的布局测量和绘制共享同一个字体资源上下文。
6. `FontAtlas` 到 WGPU 的 R8 纹理接口保持不变。
7. Web 不扫描系统文件；应用字体和内置 fallback 保证 WASM 可启动。
8. 字体注册、匹配和缺失字体使用 `Result` 或明确状态，不以 panic 作为正常路径。

## 后果

- EUI 增加 native-only `fontdb` 依赖作为系统字体发现适配器。
- Theme 提供语义 Typography Token，声明式 Label 支持 CSS-like `font-family`。
- 应用和示例不再直接引用 EUI 内置字体文件。
- 第一阶段 fallback 不等价于完整 shaping；复杂文本能力在后续文本布局层增加。
