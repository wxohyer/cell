# 依赖规则

本页同时记录当前事实和目标约束。两者不得混写：Cargo manifest 是当前依赖的最终
权威，目标约束用于评审新依赖。

## 当前内部依赖

以下内容依据 `cargo metadata --no-deps --format-version 1` 整理：

| crate | 直接内部依赖 |
| --- | --- |
| `math`、`core`、`blueprint`、`doc`、`cell_perf` | 无 |
| `eui` | `animation`、`math` |
| `eui_winit` | `eui`、`input`、`math`、`render` |
| `editor` | `blueprint`、`math` |
| `input` | `math`；可选 `eui`、`core` |
| `render` | `math`、`eui`、`input` |
| `animation` | `math`；可选 glTF 资产导入不改变内部 crate 依赖 |
| `app/*`、`arena/*` | 按应用目标装配上述模块 |

重新生成检查数据：

```bash
cargo metadata --no-deps --format-version 1
```

## 目标约束

- 基础层不得依赖框架层、应用层或实验层。
- `blueprint` 不依赖 `editor`；运行时语义不能引用画布表现类型。
- `editor` 不拥有窗口、surface 或平台主循环。
- 正式 crate 不依赖 `app/*` 或 `arena/*`。
- 应用层负责选择 feature 和具体适配器。
- 新增跨 crate 边时，必须在本页说明责任归属和替代方案。
- `animation` 的正式 API 保持 UI/窗口/GPU 无关，使 `eui` 可以复用缓动与补间而不
  形成循环依赖；相关集成示例使用 dev-dependencies。

## 第三方依赖

- 公共版本在根 `Cargo.toml` 的 `[workspace.dependencies]` 中声明。
- 子 crate 使用 `{ workspace = true }`，只在本地声明必要 feature。
- 平台专属依赖放入对应的 target dependency 表。
- Markdown 不重复记录精确第三方版本；版本事实只保存在 Cargo manifest 和锁文件。

## 已知例外

`input` 通过 feature 可选依赖 `eui` 和 `core`，用于提供集成适配器。当前保留此实现，
但任何扩展都应先评估适配器是否应放到独立集成 crate 或应用组合层。
