# Cell 渲染工作台交互设计

- 状态：review
- 更新时间：2026-10-05
- 目标平台：Cell Desktop；本轮以本机网页原型表达 EUI 的布局与交互。
- 目标窗口：1440 × 900；紧凑布局覆盖 980 × 680。
- 对应方案：[架构设计](../../../docs/architecture/path-tracing-upgrade-design.md)与[实施计划](https://github.com/wxohyer/cell/blob/92fdd4a8417a2a6cf4fa816f6df1a68f6a500772/docs/development/path-tracing-implementation-plan-2026-10-05.md)。

## 查看原型

原型源码在 [prototype](prototype/package.json)。从该目录运行：

```bash
npm ci
npm run dev
```

本机地址为 [http://127.0.0.1:3040](http://127.0.0.1:3040)。服务只监听 loopback。
模型与 HDR 使用本机 `/Volumes/App/Github/3d-demo-data` 的固定样本；Rover 使用 Arena 已解压缓存。
素材只读，未随原型复制或分发。Draco 解码器使用 npm 中 Three.js 自带的本地文件。

## 这版交互

顶栏管理资源、配方、任务和导出；左侧区分模型与场景，并展示预览层级；中央使用同一相机；
右侧按对象、场景、输出组织。参数密度比参考更紧凑，常用设置直接可见，高级层可展开。

- 模型／场景选择、搜索、聚焦、视角与网格；面数从加载后的几何实际统计。
- 8 个工作室灯组与 8 个展示方案；环境照明、背景可见和接地天空盒分别控制。
- 21 个材质预设、常用 PBR 参数与高级参数分组；临时覆盖可恢复来源材质。
- 出图／图标／烘焙页签、参数快照导出、最多 32 项的任务流程演示。
- 弹窗支持 Escape、Tab 焦点约束与触发按钮焦点恢复；模型显示具有独立键盘按钮。
- 设计说明以侧栏打开，适合对照交互规则。

预览使用真实 GLB／HDR 与 Three.js 实时 WebGL。光追模式属于布局设计；Rover 可查看已有
Cell 光追输出，参数变化不会假装重新计算了光追。正式 GPU 队列、材质作者 Command、贴图接线、
景深／Bloom、烘焙与项目发布按 RT0–RT9 接入。

配方导出包含已接线参数、实际相机位置与 target、镜头参数和图标选项；该文件是设计快照，
不是正式 `cell.render_job_snapshot`。本机图片选择目前只记录名称。场景暂以拟合相机预览，
来源相机选择在正式 RT2 中接入。

## 现场参考

2026-10-05 使用 Computer Use 操作用户已打开的 Chrome DropMesh：查看展示台、8 灯组、环境
开关、输出、光追设置、材质与 21 个预设；切换 HDR 模式后撤销，最终恢复实时预览与无缝影棚。
没有修改材质数值、删除对象或上传文件。

| 截图 | 内容 |
| --- | --- |
| [展示台](reference/dropmesh-stage.png) | 8 方案、组件参数与自适应构图 |
| [灯组](reference/dropmesh-lighting.png) | 8 工作室预设 |
| [环境](reference/dropmesh-environment.png) | HDR、背景可见与 Grounded Skybox |
| [材质](reference/dropmesh-material.png) | 常用参数与贴图 |
| [材质预设](reference/dropmesh-material-presets.png) | 分类与可继续编辑的外观起点 |
| [输出](reference/dropmesh-output.png) | 相机与共享色彩设置 |
| [光追设置](reference/dropmesh-trace-settings.png) | 采样、降噪与高级设置 |

原型类型检查和生产构建通过；独立代码审计修复了缺 Draco、资源释放遗漏、展台支撑高度、
背景旋转／强度不同步和参数导出遗漏。内置浏览器对本机地址仍因管理员安全策略核验失败而
拒绝访问，**原型实际视觉、最终 GLB／HDR 画面与键盘流程尚未验收**。
构建仍有本机文件读取造成的 Next.js tracing 范围警告；该原型只作本机使用，没有部署。
