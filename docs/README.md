# Cell 文档中心

这里存放跨 crate、需要团队共同维护的项目文档。模块内部的详细 API、配置和使用
说明放在对应 crate 的 `README.md` 或 `docs/` 中。

## 产品

- [愿景与目标](product/vision.md)
- [术语表](product/terminology.md)

## 架构

- [系统概览](architecture/overview.md)
- [模块边界](architecture/module-boundaries.md)
- [依赖规则](architecture/dependencies.md)
- [核心数据流](architecture/data-flow.md)
- [平台模型](architecture/platform-model.md)

## 开发

- [构建与测试](development/build-and-test.md)
- [桌面与 Web](development/desktop-and-web.md)
- [调试与现场证据](development/debugging.md)
- [性能基准测试](development/performance-benchmarking.md)
- [文档维护规则](development/documentation-guide.md)

## 决策

- [架构决策记录](adr/README.md)

## 模块文档

- [Blueprint](../blueprint/README.md)
- [Document](../doc/README.md)
- [Editor](../editor/README.md)
- [Input](../input/README.md)
- [EUI](../eui/README.md)
- [Math](../math/README.md)
- [Render](../render/README.md)
- [Animation](../animation/README.md)
- [Performance](../perf/README.md)
- [Cell Blueprint 应用](../app/cell_blueprint/README.md)

阅读顺序建议：先看系统概览，再进入目标模块 README；只有需要理解历史决策时才
阅读 ADR。
