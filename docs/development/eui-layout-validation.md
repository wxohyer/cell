# EUI 布局实施验收记录

日期：2026-09-09。基线：`b92ba915`。分支：`codex/eui-layout-foundation`。
范围与剩余边界见[实施方案](eui-layout-implementation-plan.md)。

最新状态：**L6 已完成本轮约定验收**，见 [L6 综合验收](eui-layout-l6-acceptance.md)。下文保留各批次当时的结果与限制。

## 自动验证

| 检查 | 结果 |
| --- | --- |
| 受影响七包全部 targets | 1053 passed，2 ignored；26 个基准冒烟用例通过 |
| workspace 全部 targets 编译 | 通过 |
| Cell Editor / Showcase 及依赖 wasm32 | 通过 |
| workspace Rust 格式、文档、差异空白 | 通过 |

```bash
cargo test --locked -p cell_graphics -p eui -p eui_components -p eui_winit -p ui_editor -p cell_editor -p ui_showcase --all-targets --no-fail-fast
cargo check --locked --workspace --all-targets
cargo check --locked -p cell_editor -p ui_showcase --target wasm32-unknown-unknown
cargo fmt --all -- --check
python3 scripts/check_docs.py
git diff --check
```

两个忽略项是既有的 release-only 字体缓存策略实验和千图标手工性能基线。
完整环境脚本仍因其他历史证据/图片 LFS 指针退出 1；运行所需字体和图标已实体化。
本机原始日志在 `target/layout-validation/2026-09-09`，不作为源文件提交。

## 实际运行

- Desktop Showcase：实际按钮尺寸、右上锚点与半宽工具绘制；工具层空白点击进入场景，
  工具自身独立获得焦点。旧的自动宽度示例已改为显式父 Slot。
- Desktop Editor：独立测试工程中的浮动工具拖动成功，场景图像保持不变。用户继续操作的
  现有窗口和草稿保留，没有关闭或覆盖。
- Web Showcase：WebGPU 首帧、布局页、实际点击穿透已观察。独立 Slot 页使用真正隐藏的页签栏，
  避免隐藏标签仍以固有宽度撑开宿主；两种尺寸的几何回归同时检查真正可见宿主边界。
- Web Editor：创建 `New UI.eui`，添加默认按钮，通过真实键盘输入把文字改为 `confirm`，
  宽度设为 `35%`。保存后去掉创建参数并重载应用，从项目列表重开同一工程和 UI 文件，
  文字及 `35%` 保留且状态为已保存。预览从 800×600 切到 1024×768 后，按钮随比例变宽，
  文档没有因此变脏。

批量操作、迁移双镜像、失败原子性、只读、旧请求拒绝和 Clipboard/IME 协议由回归覆盖。
真实系统 IME 候选窗和辅助技术操作未在本次人工验收中完成，不以编译或单测代替。

## 性能记录

本机 Debug 构建、Criterion 20 samples。稳定 Showcase 帧约 12.26µs，完全静置帧约 0.55µs。
冷态 Drawer 十二帧约 1.05s，包含首次布局/字体等工作；该用例改用按引用批处理，
不把宿主销毁计入帧段。此处记录 Debug 成本，不声明 Release 帧率或大型作者文档性能达标。

## 基线兼容

Breadcrumb 的原异键释放测试在 `b92ba915` 独立复现失败；同基线捕获合同测试明确要求
另一按键 Down 先 Cancel 旧捕获。现将“仅异键 Up”和“异键 Down 交接”拆开验证，
未改变捕获规则。声明式 10,000 节点基准现在把根也计入总数，符合明确的文档预算。

## L5 余下容器作者接入（2026-09-09）

本轮基线 `76a2610`。补齐 Grid/UniformGrid、Wrap、Dock 的持久 Slot、发现与创建、
Inspector、单位转换和真实预览几何；父边唯一拥有网格坐标及 Dock 区域参数。
新增字段与兼容边界见 [ui_editor README](../../ui_editor/README.md)。

- 自动验证：EUI 全 targets 589 passed、2 ignored，15 个基准冒烟通过；
  ui_editor 全 targets 53 passed；最终 Cell Editor 全 targets 109 passed。
  合计 751 项测试通过，忽略项仍为上文既有人工/release 基线。
- 新增回归覆盖四类容器真实 IR 构建、隐藏节点来源身份、批量修改的一次 Undo/Redo、
  保存重开、重复区域/单元与无基准百分比拒绝、非法删除覆盖时保留旧字节。
  作者视图专项 36 passed，包含真实 TextInput、多选逐项补丁、陈旧几何租约、
  Auto 单元转 px/Auto，以及 Dock Center 切四边后的实际非零矩形。
- 整合过程中两项新增测试先失败：一项先删除百分比基准而造出非法旧文档，
  一项点击在缩放手柄边界之外。修正测试事务顺序与基于实际矩形的命中坐标后通过，
  未移除合法性、几何或最终提交断言。
- 修复真实问题：Slot 语义参数保留整数，避免 Grid 行列被浮点化而无法回读；
  Auto 网格的 px/Auto 转换不再错误要求百分比基准；Dock Center 切边区恢复默认区域尺寸。
- 编译：最终 Cell Editor wasm32 检查、桌面 scene-demo 构建通过；workspace 格式、
  文档与差异空白检查通过。本轮未重复前一轮 workspace 全 targets 编译。
- 桌面实际验收：独立工程新建 Grid，设置 `cell-size=200 100`、容器 `500×300`，
  按钮宽度设 `50%`，列号从 0 改 1；Undo 回到第一列，Redo 恢复第二列。
  保存后在新应用实例经正式打开项目入口重开同一路径、同一 UI，50% 与列号 1 保留，
  状态为已保存。随后新增 `500×200` Dock，其中心按钮切换 Left 后保持可见，
  Inspector 显示默认区域尺寸 120px，再次保存成功。
- 本轮未单独手工验收 UniformGrid/Wrap 的完整交互和新增容器的 Web 界面；它们的真实
  Widget 构建、几何与保存重开由回归覆盖，Web 结论限于最终编译。
  真实系统 IME、辅助技术操作与 Release 大文档性能仍保留前述验收边界。

本机日志位于 `target/layout-validation/2026-09-09/remaining-slots`。
EUI/ui_editor 结果来自首次整合命令；应用修正后另跑最终全 targets，未将首次失败记为通过。

```bash
cargo test --locked -p eui -p ui_editor -p cell_editor --all-targets --no-fail-fast
cargo test --locked -p cell_editor --lib ui_author_
cargo test --locked -p cell_editor --all-targets
cargo check --locked -p cell_editor --target wasm32-unknown-unknown
cargo build --locked -p cell_editor --bin cell_editor_desktop --features scene-demo
```

## L6 收尾

完整环境检查通过；受影响包最终结果合计 1084 passed、3 ignored，显式 Release 作者性能夹具另行通过。
补齐正式复制/重排/重设父级、作者无障碍入口、原位拖动，以及真实滚动 IME 和作者显示坐标修复。
Web Wrap 换行、保存重开及视口切换已实际验证；用户已确认 VoiceOver 朗读和字段激活正常。
详细矩阵、Release 数值、命令、日志和平台边界统一记录在 [L6 综合验收](eui-layout-l6-acceptance.md)。
