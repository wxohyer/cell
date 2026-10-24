# Splitter 开发与验收

用户要求依据 [Ant Design Splitter](https://ant.design/components/splitter-cn/) 开发基础组件。
任务初始源码为 `b399f67748970ab364d4f27ead50d6847d51cee2`，分支 `codex/splitter`，初始干净。
期间用户明确解锁后，单独补齐旧 Segmented 的 Native 验收，文档提交为
`98a4f87a3a7f1a3555b19925a966ad0cc910ec4c`；该提交没有 Splitter 源码。
本轮最终包和 Cargo 必须来自当前 Splitter 冻结，不能使用旧 Segmented 包代替。

当前实现、自动门、Native 与 Chrome Web 实测／两主题视觉已完成；GUI 工具无法覆盖的
持按中途路径单列限制，并有独立 UiRuntime 自动证据。frontend 三项既存同名失败仍保留。
完整基础合同、范围和比较矩阵见 [Splitter 合同](../../eui/docs/splitter.md)。

## 当前基线与范围

基础 eui 没有通用 Splitter；Dock 的五命名区与 Workbench/ViewGrid 分栏是独立现有能力。
本轮新增 layout/splitter，复用 Slot、统一 Input、编辑租约与主题，不改业务工作区。
支持保留真实子内容、横纵／多项／嵌套、像素／百分比初值和限制、折叠恢复、禁用、lazy，
并补明确键盘与取消。 typed 尺寸动作仅为基础布局输出，不扩 UiValue／Player／Blueprint
数组协议或作品 writer。正式 UiTree 对 region topology 继续拒绝，并新增原边界回归。

官方 6.6.7 已现场验证 31 条交互／后态，四张原始 JPEG。bar 主轴 bbox 为 0，面板尺寸和
等于容器；2px 线／6px hit／20px grip 覆盖相邻项。min 正值折叠后不能拖出，但反向按钮能
恢复。resize separator 没有 Tab 入口，折叠按钮的 Space／Enter 单独实测。lazy 中途预览
只有文档／版本化源码证据；双击重置是 Host 示例回调，未冒称基础自动重置。

## 实施与独立审查

- root 拥有核心、solver、retained Panel、导出与 typed action、核心回归及文档。
- 独立管线角色拥有声明式构建／registry／主题适配、六项集成与 UiTree 拒绝回归。
- 独立展示角色拥有 Showcase 七路径：12 个实际 Splitter、真实 TextInput 与受控镜像，
  真 Start/Resize/Complete/Cancel 计数、七项实际 UiRuntime 回归、coverage 50+7=57。
- 独立验证角色独占 Cargo／GUI，区分编译、自动、Native/Web 运行与视觉，不改源码断言。

审查发现的全 max=0 守恒、首次无几何／零尺寸比例、不可操作首 bar 的键盘可达性、折叠后
取消 collapsible、非有限 pointer、语义与待确认按钮冲突、旧 repeat、queued cancel 唤醒与
隐藏祖先顺序，均在首次 Cargo 前修正并添加回归。取消队列的真实 UiRuntime 结果必须以
实际执行为准，审查本身不是通过证据。

## 证据与当前门禁

本轮生成物统一位于 `/Volumes/App/codex/cell-splitter-2026-10-24/`。reference、audit、
integration、showcase、core 和 verification 分别保留来源、实现／审查、冻结和原始运行。
fresh 预检退出 0：957 个 LFS 实体、Rust/Cargo 1.99.0、Native/wasm 目标及锁全部确认。
锁 SHA 为 `573c877b264a88ab33bd5aebd2085e41ddde392a64b39165079134a433666bbb`。
仅使用同 bb2b 专用 cache；JOBS 2、TMPDIR 在本任务下，--locked --offline --release。

R1 冻结 21 个 Rust/XML/CSS 路径，独立 EUI --lib 首门已启动。Markdown 与正式证据可继续
完善，冻结源码不得在命令运行中变化。当前只记录测试源码存在与原命令启动；结果待原日志。

后续验证按受影响六包、wasm、Native/Trunk 构建、准确 Native 与 Chrome 发布包真实拖动／
键盘／折叠／子内容保留／主题和正常关闭分别记录。当前不复用旧任务锁屏或 GUI 通过结论。

## 已执行结果与修复链

R1 完整 EUI --lib 实际 **993 通过、0 失败、7 忽略**，包含全部 18 项新核心测试；
取消队列跨 render、嵌套 Host retirement 后父折叠的同批行为均实际通过，21 代码路径与锁零差。

R2 完整六包已完成编译并执行，原退出码 101 保留：

| 包 | 通过 | 失败 | 忽略 |
| --- | ---: | ---: | ---: |
| eui，含集成 | 1217 | 1 新增 | 9 |
| eui_components | 337 | 0 | 0 |
| cell_ui_eui | 7 | 0 | 0 |
| ui_editor_frontend | 187 | 3 既存同名 | 1 |
| ui_showcase | 77 | 2 新增 | 1 |
| widgets | 8 | 0 | 0 |

新增主题测试发现空 style source 的 Splitter 被构造器标为 declarative-managed，但既有
BuildOutput 会跳过空来源且没有 snapshot 的 adapter，核心主题路径也跳过该标志，因而颜色
保持旧主题。R3 仅在有来源时使用 declarative style；空来源沿正常 Widget.apply_theme 初值
与后续主题路径。外部原强断言保持原字节，不改共享 Builder 规则。

新增 Showcase 的整体 bounds 与 Host 中断断言发现实际外宽 400 而非 520：旧 SizeBox
compatibility layout 通过 Widget.arrange 传递已解析矩形，Splitter 默认 trait arrange 又调用
其 intrinsic layout，错误压成 preferred width。R3 覆写 arrange 直接进入精确 Slot；另加一项
legacy SizeBox 和直接 arrange 的整个外框回归，保留原 Showcase 强断言。

R3 冻结仍为 25 路径，仅上述生产路径与新核心回归三文件改变。用户指定后续测试与 computer
use 默认 GPT-6.1 Sol 轻量；旧验证角色完成在途 Cargo 后停写，接棒角色按该配置执行后续门。
不通过重复运行或放宽断言掩盖 R2 原失败。

R3 两包完整回归实际退出 0：EUI **1219 通过、0 失败、9 忽略**，Showcase **79 通过、0 失败、
1 忽略**。19 项核心、6 项外部声明式集成、7 项 Showcase 真 UiRuntime 回归均通过；新增
legacy SizeBox／arrange 回归和原三个强断言实际通过。25 路径与锁前后零差。
其余四包维持 R2 已执行结果，原接口／源码闭包未变；frontend 三个既存同名失败不改写。
六包 wasm32 release check 退出 0，包含 widgets；格式、两平台构建和实际 GUI 另记。

R3 全 workspace fmt check 与 Native Release 构建均退出 0。新包
`verification/Splitter QA R3.app` 使用独立 bundle `dev.cell.splitter.qa.20261024`，
ad-hoc 签名及 strict verify 都退出 0。签名后二进制摘要为
`7780a8d5a3be74531fe5aff379ee84545575daa0e20c2fabb46f859da9e38b6b`，
主代理重新计算包内二进制并核对 25 个冻结路径，全部一致；未将构建／签名当作运行通过。

R3 Trunk release 构建退出 0，发布 index／JS／wasm 三文件与 manifest SHA 实际一致。
Root 已复核两包完整回执、wasm／fmt／Native／Trunk 门，及准确签名包与发布文件。

## Native 实际运行与工具恢复

准确 R3 包在 Desktop 1600×1000、PingFang SC／System 中运行，原 JPEG 为 3200×2064。
首个后台截图只有白色 shell，公开 Raise 后完整绘制。实际舞台 1040 物理像素，对应 520
逻辑像素，不再压缩为 400。真实文本编辑、基础拖动、受控镜像和左右 80／440 边界均验证。
Host 50/50、禁用后拖动和恢复／重置不增加用户计数；方向键 10px、Home/End、Tab 进入镜像
及 Enter 折叠均有后态。纵向、固定相邻条、三面板、内外嵌套和 lazy 完成后态另有原图。

中途 CUA 连续超时，保留原错误和三秒 sample；采样显示主线程在 AppKit nextEvent／mach_msg
等待，CPU 0，不能据此归因为产品卡死。一次公开 js_reset 恢复后，出现来源未确认的额外
计数／滚动，单独列为 unknown outcome，不归因用户，也不计通过。用户明确确认未在手动
操作并可继续。正常退出 PID 66852 后，同一签名包重开为 PID 67086，从 fresh 208/312、
计数零重验：一次实际拖到 258、镜像同步，Start/Resize/Complete 为 1/1/1；Host、禁用拖动
和恢复到 260/260 保持该计数。新文字跨基础拖动、折叠恢复与 Light/Dark 保留。

两次准确 R3 进程均经公开 super+q 正常退出，精确路径进程为空；未强制 kill，也未操作
另一个非本轮创建的 Segmented 进程。签名包摘要保持一致。

## Chrome Web 实测与视觉

准确 web-r3 发布包通过 `?backend=webgpu` 成功绘制，截图与应用报告视口为 1710×952。
未单独取得 adapter console 日志，不推断厂商。URL page=layout 不直接改变
路由，实际通过可见导航进入 Layout。Canvas AX 只提供 image，各组件使用真实截图坐标。

实际基础拖动与受控镜像同步，左右限制夹紧，Host 预设、禁用拖动不变及恢复正常；键盘
Right/Home/End/Tab 有最终后态。首次 typeText 只出现 R，随后真实 paste 完整编辑为
R3 Web retained，输入与镜像跨拖动、折叠恢复和两主题保留，未冒称逐键或完整剪贴板认证。
纵向、三项、内外嵌套、固定条／禁用条、空／单项布局已检查；lazy 最终显示
`Complete · 289 / 231 px`，主题切换保留尺寸。自有 tab 1849948925 公开 close 后从 inventory
消失，自有 server session 29852 经 Ctrl+C 退出 0；资源三文件 HTTP 200，favicon 404 单列。

主代理亲自复核 Native 两主题、Web Dark 拖动、Light retained 与 Light lazy 原图；内容、
分隔线、边界、字体和空／单项呈现符合本轮预期。最终 25 个冻结路径与 Cargo.lock 零漂移。

## 验收范围与交付

公开 drag 为原子操作，GUI 持按中途 lazy、Escape 取消／迟到释放未单独验收；19 核心与
7 Showcase 的真实 UiRuntime 自动回归提供独立证据，不能冒称 GUI 已逐项操作。
本轮未做邻近 Segmented／Switch 的新短烟测，未认证 VoiceOver、DOM separator 辅助功能、
完整 IME、逐键输入或完整剪贴板。它们不是本轮结果的隐含通过项。

正式源码、构建、原失败、分平台观察与 SHA 摘要见
[机器可读回执](evidence/splitter-2026-10-24.json)。原 R2 三项新增失败与 CUA timeout／unknown
材料保留。测试与 computer use 自 R3 起使用用户指定的 GPT-6.1 Sol 低推理强度。

## R4 公开查询边界收尾

提交前复核发现公开 `separator_bounds`／`collapse_button_bounds` 的极端 `usize::MAX` 查询
可能先在索引加法处溢出。R4 在加法前按 separator 数量检查范围并返回 None；正常索引路径
保持等价，不改变已验收交互。原预算回归增加空组／非空组极端查询，未放宽旧断言。
R4 仅核心实现与该测试两文件改变，其余 23 个冻结路径逐字节相同，源码清单仍为 25 项。

19 项 Splitter 核心回归已再次实际通过，fmt check 和 Native release／签名 strict verify
均退出 0。最终包为 `verification/Splitter QA R4.app`，签名后二进制 SHA
`5f1a6eb0881a24d1e4afa8d1bf3a447cc0b3703bf55f439f37a66d53309d98a3`。
R3 完整两包、六包 wasm 和广矩阵保留；R4 将补最终发布包与有效索引的小差量运行，不把
R3 原始记录改写为 R4 重跑。

R4 Trunk release 和发布三文件核对通过。主代理重新核对 core／fmt／Native／Trunk 原始回执、
准确包内二进制与 Web 实际文件，25 源与锁零差。最终运行合同采用 **R3 广矩阵 + R4 边界
回归、最终构建与正常索引差量**。

R4 Native 从完整准确包路径启动，实际命令前缀为 R4.app 内可执行文件，PID 70007，签名
摘要匹配。首屏 520px 与零计数确认。两次后续批量输入被工具报告状态变化，出现无法确认
来源的额外文本／拖动／滚动，全部作为 unknown outcome 保留，不归因人、其它会话或产品，
不计通过。两次无输入只读探测随后确认当前可见 Nested／lazy／disabled 与滚动稳定；未对
屏外受控值作推断。按最新可见 lazy 208/312，一次单独公开坐标 drag 正常返回，另读 AX／
原图得到 `Complete · 228 / 292 px`；单独 Light 切换保留该值。正常 Quit 后 PID 70007 与
准确 R4 可执行路径匹配为空。没有反复重试未知写入，也未改写 partial 或 quiet-probe 材料。

R4 Web 从独立 web-r4 发布目录与自有服务启动，单独 controlled 拖动从 208/312 变为
228/292，peer 同步，Start/Resize/Complete 为 1/8/1；Host50/50 得到 260/260、计数不变，
单独 Light 保留尺寸、计数及既有文本。自有 tab 1849948929 公开关闭并从 inventory 消失，
server session 90015 经 Ctrl+C 退出 0。主代理复核 R4 Native lazy Light 原图与 Web Light
保留内容原图。R4 不重复 R3 广矩阵，也没有新增持按中途／VoiceOver／IME 验收结论。
