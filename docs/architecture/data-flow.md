# 核心数据流

## 输入与帧生命周期

```text
winit/InputEvent
    -> InputManager
    -> Context、Binding、Trigger 求值
    -> InputFrame
    -> EUI / Editor / Application
```

事件应先全部投递，再在每个应用帧调用一次 `next_frame_with_delta` 生成只读快照。
详细契约见 [`input/docs/design.md`](../../input/docs/design.md)。

## Blueprint 编辑与执行

```text
用户交互
    -> Editor graph
    -> 连接与类型校验
    -> compile_runtime_graph
    -> blueprint::Graph
    -> Executor / flow state
    -> 日志、屏幕消息、调试状态
```

执行器不得绕过当前可视图去运行固定示例图。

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
