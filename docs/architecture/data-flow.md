# 核心数据流

## 输入与帧生命周期

```text
平台事件 / InputEvent
    -> Host / InputManager：归一化、Context、Binding、Trigger
    -> InputFrame：语义 Action + 有序 UI 子输入
    -> EUI 路由 / 窄编辑器输入适配
    -> 设备无关的编辑或视图意图
```

每个应用帧只生成一次输入快照；UI 子事件保持到达顺序。原始平台事件不能进入 Editor，
归一化键鼠状态也不能作为上层用例协议。命中、捕获和设备手势解释留在输入边界内部。
Input 的基础机制见 [input 设计](../../input/docs/design.md)，强制职责边界见
[Editor 契约](editor-interaction-command-contract.md)。

## 作品修改与观察

```text
GUI 意图 -> 可选 Interaction Draft -> 确认一次
                                         |
Agent / CLI / 自动化 ---------------------+
                                         v
统一 Project Command -> 授权 / 版本 / 领域 Adapter -> 原子 Transaction
    -> Project / Document 权威状态、项目历史与恢复
    -> Snapshot / 完整 Diff -> Editor、GUI、Agent、派生渲染
```

Draft Update 不推进作品版本和历史；取消只丢弃候选。纯视图意图只改变视图会话状态。
ProjectWorkingCopy 已属于项目接受的作者状态，与未确认的 Interaction Draft 不同。
编辑器不能直接写存储；Project/db 经 Storage Port 使用 Native/Web 后端，平台细节不返回上层。

## Blueprint 编辑与执行

```text
Project 托管的 Blueprint Document
    -> 领域连接与类型校验
    -> compile_runtime_graph
    -> blueprint::Graph
    -> Executor / flow state
    -> 日志、屏幕消息、调试状态
```

编译与执行使用明确来源和版本的文档快照，不读取 Widget 状态，也不绕过用户作品去运行固定示例图。
运行时控制与作品修改的命令边界见[运行时控制系统](runtime-control.md)。

## UI 与渲染

```text
Widget state
    -> measure
    -> arrange
    -> drawing description / mesh
    -> render
    -> wgpu command submission
```

布局和事件状态属于 EUI；GPU 生命周期和资源提交属于 render 或应用运行时。
