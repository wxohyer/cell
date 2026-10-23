# 字体启动内存重构施工与验收方案

状态：**用户已于 2026-10-22 批准；F0/F1 已完成限定范围验收，F0–F3 已阶段提交，F4 本轮字体范围证据已归档；未关闭产品项见当前结论**。
对应[源码审查与详细设计](../architecture/font-memory-refactor-design.md)。
阶段状态与实际验证见[实施记录](font-memory-refactor-progress.md)和[当前结论](font-memory-refactor-acceptance.md)，历史运行结果不作为本次测试。
路线已按用户补充改为直接采用 `skrifa + harfrust + vello_cpu`；不再先实施 ab_glyph 过渡版。

## 1. 组织与实施原则

按用户明确指定的角色执行：

| 角色 | 模型／推理 | 职责与权限 |
| --- | --- | --- |
| 主代理 | 当前主对话配置 | 设计、任务分配、manifest／lock／跨模块整合、证据复核与中文阶段报告 |
| 编码子代理 | **GPT-6.1 Sol / high** | 批准后按文件所有权实现与编写回归；不独自宣告验收或提交 |
| 独立测试子代理 | **GPT-6.1 sol / low** | 已建立；本轮审查方案，批准后负责环境、构建、测试、真实运行、性能和证据记录 |
| 独立审查代理 | 任务分配时注明 | 只读审查冻结候选，检查边界和未覆盖风险 |

用户已批准 F0 探针、F1–F4 编码和各阶段测试、实际运行、文档与独立提交。
每阶段冻结源码后由独立测试代理执行门禁；主代理复核证据，修复后只重跑受影响与未解决项目。
每一阶段一个可解释、可回退的提交，默认中文说明；不合并／推送到 main，除非后续获得对应授权。
实施分支为 `codex/font-memory-refactor`，从 `8815d26b` 创建，继续使用当前 worktree。

可控生成物统一位于 `/Volumes/App/codex/cell-font-refactor-2026-10-22/`，包括 target、日志、
探针结果、临时字体 fixture、QA 项目、截图、应用包和浏览器产物。源码与设计文档按仓库目录维护。
每阶段设置 `CARGO_TARGET_DIR`、`TMPDIR` 和测试输出参数，避免默认路径落到源码或系统盘。
如果权限不足，通过明确的目录授权处理，不偷偷改用别的生成物根目录。

## 2. 阶段依赖与交付

```text
用户批准
  -> F0 当前基线与冻结语料
  -> F1 三库后端、shaping 与中立布局候选
  -> F2 测量分离、生产切换与消费方迁移
  -> F3 工作集、生命周期与错误收尾
  -> F4 完整应用 / Web / 性能验收与文档关闭
```

F1 在测试目标中对照旧后端，生产继续使用旧入口；F2 经过完整门后统一切换。
编码可以在不共享文件的范围并行；构建和性能采样串行，避免占用与调度竞争污染测量。
所有权重叠时串行移交，不能两个代理同时改 `font.rs`、`manager.rs` 或 Cargo 文件。

### F0：建立当前 Release 基线和独立判据

交付内容：

- 冻结源码、锁文件、工具链、平台、字体资源摘要、发布项目身份、binary 摘要和构建参数。
- 新建最小字体诊断目标，只调用正式 EUI 入口；无窗口／无 GPU 与真实应用分别测量。
- 冻结旧后端的文本语料、行位置／边界／baseline／尺寸、逐字段允差和参考图；不能由新后端重新生成旧期望。
- 同时冻结新 shaping 目标的判据、语料及参数清单：字体、features、direction/script/language、
  variation、hinting、DPR。F1 先确认 API／画质并选定配置，再由独立测试和人工审阅冻结新 golden；
  探索样张不自动成为验收期望。保留旧→新的差异图与字宽／断行差异，不用旧布局约束掉正常合字／字距。
- 记录所有首屏文本实际触发的 face、唯一 glyph、atlas、布局 cache、来源访问和解析耗时。
- 查清默认三个测量上下文在真实启动中的触发情况，不用静态存在证明每个都会在启动时初始化。

建议探针矩阵，每组独立进程：

| 编号 | 输入／操作 | 隔离的问题 |
| --- | --- | --- |
| P0 | 空 manager | 程序与采样工具起点 |
| P1 | bundled / platform 目录，无文本 | 目录扫描、原始来源、零轮廓准备 |
| P2 | 注册应用字体但不显示 | 显式注册整 face 成本与新的校验时机 |
| P3 | 仅测量 Latin / CJK / mixed，完成统一测后驻留采样再退出 | 测量是否分配 bitmap、首个 CJK face 成本 |
| P4 | 同语料 measure -> 首次 paint -> 重复 paint | 几何复用、首次像素、热缓存 |
| P5 | 1 / 100 / 1000 / 5000 个唯一有效 glyph | 工作量是否随实际字形增长；绘制容量失败单列 |
| P6 | Regular / SemiBold / Italic / Mono / Math 与 TTC 多 face | 来源共享、face index、尺寸与字体映射 |
| P7 | 两个 atlas / 多个 manager / 10 轮 create-drop | 重复保留、缓存归属、退役与共享 |
| P8 | kerning 对、fi/ffi 合字、组合符、fallback cluster、行尾重 shape | cluster 编辑、换行上下文和输出膨胀 |
| P9 | 同 face 多 ppem / variation / hinting target，首次与热用 | face 级 shaper/hinting 首用、缓存容量和 Vello 暂存 |

P5 以字体真实支持字符构造固定语料并记录摘要；不把 unsupported glyph 或图集失败计成省内存。
使用系统字体的实验与 bundled-only 分列，避免平台字库变化使基准不可复现。

旧工具可参考 `/Volumes/App/codex/cell-player/performance-implementation/B/measure-font-probe.py`，
它采用 `footprint`、`vmmap` 和 `ps`；旧可执行文件、Release rlib 和结果不能直接复用。
新探针优先 Cargo 正式目标或测试支持包，避免手选错误 rlib。

退出：至少形成一套当前提交的有效冷进程内存／耗时基线、几何语料与真实首屏对照。
若缺少平台或前台条件，先完成 CPU 基线并明确未验门，不把锁屏背景样本当 GUI 前台成绩。
本阶段提交仅包含基准／回归基础和记录，不宣称产品已优化。

### F1：三库后端、shaping 与替代布局

编码所有权：`eui/src/font/backend.rs`、shaping／布局模块、测试专用对照适配；新增文件名按职责确定。
`data.rs`、`manager.rs`、`text_geometry.rs` 由同一字体内核编码代理顺序接入；主代理维护 Cargo。

工作：

1. 定向接入兼容的 skrifa/harfrust/vello_cpu；检查 read-fonts/font-types 共享、MSRV、最终 features 与 wasm。
2. Skrifa 以共享来源实现 cmap、line/glyph metrics、variation、按 glyph 轮廓／hinting，face 级准备懒建有预算。
3. Harfrust 对明确字体／script／language／direction／features 的 run shape；输出 cluster 全局 byte span，
   明确合字内部 grapheme caret，不能继续假设一个字符对应一个 glyph。
4. EUI 处理换行、unsafe-to-break、必要的行级重 shape、fallback 与行几何，彻底移除生产 Fontdue Layout。
5. Vello 只栅格化 glyph path；RGBA 暂存提取 alpha 到 R8，验证 coverage 合成，不接管 WGPU UI 渲染。
6. 验证源码／字节／运行输出预算、hinting/shaper 缓存和 glyph scratch；分配失败和无效轮廓不能静默通过。
7. 首版不增加长期 outline cache、全量 glyph 预热、多份亚像素 bitmap 或 Vello 的第二套文本缓存。

配置选择与符合性验证分开：先做 API／画质探索，确定 hinting/features 等参数，独立冻结新目标 golden，
然后才执行候选符合性与性能验收；不能把探索样张或候选自己的输出直接作为期望。

退出：独立 CPU 探针证明未展开整 face 轮廓；冻结的兼容／新 shaping golden、中文／公式视觉样张、
Native/wasm 检查通过；face 级首用开销、RGBA／path／hint/shaper scratch 和异常输入边界有证据。
生产仍可保持旧后端，候选以测试专用入口运行；不得发布运行时双后端选择器。
若目标三库无法通过画质／格式／资源门，形成具体证据后补充设计，暂停默认切换。

### F2：测量分离与生产接入

编码所有权：同一内核代理负责 `font.rs`、`manager.rs` 与逻辑 cache；另一消费方代理可在接口冻结后
负责 `widgets/widget/text_measure.rs`、TextInput、InputNumber、MathFormula。共享文件串行整合。

工作：

- `measure_text*`、编辑几何和公式测量走纯 metrics 路径；引入内部 measured layout，不修改公开
  TextLayout 的“可绘制 glyph quads”语义。Renderer 从同一逻辑结果准备像素。
- 归并 Scene 外三个静态 fallback，保留活动 Scene context 与作者验证的无字体 context。
- 迁移 TextGeometry 构造；切换默认后端，同时移除生产 Fontdue Layout/Font 与旧解析 cache。
- Retainer、Portal、UI Canvas、公式、导出保持来源身份／旧布局平移／跨 atlas 错误语义。
- TextInput／InputNumber 使用 shaped cluster 与原文 grapheme 的显式映射；fi/ffi 的内部停点、
  组合附加符、ZWJ、选择和 IME 与绘制一致。公式按语义 atom shape，不对 LaTeX 语法串直接 shape。
- 错误传播接入原 Host 整候选门；纯测量错误和绘制错误都不能发布新的失配命中／AX／IME 几何。

退出：纯 measure 不增加 raster 数、atlas glyph 数或像素 revision；正常编辑几何与实际文字对齐。
Editor、Showcase、Player 实际首屏和输入可用，Web 构建与浏览器 smoke 通过；
正常依赖路径不再构造 Fontdue Font，性能达到字体子系统的第一轮量化门。

### F3：工作集与失败生命周期收尾

工作：

- 覆盖、metrics、失败和布局缓存按条目／字节管理；同 glyph 多次使用复用，来源失败不过度重试。
- ShaperData、hinting instances、variation 缓存和 Vello Resources 按所有者与实际字节退休，
  不因第一次大 glyph／大字号永久保留峰值；不同 ppem/坐标/target 不错用缓存。
- 删除旧永久轮廓保留，统计原始字节、缓存、scratch 和 atlas；不重复保留新旧两套布局 LRU。
- 验证多窗口、DPI、关闭／重开、atlas trim / reset 和外部保留布局。
- 保留实际 GPU 在途资源所有权与多消费者上传；故障不发布空白／半帧，不通过清错误强行恢复输入。
- 若 F0 证明系统映射或目录扫描仍是主因，再在现有 Adapter 内做批次复用；不无证据引入异步字体系统。

退出：10 轮生命周期达到稳定工作集；所有容量、损坏来源与旧 mesh 回归通过；
真实故障窗口保存／重开保护通过，Editor 未确认 Draft 与已确认作品状态分别验证。
通用分页 atlas 留作后续，不能以本阶段完成宣称所有无限文本工作集永不超限。

### F4：完整应用验收与交付

使用最终冻结提交和最终应用包，分别运行 Editor、Showcase、独立 Player 与浏览器。
项目 QA 使用任务目录副本；EngineLesson 必须记录正式来源／Saved revision，不能把
`/Volumes/App/CellProjects/EngineLesson.cell` 与 `/Volumes/App/Cell Projects/EngineLesson.cell`
当成同一个项目。参考[既有项目纠正记录](engine-runtime-performance-2026-10-21.md)。

最终交付：阶段提交、设计／现状文档同步、可复核基线与候选报告、应用包、截图和未验项。
若整体内存仍高于产品目标，给出字体剩余占比和其它归属；不静默降低画质或删资源使数字过关。

## 3. 性能指标与采样规则

以下是**建议验收目标**，不是本轮已达到的结果。批准后 F0 固定具体语料、机器与基线，
F1 只能基于证据提出目标修订，不能为了通过验收事后换样本。

| 指标 | 第一轮门禁／目标 | 判定方式 |
| --- | --- | --- |
| 必须消除的机制 | 正常生产路径零整 face 轮廓预展开；纯测量零 bitmap 写入 | 源码／normal 依赖树、计数器和独立进程分配样本共同证明 |
| 字体隔离内存 | 标准 CJK 首屏（固定不超过 1000 唯一 glyph）较当前基线，字体增量 footprint 下降至少 70% | `文本后 - 同模式目录后` 与独立进程总值都报，列峰值及 5/15/60 s |
| 字体首屏耗时 | 上述冷文本累计准备 P95 下降至少 50%，目标不超过 100 ms | 目录完成至首 measure + 首 paint 完整成功；不含窗口／GPU，源 cache 冷暖分列 |
| 热文字工作负载 | layout/paint 热路径 P95 不回退超过 10% | 同一语料／重复率／缓存配置，绝对耗时和样本分布一起报 |
| 空应用与完整课件内存 | 同包／内容条件较当前基线有可归因下降；沿用空窗争取 400 MB、EngineLesson 争取 900 MB | 产品目标不是字体子系统硬保证，失败须列其它内存归属 |
| 可用启动 | 有既有 shader cache 的新进程，首屏可交互 P95 争取不超过 2 s，且不回退超过 10% | 首次呈现、输入资格、真实首击三项分别记录 |
| 首次交互 | 前台启动无需切出切回；输入到对应可见结果 P95 争取不超过 100 ms | 事件时间／呈现证据；不能用工具调用往返计时 |
| 生命周期 | 10 轮 Open/Stop / create-drop 后暖机低水位净增长 <5% 且 <20 MB | 实际 footprint 与 owner/cache 计数对照；不可回收项逐项解释 |
| 文字完整性 | 支持范围内无缺字／裁切／错字重／错光标／错公式基线 | 几何回归 + Native/Web 实际图像与输入 |

百分比在分母很小或噪声较大时可能无意义：F0 若发现该项原成本已经很小，应先记录并修订该门的
绝对阈值，不能把小于测量分辨率的变化写成收益。字体隔离门与整应用门分列，不用一方替另一方。

主对照区间固定为独立新进程中“目录完成”至同一固定语料首次 measure 和首次 paint 全部成功；
内存峰值覆盖这整个区间，不能在早期 measure 已分配后才开始计时／采峰值。
lookup、metrics、layout、raster 子阶段仅用于归因，不能把移到 measure 的工作从总成本中排除。
shape、hint 首次初始化及 alpha 提取也在该累计区间中；如果精确 ink 测量需要先 hint，不能把它
作为“目录准备”剔除。另报每个样本 run/cluster/glyph 数、hinting 模式和 RGBA 暂存峰值。
P3 measure-only 样本在 READY 后保持同样的 5/15/60 秒驻留点；P4 则在完整首 paint 后按同样时点采样。
目录初始化与进程总耗时／峰值另列，避免把成本前移到目录阶段后声称首屏加速。

采样要求：

1. 固定 Release 优化配置、机器、系统版本、电源状态、字体文件、窗口大小、DPR、课件内容与画质。
2. CPU 独立探针先各 5 次筛查；最终关键冷启动 A/B 交替各至少 20 个独立进程样本，报告中位数、
   P95、最大值与原始数据，注明经验 P95 的有限样本不确定性，不称严格统计置信界。
3. 冷进程、冷 glyph、暖 OS 文件 cache、首次 shader cache 分开；不通过清全机 cache 或制造 swap
   改变其它任务环境。采样期间不并行构建／渲染重任务；发现竞争时保留样本标记并重测受影响窗口。
4. macOS 同时记录 physical footprint、RSS、峰值、CPU heap 和映射；GPU、swap、缓存子账分别呈现，
   不与同一统一内存总量重复相加。drop 后分配器未归还 OS 的页单列，不能直接断言泄漏或释放失败。
5. Browser 的 WASM linear memory／可取得的 JS heap 与 Native footprint 分列。浏览器内存可能不收缩，
   用分配高水位和内部 owner 计数补充，不能把 WASM 页数冒充整浏览器内存。
6. 每个样本记录 source commit、binary SHA-256、字体／语料摘要、是否前台、DPR、阶段时间和失败状态。
   无效／超限／缺字样本不计成功性能；原始错误保留。

## 4. 自动验证入口

下面是实施阶段的命令清单，执行结果逐阶段记录，清单本身不表示通过。
`CARGO_TARGET_DIR` 和 `TMPDIR` 预先指向阶段目录；Cargo 使用锁定工具链和 `--locked`。

```bash
python3 scripts/check_environment.py
python3 scripts/check_docs.py
python3 scripts/workspace_dependencies.py --check
cargo fmt --all -- --check
git diff --check

cargo test --locked -p eui --lib font::
cargo test --locked -p eui --lib author_validation_tests
cargo test --locked -p eui --test font_build_gate --test text_edit_geometry --test atlas_versions --test atlas_meshes
cargo test --locked -p eui --test math_formula --test math_formula_declarative --test math_formula_parser
cargo test --locked -p eui_winit --lib ui_font_preparation
cargo test --locked -p render --test shared_ui_atlas
cargo test --locked -p eui_winit --lib font_capacity_failure_keeps_previous_complete_gpu_pixels_and_does_not_publish_empty_mesh -- --ignored --nocapture

cargo check --locked -p eui -p eui_winit -p render -p ui_showcase --target wasm32-unknown-unknown
cargo check --locked -p cell_editor -p cell --all-targets
cargo check --locked -p cell_editor -p cell --target wasm32-unknown-unknown
```

测试名、包名和 features 在实际执行前用当前 manifest / `--list` 核对；零匹配过滤不算通过。
受影响 EUI 完整测试、Player hosts、Editor 字体失败／作者状态用例随 F2/F3 运行，
必要时按[验证矩阵](validation-matrix.md)扩大调用方门，不盲目重复整个 workspace。
`shared_ui_atlas` 与显式 ignored GPU 测试要核实际执行计数和硬件适配器，不能把忽略算成通过。
共享源的 wasm check 不替代真实浏览器；Canvas／WebGPU 字形呈现、输入和 DPI 另验。

### 必须补充的有意义回归

| 回归 | 必须证明 |
| --- | --- |
| 纯测量、编辑几何、公式 measure | raster 数、atlas glyph 数、像素和纹理 revision 不变 |
| 首次 CJK 稀疏使用 | glyph 准备随实际请求增长；不分配整个 face 轮廓 |
| 字体借用和身份 | TTC 两 face 不串字；别名共享；跨 manager 同整数不串缓存；失效来源不沿用旧缓存 |
| 度量和排版 | em 换算、混合 baseline、bearing、空白/换行、DPR、grapheme/IME 与冻结旧语料和逐字段允差比较 |
| shaping | 正常 kern/liga/mark、cluster→全局byte、合字内部caret、unsafe断行重shape、输出预算；非Bidi支持边界明确 |
| hinting与变化坐标 | ppem/location/target一致，变化失效正确；首用和缓存成本单列，不能把全glyph style预分类冒称零成本 |
| R8接入 | 白色透明底RGBA的alpha提取无gamma／重复预乘；暂存先准入、tile/strip资源有预算与退休 |
| 错误与资源预算 | dimensions/乘法/complexity 先准入；无效轮廓不假装空白；失败不发布部分 UI |
| 旧布局／图集 | resize/reset/trim、Portal、Retainer、多 renderer、外部 glyph 平移、UI 导出不采错纹理 |
| 生命周期 | default measurement 无永久像素 atlas；两个窗口共享来源但分别上传；关闭一个不破坏另一个 |
| 注册校验 | 坏表立即报错、坏 glyph 首用可恢复错误；失败注册不污染成功目录 |
| 作者保护 | 字体失败时未确认 Draft 取消、已确认作者状态与迟到成功保留，保存／重开一致 |

旧语料是迁移对照，不要求所有 shaped 输出与 Fontdue 逐字符布局等宽。未批准变化、缺字／丢字符、
输入与绘制失配仍是失败；新 shaping golden 的来源和允差要独立冻结，不能由候选自己生成。

已有测试 `math_formula` 中名为 cold 的 Widget 实验复用 atlas，只能说明局部准备成本；
`text_edit` bench 默认预热 30 次，二者都不能代替新进程首次中文测量。
必须保留旧后端独立期望／人工视觉，不能把测试 oracle 一起改成候选后端后宣布等价。

## 5. 实际运行与视觉矩阵

| 环境 | 操作与证据 |
| --- | --- |
| EUI Showcase Native | 中文／英文／等宽／数学，10–32 字号，常规与半粗、输入框、长行、滚动、DPI；记录启动、截图、真实输入 |
| Cell Editor Native | 无项目首屏、项目打开、Inspector／Console／UI Canvas、IME preedit/提交/取消、保存重开、窗口关闭与再开 |
| 独立 Player Native | 简单 UI 和正确 EngineLesson 分开；首屏、首次按钮、播放／暂停／停止、同进程重新加载及退出 |
| Browser | bundled-only 与实际项目两组；网络字体不可用条件、首屏、缩放／DPR、输入/IME、公式、重载 |
| 故障候选 | 小预算强制 atlas 失败；此前完整 GPU 画面仍有效，失败的新布局无输入资格；正式保存／关闭继续工作 |
| 多窗口／导出 | 多消费者 atlas、一个窗口退役、retained mesh 重建；glTF 字体贴图及 UI 截图无错采样 |

图片必须来自最终候选 binary 与固定样本；编译通过、CPU 几何通过、GPU 像素通过、实际窗口通过分别记。
字体渲染不同允许已审阅的 shaping／hinting／抗锯齿变化，断行变化必须能归因于批准的排版策略；
缺字、文字变小、未说明的换行漂移、公式错位不是可接受的性能折衷。
后端替换并未新增声音功能；EngineLesson 保留既有播放／音频的可用性 smoke，听觉与字体视觉结果单列。

## 6. 文档、证据与回退

每阶段维护同一记录的 source manifest、测试命令／exit code／实际用例数、运行日志、截图和测量 JSON。
建议生成物结构为 `baseline/`、`f1/`、`f2/`、`f3/`、`final/`；正式摘要纳入仓库开发文档，
大文件仍留任务生成物目录。不可仅提供不可追溯的一个百分比。

需要同步的文档：`eui/README.md`、`eui/docs/fonts.md`、`eui/docs/text-editing.md`、
MathFormula 相关说明、必要的 eui_winit/render 合同、依赖说明与文档导航。
为长期后端决策记录新 ADR，并说明与 ADR-0013 的关系；实施结果与设计批准分开记录。

回退按阶段 commit 进行：F1 候选未切生产可独立撤销；F2 生产切换若回退，需同时回退布局／测量／
backend 和对应依赖，不能只换 raster 调用留下半套体系。无作品格式迁移，QA 项目和作者数据无需转换。
不建立永久运行时双后端开关；参考后端仅在测试中保留到最终验收结束。

最终报告必须分别列出：实现范围、编译、自动测试、Native 运行、Web 运行、视觉、性能、生成物与限制。
未达到某个目标时不能把阶段提交当整体通过；若要缩减已批准范围，先报告具体阻碍和候选处理。

## 7. 用户批准范围

用户于 2026-10-22 批准：直接采用 skrifa + harfrust + vello_cpu、以 shaping cluster 接入 EUI 布局与编辑、
测量与像素分离、灰度 atlas 和原错误／作者合同、F0–F4 阶段与性能／验收目标。
这包含正常字距／合字带来的可审阅排版变化，不包含完整 Bidi 或全部复杂脚本产品支持承诺。
编码子代理使用 GPT-6.1 Sol high，独立测试使用 low；每阶段测试、实际运行、文档完成后独立提交。
