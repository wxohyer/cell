# Scene 显示设置

场景视图右上导航器下方的“显示设置”是可收起、内容可滚动的本地工具区域，沿用 Model / Material
预览的深色控件和同一渲染后端。它不保存场景正文，不发起作品 Command，也不改变动画或运行时钟。
每个 Scene 文档的 `ScenePreview::display_request` 是这一组视图偏好的唯一来源，控件只投影该值。

## 控件与实际能力

- 预设：Edit Fast、Edit Preview、工作室预览、高档工作室。高档工作室一次请求高档 PBR、工作室灯光、IBL 和方向光阴影，不显示环境背景；适合检查无自带灯光的金属模型。与 PathTrace 比图时需另行匹配同一环境和灯光。
- 质量：低关闭边缘抗锯齿，标准开启显示边缘抗锯齿，高档再为受光 PBR 启用高光过滤；有 IBL 时还补偿粗糙金属反射的能量损失。单独切质量不更换光源、不开关 IBL。
- 着色：纯色、无光照纹理、PBR。非 PBR 时光照、曝光、环境与阴影控制禁用，解析器仍保留请求与实际值的区别。
- 直接光：场景灯光、工作室灯光、关闭。新建 Scene 视图默认使用工作室灯光，显式选择 Edit Preview 则使用场景灯光；缺少方向光时明确报告，绝不添加或冒充作者灯光。
- 工作室强度：只影响固定工作室灯组。场景灯光的作者强度不被此控件更改。
- 曝光：-4 到 +4 EV，复用资产预览的 `2^EV` 转换。
- 环境：IBL 开关、强度、角度和背景开关；使用既有 `StudioEnvironment`，不新增环境资源格式。
- 阴影：方向光阴影开关；质量映射到 512 / 1024 / 2048。状态直接查询 R18 后端，区分无方向光、没有投影/接收物体、预算或设备限制。

Bloom、未实现的调试模式及其它光源阴影不提供虚假的开关。

## 接线与数据准备

EUI `UiAction` 在 `scene_display` 中转换为 `DisplayIntent`，数值先验证，再更新临时显示请求。
`EditorDocuments::scene_display_action` 返回新的资源需求；组合根沿已有
`ProjectController::set_scene_resource_demand` 路径更新可取消的读取，不写作品 revision。

Model / Material 的 `ShadingSettings`、工作室灯组和 `StudioEnvironment` 被继续复用。
`DisplayRequest` 增加工作室灯强度、环境强度和角度三个纯视图字段；解析器统一校验范围，
`ResolvedRenderPlan` 的旧入口与预算入口应用同一组参数。环境强度为 0 和关闭 IBL 是不同请求。

显示资源尚未准备好时面板提示保留原画面。切曝光或环境角度只改变显示参数；切 PBR/纯色
可能改变贴图需求。两者都不推进动画、重置播放位置或建立独立作者状态。

相关：[显示策略](../../../render/docs/view-policies.md)、[方向光阴影](../../../render/docs/directional-shadows.md)、
[渐进场景显示](progressive-scene-display.md)和[输入与作品权威](../../../docs/architecture/editor-interaction-command-contract.md)。
