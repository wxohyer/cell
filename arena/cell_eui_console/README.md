# Cell EUI Console

`cell_eui_console` 是正式 `cell_console::ConsoleSession` 的桌面 EUI 验证入口。它使用
`eui_components` 提供的工作区壳、日志视图和统计浮层，验证
本地单会话的命令、历史、搜索、过滤、补全、变量浏览、类型化编辑和任务进度，不建立
第二套 Control 语义。

当前视觉稿见
[Console 工作台 v2 · UE 风格](../../design/products/cell-eui-console/screens/console-workspace-v2-ue.svg)，
设计取舍与验收标准见
[v2 说明](../../design/products/cell-eui-console/screens/console-workspace-v2-ue.md)。

## 运行

```bash
cargo run --locked -p cell_eui_console
```

常用操作：

- <code>~</code> / <code>`</code>：打开或关闭 Console Popup；
- `Esc` 或点击遮罩：关闭 Console Popup；
- `Enter`：执行命令；
- `Tab`：接受当前补全；
- `↑` / `↓`：浏览补全或命令历史；
- 在 Output Log 中拖动选择文本，使用 `Command/Ctrl+C` 复制；
- Output Log 获得焦点后，使用 `Command/Ctrl+A` 选择全部过滤结果；
- 点击左侧变量：在右侧 Inspector 中查看并编辑；
- 点击“清空”：清空当前 Console 输出。

示例命令：

```text
render.fov
render.fov 75
render.force_wireframe true
render.force_wireframe false
ui.export_obj
ui.export_obj "exports/ui/topology-check.obj"
ui.export_gltf
ui.export_gltf "exports/ui/blender-check.gltf"
render.reload_shaders
console.echo hello Cell
describe app.fps_limit
stat fps
stat drawcalls
stat all
stat none
```

`stat fps` 和 `stat drawcalls` 使用 UE 风格的再次执行切换，也支持显式的
`stat fps on|off`、`stat drawcalls on|off`。浮层显示真实重绘间隔、Host CPU 帧耗时、
EUI Renderer 实际提交的 Draw Call，以及当前 GPU UI Mesh 的顶点、索引、primitive
区段和提交三角形数。显示值每 250 ms 更新一次，采样仍按渲染帧进行。

`stat scene` 当前明确返回 unavailable；本 Arena 没有场景资源 Provider，因此不会用
模拟数字冒充场景资源统计。

### 导出当前 UI Mesh

`ui.export_obj [path.obj]` 将执行命令时的当前帧 EUI Mesh 导出为 Wavefront OBJ，供
Blender 检查三角形拓扑。不传路径时写入工作目录下的
`exports/ui/current-ui.obj`；重复执行会覆盖该生成文件。相对路径以进程工作目录为基准，
包含空格的路径需要使用引号。默认 `exports/ui/` 下的输出是本机生成物，不进入版本控制，
也不是运行输入或测试夹具。

导出内容包含普通 UI 顶点、索引和渲染时展开的字形四边形；Console 会回显绝对路径、
顶点数、三角形数和字形四边形数。OBJ 保留 EUI 的二维坐标约定：`Z = 0`，Y 轴向下。
该命令属于桌面前端诊断能力，不注册进 `cell_core::control`，也不会赋予远程客户端任意
文件写入能力。

`ui.export_gltf [path.gltf]` 面向 Blender 场景还原。不传路径时写入
`exports/ui/current-ui.gltf`。它不会使用合批后的单一 Mesh，而是把当前活动 Widget Tree
导出为 glTF 节点：每个有绘制输出的控件对应一个 Mesh，纯 Layout 控件保留为空节点，
父子关系保持不变，节点统一命名为 `类型_UUID`。

同目录还会生成 `.bin`、烘焙外观贴图、字体图集和图片图集。glTF 的 `TEXCOORD_0`
用于烘焙外观，原始 EUI UV 保存在 `TEXCOORD_1`；原始颜色、Shader mode/data 和裁剪区域
保存在 `_EUI_*` 自定义顶点属性与 glTF extras 中。Blender 直接导入 `.gltf` 即可查看
层级、空节点、独立网格和接近当前帧的 UI 外观。OBJ 命令仍保持合批后单 Mesh 的原有
语义，适合只检查最终提交拓扑。

## 当前边界

- 仅桌面本地目标；不包含远程连接和 Web 生命周期。
- 异步任务展示进度，但当前 Control 协议不提供取消操作。
- 任意实时 `stat` 分组开启时，Arena 会请求连续重绘；全部关闭后恢复事件驱动。
- 输出上限为 2048 行；`eui_components::LogView` 内建 ScrollView，只绘制当前可见行，选择与复制不会
  展开为逐行输入控件。
- `eui` 只拥有通用控件；`eui_components` 拥有可复用组合控件；Console 会话、命令、
  Control 和统计采样仍保留在本 Arena。

## 验证

```bash
cargo test --locked -p cell_console -p cell_eui_console
cargo run --locked -p cell_eui_console
```
