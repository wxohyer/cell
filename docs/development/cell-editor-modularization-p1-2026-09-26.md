# Cell Editor 补全施工 P1：静态模板与模块合同

承接[P0 当前运行基线](cell-editor-modularization-p0-2026-09-26.md)。P1 拆成两个
可单独回退的切片：P1a 建立已有 EUI Builder 的挂载/主题基础，P1b 让 Scene
文档工具层成为第一个生产模板消费者。未完成的模块生命周期/Inspector provider
合同继续在后续切片中核验，不因共用类型出现就提前标记 P1 完成。

## P1a 静态解析与同场景主题基础

`editor_ui_shared::ParsedTemplate` 持有一份不可变 UiDocument/StyleSheet 与模块、
模板、版本身份；同一份解析结果可构建两个独立 View 的 `TemplateInstance`。
实例继续使用 EUI `BuildOutput` 保留局部 XML ID、命令和绑定，并在当前 Workbench
主题下构建。EUI 的 `set_theme_with_mounted_outputs` 先为主输出和所有挂载输出预检
token/样式，成功后统一更新同一 UiScene；未引入另一个运行时或 CSS 实现。

验证：`editor_ui_shared` 3 项、`eui` 534 项通过/1 项显式忽略；双实例同名 XML
ID 对应不同 WidgetId，命令不串，挂载后深浅主题都更新；同值 TextInput 绑定保留
光标。`cargo check --locked -p cell_editor --target wasm32-unknown-unknown` 通过。
这些测试未覆盖跨文档选择的活动 IME、动态行增删和真实窗口，分别留 P3 与 P9。

P1a 只提供基础能力，尚没有生产 Scene 文档调用 `ParsedTemplate`。
