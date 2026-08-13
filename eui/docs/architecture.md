# EUI 架构

## 职责

EUI 维护保留式 Widget Tree、布局状态、交互状态和绘制描述。应用负责平台生命周期，
render 负责 GPU 资源与提交。

## 帧流程

```text
归一化输入
    -> 命中测试与事件传播
    -> Widget 状态更新
    -> measure
    -> arrange
    -> 绘制描述与 UiMesh
    -> render 提交
```

布局只对脏子树重新计算。滚动量、指针位置和控件尺寸统一使用逻辑像素，高 DPI 转换
应在平台适配层完成。

## 布局与外观

`Panel`、`VBox`、`HBox`、`GridPanel` 和 `WrapBox` 专注于布局。视觉装饰通过
`Frame`/`FrameContainer` 组合，避免容器根据具体 Widget 类型分支。

## 与其他模块协作

- `math`：提供几何、颜色、描边、Path 和 UI mesh 类型。
- `input`：可选适配器把输入帧应用到 `UiRuntime`。
- `render`：消费 EUI 产生的网格与绘制状态。
- `app/*`：拥有事件循环、帧调度和业务状态同步。

EUI 不直接依赖 `blueprint`、`editor` 或具体应用。
