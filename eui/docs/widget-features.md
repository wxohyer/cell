# 控件按需编译

EUI 的基础输入、布局、主题、事件和 Scene 默认可用；低频复杂控件通过 Cargo feature
显式启用。`default = []`，`all-widgets` 聚合全部可选控件，不作为默认值。
这是真正的条件编译，不是运行时隐藏控件或给工厂放一个空实现。

相同 Cell Release 配方的实测结果见[精简与全量对比](https://github.com/wxohyer/cell/blob/92fdd4a8417a2a6cf4fa816f6df1a68f6a500772/docs/development/cell-release-feature-comparison-2026-10-29.md)。
其中可见基础 UI 的安装时间与内存采用每版 7 个有效新进程，不能从包体积直接外推全部运行收益。

## 可选清单

| Feature | 控件与模块 | 拆分理由 | 关闭后的标签 |
| --- | --- | --- | --- |
| `border-beam` | BorderBeam、方形渐变交点和动画 | 独立装饰效果，普通项目不必携带 | `BorderBeam` |
| `color-picker` | ColorPicker、色标、渐变、字段、Draft 和弹层 | 颜色编辑交互复杂，运行作品未必需要 | `ColorPicker` |
| `date-picker` | DatePicker、日历与日期选择 | 专用日期输入 | `DatePicker` |
| `time-picker` | TimePicker、格式、滚动列与确认 | 专用时间输入 | `TimePicker` |
| `math-formula` | MathFormula 及整个 `formula` parser/layout | 数学作品需要，普通运行界面未必需要 | `MathFormula` |
| `inspector` | Inspector 及内部组合行 | 作者属性面板，职责区别于作品自身的基本 UI | `Inspector`、`DetailsPanel` |
| `floating-window` | EUI 内部浮动 Window | 复杂工作区才需要；不是 Native OS 窗口开关 | `Window` |
| `retainer` | RetainerPanel 和专用缓存容器 | 显式缓存包装，使用范围较窄 | `Retainer`、`RetainerPanel` |
| `descriptions` | Descriptions 字段排布、测量与富内容 | 低频详情展示容器，普通界面无需携带 | `Descriptions` |

每项可独立开启，也可组合开启；不设置互斥 feature。模块、公开导出、声明式工厂、
样式、绑定及专属解析路径一起裁剪。未启用的类型不能被 Rust 调用方导入。
默认内置注册表有 **51 个标签**，全部开启时 **62 个**，包含 Inspector 和 Retainer 的别名。
控件全集与源码位置见[控件总表](component-catalog.md)。

TreeView、Drawer、AutoComplete 本轮仍为默认能力：共享 ProjectExplorer、ConsoleDrawer
有实际生产依赖。基础 Frame、普通输入、Progress、Typography、布局和共享渲染也保持默认。
不能只按代码行数判断是否低频；源文件规模也不等于最终二进制或内存占比。

## 依赖声明

只需要颜色编辑：

```toml
[dependencies]
eui = { path = "../eui", default-features = false, features = ["color-picker"] }
```

需要完整控件的 Editor 或组件实验室：

```toml
[dependencies]
eui = { path = "../eui", default-features = false, features = ["all-widgets"] }
```

EUI 的 `chrono` 依赖仅由 `date-picker` / `time-picker` 引入；两者均关闭时 EUI 不再依赖它。
这不保证整套应用没有 chrono：例如 db 自己仍需要它。ColorPicker 的通用颜色值、事件、
OverlayKind 及共享渐变绘制协议保持可复用，不能连同某个控件误删公共能力。

## Cell、Player 与作者端

| 层次 | 默认策略 | 如何开启 |
| --- | --- | --- |
| `eui` | 基础控件 | 九个独立 feature 或 `all-widgets` |
| `cell_ui_eui` | 共享最小注册表 | 同名 feature 转发 EUI；作者、发布与运行使用同一工厂 |
| `ui_editor` | 领域库不强开完整控件 | 同名 feature；不新增作品格式、历史或 writer |
| `cell_publish` | 发布库不强开完整控件 | 同名转发作者校验所需能力；Editor 组合根显式全开 |
| `cell_player` | 原运行能力分层；控件默认最小 | 同名 feature 进入原 `ui` 能力并转发 EUI / 适配器 |
| `cell` | 默认精简的 Native / Web 运行器 | 同名 feature 或 `all-widgets` |
| Cell Editor / UI Frontend / Showcase | 显式完整 | Cargo 依赖声明完整能力，保留现有编辑/预览 |
| 通用 Host / Renderer / components | 不强开整套 | 各消费者只声明实际需要的能力 |

Player 的 ColorPicker / MathFormula 专属状态投影、setter、取消和自动化分支随能力编译，
不是只裁掉 Widget 后让 Host 继续引用不存在的类型。CLI 经 Editor 的正式依赖获得相同作者能力，
GUI、CLI 和发布校验不另建一套规则。

项目文件不会携带 Rust 控件实现，也不会根据项目内容自动更改 Cargo feature。
缺少所需控件时，项目在共享注册表/准备阶段明确拒绝，不静默删除节点或等到点击才失败。
例如未启用颜色控件时，构建/纯作者校验会指出 `ColorPicker` 需要 `eui/color-picker`。
`WidgetFactoryRegistry::unavailable_feature(tag)` 可查询被裁剪内置标签所需的 feature；
它不登记假 Descriptor，不自动加载实现。Palette、属性发现和运行构建以实际注册表为准。
`optional_feature(tag)` 在启用与关闭时都返回同一份正式归属映射，Player 复用它检查自身
编译能力；只在其他依赖上开启 EUI feature，不能代替开启 `cell_player` 的对应功能。
Cell 的同名转发会同时启用这些层，避免出现控件可创建而专属 Host 操作未编译的半支持状态。

## 构建与打包

默认轻量运行器：

```bash
CARGO_TARGET_DIR=/Volumes/App/codex/cell-runtime/native-target \
cargo build --locked -p cell --release
```

只加入数学显示与颜色编辑：

```bash
CARGO_TARGET_DIR=/Volumes/App/codex/cell-runtime/native-target \
cargo build --locked -p cell --release --features math-formula,color-picker
```

完整运行器：

```bash
CARGO_TARGET_DIR=/Volumes/App/codex/cell-runtime/native-target \
cargo build --locked -p cell --release --features all-widgets
```

macOS 项目捆绑使用原打包器，新增 Cell 专属参数：

```bash
python3 scripts/package_macos_app.py cell --release \
  --cellapp '/path/to/Lesson.cellapp' \
  --widget-features math-formula,color-picker \
  --output /Volumes/App/codex/cell-feature-bundles
```

省略 `--widget-features` 保持默认精简；参数支持九个名称与 `all-widgets`，规范化去重后传给
主程序 Cargo 构建，包元数据记录请求的功能集合。该选项不改变函数 helper 的构建，
也不跳过原有的作品核验、内嵌身份检查、签名和原子更新。Editor 已由依赖显式启用完整控件，
不接受这个 Cell 专属参数。Web 可在原 Trunk 构建命令中用 `--features` 选择相同集合。
容器字节校验与运行能力准入是不同门；分发前仍用对应构建实际加载作品，不能仅凭包能解析
推断所有可选控件已满足。

## 避免 feature 合并掩盖

Cargo feature 是累加的：同一次构建所选包若共同依赖 EUI，Cargo 会合并它们要求的功能。
`--no-default-features` 只关闭默认集合，不能撤销其他依赖已经开启的功能。
因此不要用同时选择 Editor / Showcase 的 workspace 构建产物来交付轻量 Cell。
规则依据见 [Cargo Features](https://doc.rust-lang.org/cargo/reference/features.html#feature-unification)。

检查生产依赖树时单独选择目标，并排除 dev 边：

```bash
cargo tree --locked -p cell -e normal,build,features -f '{p} {f}'
```

CI / 本地需要分别执行最小、每项单开、全部开启的 Native / wasm 检查，不能把这些目标
放在一个命令里后宣称全部独立通过。源码测试中的可选用例随 feature 编译，完整用例用
`--features all-widgets` 执行，不用 dev-dependency 偷开全量来掩盖最小构建。
命令入口见[验证矩阵](../../docs/development/build-and-test.md#验证矩阵)，本轮结果见
[按需编译验收](widget-features-acceptance.md)。
