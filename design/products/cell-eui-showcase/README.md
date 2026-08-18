# Cell EUI Showcase

这里保存覆盖 `eui` 与 `eui_components` 的组件展示、交互验证和视觉回归工作台设计。
Showcase 是开发与设计共同使用的验证产品，不改变两个 crate 的依赖边界。

## 设计目标

- 参考 Ant Design 的组件总览、分类导航和单组件示例结构；
- 延续 Cell 深色、紧凑、低干扰的编辑器工作台风格；
- 同时展示组件外观、交互状态、声明式能力、Rust API 和运行时指标；
- 将编译覆盖、自动化测试、运行时交互和视觉验收明确区分。

## 稿件

- [Showcase 总览 v1](screens/showcase-overview-v1.svg)
- [页面结构与交互说明](screens/showcase-overview-v1.md)

通用控件的视觉状态仍以
[`../../components/eui-widget-system/`](../../components/eui-widget-system/README.md)
为来源；本目录只定义如何把它们组织为一个完整的 Showcase 产品。
