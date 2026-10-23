# Switch 参考重构与验收

用户要求参考 [Ant Design Switch](https://ant.design/components/switch-cn/) 重构。
基线为 `8197b6e5558afe730a041af663f4fea898cf84d4`，当前工作区 `bb2b/Cell`，
分支 `codex/switch-refactor`，开始时 Git 干净。工具链锁定 Rust 1.99.0，依赖版本不变。

当前实现、自动验证与 Web 实际验收完成；Native 首次入口被主机锁屏阻断，
等待用户手动解锁后继续，该门不计通过。

## 范围和证据

采用即时 Boolean 开关、medium/small、两态文字/正式图标、disabled/loading、方向键设值、
受控绑定和明确取消行为；readonly 为 Cell 已有表单体系的扩展。
基础 Widget、声明式 registry/builder、UI 纯校验、作者 Command/Inspector、运行模型和
Showcase 同步接入，不创建平行持久化或异步任务系统。

完整对比和公开合同见 [Switch 合同](../../eui/docs/switch.md)。
源码事实、官方参考实测、Cell 实际运行和设计决策分别保留，编译不能替代交互或视觉。

所有可控运行生成物在 `/Volumes/App/codex/cell-switch-refactor-2026-10-24/`：

- `reference/reference.md` 与 `reference-interactions.json`：Ant 6.6.7 的真实交互及边界；
- `core/`：核心旧源码、实现审查与冻结摘要；
- `integration/` / `audit/`：正式接入审查及兼容性判断；
- `showcase/`：演示源码清单；
- `verification/`：环境、原始命令、日志、最终运行包与独立验收。

环境预检确认 Native/wasm 目标齐全，957 个 LFS 实体的大小和 SHA 全部一致。
构建缓存只复用同一 bb2b checkout 的专用 target；TMPDIR 放到本任务 verification/tmp，
使用 `--locked --offline --release`，不升级依赖、不覆盖 release profile。

## 变更理由

基线 Switch 只有普通布尔、Pressable、38×22 轨道、动画与旧样式，没有 loading、两态内容或
专门演示。补充行为复用已有 Input/Scene/Pressable 下层，键盘特例保持在 Switch 内，
不改变所有 Button/Checkbox 的共享 Pressable 协议。

独立审查确认现有 `UiKeyEvent.repeat_count` 表示操作次数，首次真实按键也为 1，不能当作
系统 repeat 标志。UiRuntime 现在为 Enter/Space 附带已有 KeyState 的 repeat 元数据，
原 Key 仍只分发一次、次数仍为 1；既有文本编辑和方向移动的次数语义不变。
公开 `activate()` / `submit_text()` 及旧 UiInput 的完整激活/提交请求补齐对应 release，
真实 Collector 仍按真实 Down/Up 表达，防止引入松开确认后破坏旧便捷调用。

作者接入发现两个实际阻断：lowering 将 size 当作几何旁路，通用批量命令又无条件禁止 size。
现在只允许正式控件拥有的枚举属性进入已有候选校验；普通几何和行为写入仍拒绝。
既有 on-color 也以准确键进入同一路径，不开放任意 on* 行为属性。
运行初始模型补捕获 Switch 的显式 enabled，避免重建时将静态 disabled 恢复为 true；
loading/readonly 继续是配置和交互能力，不污染 enabled 权威。

## 验收门

自动验证覆盖：真实 Collector 的 pointer/keyboard/失焦/取消/重复、disabled/loading/readonly
门禁、AX 同入口、silent Host 更新、两尺寸/窄 Slot/稳定内容宽度、主题及减少动画；
声明式 XML/CSS/Bool 往返、纯作者校验、Inspector 元数据、Runtime 重建、正式 ProjectSession
批量命令一次事务、非法候选不改历史、Undo/Redo 与保存冷开。

独立角色按顺序执行受影响包完整测试、指定 feature 的保存冷开、六包 wasm 检查、Native
release 与 Trunk release；随后实际启动本轮包，在 Native/Web 验证点击/键盘/拖出取消、
文案/图标/两尺寸、loading 与恢复、只读/禁用、绑定计数及深浅主题，最后正常关闭自有资源。
真实 GUI 与无窗口 Session、系统 AX 与内部语义、视觉与构建结果分别报告。

## 自动结果与版本绑定

R6 完整六包门实际退出 101，仅保留 frontend 三项已验证的既存失败：

| 包／门禁 | 通过 | 失败 | 忽略 | 版本 |
| --- | ---: | ---: | ---: | --- |
| eui，含集成 | 1170 | 0 | 9 | R6 |
| eui_components | 337 | 0 | 0 | R6 |
| cell_ui_eui | 5 | 0 | 0 | R6 |
| ui_editor，含默认模式 Session 冷重开 | 131 | 0 | 0 | R6 |
| ui_editor_frontend | 187 | 3 | 1 | R6 |
| ui_showcase | 66 | 0 | 1 | R6 与 R8 分别完整执行 |
| memory-first-authoring 同名冷重开专测 | 1 | 0 | 0 | R6，10 filtered |
| Switch 属性发现定向回归 | 1 | 0 | 0 | R7，96 filtered |

核心 Switch 的 21 项回归逐项执行通过，包含真实 Collector、public activation helpers、
AX 内部语义、边界几何、1×/2× 中英文字形、reduced motion 和结束休眠。
默认模式与显式 memory-first-authoring 的 ProjectSession 门分别执行，后者实际匹配 1 项，
没有将零匹配或仅编译作为通过。两者都是 MemoryStorage 保存后创建新 Session 的冷开，
不是磁盘项目或整个 Editor 新进程的 GUI 验收。

保留的三项 frontend 失败为：

- `author_view::tests::layout_icons_are_specific_and_aliases_keep_their_semantics`
- `inspector_rows::tests::inspector_color_modal_uses_global_portal_and_palette_is_inline_in_light_theme`
- `runtime_instance::tests::runtime_capacity_rejects_host_write_and_rolls_back_input_without_partial_events`

main 起点已实际验证同名三失败，证据见
[此前合并回执](evidence/time-picker-main-merge-2026-10-24.json)；本次未改这些断言，
没有将完整六包写成全绿。

R7 只修正属性发现中的 literal 文字 token 元数据及对应文档；Widget、Showcase、Command
和持久化实现与 R6 完全一致，因此复用 R6 未变闭包的完整门禁，并对属性发现新增定向回归。
`core/source-freeze-r7.json` 绑定 33 个路径，排除本实施记录和最终 evidence 回执；
每次独立命令在前后复核来源和 Cargo.lock，均无漂移。

Web 实图复核发现新 Switch 计数 Label 的固定深蓝底／蓝字对比度偏低。R8 仅将该 Label
从 `value-accent` 改为已有 `value`，不改其他组件或全局样式。受影响 Showcase 完整重跑，
重新构建 Native/Web 发布包，在 Web 深浅主题补计数可读性及受控交互差异验收。
核心、模型、Command、元数据与持久化字节均未变化；R7 广矩阵依版本复用。
最终冻结为 `core/source-freeze-r8.json`，仍为 33 个路径。

早期原始失败保留于 verification：R3 阴影参数类型错误、R4 测试键值移动错误均为编译失败，
没有测试执行；R5 新增的四项失败经诊断处理，其中 XML literal 和 on-color 发现为实现修正，
另两项为主题测试漏真实 set_theme 及错误分类预期不准确。没有删除原始日志或放宽原子性断言。

六包 wasm release check、Native release build、Trunk Web release 和独立验收包签名校验均已通过。
原始命令回执分别位于 verification 的 `six-package-wasm-r7-receipt.json`、
`showcase-native-build-r8-receipt.json` 与 `showcase-web-build-r8-receipt.json`。
最终独立包为 `verification/Switch QA R8.app`，bundle ID `dev.cell.switch.qa.20261024`，
签名后可执行文件 SHA 为 `548d71a7b8dba007cc466f8bff71c3c5e91284201582360b166d6f9c85db2704`。

## 实际运行状态

Native 首次通过 CUA 获取 R7 包时，主机明确返回 Mac 已锁屏且必须手动解锁，
未取得应用状态或截图，不能计为启动、交互或视觉通过。已向用户请求手动解锁，
未收到解锁确认前没有重试 Native。R8 最终包已准备，仍待实际运行。

独立 IAB Web 入口返回 browser unavailable，未创建 tab；仅为这次尝试启动的
`127.0.0.1:18789` 服务已 Ctrl+C 正常退出，没有页面请求。

公开浏览器 inventory 随后确认 Chrome extension 可用，正常入口成功加载本轮构建。
实际环境为 Chrome 155.0.8059.86、1710×952 CSS px、DPR 2；DOM/AX 仅暴露 Canvas image。
通过公开、tab-scoped 的普通鼠标、滚轮和键盘交互验证，没有读取私有应用状态。

R7 实际完成两尺寸、中英文字、图标和组合、disabled/loading 两态、readonly、共享绑定和
镜像、宿主静默赋值、loading 恢复、两主题，以及完整受控计数链：初值 true/0，点击 false/1，
拖出取消不变，Space true/2，Enter false/3，Right 重复与上下键仅 true/4，Left 重复仅 false/5，
Tab 到小号镜像后 Space true/6；Host off/on 保持 Change 6，loading 输入不变，恢复后点击
false/7，再 reset 静默 true/7。普通 TextInput、TimePicker、DatePicker、Slider 和 Console
Tab／Shift+Tab／单次命令烟测通过。根路由允许自动选择 WebGPU 或 GL，未将其硬说成某个 backend。

R8 使用正式支持的 `?backend=webgpu` 路径，成功呈现和交互，该路径只允许 BrowserWebGpu。
计数样式在 Light/Dark 均已实际确认清楚；受控点击、Host on、loading 拦截、ready 后点击
和 reset 使真实 Change 由 0→1→2，宿主设置与主题切换均不增加。没有推测 adapter 品牌。
两版本均未捕获浏览器 warn/error，自有页正常关闭、HTTP 服务 Ctrl+C exit 0。

原始截图为公开 API 返回的 JPEG 字节，R7 早期 .png 引用保留兼容软链，正式记录用 .jpg；
没有改动图像内容。最终 Light/Dark 实图位于 verification/screenshots 的
`web-r8-light-switch.jpg`、`web-r8-dark-switch.jpg`。主代理与独立角色均已查看并复核。

尚未完成的验收门：

- [ ] 用户手动解锁后，在最终 R8 Native 包完成实际输入、主题和视觉验收并正常退出。

系统 VoiceOver、完整 Editor GUI 项目作者／磁盘保存新进程重开，以及手动极窄 Slot 矩阵
未在本轮执行；内部语义、受约束几何与两种 ProjectSession 模式的自动回归不能替代这些观察。
Web 全矩阵及最终差异、Native 锁屏边界、原始命令和摘要见生成目录的
`verification/verification-report.md`、`verification/final-receipt-r8.json`，
可版本控制的来源及结果汇总见 [验收回执](evidence/switch-refactor-2026-10-24.json)。
