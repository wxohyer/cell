# Cell 控制台 v1

## 元数据

- 状态：`in-progress`（Core 后端已实现，EUI 前端待实现）
- 最后更新：2026-08-15
- 目标平台：macOS / Web
- 视觉令牌来源：[EUI 控件视觉系统 v1](../eui-widget-system/README.md)（共享令牌表，不新建配色）
- 关联规范：[设计系统](../../../docs/product/ui/design-system.md)、[交互规范](../../../docs/product/ui/interaction-guidelines.md)
- 后端实现：`cell_core::control`
- 建议前端位置：应用组合层；复用达到两个产品后提升为独立 EUI 适配层
- 建议验证入口：`examples/eui/widgets` 新增一屏，或独立 `app/cell_console_demo`

底层变量、命令、权限、历史和结构化结果已经在 `cell_core::control` 实现；本稿所示
EUI 覆盖层尚未实现。

## 背景与定位

游戏/渲染引擎的开发者控制台（Quake、Source、Unreal 均有对应实现）用一套统一命令语法
覆盖“查看状态”“修改参数”“触发动作”三类需求，且不需要为每个新增的运行时状态单独
设计界面。Cell 的应用（`cell_app` 渲染示例、`cell_blueprint` 运行时等）需要同样的能力：
在不重新编译、不额外搭 UI 的前提下检查和调整系统变量、执行系统命令。

**与 `cell_blueprint` 现有 DEBUG CONSOLE 的区别**：蓝图调试工作台底部面板中的
“DEBUG CONSOLE”（见
[运行调试工作台](../../products/cell-blueprint/screens/debug-workspace-v1.svg)）是限定在
蓝图 `ExecutionContext` 内的表达式求值器，仅在暂停时可用，作用域是单个蓝图运行实例。
本稿定义的 `Cell 控制台` 是应用级、随时可呼出的覆盖层，作用域是整个运行时（渲染、窗口、
蓝图调度等系统变量与命令），两者不是同一组件，未来可以共存：蓝图调试面板内的求值器
可以视为控制台在“蓝图作用域”下的一个子集实现，但本稿不对此做强制约束。

## 视觉稿

- [控制台 · 输出与建议](console-overlay-v1.svg)：覆盖层整体布局、输出日志、自动补全建议浮层、命令输入行。
- [控制台 · 变量面板与状态规格](console-variables-v1.svg)：按命名空间分组的变量巡检面板，以及字段、建议行、语义色的状态样张。

## 命令模型

- 变量和命令共用一套点分命名空间，不区分两套语法：单独输入 `render.fov` 读取当前值，
  追加参数 `render.fov 75` 即写入；命令以动词结尾（如 `render.reload_shaders`），
  返回完成、失败或已接受的结构化结果。
- 命名空间按系统划分，当前示例：`render.*`（渲染）、`app.*`（应用/窗口）、
  `blueprint.*`（蓝图运行时）、`ui.*`（EUI 主题与缩放）。具体变量表由各自 crate
  注册，本稿不规定命名空间归属规则之外的内容。
- 只读变量（如 `app.build`）允许查询、拒绝写入，在变量面板中以锁形图标标出，
  而不是从命令列表中隐藏。
- 类型不匹配、目标状态不满足前置条件（如 `blueprint.pause` 要求 Running）等错误
  必须说明原因，不能只回显失败。

## 交互规范

- 呼出键：反引号 <code>`</code>（沿用行业惯例），输入框内输入反引号不触发呼出/关闭，
  避免和文本输入冲突。
- `Esc`：第一次按下收起建议浮层，第二次关闭控制台；控制台为非模态覆盖层，
  不暂停应用运行，背后场景保持可见（半透明遮罩降低对比但不完全遮挡）。
- `Tab`：补全公共前缀或接受当前选中建议；`↑` / `↓`：无建议浮层时翻阅命令历史，
  有建议浮层时移动选中项。
- 点击建议行等价于补全该项；点击变量面板中的历史输出行可将该命令重新填入输入框
  （对应“重新执行”场景，视觉细节见后续版本）。
- 符合 [交互规范](../../../docs/product/ui/interaction-guidelines.md) 的通用要求：
  悬停、聚焦、选择、按下必须可区分；不仅依赖颜色表达错误或选中状态（建议行选中态
  额外用左侧强调条 + 加粗，错误字段额外附文字说明）。

## 控件构成

对照 [EUI 控件视觉系统 v1](../eui-widget-system/README.md) 的清单，本组件不引入新的
控件类型，均由已归类控件组合：

| 区域 | 复用控件 | 说明 |
| --- | --- | --- |
| 覆盖层外框 | `Window` / `FrameContainer` | Elevated 表面、10 px 圆角、阴影 |
| 标签切换（输出 / 变量） | `SegmentedControl` | 当前项用 Elevated 高亮 |
| 输出日志 | `ScrollView` + `Text`（code 语义） | 语义色区分 echo/info/ok/warn/error |
| 自动补全建议 | `Popover` + `ListView` | 选中态复用 Accent 12% 透明度规则 |
| 命令输入行 | `TextInput`（code 语义） | 幽灵文本表示自动补全建议 |
| 变量面板 | `TreeView`/`ListView` 分组 + `TextInput` | 按命名空间分组，行内直接编辑 |
| 只读变量 | `TextInput` 禁用态 + `Icon`(`lock`) | 复用 [Cell 小图标系统](../cell-icon-system/README.md) 的 `lock` 图标 |
| 命令类建议行 | `Icon` 区分变量/命令 | 变量用圆点，命令用箭头，见变量面板稿的图标图例 |

## 必备状态

字段类控件覆盖：默认、悬停、聚焦（编辑中）、只读、错误——样张见
[控制台 · 变量面板与状态规格](console-variables-v1.svg)。当前范围内变量写入是本地
同步操作，不涉及网络往返，因此未定义 `loading` 态；如果未来支持远程目标（见开放
问题），需要补充该状态。

建议行覆盖：默认、悬停、键盘选中、禁用（附不可用原因，例如“未处于暂停状态”）。

## 当前决策与后续

- **持久化**：当前只实现内存来源层和 Session 历史；User/Project 持久化由后续存储
  适配器实现，变量默认不持久化。
- **远程目标**：请求模型已包含 target，当前终端只使用 `local`；未来远程适配器需要
  补充目标选择、认证、断线和 loading 状态。
- **权限分级**：Core 已实现 Read、Operate、Admin，远程默认关闭且条目需显式加入
  白名单；Release 的最终控制台启用策略由应用组合根决定。

## 实现边界

- `cell_core::control` 已实现无 UI 后端；`arena/console` 是当前终端验证入口。
- EUI 覆盖层仍是视觉与交互提案，不表示任何 `app/*` 已经实现该界面。
- `eui` 只提供通用控件，不拥有控制台业务语义；组合层消费 Core 的结构化 API。
- 命令注册表、具体变量集合由各自领域 crate（`render`、`app`、`blueprint` 等）定义，
  本稿不预先规定命名空间之外的业务字段。
- EUI 前端实现前需经过设计与开发评审，并在 `examples/eui/widgets`（或专属 demo）中同屏验证默认、
  悬停、聚焦、只读、错误状态，桌面 Retina 与 Web 缩放分别检查。
