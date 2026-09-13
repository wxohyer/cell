# 中央材质预览器

材质资源双击后作为独立文档页在 Cell Editor 中央打开，同一资源复用同一页签。
单击仍选中资源并查看属性。预览以资源的已保存版本及其授权纹理依赖为输入。

## 预览内容

- 默认 UV 球体，可选择圆柱或项目中已保存的 Model。
- 工具栏的“导入模型”复用已有 glTF/GLB 导入命令；导入后的模型出现在选择列表。
- 固定双灯工作室、真实不透明地面、PBR 参数与五种贴图；材质也可为 Unlit 或 MatCap。
- 左键拖动旋转，右键拖动平移，滚轮缩放；支持适应视图、地面开关、曝光和失败重试。
- 每个页签保留自己的相机、模型选择与曝光。自定义模型保留自身节点变换，全部主体表面
  临时使用当前材质；地面使用独立的中性材质，取景只计算主体。

灯光使用当前 renderer 的材质预览档案，尚无 IBL 或投影阴影。此页查看材质，不编辑材质参数。
自定义模型通过项目导入后使用，不能通过任意本地路径绕过资源读取权限。

## 权威与生命周期

预览形状、灯光、相机、地面与曝光是临时视图状态，不创建 Scene、Material 或 Model 资源，
不改变项目 Revision、dirty 或 Undo/Redo。导入模型仍属于作品修改，复用现有
Project Command → Domain Adapter → Transaction；只读项目禁用导入，但允许查看预览。
输入沿 ImageViewport 和 EUI 控件的设备无关意图进入预览状态。

控制器只保留一个活动材质组合。读任务以项目、材质/模型精确版本、ProjectRevision 和
generation 为键；切换后消费旧回执但不回填，读取失败保留错误并由用户显式重试。
描述预算每份 8 MiB、来源 64 MiB、最多 128 资源和 256 块；模型选择列表最多 2048 项。
切走页签释放来源快照、大块 GPU 资源与目标；非活动分屏显示加载提示，激活时按保留的视图设置重建。

GPU 复用窗口设备与 encoder，同尺寸目标复用。最长边 2048、保持宽高比，主体最多 1024 draws，
地面另占一项；几何和贴图各 64 MiB、解码 128 MiB，颜色/深度/HDR 目标分别最多 16/16/32 MiB。
资源和设备错误清除当前图像并显示在该页，不改变 Scene 作者编辑的错误状态。

## 验证入口

```bash
cargo test --locked -p cell_editor --lib material_preview -- --test-threads=1
cargo test --locked -p cell_editor --lib gpu_studio_renders_shapes_floor_reuses_target_and_clears_failed_image -- --ignored --nocapture
cargo check --locked -p cell_editor --target wasm32-unknown-unknown
```

回归覆盖几何法线/UV/绕序、地面与主体取景、自定义变换和完整身份、读取中切换与只读重开，
以及中央页签的球体/圆柱/自定义模型选择不产生作品历史。
显式 GPU 回读生成 `/tmp/cell-material-studio-{sphere,cylinder,no-floor}.png`，与实际窗口验收分别记录。

## 2026-09-13 验证记录

- 材质专项：10 passed，1 个显式 GPU 用例默认 ignored；页签回归：11 passed。
- Select 长名称单行裁剪及原有键盘/选择回归：8 passed；完整名称仍保留在列表及辅助功能值中。
- Apple M4 / Metal 上显式 GPU 用例：1 passed，覆盖球体、圆柱、地面切换、目标复用及失败清图。
- Desktop 最终构建与 `wasm32-unknown-unknown` 编译通过；Web 浏览器交互未在本轮验收。
- 独立临时项目的真实 Desktop 窗口确认双击材质球打开中央页签、默认球体、圆柱与已导入
  自定义模型切换、旋转/缩放/适应、地面开关、曝光以及两材质页签的设置独立保留。
  自定义模型使用当前材质，长模型名称不越出工具栏；导入选择器打开后取消正常。
- 上述查看操作前后临时项目的持久 generation 均为 4；只读重开由控制器测试覆盖。

原始验证日志保存在本机 `/tmp/material-previewer-*.txt`；GPU PNG 是实际渲染回读，
原生窗口验收通过独立的 `Material Preview.app` 执行。
