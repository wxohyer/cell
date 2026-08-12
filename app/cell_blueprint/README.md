# cell_blueprint

这是一个面向桌面端与 Web 端的最小可执行蓝图编辑器。应用使用工作区现有的 `winit + wgpu + eui + render` 技术栈，并接入 `blueprint` 执行器。

## 目标

- UE5 Blueprint 风格的无限画布、分级网格与类型着色连线。
- 节点选择、拖动、从节点库拖放添加、端口拖线连接。
- macOS 触控板双指平移和捏合缩放，并兼容鼠标中/右键拖动画布与滚轮缩放。
- 顶部执行/终止控制，执行按钮会从 BeginPlay 沿执行 pin 运行 Branch、Delay 和 PrintString，同时按需计算数据节点。
- UE 风格 Print String 节点支持屏幕/日志开关、文字颜色、显示时长和 Key 替换，并在画布左上角显示定时消息。
- `Format Text` 默认带一个字符串参数 Pin，可从属性面板用 `+` 按需增加参数，并以 `{0}`、`{1}`… 占位符替换；`Append` 用于串接两个字符串。
- Pin 与连线遵循 UE 类型配色：执行白、Boolean 深红、Float 绿、String 洋红、Color 蓝、Name 淡紫；已连接 Pin 实心，未连接执行 Pin 显示空心箭头。
- 右侧已接入 `eui::DetailsPanel`（底层为 `Inspector`），支持修改标题、启用状态、节点
  位置及不同节点类型的默认值；Print String 还可编辑输出目标、时间、颜色和消息 Key。
- 同一套编辑状态和渲染代码支持桌面端与 WebAssembly。
- 桌面端使用共享前后台帧调度：前台限帧，失焦时降帧并继续推进 Blueprint 时钟，遮挡或系统挂起时暂停 GPU 工作，恢复时安全重绘；wasm 继续使用浏览器帧调度。

## 目录结构

- `src/lib.rs`：公共启动入口。
- `src/main.rs`：桌面端入口。
- `src/runtime.rs`：winit 生命周期、WebGPU surface 与跨平台输入适配。
- `src/ui.rs`：编辑器界面组合、命中测试与应用交互。
- `src/shape.rs`：节点、端口、贝塞尔连线的 UE 风格 Shape 绘制层。
- `src/layout.rs`：工具栏、左右面板、画布和状态栏布局。
- `../../editor`：平台无关的画布变换、节点图、连接规则和运行状态。
- `index.html`：Web 端全屏 Canvas 容器。
- `Trunk.toml`：Web 端 Trunk 构建配置。

## 当前交互

| 操作 | 结果 |
| --- | --- |
| 触控板双指滑动 | 平移画布 |
| 触控板捏合 | 以指针位置为锚点缩放 |
| 鼠标中键/右键拖动 | 平移画布 |
| 鼠标滚轮 | 缩放画布 |
| 拖动节点 | 移动节点 |
| 从输出端口拖到输入端口 | 按类型规则创建连接 |
| Alt + 左键点击端口 | 断开该端口上的全部连接 |
| 从左侧节点库拖到画布 | 添加并选中新节点 |
| 点击右侧标题输入框 | 编辑标题，Return 保存，Escape 取消 |
| Space / 顶部“执行” | 执行示例蓝图 |
| Escape / 顶部“终止” | 取消当前操作或终止执行 |
| 0 / “适应视图” | 重置画布视图 |

## 运行方式

### 桌面端

```bash
cargo run -p cell_blueprint
```

### Web 端

先安装目标：

```bash
rustup target add wasm32-unknown-unknown
cargo install trunk
```

然后运行：

```bash
cd app/cell_blueprint
trunk serve --open
```

## 验证

```bash
cargo test -p editor -p cell_blueprint
cargo check -p cell_blueprint
```

如已安装 wasm target，还可运行：

```bash
cargo check -p cell_blueprint --target wasm32-unknown-unknown
```

## 技术约束

1. 当前项目必须保持跨平台设计：同一套逻辑应支持桌面和 Web。
2. 需要优先复用现有工作区中的 `blueprint`、`render`、`eui`、`doc` 等模块，而不是在应用层重复实现底层能力。
3. 新增功能需保持 `cfg(target_arch = "wasm32")` 兼容逻辑，以避免浏览器环境无法编译。
4. 任何 UI 更改都应以最小状态管理和明确模块分层为前提，避免直接在入口文件堆积逻辑。

## 后续开发建议

### 1. 蓝图数据模型

当前 UI 图模型位于 `editor`，运行时图模型位于 `blueprint`。编译层支持浮点、加法、乘法和打印数据，以及 BeginPlay、Branch、Delay 控制流；下一步应扩展：

- 完善事件流与数据流的共同执行语义
- 增加图版本、序列化与迁移

### 2. 编辑器 UI

继续复用 `eui` 与当前 Shape 层：

- 框选、多选、复制粘贴和删除
- 右键菜单与节点搜索
- 可折叠分类和节点库检索
- 属性输入控件接入 `eui::TextInput` / `InputNumber`

### 3. 运行时与调试

当前执行按钮会编译并运行可视图中的数据流和显式控制流。Delay 由逐帧推进的可恢复状态机调度，不阻塞桌面事件循环或 wasm 主线程。后续应增加：

- 长任务取消令牌
- 运行/暂停/真正的异步停止控制
- 日志面板和节点执行高亮
- 断点与单步
- 值面板

### 4. Web 兼容策略

当新增功能依赖平台 API 时，遵循如下策略：

- 先用 `cfg` 分离桌面和 Web 实现。
- Web 环境优先使用 `wasm-bindgen` / `web-sys`。
- 不要直接引用非浏览器可用的桌面 API。

## 推荐开发顺序

1. 添加保存/加载和撤销/重做。
2. 接入取消令牌和节点状态高亮。
3. 完善框选、快捷键和右键节点搜索。
4. 做桌面端与 Web 端的自动化交互回归。

## 当前边界

MVP 已具备完整编辑器壳层和基础交互。执行工具栏要求唯一的 BeginPlay 入口，并沿执行线运行 Branch、Delay 和 PrintString；缺失必需输出、多入口、单个执行输出连接多个目标或可达执行环会在编译阶段报错。终止按钮可丢弃正在等待 Delay 的运行状态；更通用的长任务仍需要取消令牌。
