# EUI 公共图标资源

这里保存由多个 Cell 应用共同使用的运行时 SVG 图标。应用通过 EUI 图标能力加载这些
资源，不应从 `design/` 目录读取视觉稿，也不应在各自的 `app/*/assets/` 中复制同名图标。

## 资源信息

- 来源：Cell 小图标系统 v1；
- 设计快照：[`../../../design/components/cell-icon-system/`](../../../design/components/cell-icon-system/README.md)；
- 格式：SVG，24 × 24 `viewBox`；
- 着色：路径使用 `currentColor`，由 Widget 状态和 EUI Theme 决定最终颜色；
- 第三方许可证：无，当前图标为 Cell 项目自有设计；
- 平台：Desktop 与 Web 共用同一份 SVG。

## 目录规则

- 文件名使用描述动作或语义的 kebab-case，例如 `folder-open.svg`、`step-over.svg`；
- 这里只接收两个及以上应用会使用的通用图标；编辑器专属或一次性图片留在对应应用；
- 不在 SVG 内写死 Hover、Accent、Danger 等状态色；
- 修改图标时同步更新设计快照，并在 16、20、24 px 与高 DPI 下检查轮廓；
- 新增第三方资源必须在此记录来源和许可证。

当前目录包含 Cell 小图标系统 v1 的 39 个已批准 SVG，以及三个编辑器共同使用的
`project-identity-thumbnail.svg`。资源目录已经建立，但将图标注册为
稳定的 EUI 公共 API、预加载或打包清单属于后续实现，不在本次目录整理范围内。
