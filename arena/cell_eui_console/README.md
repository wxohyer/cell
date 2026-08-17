# Cell EUI Console

`cell_eui_console` 是正式 `cell_console::ConsoleSession` 的桌面 EUI 验证入口。它验证
本地单会话的命令、历史、搜索、过滤、补全、变量浏览、类型化编辑和任务进度，不建立
第二套 Control 语义。

当前视觉稿见
[Console 工作台 v2 · UE 风格](../../design/products/cell-eui-console/screens/console-workspace-v2-ue.svg)，
设计取舍与验收标准见
[v2 说明](../../design/products/cell-eui-console/screens/console-workspace-v2-ue.md)。

## 运行

```bash
cargo run -p cell_eui_console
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

## 当前边界

- 仅桌面本地目标；不包含远程连接和 Web 生命周期。
- 异步任务展示进度，但当前 Control 协议不提供取消操作。
- 任意实时 `stat` 分组开启时，Arena 会请求连续重绘；全部关闭后恢复事件驱动。
- 输出上限为 2048 行；专用输出视图只绘制当前可见行，选择与复制不会展开为逐行输入控件。
- `eui` 继续只拥有通用控件和焦点能力，Console 业务组合保留在本 arena 项目。

## 验证

```bash
cargo test -p cell_console -p cell_eui_console
cargo run -p cell_eui_console
```
