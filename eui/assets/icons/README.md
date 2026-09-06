# 公共图标迁移导航

本目录原有的 40 个 SVG 已迁入独立的 [Cell 图标包](../../../icons/packs/cell/manifest.json)，
按类别存放在 `icons/packs/cell/assets/`。运行时源、清单与生成的稳定引用统一由
[`cell_icons`](../../../icons/README.md) 管理；这里仅保留迁移说明。

调用方使用 `IconRef` 或生成常量，例如 `cell/actions/save` 或
`cell_icons::builtin::actions::SAVE`，并由应用显式注册内置包。不要再通过旧路径
`include_str!` 加载 SVG，也不要从设计目录加载或向应用目录复制这些共享源。

旧 `Icon::from_svg`、`TreeNodeIcon::Svg` 等代码 API 保留兼容；旧资源文件路径不保留
副本。兼容入口仍采用原有 SVG 实现，不具备新注册光栅路径的完整支持范围和资源预算。

这批资源来自 Cell 自有设计，许可证、来源、颜色模式、默认尺寸与变体以新包清单为准。
[设计快照](../../../design/components/cell-icon-system/README.md)用于视觉评审与历史追溯；
新设计批准后进入正式图标包，源修改只维护正式包，不要求双写快照。
