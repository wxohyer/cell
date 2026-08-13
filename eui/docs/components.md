# EUI 复合控件参考

本页只记录复合控件的稳定语义；完整字段和类型以 Rustdoc 与源码为准。

## Menu

`Menu` 用于常驻导航，支持 horizontal、vertical 和 inline 模式。业务层通过稳定
字符串 key 读取选择、展开和点击事件。临时右键菜单使用 `ContextMenu`。

## Dropdown

`Dropdown` 把命令收纳到临时浮层，支持 click、hover 和 manual 触发。它复用菜单
条目，但与用于选择值的 `Select` 保持不同语义。

## Inspector / DetailsPanel

`Inspector` 是编辑器属性控件，`DetailsPanel` 是其 UE 风格别名。属性使用稳定 key，
业务层消费 `InspectorEvent` 后写回自己的领域模型。控件不直接持有编辑器对象。

## Modal、Popover 与 Popconfirm

这些控件通过 overlay 显示，不要求布局容器识别具体控件类型。应用应根据控件事件
决定业务动作，不在控件内部执行外部写入。

## 验证入口

新增或修改控件时同时更新 `app/eui_test` 中的可视验证页面，并运行：

```bash
cargo test -p eui
cargo run -p eui_test
```
