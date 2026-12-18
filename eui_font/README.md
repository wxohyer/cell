# eui_font

EUI 的字体来源、Shaping、测量和字形栅格化。公开模块入口见 [lib.rs](src/lib.rs)；
字体管理、后端与图集分别从 [manager](src/manager.rs)、[backend](src/backend.rs) 和
[atlas API](src/atlas_api.rs) 查起。设计理由见 [ADR-0033](https://github.com/wxohyer/cell/blob/cbc8b55fb8d1331aa7a8a45081074856c4b77f8c/docs/adr/0033-demand-driven-font-shaping-and-raster.md)。
控件本身及应用平台接入分别由 [EUI](../eui/README.md) 与 [EUI Winit](../eui_winit/README.md)维护。

[字形分配器](src/atlas_raster.rs)在当前区域排满时向较短的一边扩容，新增列从顶部开始排版，新增行从左侧开始排版。
旧字形的像素坐标保持不变，扩容沿用原有尺寸、字节与字形数量预算。清理图集会改变内容代次，只能在帧之间执行。

验证：`cargo test --locked -p eui_font`。字体资源前置条件见[构建与验证](../docs/development/build-and-test.md)。
