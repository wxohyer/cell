# 字体启动内存重构：源码审查与详细设计

状态：**用户已于 2026-10-22 批准；生产后端迁移与本轮字体范围验证已落地，实际结果和未覆盖项见当前结论**。
审查工作区为 `/Volumes/App/worktrees/bb2b/Cell`，源码基线
`8815d26b7998223a3bd21d9d0c7a54a20d3d7d02`（detached HEAD，开始时工作区干净）。
本文记录源码审查、已批准设计与[施工方案](https://github.com/wxohyer/cell/blob/92fdd4a8417a2a6cf4fa816f6df1a68f6a500772/docs/development/font-memory-refactor-plan.md)。
实施、当前性能与验证证据见[阶段记录](https://github.com/wxohyer/cell/blob/92fdd4a8417a2a6cf4fa816f6df1a68f6a500772/docs/development/font-memory-refactor-progress.md)。历史数值不作为当前实测；[当前验收结论](https://github.com/wxohyer/cell/blob/92fdd4a8417a2a6cf4fa816f6df1a68f6a500772/docs/development/font-memory-refactor-acceptance.md)区分已验范围与产品限制。
路线修订：用户提出直接采用 `skrifa + harfrust + vello_cpu`，本稿已据此调整；
此前 ab_glyph 首选提案被替代；用户已明确授权此修订版的 F0–F4 实施、验证与独立提交。

## 1. 目标与建议决策

用户主要问题是程序启动占用过大内存，同时希望启动快、首次交互可靠、文字体验良好。
建议本版将字体准备粒度从 **face 内所有可访问字形** 改为 **实际请求的 glyph**，
并将文字测量与像素准备分离。最终生产文本路径移除 `fontdue::Font` 和 `fontdue::Layout`。

已批准的实施边界：

1. 保留 `FontManager`、`FontDatabase`、现有字体资源、fallback 次序与 `FontId` 身份规则。
2. 直接采用 `skrifa + harfrust + vello_cpu`：字体读取／轮廓、OpenType shaping、单字形 CPU 栅格化各自负责一段。
3. EUI 拥有 fallback、run 切分、换行与编辑几何；适配 shaping cluster，保留字号语义，不依赖 egui 控件体系。
4. 纯测量只产生 metrics、行与光标几何；实际绘制才准备字形像素。统一三个 Scene 外默认测量入口。
5. 保留现有灰度 atlas、纹理版本、多消费者上传、整帧错误与输入资格合同。
6. 用当前提交的 Release 独立进程和真实 Editor/Player/Web 验收判定收益；不以旧数据宣称达标。

本版将 shaping 作为正式生产路径，首个验收范围为现有主要 LTR 中文、拉丁及混合 UI。
默认 OpenType kerning／标准合字可能改变旧的字宽和断行，必须作为可审阅的排版变化验证，
不能再要求所有文本与 Fontdue 的字符布局完全相同。
本版不承诺完整 Bidi、自动 RTL 段落排版、所有复杂脚本编辑、彩色 Emoji、富文本段落、
异步字体替换或新的字体资源格式；引入 shaper 不等于这些产品能力全部具备。
通用多页 atlas、逐 glyph GPU 驱逐也不作为本版前置工作；已有容量错误的正确性仍必须通过。

## 2. 审查结论与证据

### 2.1 主要成本已经从目录初始化转移到首次使用

当前字体入口见 [font.rs](https://github.com/wxohyer/cell/blob/92fdd4a8417a2a6cf4fa816f6df1a68f6a500772/eui/src/font.rs)、[manager.rs](https://github.com/wxohyer/cell/blob/92fdd4a8417a2a6cf4fa816f6df1a68f6a500772/eui/src/font/manager.rs)、
[cache.rs](https://github.com/wxohyer/cell/blob/92fdd4a8417a2a6cf4fa816f6df1a68f6a500772/eui/src/font/cache.rs)、[data.rs](https://github.com/wxohyer/cell/blob/92fdd4a8417a2a6cf4fa816f6df1a68f6a500772/eui/src/font/data.rs)。
下表行号均对应上述源码基线，后续文件变化时以符号名为准。

| 事实 | 源码定位 | 影响 |
| --- | --- | --- |
| `FontManager::new` 注册内置来源，`platform_default` 发现平台目录 | manager.rs:285、371；data.rs:23 | 已不在默认注册时展开所有 face |
| 系统目录首次同步扫描，进程内共享 | system.rs:16–23 | 目录扫描耗时要单列，不等于轮廓解析成本 |
| `prepare_text` 先 cmap 查询，再只准备实际选择的 face | manager.rs:598–677 | 不能重复实施旧的 face 懒加载优化 |
| `ParsedFaceCache::acquire` 调用 `Font::from_bytes` | cache.rs:158–170 | 首次显示少量中文仍可能展开大型 CJK face |
| 应用 `register_font_variant` / collection 注册同步 acquire | manager.rs:395–429 | 未显示应用字体也会展开轮廓 |
| 测量入口调用完整 layout，layout 随后插入 atlas | font.rs:386–427、572–602 | 只求宽高也付出像素准备成本 |
| 三个默认静态 `FontAtlas` | widgets/widget/text_measure.rs:72、103、145 | Scene 外普通测量、带 options 测量和编辑路径分别保留像素及布局缓存 |
| 默认解析缓存目标为 4 个 ready face | cache.rs:9、192–235 | 是数量软目标，不能限制单个大 face 的内存 |
| 布局 LRU 有条目、字形、估算字节限制 | font.rs:34–37、667–703 | 每 atlas 上限 4096 项 / 256k glyph / 32 MiB，外部布局不计入 |
| atlas 已有准入限制 | font.rs:73–86、873–894 | 默认 4096 边长、16 MiB R8、65536 glyph，不能说当前无预算 |
| TextGeometry 对外中立，构造仍读取 Fontdue Layout/Font | font/text_geometry.rs:36–98 | 需要替换构造依赖，保留消费方的字节偏移、行、光标合同 |

实际链路是：

```text
Widget 测量 / 文本绘制
  -> 当前 Scene 字体上下文，或默认测量上下文
  -> FontAtlas::layout_text...
  -> FontManager::prepare_text：选择用到的 face
  -> ParsedFaceCache::acquire
  -> fontdue::Font::from_bytes：展开该 face 的可访问 glyph 轮廓
  -> fontdue::Layout -> TextGeometry
  -> 字形栅格化 -> FontAtlas
```

锁定的 Fontdue 0.8.0 源码 `src/font.rs:258–309` 枚举 cmap，按设置收集 GSUB 字形，
分配 `glyph_count` 长度的数组并生成轮廓；`Glyph` 保存展开的线段数组。
`src/layout.rs:420–426` 的 `append<T: Borrow<Font>>` 依赖具体 `fontdue::Font`。
所以仅把 `rasterize_indexed` 换成另一个库、继续使用 Fontdue 布局，无法消除主要结构性成本。
源码可复核于 [Fontdue 0.8.0](https://docs.rs/crate/fontdue/0.8.0/source/src/font.rs)；
本轮还核查了本机 Cargo registry 中的锁定源码。

### 2.2 已有优化和保护应继续使用

- 目录与解析对象分离、实际 face 懒准备、跨管理器共享来源、稳定 ID 与布局紧凑索引分离已经实现。
- 系统 TTC 数据通过 fontdb 的访问作用域借用，不为每个 face 复制整个文件。
- 已有 Scene 字体测量 context 和作者结构校验用的无字体 context；后者不应初始化真实字体。
- 纹理 `identity/generation/content_epoch/revision`、保留布局重建、跨 atlas 拒绝、多消费者上传已存在。
- `eui_winit::UiFontPreparation` 把字体错误作为整候选失败；Editor 保留已确认作者状态及保存保护。
- 现有 TextInput 已按 grapheme 导航／删除，光标、选区和 IME 位置共用 TextGeometry。
  这不等于完整复杂文字 shaping。

保留合同见 [字体文档](../../eui/docs/fonts.md)、[文本编辑](../../eui/docs/text-editing.md)、
[共享 Host](../../eui_winit/README.md) 和 [输入与作品权威](editor-interaction-command-contract.md)。

### 2.3 历史数值与当前未知项

仓库[性能实施记录](https://github.com/wxohyer/cell/blob/92fdd4a8417a2a6cf4fa816f6df1a68f6a500772/docs/development/cell-runtime-performance-progress.md)已经记录：

| 样本 | 历史结果 | 本次用途 |
| --- | --- | --- |
| 旧默认 FontManager | 约 1.462 GB，20 face | 说明早期整 face 预解析问题，不作为当前基线 |
| B 阶段默认目录 | 2,933,240 B、53 ms、parsed=0 | 证明目录懒加载已有收益；不包含显示文字 |
| B / D EngineLesson 前台 | 约 932.0 / 929.1 MB | 说明历史整应用尚有较大工作集；不能全部归给字体 |

当前提交新增了数学字体等内容，不能复用旧的 face 数和可执行文件数值。
本轮源码足以确认整 face 解析机制，尚不足以量化它在当前 Editor/Player 启动中的占比。
批准后的 F0 必须重测：目录、拉丁首屏、中文首屏、公式、完整应用，以及各自冷启动峰值。
若测量表明字体不是当前整应用主要成本，仍按证据汇报，不把 GPU/模型成本计作字体收益。

### 2.4 需修正文档的位置

`eui/docs/fonts.md:20` 的“保存已解析 face”与现有轻量目录不符；`:21` 对 FontAtlas 职责的
描述遗漏其布局与 LRU；`:134` 把 grapheme 统列未实现，与已有编辑几何不符。
实现阶段同步这些现状与新合同；旧性能计划保留历史基线说明，不改写成当前事实。

## 3. 对照 egui：借鉴机制与技术选择

本设计使用固定参照，避免把一个版本的实现当成 egui 永久架构：

- egui **0.33.0**，提交 `28cbd73c5c0862c8a66321ebdfaebfce4839fabb`：
  [字体实现](https://github.com/emilk/egui/blob/28cbd73c5c0862c8a66321ebdfaebfce4839fabb/crates/epaint/src/text/font.rs)
  与 [字体目录／布局缓存](https://github.com/emilk/egui/blob/28cbd73c5c0862c8a66321ebdfaebfce4839fabb/crates/epaint/src/text/fonts.rs)。
  可借鉴按字符缓存度量、按 glyph/尺寸缓存像素和按需取轮廓；其 Owned 字节路径与亚像素策略
  不能直接照搬到 Cell 的大型 TTC 来源和内存目标。
- egui **0.36.2**，提交 `49682f8baa058bf49e011035cfbd6e825f88a5ef`：
  [字体实现](https://github.com/emilk/egui/blob/49682f8baa058bf49e011035cfbd6e825f88a5ef/crates/epaint/src/text/font.rs)
  与 [依赖清单](https://github.com/emilk/egui/blob/49682f8baa058bf49e011035cfbd6e825f88a5ef/crates/epaint/Cargo.toml)。
  已采用 skrifa / harfrust / vello_cpu 路线，提供更广的文字能力。
  本次以该固定版本的字体栈为主参考，采用三个库而不引入 epaint 的整个 UI／图集体系。

| 方案 | 对本次问题的作用 | 取舍 |
| --- | --- | --- |
| 继续调 Fontdue face 数量或挪到后台 | 不能消除一个大 face 的轮廓展开；可能把卡顿移到首用 | 不作为主方案 |
| ab_glyph 按 glyph + EUI 轻量布局 | 可消除整 face 轮廓保留，迁移较小 | 原提案备选；本次不实施这条中间路线 |
| skrifa + harfrust + vello_cpu | 按 glyph 准备，同时获得 shaping、hinting／变量字体的底层能力 | **本版目标路线**；需接好 cluster、缓存、灰度输出和预算 |
| 直接引入 epaint / cosmic-text 整体文本系统 | 可复用更大一套排版与缓存 | 会重叠 Cell 现有身份、图集、编辑几何和错误边界；本版不采用 |
| CoreText / DirectWrite 分平台渲染 | 可使用系统文本栈 | Native/Web 行为和回归面扩大；本版保持共享 Rust 路径 |
| fork Fontdue 改成 lazy glyph | 可保留部分布局代码 | 长期维护第三方内部耦合和上游差异；不作为首选 |

固定参照 egui 的[工作区依赖](https://github.com/emilk/egui/blob/49682f8baa058bf49e011035cfbd6e825f88a5ef/Cargo.toml)
给出一组起点：`skrifa 0.44.0`、`harfrust 0.12.0`、`vello_cpu 0.1.0`。
这三个库目前不在 Cell 的锁文件中；批准后作定向依赖接入并生成锁文件，后续构建使用 `--locked`。
参照中 skrifa 与 harfrust 共享 read-fonts 0.41 系列的版本约束，不能独立追新制造重复解析层。

| 库 | Cell 中的职责 | 不应扩大到的职责 |
| --- | --- | --- |
| skrifa | cmap、字体／glyph metrics、variation、单 glyph 轮廓与 hinting | 不拥有应用字体目录、Widget 或作品状态 |
| harfrust | 对有字体、方向、script、language、features 的 run 进行 shaping，返回 glyph ID／position／cluster | 不提供完整段落 Bidi、fallback 管理、自动换行或 GUI caret |
| vello_cpu | 把当前 glyph 的轮廓栅格化到受限暂存区 | 不替换现有 WGPU UI／Scene 渲染器，不栅格化整个窗口 |

低启动内存依靠来源共享、惰性 face/shaper/hinting 准备、实际 glyph 轮廓和有界缓存，
并非只更换库名。ShaperData、HintingInstance 和 Vello Resources 都要计入工作集；
不得在目录扫描时为所有系统字体初始化这些对象。

F1 对实际 bundled 字体、平台 CJK/TTC、1×小字号和独立冷进程验收。
若字体格式、画质、预算或 Web 门不过，返回具体设计修订；不静默切回 ab_glyph 或删减正常字体能力。

## 4. 目标结构、所有权与 API 迁移

第一版在 `eui/src/font/` 内拆职责，暂不新建 crate；该模块已经拥有公共请求类型和主要消费者。
只添加能解释实际依赖的私有模块，不为形式统一新增服务层或全局资源管理器。

```text
FaceData：静态 / 应用 Arc 字节 / 系统借用来源
      |
FontManager / FontDatabase：稳定身份、字族、覆盖与匹配
      |
私有 FaceAccess：skrifa，批量 cmap / metrics / 单 glyph 轮廓
      |
RunBuilder / harfrust：glyph positions / 原文 cluster
      |
TextLayoutEngine：换行、行与 UTF-8 / grapheme / caret 几何
      |                         |
测量 / TextGeometry              绘制准备
不写像素                         按 glyph 准入、vello_cpu 栅格化
                                |
                         现有 FontAtlas / TextureVersion
                                |
                         现有 Renderer / UiMesh / render
```

| 现有入口或内部对象 | 目标 | 迁移规则 |
| --- | --- | --- |
| `FontRequest` / `FontRole` / family / weight / style | 保留 | 不改作者文件、CSS 字段或默认字体资源 |
| manager 局部 `FontId(u16)` | 保留 append-only | 不能用另一个 manager 的相同整数命中缓存 |
| `FaceData.key + collection_index` | 作为后端来源身份 | 来源变更后使用新 identity；不能用族名或文件名作为唯一缓存键 |
| `manager.font() -> Arc<fontdue::Font>` | 私有作用域 FaceAccess | 返回中立 metrics / glyph 结果；后端类型不越过模块边界 |
| `PreparedFonts { ids, fonts, selected }` | 已选 face 的 shaping runs / cluster / glyph identities | 直接携带稳定 face 身份与原文范围，删除 Fontdue 数组下标依赖 |
| `ParsedFaceCache` | 有界覆盖／metrics 缓存及诊断 | 删除整 face 轮廓 ready cache 和串行整字体 parse gate |
| `TextGeometry::build(fontdue...)` | 消费中立 positioned glyph / line 数据 | 对外 UTF-8 偏移、grapheme stop、baseline 等继续提供 |
| `measure_text*` | metrics-only layout | 可以读单 glyph bounds，不产生 bitmap，不改 atlas revision |
| `layout_text* -> TextLayout` | 保留可绘制兼容门面 | 通过新逻辑结果 + 绘制准备生成现有公开 glyph quads；不再用它做纯测量 |
| TextInput / InputNumber 编辑布局 | metrics-only 文本结果 | 与绘制共享同一次逻辑几何；不存在独立估算光标 |
| 默认三个静态 atlas | 一个受限 metrics-only 默认上下文 | 正常 Scene 使用既有活动上下文，作者验证仍使用无字体上下文 |
| `FontCacheStats` 等诊断 | 新工作集统计 | 不把 glyph 准备次数伪装成旧整 face parses；明确弃用／迁移旧计数 |

公共 `TextLayout` 的 bounds / geometry / glyph rect 可被外部使用，不能悄悄返回空 glyph 数组。
新纯几何结果先作为内部类型（例如 `MeasuredText`），由 TextLayout 门面构造绘制兼容结果。
Renderer 需能准备 metrics-only 结果；保留旧的外部布局平移和跨 atlas 拒绝行为。
这允许旧公开绘制 API 正常工作，同时真正移除测量和编辑阶段的像素准备。

`MeasuredText` 至少包含：catalog／来源身份、布局参数与 generation、原文 byte range、各 glyph 的
稳定 face/glyph ID、logical origin、advance、无 UV 的 ink bounds／paint bounds，以及共享
TextGeometry。公式现用 glyph rect 决定墨迹外溢、上下标与根式间距，因此不能只提供行宽／baseline。
ink bounds 可以按需读取一个 glyph 轮廓；“不生成 bitmap”不等于“只能用 advance 估算”。
公式内部的逻辑缓存改存这些无 UV 数据，最终绘制才形成 TextLayout 或 paint quads。
公式 `FormulaPaint::Text` 持有 measured result 与 origin，公式内存预算同步统计新结构；
paint 只补字形像素／UV，不重算公式排版。ink、advance 与抗锯齿 paint envelope 分别保留。

生产默认只保留一个后端；对照用的 Fontdue 仅允许留在测试／基准目标或冻结基线可执行文件中。
最终检查 normal 依赖树与符号路径，而不是仅搜索 `rasterize_indexed` 调用消失。

## 5. 按字形后端的具体合同

### 5.1 来源、借用和批量

- 内置字体保持静态借用；应用字体保持共享不可变字节，增加 Arc 所有权入口可以避免已有 Arc 再复制。
- 系统字体继续通过 fontdb 窄 Adapter；同一 face 的 cmap、metrics、轮廓请求按批处理。
  沿用来源 stamp 校验，访问失败返回可恢复错误；不在缓存里存储越过借用期的裸切片或伪造 static。
- 同一 TTC 内不同 face 必须区分 index，别名可共享来源。系统映射次数、字节访问次数加入诊断。
- 第一期不永久缓存所有系统字体二进制、不预热全部字形、不构建全字符 cmap HashMap。
- 覆盖判断和 shaper／outline lookup 使用相同 FontRef、face index 和 variation 语义。
  cmap 覆盖不保证一个完整 cluster 可正确 shape；需要时对缺失 cluster 重新选择 fallback 并重做该 run，
  再确定最终布局。不能出现“报告覆盖却输出 .notdef”或绘制时再偷偷替换字体。
- ShaperData 按实际使用 face 懒建、预算内复用，shaper instance 按当前坐标短期构造。
  HintingInstance 按实际使用 ppem/target/location 懒建，限制缓存字节与实例数，不按全部字号预建。
  裸字体切片不能逃逸来源访问作用域；若选择 owner/dependent holder，必须共用同一原始来源所有者。

本路线仍有 face 级首用成本，不能宣称全部操作都是逐 glyph：Harfrust 的 ShaperData 持有
OpenType/AAT 查询元数据和固定大小 cmap cache；Skrifa hinting 可能建立解释器数据并执行字体程序。
AutoFallback 在部分无指令 TrueType 字体上采用 autohint，其 GlyphStyles 会预分类全部 glyph
（是样式元数据，不是全部轮廓），需要按 face 共享，不能每换字号重新预分类。
这些对象在首次实际 shaping／hinted ink／paint 需求才初始化；普通 cmap／advance 查询不强制 hint。
精确测量若先触发 hint，这份成本仍计入首次 measure+paint 的累计耗时和峰值。
不能通过不报告此成本，或静默禁用 autohint 来取得性能成绩。

### 5.2 字号、坐标与排版

Cell 的 font_size 继续表示逻辑像素的 em 大小。设 `physical_em = font_size * DPR`，
`font_units_scale = physical_em / units_per_em`。
Harfrust 输出的 font-unit advance/offset 统一按该比例转换；Skrifa 使用相同 physical ppem、
variation location 和字体 metrics。y-up offset 转成 y-down 只做一次，保留 fractional advance，
不对每个 glyph advance 单独 ceil，从而避免累积字距误差。

EUI 先按段落与明确的 script/language/direction/font 形成 runs，再用 Harfrust shape；
grapheme 不拆到不同 fallback face，Common/Inherited 字符归入适当邻接 run。首版验收支持 LTR
中文、拉丁及混合 UI，unsupported direction/script 有明确诊断，不宣称已实现 Unicode Bidi。
一般 UI 采用正常默认 shaping features（含字体支持的 kerning、标准合字、mark positioning），
不通过全部禁用 features 伪装成已接入 shaper。数学公式由语义 atom 指定字体和 features，
不能把完整 LaTeX 字符串作为普通段落 shape；公式布局本身仍由现有公式引擎负责。

换行不能简化成遇空格断行。当前 Fontdue 0.8.0 使用基于 Unicode 10 数据的 linebreak 状态表；
首版在私有兼容模块提取必要的断行分类／状态表，保留原版权、许可、来源版本和摘要，
布局控制流由 EUI 的 shaped runs 驱动，不复制整套 Fontdue 引擎。以安全的 Rust 字符迭代代替
旧库私有 UTF-8 解码，保留硬／软断行优先级、跨 run 的断行状态和控制字符行为。
这是一份有限的兼容数据与算法依赖，不引入另一个字体后端；Unicode 规则升级另立变更。
可断行点要与 grapheme、shaping cluster 和 unsafe-to-break 标记相交；候选边界若改变上下文，
在确定的行范围重做 shaping，带正确行首／行尾上下文，并有明确次数和 glyph 输出预算。
不能简单切开一个合字的 glyph 数组，也不能因重新 shape 宽度变化而无限试排。

`MeasuredText` 需要额外保存 run/script/language/direction/features 与原文全局 byte offset；
每个 glyph 记录 cluster byte span，支持多字符合一 glyph 和一个 grapheme 对应多个 glyph。
cluster 与 grapheme 不等价，不能沿用“glyph 数等于字符数”的内部假设。
caret 仍按原文扩展 grapheme 导航：多个 grapheme 合为一个 LTR 合字时，首版将该 cluster 的
advance 区间按 grapheme 数确定性分配停点（无量化误差累积）；组合附加符／ZWJ 内不增加停点。
这不是精确字体 GDEF ligature caret 或复杂脚本编辑承诺。单击命中、选择和 IME 使用同一停点表；
测试必须检查合字内部停点和原文字节往返，不能吞掉原可编辑字符。

F0 冻结以下旧行为；F1/F2 用同一语料比较，不靠新后端自己证明自己正确：

- 单行／多行、空串、尾换行、CRLF、连续与尾随空格、Tab、CJK/英文混排和缺字；
- wrapping 的断行位置、行高、baseline、ascent/descent、可见墨迹外溢；
- 组合附加符、ZWJ emoji 的编辑边界安全，不能承诺本来不支持的复杂字形组合正确；
- 同行混合数学斜体／常规 face，公式分式、根式、上下标及推导对齐；
- 10–32 常用字号和大标题，DPR 1 / 1.25 / 1.5 / 2，以及跨屏切换。

字形 advance、ink bounds 与 caret 是不同量。bearing 只应用一次，y-up 字体坐标转换到 y-down
UI 坐标有独立回归。Raster 输出不同可允许抗锯齿边缘差异，但不能用宽松像素阈值掩盖字号缩小、
缺字、裁切、基线偏移或换行改变。

F0 仍冻结旧基线，同时为本次明确引入的 shaping/hinting 变化冻结独立目标判据与参数清单；
F1 完成 API／画质探索并确定 hinting/features 后，由独立测试与人工审阅冻结新 golden，随后才验收。
严格保留原文、全局 UTF-8 byte range、grapheme 导航／删除语义、无丢字／重复字、布局与输入一致性。
kerning/ligature/mark 变化可能导致字宽、换行、glyph 数和 caret 位置变化，不再以旧 Fontdue 完全相等为门。
新目标 golden 固定字体摘要、features、script/language/direction、variation、DPR 与 hinting 策略，
由独立可信 shaping 样例／规范字体测试和人工差异审阅共同确定；不能用候选现场生成自己的期望。
原样兼容语料与新目标各自冻结允差：caret/advance/baseline 默认 1/64 逻辑像素，ink/paint 边界
默认 1 个物理像素，均不得引起裁切或公式布局失败。所有预期断行变化量化并留差异图，
不能看到候选偏差后再放宽阈值；缺字、错映射或光标与绘制不一致始终是失败。

### 5.3 栅格化与临时内存

每次只准备当前 glyph。先检查 glyph、字号与有限值，取得或计算 bounds，再做尺寸、乘法溢出、
图集摆放及像素预算准入，最后生成像素并提交。空格等无墨迹 glyph 保留 advance，不分配像素。
按锁定 egui 参照，Skrifa 轮廓经 path 交给 Vello CPU，输出透明底白色 glyph 的 RGBA 暂存图。
Cell 提取 alpha coverage 写入 R8 atlas，丢弃临时 RGB；不宣称所用 API 原生直接输出 R8。
alpha 是覆盖率，不套 sRGB gamma、字体颜色或二次预乘；透明、边缘和完全覆盖像素都要回读验证。
最终 Tint／合成继续由现有 UI shader 执行，不把 atlas 长期改为 RGBA，也不替换界面渲染后端。

首版不长期缓存整套轮廓，也不另建全局 bitmap 副本。Vello RenderContext、Resources、Pixmap
在可执行的范围复用并有容量／退役边界，不能用一个巨大曾用 glyph 永久 pin 住峰值 scratch。
临时 RGBA 的 `stride_bytes * height`（紧密排列为 `4 * width * height`）、path、
Skrifa draw/hint scratch、Vello tile/strip 缓存、
输出 R8 和 atlas 扩容旧新重叠均独立计数；仅 R8 保留字节不能说明准备峰值。
glyph key 包含来源／face、glyph ID、物理 ppem、规范化 variation、hinting target/mode、
AA／subpixel bin 和影响像素的 transform；量化值同时用于 key 和实际 raster。

不默认引入 egui 的多份亚像素位置 bitmap。先保持当前像素定位质量，若 F1 小字号画质门不过，
再在有证据的范围评估有限亚像素分桶，并重新计算像素预算。

首版使用确定的 grayscale hinting 目标；布局使用 Harfrust fractional advance，绘制不擅自替换为另一套
hinted advance。度量所需 ink bounds 与 paint 必须使用同一 ppem/location/hint 策略。具体 hinting target
按锁定 API 和 1×/2×画质在 F1 冻结，随后纳入 golden、缓存 key 和性能对照，不在测量时偷偷关闭。

F2 的真实调用方回归补充一个显式兼容例外：内置 Inter `↺`（glyph 1882）在 ppem 26
触发严格 hint 的 `InvalidCvtIndex`，同源独立 FreeType 2.14.3 DEFAULT 成功、PEDANTIC
返回 Invalid_Reference。该类错误可在同 glyph／来源／ppem／坐标下局部 unhinted 重试一次。

QA-13 增补第二种情形。编译期内置 JetBrains Mono 的字形在 `LOOPCALL` 发生
`ExceededExecutionBudget` 时，先按原 VM 预算停止，再复用同一无指令重画流程。
来源按静态字节和集合索引核实，外部字体、其它操作码及无字形上下文的执行超限仍拒绝。
两种兼容重试都由测量和像素准备统一调用并单列计数。
其它 HintingFailed、Read、坏轮廓和路径／像素预算仍拒绝。
不用 Skrifa 的 non-pedantic 分支整体吞掉 hint 错误；Skrifa vendor 只增加窄分类查询，
不改其 VM／scaler 算法。新例外的源摘要、独立判据与图像保留在 F2，F1 冻结记录不回写。

同轮畸形输入回归发现惰性 Glyf Reader 的数组读取失败可能被上层当成合法空 outline。
EUI 在请求级别增加公开 Reader 的结构资格：contour／指令／点／component 完整、33 项
祖先栈／32 深度、最多 `min(glyphs,4096)` 次出现及累计点工作预算，放在 Skrifa 递归准备前。
合法 10 字节零 contour 的原最小 12 字节门槛由同版本 read-fonts 修正；快速读点在既有
buffer 长度校验后对零点直接成功，避免读取末尾字节并越界写入空 flags。零点仍由原
Skrifa 路径设置 phantom points 和执行指令，不用拒绝合法空 child 或尾部字节来换取
坏数据门通过。该检查不是全字体扫描或完整 OpenType 验证器。

**资源边界必须诚实：** Skrifa、Harfrust、Vello 均有内部准备／分配；像素准入不等于
已限制 shaping 膨胀、复合 glyph、hinting 程序或 path 的临时成本。F1 核验各层递归与复杂度，并通过
有超时子进程的畸形字体和高复杂 glyph 用例。测试完成不代表已经证明任意输入的硬实时边界。
F1 提交一份 API 预算审查：每个分配／递归／循环的上界在哪里执行、库内可否中止、
最终 feature 组合、单 run 输入／glyph 输出、重排次数、path elements、单 glyph RGBA 大小、
hinting cache 字节、同进程最大在途任务与总 scratch 准入如何约束。
若 API 无法满足边界，则先补充设计并返回评审，不能只在库内分配完成后计数，
或未经评审扩展为自研字体解析器。
拒绝仅适用于明确损坏／不支持或超出已声明预算的输入；不能把输入文件大小或 face 数量宣称为
完整内存上限。此门未过，不能将新后端设为生产默认。

### 5.4 注册校验与失败时机

显式注册由“Fontdue 整 face 轮廓展开”改为“来源、目录、face index、必要 metrics/cmap 校验”。
部分损坏轮廓会延迟到首用 glyph 才发现，这是明确的错误时机变化，需要更新 API 文档与回归。
若库以 `None` 同时表示无墨迹和不支持轮廓，适配层须区分可接受的空格、missing glyph、
不支持格式和损坏来源，不得把错误静默绘成空白。

内置必需资源继续构建前校验，新增 glyph corpus 覆盖；系统发现失败保留注册诊断与正常 fallback。
来源解析失败可按已确定的匹配策略选择下一 face；一份布局一旦确定 metrics，绘制时不得临时换字体。
未知绘制错误或预算超限使完整候选失败，经既有 Host 错误门处理。

“拒绝不支持来源”不能缩减当前有效字体支持来通过测试。F0 盘点现用 TTF/TTC/CFF／变量 face
的实际表现与默认坐标；新后端对当前可正常使用的 face 必须通过等价门，否则 F1 不通过或提交
明确替代设计。资源限制针对异常／超预算来源，不能把正常系统 CJK 列为 unsupported。

## 6. 测量、缓存与生命周期

### 6.1 测量与绘制分离

Scene 的现有活动字体 context 持有逻辑字体服务；纯测量和编辑只访问这个服务。
Scene 外默认入口归并成一个 metrics-only context，不持有纹理／bitmap。
运行期间借用冲突不得悄悄改用不同字体集的全局服务；需用可重入的只读目录与短缓存锁，
或返回明确准备错误，避免测量与绘制不一致。

逻辑布局缓存 key 包含文本、resolved face 身份／catalog revision、字号、DPR 兼容度量参数、
宽度与行高，以及 script/language/direction/features、variation 和影响 metrics 的 hint 策略。
atlas content epoch 不属于逻辑排版语义；单独像素重置只让绘制缓存失效。
DPR 改变仍按首版兼容度量规则重新测量，不宣称所有逻辑位置与 DPR 无关。

明确区分两类缓存：Scene 正常布局按新 DPR／catalog revision 重排，生成新 measured result；
旧公开 TextLayout 的兼容重绘则保留调用方已经平移的 glyph rect，只在同来源 atlas 重新准备像素。
它不会悄悄改写旧几何或成为新 DPI 下编辑命中的权威。需要新布局的消费方通过新 key 重建，
旧 mesh 继续按现有 generation/content epoch 规则修复或拒绝。
公式的逻辑 stamp 包含 catalog/metrics revision、字号、DPR 度量策略及表达式参数；
atlas identity/content epoch 仅标识绘制资格，单独 trim 不使逻辑公式重新排版。

TextInput 的命中、选区、IME 和绘制必须共享同一份不可变几何。MathFormula 的 measure 应只做
逻辑公式布局，paint 再准备字形。Retainer、Portal、UI Canvas、文本导出使用相同绘制准备入口。
旧 TextLayout 的调用方自定义平移须保留；不能用新布局覆盖调用方已平移的 glyph rect。

metrics-only 内核返回 `Result`。正常 Scene 上下文把首个准备错误写入现有 FontAtlas 错误锁存／
共享候选错误通道，Host 仍经 `take_error` 拒绝该候选；保留旧 Vec2 等同步接口的门面也必须锁存，
不能只返回零宽度让 Host 当成功。Scene 外默认测量服务保存可消费的错误状态，进入正式 Scene
后必须用正式 context 重新资格检查；无字体作者结构验证 context 继续保持独立的既有作用域行为。
公式区分内容语法错误与暂时字体／容量错误，后一类不得作为稳定公式布局结果缓存；恢复规则沿用
原一次完整无输入候选，不因新的独立测量服务而绕过 Host。

F2 回归明确了两个实施细节。第一，成功 fallback 若携带临时来源诊断，本次可以显示完整结果，
但逻辑 LRU 及 TextInput／InputNumber／MathFormula 不得将其作为下一次 prepare 的长期
查询缓存；同来源恢复后的新 prepare 应重新选择。文本控件还须保留当前已绘制 CPU 候选对应
的命中／IME 几何，即使该候选使用 fallback。不可跨 prepare 复用不等于立即丢弃当前画面的
编辑几何；下一次成功绘制再替换它，避免在旧保留网格上用新字体命中。第二，纯测量不会证明像素可准备，Scene 在非空闲内容输入派发前，需要对
初始／外部变化或前一事务变脏的候选沿现有 `render_after_layout` 完成 CPU 准备并复查错误。
成功沿现有 mesh cache 复用；失败在派发前走原 reject／retire，保留真实窗口 focus。
这是 CPU 候选资格，不是 GPU present，也不是整个任意 Widget batch 的原子回滚协议。
已经合法派发的输入若产生后续新字形失败，仍由原 Host 整候选失败与恢复处理，不能靠清掉
输出动作冒称 Widget 未被触碰，也不能撤销 Project 已经确认成功的事实。

### 6.2 第一版预算提案

以下为待 F0/F1 实测校准的默认提案，不是已经达到的数值。预算变更必须在验收记录说明原因。

| 资源 | 提议策略 | 口径 |
| --- | --- | --- |
| 覆盖、glyph metrics、失败记录 | 合计 4 MiB / process 的可回收缓存目标，并限制条目数 | 实际 capacity 加 bookkeeping 的估算，不含字体文件 |
| face 级 shaping / hinting 元数据 | 按实际使用懒建，分别限制 ready face／实例数并统计字节；F1 冻结具体限额 | 不按库名假定很小；内部不可观测分配单列，未确认前只有可观测缓存软目标 |
| 逻辑布局缓存 | 沿用每上下文 32 MiB / 4096 项 / 256k glyph 上限，按需增长 | 先避免同时保留完整旧、新两份 LRU；F0 再决定是否下调默认 |
| Scene 外默认测量缓存 | 独立上限 2 MiB，无像素 | 不隐含创建额外 atlas |
| glyph atlas | 继续 16 MiB R8 / 4096 边长 / 65536 glyph，受设备上限约束 | CPU 保留像素；GPU 独立计账，扩容旧新重叠另计 |
| glyph 临时准备 | 逐 glyph 检查 dimensions / area / complexity；scratch 复用与总在途准入需 API 验证 | 具体硬限制在 F1 确认 API 可执行性，未确认前不宣称进程硬上界 |
| 应用原始字体与系统来源 | 每个真实来源只保留一份；owned / static / mapped 分列 | 来源准入预算在 F0 按实际最大字体确认，不能为省内存悄悄丢弃 CJK |

缓存上限只覆盖缓存所有者。调用方保留的布局、活动准备租约、系统映射、分配器空闲页和 GPU 在途
对象另记，不能把几个缓存配置相加后宣称整个程序只占这些字节。

缓存命中不得扫描全字符集；驱逐不改变 FontId，不丢失字体来源，不影响其它窗口仍在使用的数据。
窗口／Run 退役走原 owner 清理边界，多窗口保活分别验证；不每帧 trim，也不在 atlas 满时递归清空重画。
本版保留容量错误门；若固定的真实首屏仍超限，应先检查重复准备、字号 key 与生命周期，不能只调大图集。

### 6.3 必须可观测的统计

拟提供诊断：目录扫描耗时、来源访问次数、去重来源 bytes、cmap/metrics 命中和 miss、glyph outline
读取数、shape run/cluster/glyph 数、ShaperData／hinting／GlyphStyles 首用次数与字节、
raster／alpha 提取耗时、RGBA 与其它 scratch 峰值（可测部分）、atlas bytes／glyph、布局缓存与外部租约。
统计区分当前、峰值、累计，不通过记录用户文本实现诊断。关闭诊断的性能与开诊断的因果 trace 分列。
原 `parsed_font_cache_stats` 的字段迁移要有文档；测试不能仅把新 `parses=0` 当成低内存证明。

## 7. 依赖、平台与作者状态边界

- 以固定 egui 兼容组为起点：skrifa 0.44.0、harfrust 0.12.0、vello_cpu 0.1.0，workspace 声明、EUI 继承。
  初始 feature 参照 skrifa `std/autohint_shaping`、harfrust 默认 std、Vello `std/u8_pipeline/f32_pipeline`，
  Vello 关闭 text/png/multithreading，使用 fill_path，避免引入其额外 glyph cache。实际组合在 F1 定向
  锁定并检查 Native/Web 依赖树；是否需要两个像素 pipeline 依据锁定 API 和画质实测决定。
  不引入 GPU Vello、egui/epaint、字体 PNG 解码或线程池来满足本次单色字形需求。
- 新栈使用统一 read-fonts/font-types 兼容组；与当前 ttf-parser 0.20 不混用类型和覆盖判断。
  生产字体路径统一 lookup 规则；
  若直接 0.20 仅服务旧字体路径则移除，保留其它消费者真实所需的版本，不顺带升级全 workspace。
- F1 源码预审确认 Harfrust 0.12.0 的 shaping 预算／`successful` 未完整公开，不能通过 glyph
  覆盖推断内部是否成功。沿工作区既有 vendor patch 机制补充窄接口：公开输入限额和输出成功状态，
  在内部 enter 时取调用方限额与原默认限额的较小值，明确 clear/reuse，保持原 shaping 算法。
  补丁原版、摘要、许可、回归与移除条件必须记录；未通过预算耗尽／默认行为回归前不切换生产。
- 不更换现有字体文件、字体许可和默认 CJK 策略，避免把换字体造成的尺寸变化算作后端收益。
- Native 系统发现仍在窄 Adapter；Web 使用内置／应用字体。bundle-only 跨端几何应一致；默认系统
  fallback 本来可能不同，不要求所有 Native/Web 默认文本逐像素相同。
- 内核不依赖窗口、GPU、项目。渲染继续消费既有 mesh 和 R8 atlas，`cell_core/math/project` 不引入字体依赖。
- 字体缓存是派生状态；本版不改 Project Command、作品格式、Undo/Redo、作者 revision。
  准备错误和恢复期间仍须消费迟到的作者成功结果、保留已确认修改与关闭／保存保护。

## 8. 风险、验证与退出条件

| 风险 | 控制方法 | 阻止切换默认的条件 |
| --- | --- | --- |
| 新后端字号或基线不同 | em 转换、冻结几何语料、公式对照 | 字号、换行、caret、公式错位 |
| 稀疏按 glyph 省内存但首次生成慢 | 中文首屏和唯一 glyph 数阶梯，独立冷进程 | 代表性首屏字体准备未达施工方案的时间门 |
| TTC 借用过短或逐字符映射 | 按 face 批量访问、计数、生命周期测试 | 每个 glyph 复制整文件或频繁重映射成为瓶颈 |
| 非法轮廓隐藏成空白／临时分配过大 | 分类型错误与有预算准备门 | 不能区分失败、预算未关闭或进程 abort |
| 图集 reset 使旧 UI 采样错位 | 原 texture version / retained mesh / 多消费者 GPU 回归 | 部分帧、旧 UV、错误新命中资格 |
| 内存下降来自少显示、少加载或不同构建 | 同内容、字体、DPR、画质、profile 和 binary 摘要 | 对照条件不等价 |
| 跨上下文缓存字体身份冲突 | 来源身份与 catalog generation key | manager 的相同整数被当成同字体 |
| shaping cluster 与字符数不同 | 全局 byte span、grapheme caret、合字与组合符回归 | 丢停点、错误选择／IME、断行切开 cluster |
| hinting／shaper cache 重新造成启动膨胀 | 按用到的 face/size 懒建，分项预算与峰值采样 | 所有系统 face 预热或 cache 无法退役 |
| Vello RGBA 暂存／alpha 接入错误 | RGBA scratch 准入、R8 coverage 和合成回读 | 瞬时峰值无界、字边变黑或重复 gamma |

完整实施顺序、角色、命令、性能目标、真实运行矩阵和审批边界见
[施工方案](https://github.com/wxohyer/cell/blob/92fdd4a8417a2a6cf4fa816f6df1a68f6a500772/docs/development/font-memory-refactor-plan.md)。
上述范围与技术路线已获批准；收益数字仍需以基线／候选实测证明。
