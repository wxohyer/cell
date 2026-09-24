# Cell Blueprint 开发说明

本页描述 `cell_blueprint` 当前的内部边界和功能变更验收要求。当前能力概览与运行命令
见上级 [`README.md`](../README.md)。

## 结构

```text
app/cell_blueprint/
├── input.ron        # Input Context、Action 与设备绑定
├── src/
│   ├── lib.rs       # 公共启动入口
│   ├── main.rs      # 桌面入口
│   ├── runtime.rs   # 平台生命周期、surface、输入与帧调度
│   ├── ui.rs        # 应用界面组合与交互
│   ├── shape.rs     # 节点、Pin 和连线表现
│   └── layout.rs    # 编辑器区域布局
├── index.html
└── Trunk.toml
```

平台无关的图状态位于 `blueprint_editor`，运行语义位于 `blueprint`。

## 状态流

```text
winit / browser event
    -> InputManager 平台适配
    -> 唯一 InputFrame
    -> UI 命中与命令
    -> BlueprintEditor 状态
    -> compile_runtime_graph
    -> blueprint::Graph
    -> FlowExecution
    -> UI 消息与运行状态
```

`BlueprintUi::apply_input` 按 `UiInputFrame::events()` 顺序消费指针与标题编辑，
业务 Action 查询仍用于画布手势及运行命令。

不得在执行按钮中绕过 `BlueprintEditor` 运行固定 sample graph。

## 编辑器与 Shape

- 节点位置、选择、连接和属性的权威状态位于 `BlueprintEditor`。
- `shape.rs` 根据状态生成节点、Pin 和贝塞尔连线，不保存另一份节点模型。
- `layout.rs` 只计算工具栏、面板、画布和状态栏区域。
- `ui.rs` 把输入意图转成编辑器操作，不实现运行时节点语义。

## 运行时

- 数据和执行线在编译阶段转换为 `blueprint::Graph`。
- Branch 只推进选中的执行分支。
- Delay 使用可恢复状态逐帧推进，不阻塞桌面事件循环或 wasm 主线程。
- 终止操作可以丢弃当前 FlowExecution；更一般的外部异步任务需要独立取消协议。

## 平台规则

- macOS 优先支持双指平移和以指针为锚点的捏合缩放。Blueprint 业务代码只查询
  `InputFrame` 中的语义 Action，不直接匹配平台事件。
- Action 名称由 `controls.rs` 集中导出，设备绑定在 `input.ron` 中声明。配置通过
  `include_str!` 嵌入二进制并由 `InputConfig::from_ron_str` 校验，桌面和 Web 使用同一份
  配置且不依赖运行时文件系统。
- 布局和输入统一使用逻辑像素；字体图集按窗口设备倍率栅格化，GPU 网格在物理像素中
  保持与逻辑布局一致的间距。画布缩放必须以同一倍率缩放节点文字、Pin、圆角和描边。
- 鼠标中/右键拖动和滚轮作为通用回退。
- 桌面专属 API 使用 `cfg(not(target_arch = "wasm32"))` 隔离。
- Web 分支不得阻塞浏览器主线程或直接调用桌面文件系统 API。

## 变更验收

逻辑修改至少运行：

```bash
cargo fmt --all -- --check
cargo test -p blueprint_editor -p cell_blueprint
cargo check -p cell_blueprint
```

影响共享 Web 代码时还应运行：

```bash
cargo check -p cell_blueprint --target wasm32-unknown-unknown
```

布局、字体、触控板、拖线和执行反馈需要实际启动目标应用检查。报告中分别说明自动化
测试、桌面运行和浏览器运行结果。

## 当前限制

- 图要求唯一 BeginPlay 入口。
- 编译器拒绝执行输出多目标、缺失必需输出和可达执行环。
- 持久化、通用复制粘贴、断点 UI 和完整异步取消仍需独立设计后再实现。
