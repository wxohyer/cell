# eui_font

EUI 的字体来源、Shaping、测量和字形栅格化。公开模块入口见 [lib.rs](src/lib.rs)；
字体管理、后端与图集分别从 [manager](src/manager.rs)、[backend](src/backend.rs) 和
[atlas API](src/atlas_api.rs) 查起。设计理由见 [ADR-0033](../docs/adr/0033-demand-driven-font-shaping-and-raster.md)。
控件本身及应用平台接入分别由 [EUI](../eui/README.md) 与 [EUI Winit](../eui_winit/README.md)维护。

验证：`cargo test --locked -p eui_font`。字体资源前置条件见[构建与验证](../docs/development/build-and-test.md)。
