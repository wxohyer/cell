# Cell Blueprint 开发说明

## 目标

本说明用于指导后续 Codex 在 `app/cell_blueprint` 中进行功能性开发，确保新增能力符合 Cell 工作区的整体架构和跨平台要求。

## 项目定位

`cell_blueprint` 是一个最小蓝图编辑器应用，目标是：

- 作为桌面端启动入口
- 作为 Web 端 wasm 启动入口
- 作为后续蓝图编辑器、节点执行器和调试面板的统一入口项目

## 当前 MVP（2026-08）

`cell_blueprint` 已从启动骨架升级为可执行编辑器：

- UE5 风格暗色画布和 GPU 分级网格
- 画布平移、缩放和以指针为锚点的缩放变换
- macOS 双指滚动平移、捏合缩放；鼠标中/右键拖动和滚轮作为兼容操作
- Shape 层统一绘制节点、端口、选中发光与类型着色贝塞尔线
- 节点选择/拖动、节点库拖放、端口拖线和连接类型检查
- UE 风格 Alt + 左键点击端口断开该端口全部连线
- 顶部执行/终止工具栏、右侧可编辑属性面板、底部状态反馈
- BeginPlay、Branch、Delay 和 PrintString 的显式执行 pin 编译与逐帧运行
- Print String 的屏幕/日志路由、颜色、显示时长与同 Key 消息替换
- Format Text 的可变字符串参数 Pin（`{0}`、`{1}`…）与 Append 字符串串接
- 第一阶段数据节点：Boolean、Integer、Float、String、Text、Name、Color、Vector 与 Object；Pin 颜色按类型区分，Object 当前为运行时对象引用标识符
- 桌面窗口统一通过 `render::FrameScheduler` 限制前台帧率；失焦时降到低帧率继续推进 Blueprint 时钟，完全遮挡或系统挂起时才停止 UI 重建、GPU 上传和 surface present，恢复时从新的时间基准请求单帧，避免 macOS WindowServer/Metal 积压
- UE Pin 视觉语义：执行箭头、连接状态填充，以及 Boolean/Float/String/Color/Name 类型线色
- 桌面和 Web 共用 `editor` 状态模型及应用 UI

当前运行按钮要求一个 BeginPlay 入口，将数据依赖和执行线一并编译成 `blueprint::Graph`。Branch 只运行条件选中的路径；Delay 通过可恢复状态在后续帧从 `completed` pin 继续，不阻塞 wasm 主线程。编译器会拒绝多入口、执行输出多目标、缺失必需输出和可达执行环。长任务取消和持久化仍属于下一阶段。

## 代码结构

推荐的开发边界如下：

- `app/cell_blueprint/src/lib.rs`
  - 统一应用启动入口
  - 委托跨平台 runtime 启动
- `app/cell_blueprint/src/runtime.rs`
  - 负责窗口/Web Canvas、WebGPU surface、Retina 缩放和输入事件适配
- `app/cell_blueprint/src/ui.rs`
  - 负责编辑器组合、面板命中测试、拖放、属性编辑和执行反馈
- `app/cell_blueprint/src/shape.rs`
  - 负责 UE 风格节点、端口和连线绘制，不持有业务状态
- `app/cell_blueprint/src/layout.rs`
  - 定义编辑器各固定区域的布局边界
- `app/cell_blueprint/src/main.rs`
  - 桌面端调用入口
- `app/cell_blueprint/index.html`
  - Web 端容器页
- `app/cell_blueprint/Trunk.toml`
  - Web build 配置
- `blueprint/`
  - 图构造、节点、连接和执行逻辑
- `editor/`
  - 平台无关的编辑图、画布变换、选中状态、类型连接规则和 MVP 运行图编译
- `eui/`
  - UI 基础组件与交互模型
- `render/`
  - 画布/图形渲染能力
- `doc/`
  - 工程文件持久化与文档模型

## 设计原则

1. 单一源码适配多端
   - 不要为桌面和 Web 各写一套业务逻辑。
   - 用 `cfg(target_arch = "wasm32")` 分离平台差异代码。

2. 先封装后开发
   - UI 组件优先使用 `eui`。
   - 图结构与执行逻辑优先纳入 `blueprint`。
   - 应用层只做窗口和生命周期组织。

3. 以最小功能迭代推进
   - 先完成图结构，再做连接绘制，再做属性面板，再做执行器。

4. 保持可调试
   - 任何执行器必须保留日志与状态输出。
   - 对关键状态增加调试视图与可观察字段。

## 功能路线

### Phase 1: 蓝图基础

- [x] 定义 MVP 节点模板与端口类型
- [x] 支持图的添加和连接
- [ ] 删除、复制和多选
- [ ] 支持序列化和加载

### Phase 2: 编辑体验

- [x] 可拖拽的节点布局
- [x] 连接线渲染
- [x] 选中状态
- [x] 属性编辑面板
- [ ] 右键菜单/完整快捷键

### Phase 3: 执行与调试

- [x] MVP 数据节点编译与执行反馈
- [x] BeginPlay / Branch / Delay 控制流编译与执行反馈
- [ ] 执行栈/日志
- [ ] 单步执行
- [ ] 断点和值观察

### Phase 4: 工程管理

- [ ] 新建/打开/保存工程
- [ ] 格式兼容与版本化存储
- [ ] 多文档管理

### Phase 5: 跨平台验证

- [x] 桌面端窗口运行
- [x] Web 端 wasm 编译
- [ ] 浏览器运行与桌面/Web 交互回归

## Codex 使用建议

### 代码编写范式

- 尽量按模块边界写入，而非堆积在应用入口。
- 新增功能优先放到对应库模块，再用 `cell_blueprint` 组装。
- 保持 API 明确，避免跨模块耦合过强。

### 平台分支处理

```rust
#[cfg(target_arch = "wasm32")]
{
    // Web-specific logic
}

#[cfg(not(target_arch = "wasm32"))]
{
    // Desktop-specific logic
}
```

### UI 设计建议

- 视图层与状态层分离
- 事件处理放在应用或控制器层，渲染逻辑尽量解耦
- 尽量使用现有 `eui` 构件和布局抽象

## 验收要求

后续新增功能应至少满足：

- `cargo check -p cell_blueprint` 可通过
- 桌面端启动成功
- Web 端 `trunk serve` 可启动（若已安装工具链）
- 业务逻辑不破坏 `blueprint` 工作区已有模块

## 备注

该项目目前是可运行的编辑器 MVP。后续功能开发继续围绕“编辑器 + 执行器 + 调试器”的三层结构推进，并保持与现有 Cell 生态一致的抽象、命名和跨平台思路。
