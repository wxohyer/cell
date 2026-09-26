# Cell Editor 补全施工 P3：稳定动态字段行

承接 [P2 Scene 固定界面与交互状态](cell-editor-modularization-p2-scene-2026-09-26.md)。
P3 的首个独立切片提供 EUI/共享前端机制；尚未把 Blueprint/UI Inspector 的
手绘字段改为生产模板，因此不能标记 P3 完成。

`VBox::reorder_children` 根据完整 WidgetId 集合调整行顺序，直接移动原有
Widget 对象及 Slot，事先拒绝重复、缺失或额外 ID。共享前端的
`KeyedFieldRows<T>` 把 View、规范化目标集合、字段名和模板类型作为控件
复用 key；作者 Revision、选择/focus generation 仍属于单独的编辑租约。
缺失行先构建模板，全部成功后才改现行 UiScene；未变行、输入缓冲和命令
元数据保留。移除行同步撤销命令/绑定路由，旧 UiAction 无法命中新行，
新行即使复用相同局部 XML id 也拥有新 WidgetId。只改行顺序时不会重建
Widget 或重新索引所有字段命令。

验证重点是聚焦 TextInput 的行重排、光标、行移除后的焦点和旧命令失效，
以及新模板构建失败前的树原样保留。下一切片需接入至少一个真实 Scene
动态字段，再迁 Blueprint 节点族与 UI 父 Slot 字段；普通值回显必须只更新
对应绑定而不触发 reconcile。本文不会将测试夹具计作生产声明式界面。

验证：`eui` 535 项通过/1 项显式忽略，`editor_ui_shared` 5 项通过，
`cell_editor` wasm 目标编译通过。测试包含真实 UiScene 中聚焦 TextInput 的
重排/移除、光标保留、同名局部 XML id 新建行不复用旧 WidgetId、旧命令
失效，以及新模板构建失败时现行行树不变。P3 的实际三域生产接入和真实
Web/macOS 响应仍需后续阶段。
