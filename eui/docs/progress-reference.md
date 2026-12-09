# Progress 官方对照与本轮实施范围

本轮按用户要求重构 EUI Progress 的外观、功能与展示交互，尽量贴近 Ant Design。
本文件是实现与验收的有界合同，不是完整 React API 兼容声明。保留现有
`ProgressBar`、数值范围和只读展示语义；由同一控件承载 line、circle、dashboard，
避免再建平行数值状态或绕过声明式绑定入口。

## 证据口径与基线

- 检查日期：2026-10-26；Cell 基线：`45a849660bef4349d104317c4bf649f957a565aa`。
- **Cell source fact**：基线 `ProgressBar` 只有矩形轨道/填充、居中整数百分比、
  `value/min/max`，默认 200 × 20，边框 1px；没有形态、状态、分段、渐变或动画。
  源码入口为 [progress_bar.rs](../src/widgets/progress_bar.rs)。
- **Cell source fact**：公开类型经 [widgets/mod.rs](../src/widgets/mod.rs) 导出；
  声明式注册与构造分别在 [registry.rs](https://github.com/wxohyer/cell/blob/45a849660bef4349d104317c4bf649f957a565aa/eui/src/declarative/builder/registry.rs)、
  [builtins.rs](https://github.com/wxohyer/cell/blob/45a849660bef4349d104317c4bf649f957a565aa/eui/src/declarative/builder/builtins.rs)，仅 `value/min/max/bind`；
  [bindings.rs](../src/declarative/builder/bindings.rs) 通过 `set_value` 静默投影数值。
  原 [Showcase](../../examples/eui/ui_showcase/src/native.rs) 只有静态 68% 示例。
- **Ant Design reference fact**：实际隐藏 IAB 打开的
  [中文官网](https://ant.design/components/progress-cn/) 页眉为 **6.6.8**；
  本轮 Web 读取工具的缓存页眉仍为 6.6.7，因此以实时浏览器版本标注观察结果。
- **Ant Design reference fact**：下述官方 GitHub 源码核实使用可读取的 `master`，
  包括 [progress.tsx](https://github.com/ant-design/ant-design/blob/master/components/progress/progress.tsx)、
  [Line.tsx](https://github.com/ant-design/ant-design/blob/master/components/progress/Line.tsx)、
  [Circle.tsx](https://github.com/ant-design/ant-design/blob/master/components/progress/Circle.tsx)、
  [Steps.tsx](https://github.com/ant-design/ant-design/blob/master/components/progress/Steps.tsx)、
  [utils.ts](https://github.com/ant-design/ant-design/blob/master/components/progress/utils.ts)、
  [style/index.ts](https://github.com/ant-design/ant-design/blob/master/components/progress/style/index.ts)。
  6.6.7/6.6.8 固定 tag 的 Web 抓取返回 cache miss，终端普通网络读取失败，
  未把 `master` 冒充已锁定的 6.6.8 发布源码。
- **Cell runtime observation**：本研究阶段没有运行重构后的 EUI；下文官方运行观察
  不能替代最终 EUI Native/Web 验收。

## 对照矩阵

下表官网行为均为 **Ant Design reference fact**，Cell 列为基线 **Cell source fact**，
实施列为 **Recommendation**；没有观测到的 EUI 行为不计通过。

| 维度 | Ant Design 参考行为 | Cell 基线 / 差距 | 最小 EUI 合同 | 所需证据 |
| --- | --- | --- | --- | --- |
| 用途与输入 | 只读显示后台任务进度；没有 `disabled` 或调值回调 | 已是只读范围展示，不接受用户调值 | 保留非交互 ProgressIndicator；演示按钮和滑杆由宿主控制 | 鼠标/键盘不直接改变值；setter/binding 无 ValueChanged |
| 形态 | line / circle / dashboard；默认 line | 仅矩形 line | 同一 `ProgressBar` 提供三种类型 | 各形态 0/中间/100% 几何与截图 |
| 默认外观 | 无边框胶囊轨道；普通蓝、完成绿、失败红、浅色剩余轨道 | 厚矩形加边框；文字居中 | 对齐线条、圆帽、主题语义色；深浅主题沿用 EUI Theme | 原生截图与官网同类示例对照 |
| 尺寸 | line 默认高 8、小号 6；circle/dashboard 默认 120、小号 60；支持数值尺寸 | 200 × 20 与显式 preferred_size | 保留 preferred_size；提供明确预设和圆形直径配置，不复制 React 联合类型 | 大小及窄容器布局；文本不截断 |
| 圆笔宽 | `strokeWidth` 是画布宽度百分比，默认 6；源码默认还保证至少 3px 物理宽 | 没有圆形笔宽 | 圆形宽度按直径百分比解释，并限制非有限/越界输入 | 20/60/120 三档；极端输入无 NaN 几何 |
| 数值位置 | line `percentPosition` 为 start/center/end × inner/outer；默认 end/outer；center/outer 在条下方 | 只有居中 | 支持六种组合与隐藏文字；inner 文字按填充区排列，允许零值可读 | 六位置、0/10/100、亮色填充可读性 |
| 状态 | normal / active / exception / success；active 只用于 line | 没有状态 | 状态、进度值、显示格式独立；默认完成状态派生；自定义格式优先 | 失败/完成图标与格式覆盖；显式 normal 不被100覆盖 |
| 成功片段 | `success.percent/strokeColor`：line 叠加成功前缀；圆环先成功段再普通段 | 没有分段 | 成功前缀使用百分比与独立颜色，不另设任务状态 | 60% 总进度 + 30% 成功段；线/圈/仪表盘 |
| 步骤线 | steps + `Math.round(steps × percent / 100)`；颜色数组仅用于步骤线 | 没有步骤 | 有界步数、gap、逐步颜色和默认四舍五入；不创建无界几何 | 3/5步、30/50/100%、颜色数组与未完成轨道 |
| 步骤圈 | steps 为数量或 `{count,gap}`，默认 gap 2px；支持 dashboard 缺口 | 没有步骤 | circle/dashboard 都支持分段数量及像素间隔 | 数量/间距动态改变；0/50/100与缺口交叉 |
| 颜色与渐变 | line 为字符串或 from/to/direction、百分比色标；circle 为百分比色标；步骤线可数组 | 只有单色 | 单色、线性/圆弧渐变、步骤色数组；颜色作用域明确 | 渐变50/90/100%，颜色覆盖状态的优先级 |
| 边缘形状 | round 默认；line 的 butt/square 都是零圆角；circle/dashboard 渐变时忽略端帽 | 没有端帽 | 提供三枚举；圆形非渐变端帽区分；渐变行为有明确说明 | 三端帽与渐变交叉截图 |
| 仪表盘缺口 | 默认 75°，范围 0～295°；bottom 默认；top/bottom/start/end | 没有仪表盘 | 缺口角度与位置独立；start/end 按书写方向解析 | 0/50/75/100/295°，四位置，数值不改变 |
| 微型圆提示 | 直径 ≤20 时隐藏内部文字，使用 Tooltip | 没有圆形/提示 | 同阈值提示；继续使用已有 Tooltip 机制 | 实际 hover 的文本、位置、退出恢复 |
| 动画与空闲 | 普通line active 是2.4s循环高光；数值更改用0.3s过渡 | 静态，无 update | 值变化有界过渡；仅有效活动状态持续请求帧；完成/静态停止 | 动态前后值与画面；静态需要动画标志为false |
| 声明式/主题 | React属性与语义槽位；root/body/rail/track/indicator | 原XML只有值范围、基本CSS | 新增能力接入现有 registry/build/binding/style；Theme管理与显式style所有权不丢失 | XML创建、绑定更新、CSS重算及主题切换 |

## 需要特别保留的源码细节

**Ant Design reference fact**：`progress.tsx` 的 `format` 或 inner 数值优先于成功/失败图标。
省略有效状态且派生百分比达到100时自动 success；若传入 `success.percent`，
该成功百分比参与状态派生，而不是始终用主进度。显式 normal/active/exception/success
有自身优先级。EUI 应避免把数值100无条件覆盖成成功，且应在文档记录自定义格式覆盖图标。

**Ant Design reference fact**：`Line.tsx` 分别绘制主轨迹与成功轨迹；`Steps.tsx`
只对已完成步骤使用对应数组颜色。`Circle.tsx` 在步骤模式下把普通分段值传给底层；
因此“成功片段 + 圆步骤”的组合不能未经测试就声明与连续圆环等价。
EUI 可以给出一致、受测的组合合同，需在交付中说明这一适配。

**Ant Design reference fact（精确公式，官方 `master`，非固定发布tag）**：令
`C(x)=clamp(x,0,100)`（缺省值按0处理）、`P=percent`、`S=success.percent`。
成功片段没有被钳制为 `min(S,P)`：

- [Line.tsx 第123～136行](https://github.com/ant-design/ant-design/blob/master/components/progress/Line.tsx#L123-L136)
  的两条轨迹宽度分别为 `C(P)%` 与 `C(S)%`；
  [第163～170行](https://github.com/ant-design/ant-design/blob/master/components/progress/Line.tsx#L163-L170)
  后绘制成功轨迹，故可见总填充比例为 `max(C(P),C(S))`。例如主30、成功100时，
  成功轨迹覆盖整条轨道，而不是仅覆盖主进度的30%。
- [utils.ts 第24～26行](https://github.com/ant-design/ant-design/blob/master/components/progress/utils.ts#L24-L26)
  得到连续圆形分段 `[C(S), C(C(P)-C(S))]`；
  [Circle.tsx 第70、93～100行](https://github.com/ant-design/ant-design/blob/master/components/progress/Circle.tsx#L70-L100)
  把该数组交给底层。连续circle/dashboard主30、成功100同样是 `[100,0]`、全成功色。
  此时省略状态也会由成功100派生success。
- 同一 `Circle.tsx` 第96行在 **steps** 模式只传数组第二项；因此主30、成功100
  的圆步骤交给底层的百分比是0。此特例与连续圆形合同不同，不据此要求EUI复制反直觉组合。
- [Line.tsx 第153～160行](https://github.com/ant-design/ant-design/blob/master/components/progress/Line.tsx#L153-L160)
  将inner indicator放在主填充track内；
  [style/index.ts 第197～209行](https://github.com/ant-design/ant-design/blob/master/components/progress/style/index.ts#L197-L209)
  通过该子项的100%宽度及start/center/end对齐，参照的是 **主fill**，不是整个rail。
  [第157～165行](https://github.com/ant-design/ant-design/blob/master/components/progress/style/index.ts#L157-L165)
  的 `minWidth: max-content` 允许低/零进度时轨迹容纳文字。
- [Line.tsx 第97行](https://github.com/ant-design/ant-design/blob/master/components/progress/Line.tsx#L97)
  对 `butt` 和 `square` 都设置 `borderRadius=0`；该条形实现的两者视觉相同。

**Ant Design reference fact**：`utils.ts` 对普通百分比做0～100钳制；圆形尺寸不建议
数组/对象；`progress.tsx` 对这些圆形尺寸发出开发警告。EUI 保留Rust结构化配置即可，
无需复刻无效联合类型。Ant API已使用 `railColor`、`gapPlacement`；旧 `trailColor`、
`gapPosition` 为废弃别名。本轮无需为了对齐而引入这些旧名。

**Ant Design reference fact**：官网组件Token为 `defaultColor`、`remainingColor`、
`lineBorderRadius`、`circleTextColor`、`circleTextFontSize`、`circleIconFontSize`。
默认示例对应蓝 `#1677ff`、轨道 `rgba(0,0,0,0.06)`、文本 `rgba(0,0,0,0.88)`、
成功 `#52c41a`、失败 `#ff4d4f`。源码从主题info/fill/text/success/error角色生成，
胶囊圆角100仅用于形成大圆角，不要求EUI新增硬编码100像素视觉常量。

## 官方实际运行观察

以下为 **Ant Design reference fact（官方运行观察）**，由独立研究代理在自己新建的
隐藏 IAB 标签页实际操作。每轮动作后读取 AX 状态，并查看截图；不是仅阅读示例源码。

| 官网锚点 | 实际操作与前后值 | 可见结果 |
| --- | --- | --- |
| [动态展示](https://ant.design/components/progress-cn/#progress-demo-dynamic) | 初始0；加号0→10→20；减号20→10；再加9次到100；额外加号保持100；减号回90 | line/circle同步显示；100时线条绿色、末端实心圆勾，圆环绿色且中央勾；90恢复百分比 |
| [仪表盘](https://ant.design/components/progress-cn/#progress-demo-dashboard) | 50°/bottom→100°/top→start→end→bottom，最后恢复50°/bottom；主值始终30 | AX各单选项切换；截图确认缺口上/左/右/下旋转、100°缺口更大 |
| [步骤进度圈](https://ant.design/components/progress-cn/#progress-demo-circle-steps) | 初始count5、gap8；对count滑杆点击并按右键后count7；gap滑杆点击并按右键后gap16 | 50%仪表盘和100%成功圈段数/间隔改变；绿色圈仍为成功勾 |
| [响应式进度圈](https://ant.design/components/progress-cn/#progress-demo-circle-micro) | 20px小圆无内部文字；点击其坐标使pointer驻留 | AX新增“In progress, 60% complete”；截图出现黑色Tooltip；离开后消失 |
| [尺寸](https://ant.design/components/progress-cn/#progress-demo-size) | 点击目录锚点，查看完整静态尺寸矩阵 | line不同厚度、circle/dashboard大中微型、步骤线多种尺寸均可见；所有值50%；本示例没有“切换尺寸”按钮 |
| [数值位置](https://ant.design/components/progress-cn/#progress-demo-info-position) | 查看步骤/尺寸截图下方的静态位置示例 | inner0/10/50/60/100文字与填充/轨道相对位置可见；未把静态示例称为可点击切换 |

**Unavailable evidence**：工具截图在本轮对话中可见，但将字节写入
`/Volumes/App/codex/eui-progress-20261026/ant-reference/` 时 CUA 的文件写入返回 `EPERM`；
没有成功落盘的官方PNG文件，不将空目录或失败写入称为截图生成物。官方临时标签页
已关闭并交回浏览器给独立测试代理。

## 实施优先级与边界

**Must-have（Recommendation）**：三形态、状态与完成派生、百分比显示位置/隐藏/自定义
文字、成功片段、尺寸/笔宽/三端帽、步骤及gap、单色/渐变/步骤色、仪表盘四位置及角度、
微型圆Tooltip、动态宿主控制、有效动画/空闲停止、Rust和XML入口一致、Theme所有权。
输入非有限值、负步数、零尺寸和极大步数必须有限归一化，不生成无界网格。

**Useful later（Recommendation）**：任意用户回调式 rounding、自定义语义槽位样式、
所有CSS渐变方向字符串和ReactNode格式化节点。若本轮只提供明确枚举/文本或有界色标，
需记录可用子集，不声称完整React兼容。

**Non-goal（Recommendation）**：Progress本体拖拽/点击调值、disabled交互状态、
任务调度/取消/上传协议、Editor作品写入、React兼容层、整个Tooltip或输入框框架重构。
Showcase控制器仅改变演示视图；不得引入新的作品作者路径。

## 本轮验收轨道

- **Compile/build**：`--locked` 构建受影响eui、ui_showcase以及wasm目标；编译失败保留原始错误。
- **Automated**：几何钳制、三形态/缺口、步数与gap预算、渐变、状态优先级、无用户Action、
  XML/绑定/Theme、活动帧结束与静态空闲；对跨crate调用方做针对回归。
- **Runtime**：运行本次准确二进制；在实际Progress页点击±、重置、类型/状态/尺寸/缺口/
  步骤/颜色控制并逐项记录前后值；宿主控制不能直接写平台键鼠状态。
- **Visual**：对照本文件官方观察，分别检查线条、圆环、dashboard、状态符号、文字位置、
  成功前缀、渐变、步骤缝隙、小圆提示与窄容器；深浅主题各核一遍。
- **Evidence**：最终验收截图、日志、专用构建缓存放在 `/Volumes/App/codex/eui-progress-20261026/`。
  Native、Web、编译、自动测试与视觉各自报告，研究记录不替代这些门。
