# Altas 功能测试

`altas` 模块现在仅保留针对 UI 素材生成流程的功能性测试。实际的渐变、SDF 以及 UI 图集生成逻辑已经迁移到 `render` 模块中的 [`render::altas`](../../render/src/altas/)。

详细设计与迁移说明见 [Texture Atlas](docs/texture-atlas.md)。

运行测试：

```bash
cargo test -p altas
```

测试会调用 `render` 模块提供的生成 API，并在临时目录中验证 PNG 资源与合图输出是否正确写入。GPU 不可用时会自动回退到 CPU 路径，因此无需额外配置即可验证生成流程。

## 可执行示例

`examples/pipeline.rs` 保留了原先 `altas` 应用的执行入口，便于在重构后的架构下手动生成素材。

```bash
cargo run -p altas --example pipeline
```

默认情况下，渐变与 SDF 素材仍然会写入 `render/assets` 目录，UI 图集及其测试 PNG 会输出到 `arena/altas/target/ui-preview`，方便独立检查生成结果。若希望更新仓库中保存的示例图片，可以显式传入输出目录：

```bash
cargo run -p altas --example pipeline --output arena/altas/assets/ui
```
