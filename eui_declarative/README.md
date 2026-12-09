# eui_declarative

定义 EUI 声明式文档和样式的数据、解析与作者字段合同，不拥有 Widget 实例或平台事件。
查阅[文档模型](src/document.rs)、[样式表](src/style_sheet.rs)和[作者字段](src/authoring_fields.rs)；
控件工厂、构建与运行接入见 [EUI 声明式模块](../eui/src/declarative/mod.rs)。

验证：`cargo test --locked -p eui_declarative`。修改公共规则时，再验证 EUI 实际消费方。
