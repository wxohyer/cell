# 编辑器前端

`frontend/` 将作品数据呈现为编辑界面、资源浏览器和预览，并把用户意图交给宿主。
领域规则在 `editor/`，作品状态与历史在 ProjectSession，共享运行能力在 Player。
这里没有独立应用入口，由 [Cell Editor](../app/cell_editor/README.md) 组合运行。

## 项目索引

| 项目 / Cargo 包 | 作用范围 | 最先阅读的核心类型或入口 |
| --- | --- | --- |
| [blueprint](blueprint/README.md) / `blueprint_editor_frontend` | 蓝图画布、节点属性、函数/变量、组织视图及调试展示 | `BlueprintDocument`、`BlueprintViews`、`BlueprintNodeInspector` |
| [ui](ui/README.md) / `ui_editor_frontend` | UI 画布、组件库、层级、属性、事件入口和作者预览 | `UiDocument`、`UiAuthorViews`、`LayoutPreview`、`UiWidgetInspector` |
| [scene](scene/README.md) / `scene_editor_frontend` | 场景作者视图、层级、属性、相机和 Gizmo 交互 | `SceneDocumentView`、`SceneUi` |
| [asset_preview](asset_preview/README.md) / `asset_preview` | 资源预览、材质/特效/渲染配方界面和缩略图 | `PreviewDocument`、`MaterialDefinitionInspector`、`ThumbnailCoordinator` |
| [resource_browser](resource_browser/README.md) / `resource_browser` | 资源动作路由、目录查询投影和浏览视图状态 | `BrowserProjectPort`、`BrowserProjection`、`dispatch` |
| [shared](shared/README.md) / `editor_ui_shared` | 前端注册、模板、稳定字段行和共用交互适配 | `EditorModuleRegistration`、`TemplateInstance`、`InspectorController` |
| [scene_view](scene_view/README.md) / `scene_view` | Scene 与 Prefab 共用的只读 3D 呈现与交互草稿 | `ScenePreview`、`SceneInteraction` |
| [effect_runtime](effect_runtime/README.md) / `effect_render_shared` | 兼容旧依赖入口，重导出 Player 特效准备能力 | `cell_player::scene::effect_render` |

各项目 README 列出功能模块、核心结构体/枚举/trait 及所在文件，专题文档补充细节。

## 共同边界

- **前端拥有**选择、面板状态、焦点、可丢弃的展示缓存和未确认交互草稿。
- **领域层拥有**作品格式、领域校验及命令规划；前端不能另建作品正文或 Undo 权威。
- **Host 拥有**项目会话接入、Workbench、跨模块路由、平台 I/O 和 GPU 提交。
- **修改作品**经过统一 Project Command；连续操作先更新 Draft，确认后一次命令，取消不写历史。
- **预览与运行**复用共享转换及 Player；作者侧占位和视图适配不能变成第二套运行规则。
- **共享 UI**由 EUI 和 `eui_components` 提供；领域规则不下放到通用 Widget。

四类 Inspector 的字段入口、行挂载和回显路径见[属性投影](../docs/architecture/editor-projection-invalidation.md)。
强制约束见[输入、命令与作品权威契约](../docs/architecture/editor-interaction-command-contract.md)。

## 目录内的直接依赖

下表只列 `frontend/` 内的正常 Cargo 依赖，不混入测试依赖或宿主调用关系。

| 调用方 | 直接依赖的前端包 |
| --- | --- |
| `blueprint_editor_frontend`、`ui_editor_frontend` | `editor_ui_shared` |
| `scene_editor_frontend`、`asset_preview` | `editor_ui_shared`、`scene_view`、`effect_render_shared` |
| `scene_view` | `effect_render_shared` |
| `resource_browser`、`editor_ui_shared`、`effect_render_shared` | 无 |

Scene 与资源预览复用 `scene_view`，Blueprint 与 UI 的高层前端保持独立。
目录外的领域、控件、渲染和平台依赖见各包入口与 Cargo 配置。应用级离屏渲染偏好见 [Editor 系统设置](../app/cell_editor/README.md#系统设置)。

## 修改与验证

界面布局从各模块 `ui/*.eui.xml` 和 CSS 入手，行为从对应核心类型及领域入口入手。
XML 统一两空格缩进、按元素层级换行，保留属性、文本、实体及顺序。

```bash
python3 scripts/check_environment.py
python3 scripts/check_docs.py
git diff --check
```

Rust 修改另做格式与受影响包测试；模板修改验证正式解析和构建，
交互或作品能力修改再做实际应用、确认/取消与保存重开验收。
具体命令见各项目和[验证矩阵](../docs/development/build-and-test.md#验证矩阵)。
