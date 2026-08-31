# 依赖规则

本页同时记录当前事实和目标约束。两者不得混写：Cargo manifest 是当前依赖的最终
权威，目标约束用于评审新依赖。

## 当前内部依赖

以下内容依据 `cargo metadata --no-deps --format-version 1` 整理：

| crate | 直接内部依赖 |
| --- | --- |
| `cell_id` | 无 |
| `cell_semantics` | `cell_id` |
| `cell_permission` | `cell_id` |
| `cell_storage` | 无 |
| `cell_project` | `cell_id`、`cell_permission`、`cell_semantics`、`cell_storage`、`db` |
| `cell_core` | `cell_id`、`cell_permission` |
| `cell_console` | `cell_core` |
| `math`、`blueprint`、`cell_perf` | `cell_core` |
| `db` | `cell_core`、`cell_id`、`cell_permission`、`cell_storage` |
| `eui` | `animation`、`input`、`math` |
| `eui_components` | `eui`、`math` |
| `eui_control` | `cell_core`、`render` |
| `eui_winit` | `cell_core`、`eui`、`input`、`math`、`render` |
| `editor` | `cell_core`、`cell_id`、`cell_semantics`、`cell_project`、`blueprint`、`db`、`math` |
| `ui_editor` | `cell_id`、`cell_semantics`、`cell_project`、`db`、`eui`、`math` |
| `scene_editor` | `cell_id`、`cell_semantics`、`cell_project`、`db` |
| `input` | `cell_core`、`math` |
| `render` | `cell_core`、`math`、`eui`、`input` |
| `animation` | `cell_core`、`math`；可选 glTF 资产导入不改变内部 crate 依赖 |
| `app/*`、`arena/*`、`examples/*` | 直接依赖 `cell_core`，并按目标装配其它模块 |

重新生成检查数据：

```bash
cargo metadata --no-deps --format-version 1
```

## 目标约束

- `cell_id` 是不依赖其它 Cell crate 的最低层 ID 基础节点；需要持久身份的领域模块
  按迁移阶段直接依赖它。
- `cell_semantics` 只依赖 `cell_id`，不得反向依赖领域、UI、存储、权限或应用 crate；
  领域模块通过 Provider 适配公共协议。
- `cell_permission` 只允许依赖 `cell_id`。
- `cell_storage` 提供跨平台字节存储，不依赖 UI、渲染、`db` 或应用。
- `cell_project` 是 UI 无关的项目会话编排层；允许依赖 ID、权限、存储、语义协议和 `db`，
  不得依赖 EUI、渲染、应用或 Blueprint/UI/Scene 具体实现。M1 当前只实现契约和内存状态机。
- `cell_core` 只依赖 `cell_id` 和 `cell_permission`，不得依赖其它 Cell crate。
- 除 `cell_id`、`cell_permission`、`cell_storage` 等独立基础节点外，运行时、领域、框架和
  应用项目直接声明 `cell_core = { workspace = true }`。
- 数学及其它基础模块不得让 `cell_core` 反向引用其类型；需要扩展值类型时由上层适配。
- `blueprint` 不依赖 `editor`；运行时语义不能引用画布表现类型。
- `editor` 不拥有窗口、surface 或平台主循环。
- 正式 crate 不依赖 `app/*` 或 `arena/*`。
- `eui_components` 可以依赖 `eui` 和 `math`，不得依赖 `eui_winit`、领域服务、
  `app/*` 或 `arena/*`；领域数据由应用适配为组件 ViewModel。
- `eui_control` 是可选的 Control/宿主策略适配层；允许依赖 `cell_core` 和 `render`，
  但 `render`、`eui` 和 `eui_winit` 不得反向依赖它。
- 应用层负责选择 feature 和具体适配器。
- 新增跨 crate 边时，必须在本页说明责任归属和替代方案。
- 需要权限判定的模块依赖 `cell_permission`；纯算法或纯数据模块不为满足形式统一而
  强制增加该依赖。
- `db` 可以依赖 `cell_permission` 并持久化其策略类型，`cell_permission` 不得反向
  依赖 `db`。
- `db` 可以依赖 `cell_storage`，后者不得反向依赖 `db` 或资源领域类型。
- `cell_console` 依赖 Control 的结构化客户端接口，不得拥有另一套设置或命令注册表；
  远程传输位于独立适配层。
- `animation` 的正式 API 保持 UI/窗口/GPU 无关，使 `eui` 可以复用缓动与补间而不
  形成循环依赖；相关集成由 `examples/animation` 独立应用组合，不使用
  `animation` 的 dev-dependencies 反向引入 EUI。

## 第三方依赖

- 公共版本在根 `Cargo.toml` 的 `[workspace.dependencies]` 中声明。
- 子 crate 使用 `{ workspace = true }`，只在本地声明必要 feature。
- 平台专属依赖放入对应的 target dependency 表。
- Markdown 不重复记录精确第三方版本；版本事实只保存在 Cargo manifest 和锁文件。

## EUI 输入边界

`input` 不依赖 `eui`。平台事件先在 `input` 中归一化为 `UiInputFrame`，再由 `eui` 或
其它消费者读取；窗口循环、剪贴板和 GPU surface 仍由 `eui_winit` 等组合层拥有。
