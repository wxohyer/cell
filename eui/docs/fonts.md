# EUI 字体系统

## 责任边界

EUI 的文本资源由 `FontManager` 统一管理。Widget、Theme 和声明式样式只表达字体角色或
字体族列表，不引用字体文件路径。

```text
Cell Bundled Fonts + Application Fonts + System Fonts + Cell Built-in Fallback
                         ↓
              FontDatabase / FontManager
                         ↓
        Skrifa metrics + Harfrust shaping + cluster fallback
                         ↓
                 MeasuredText → Vello CPU → FontAtlas glyph cache
                         ↓
               UiMesh GlyphQuad → WGPU
```

`FontDatabase` 保存 face 元数据、字体族别名和不可变来源身份。`FontManager` 负责默认
字体族、匹配和 fallback；共享逻辑服务负责测量与编辑几何，`FontAtlas` 在绘制时准备
字形像素和纹理缓存。
渲染后端仍只读取 atlas 尺寸、灰度像素和 dirty 状态。

## 必需资源校验

`build_support/font_validation.rs` 的清单同时驱动构建校验和运行时字体嵌入，包含字体子目录。
必需字体缺失、仍为 Git LFS pointer 或 SFNT/TTC 表目录无效时，构建会报告具体文件并停止。
使用 `git lfs checkout 'eui/assets/fonts/**'` 展开本地已有字体资源；用户动态字体注册仍返回
可恢复的 `FontLoadError`。构建校验不代替字体解析，内置字体解析由字体测试验证。

## 图集版本与上传进度

`FontAtlas` 与 `UiTextureAtlas` 提供 `texture_version()`：`identity` 区分资源实例，
`generation` 标记归一化采样坐标失效，`content_epoch` 标记重置或重排，`revision`
标记像素修改。追加内容只增加 revision；扩容增加 generation，重置还增加 content_epoch。

共享图集的消费者分别保存成功上传时的版本，调用 `take_dirty_region_since(uploaded)`。
首个消费者可获取局部脏矩形；落后且已失去局部记录的消费者获得全量区域。
`take_dirty` / `take_dirty_region` 保留为单消费者兼容入口，不可用于判定其它消费者是否同步。

## 保留网格和布局

`UiMesh` 的可选 `font_mapping` / `image_mapping` 保存资源身份、像素位置 epoch 和归一化
尺寸；基础 `math` 只保存中立数据。组合网格前由资源所有者对齐坐标。
EUI Renderer 在构建期间保存字形像素坐标，输出或结束 capture 时按最终图集尺寸归一化，
Scene 合成 Portal 时也会对齐已缓存的基础网格。尺寸增长可直接换算；重置使旧 Mesh
不可复用，Retainer 即使处于间隔刷新模式也需重新绘制。

`draw_mesh` 和 `draw_text_layout` 现在返回 `Result<(), StaleMeshError>`。外部缓存应处理
资源不匹配并重建。TextLayout 保留字形来源，原图集扩容或重置后仍可绘制，用户对字形矩形
做的平移会保留；跨图集使用会报错。请通过 FontAtlas / Renderer 构建 TextLayout，
不再使用结构体字面量。手工 UiMesh 没有 mapping 时，调用者负责保证其 UV 对应当前图集。

## 默认优先级

默认 UI 文本按以下候选次序匹配；排版按完整 grapheme cluster 选择覆盖 face：

1. 样式或应用显式指定的字体族；
2. Cell 内置 Inter UI 字体或 JetBrains Mono 等宽字体；
3. 平台 UI 字体；
4. 平台文字 fallback；
5. Cell 内置 SimSun fallback。

Inter Regular/SemiBold 与 JetBrains Mono Regular/SemiBold 会同时编入桌面和 Web 构建，并
分别作为 `system-ui` 与 `monospace` 的首选 face。EUI 共享的 Skrifa／Harfrust／Vello CPU
和 WGPU 文本管线在两个后端使用相同字体文件、字宽和字重，而不是让 Web 因无法读取系统字体而退回 SimSun。
两套字体均按 SIL Open Font License 1.1 分发，许可证随字体文件保存在
`assets/fonts/inter/` 与 `assets/fonts/jetbrains-mono/`。

macOS 候选包含 SF Pro Text、Helvetica Neue 和 PingFang SC；Windows 候选包含 Segoe UI
和 Microsoft YaHei UI；Linux 使用系统 sans-serif，并尝试 Noto、DejaVu、Liberation 和
常见 CJK sans。候选是字体族名称，不是系统字体文件路径。

系统字体发现失败是可恢复状态。`FontRegistrationReport` 记录已注册、跳过和警告项，
不会阻止内置 fallback 启动。

## 数学公式字体

数学公式可显式使用 `Cell Math`，包含 KaTeX 0.16.22 的 Main Regular 和 Math Italic，
两份未经修改的 TTF 共 84,888 字节，桌面和 Web 使用相同资源。数字和运算符使用 Normal，
数学变量使用 Italic；普通 UI、`system-ui`、`monospace` 和默认 fallback 均不加入这个 family。
完整来源、SHA-256 和授权见 [字体资源说明](../../cell_content/runtime/fonts/katex/README.md)。实际 TTF 的
name table 标记为 SIL OFL 1.1，相关版权和完整许可证随资源分发；npm 包的 MIT 许可证也
单独保留。

数学 face 在现有 Inter、JetBrains Mono 和 SimSun 的 5 个 identity 之后追加，不改变
现有 FontId 顺序。内置目录注册只保存静态字节与元数据，按实际请求准备 shaper、metrics
与字形轮廓；未显示公式时不会提前栅格化或展开完整数学字体。

## Web

浏览器不会把 CSS `system-ui` 的字体二进制暴露给 EUI 的 Rust 字形管线。WASM 构建不会
扫描文件系统；`system-ui` 和 `monospace` 在 Web 上解析为上述 Cell 内置字体，
再回退到 SimSun。桌面仍会注册系统字体用于内置字体不覆盖的字符；因此中日韩文字在桌面
可能使用平台 fallback、在 Web 使用 SimSun。若后续要求这部分也逐像素一致，应再加入共享
CJK 字体，而不是在 Workbench 样式中做平台特判。

## API

```rust
use eui::{FontFamily, FontFamilyList, FontManager, FontRequest, FontRole};

let mut fonts = FontManager::new();
let report = fonts.register_system_fonts();
let app_font = fonts.register_font("Cell App Sans", font_bytes)?;
fonts.set_default_family(
    FontRole::Ui,
    FontFamilyList::new([
        FontFamily::named("Cell App Sans"),
        FontFamily::SystemUi,
        FontFamily::SansSerif,
    ]),
);

let primary = fonts.resolve_font(&FontRequest::role(FontRole::Ui));
let chinese = fonts.resolve_fallback(&FontRequest::default(), '中');
```

应用应先配置 `FontManager`，再用 `FontAtlas::with_manager` 创建 Scene 资源。声明式 Label
支持：

```css
Label { font-family: system-ui, sans-serif; }
.code-label { font-family: monospace; }
.localized { font-family: "PingFang SC", "Microsoft YaHei UI", system-ui, sans-serif; }
```

## 测量、缓存与错误

`FontAtlas::try_measure_text_size_with_request_and_options` 走纯逻辑测量；Widget 使用内部
共享服务，文本输入与公式保存同一 `MeasuredText`。精确 ink 可能需要 hinted outline，
因此零 raster 不等于零轮廓工作。measurement stamp 包含 service 身份、目录代际、DPR
与固定后端配置；像素 trim 不使逻辑结果失效，目录／DPR 变化则使旧命中、IME 与公式几何失去资格。
直接 Scene render、capture 和 mesh snapshot 同样安装该 service scope。

每个字体目录按角色、显式字族列表、字重和样式复用最近 64 项后备链解析结果。
窗口大小和换行宽度变化时可复用字体顺序，文字测量仍按实际约束执行。
注册字体、设置别名、更改默认字族或后备顺序会清空该目录的解析缓存。

布局保留 Harfrust 的分数 advance／offset，不再把每个 physical glyph advance 单独向上
取整；hinted ink 与布局推进分开。这是批准设计中的固定策略，不能为了匹配旧字号取整
再次替换 shaping 的 advance。旧 Fontdue 每字形 ceil 的累计误差会改变英文／混排行宽
和断行，CJK 整数 advance 则可能完全相同。字号与 DPR 输入保持原值，实际 hint/raster
图像仍单独验收；宽度变化不能当成字体整体缩放的证明，也不能免除实际视觉审阅。

公开 `TextLayout` 仍是带 UV 的绘制结果。逻辑 LRU、atlas bitmap 和调用方持有的布局分别
记账；逻辑 cache 默认最多 4096 项、256k glyph、32 MiB 估算 payload，Scene 外共用服务
降为 2 MiB。`backend_cache_stats` 是当前后端诊断入口，`backend_residency` 报告实际 owner/lease
驻留。C4 删除了恒为零的 `FontCacheStats`、`BackendFaceCache::stats()` 和
`FontManager::parsed_font_cache_stats()`，仓库外消费者须迁移到 `BackendCacheStats` 与
`FontManager::backend_cache_stats()`，不能把新后端计数塞进旧 Fontdue 字段。
`FontManager::trim_unused_parsed_fonts()` 同时删除，显式闲置／压力回收直接调用既有
`FontManager::trim_unused_backend_faces()`。这是公开 Rust API 的名称收敛，外部调用方需同步迁移；
探针 schema 1 的旧零字段只在序列化兼容出口保留。

来源 UUID／TTC index 与 glyph instance 共同决定像素身份。坏表在显式注册时报错，坏 glyph
在首用时报错；来源暂不可用、分配或预算失败可在消费错误后重试。整帧 Host 错误门仍负责
阻止失败的新 mesh、命中、AX 与 IME 几何发布。不能只清掉错误后继续沿用失败候选。

## 绘制工作集与退役

F3 在原逻辑 LRU 项内保存至多一份有预算的 paint sampling projection：只保存 glyph
索引、像素矩形与完整来源资格，不复制 geometry、key 或 bitmap，也不另建永久绘制缓存。
逻辑结果仅以 Weak locator 指回原项。命中须同时匹配 measurement stamp、atlas UUID、
content epoch、limits 和来源 UUID／TTC index；原项已逐出或资格改变时沿原准备路径重建。
投影与逻辑项共用 glyph／payload 额度，容量而非长度参与 checked 计费；atlas 退役时按身份
撤销投影，调用方持有旧逻辑结果不会因此留住其像素采样数据。

全命中绘制直接借用已资格化的采样并输出 UV，不重复取得 backend lease、构造轮廓请求数组或
逐 glyph 查像素缓存。需要准备时，按来源批量借用原 backend，同一批次完成结构验证与 raster；
失败仍不得发布部分 mesh。逻辑测量命中不触发 backend retirement sweep，实际 backend scope
结束后统一处理闲置 face；活动 lease 不受闲置预算逐出。共享缓存默认保留最多4个可退役的暖 face，
它不是所有来源／第三方堆或进程 footprint 的硬上界。

默认空 variation coordinates 不分配 owner；非空坐标为不可变共享值，保持内容 Eq／Hash
与完整 instance 身份。`coordinates_bytes` 保留原 capacity 口径，新保守 owner 字节另含共享
分配块并按引用收费；后者已含前者，不重复相加。逻辑／Formula 预算也计入该保守费用。
这减少普通空坐标 glyph key 的尺寸，不新增公开 variable-axis 作者能力。

`backend_residency`、`source_memory_stats` 和逻辑 measurement residency 分别呈现活动 scope、
lease／idle face、shaper／hint owner、来源字节与 projection 费用。静态字库与暖缓存可能合法保留；
`opaque_heap_bytes=None` 表示不可观测，不能写成0。公开探针现以磁盘 spool 保存 stage 和几何，
固定缓冲输出完整报告，当前 Value 在输出后释放；单次分配与 I/O 开销仍须单列。
新候选须重新运行全报告对比与进程采样，不能用历史流式控制覆盖旧生命周期失败；
具体输出、清理和验证约定见[字体内存探针](font-memory-probe.md)。

## Hint 程序兼容

正常字形先按固定 grayscale 目标严格 hint。F2 的完整 Showcase 回归定位到内置 Inter
`↺`（glyph 1882）在 26 物理像素时的 `InvalidCvtIndex`：独立 FreeType 默认 outline
加载成功，PEDANTIC 模式失败，其它测试字号与 `A` 对照成功。这是可选 hint 程序的严格
兼容问题，不能把整个字形当成损坏或空白。

QA-13 还发现，内置 JetBrains Mono 的 `→`、`≠` 等符号在字形程序的 `LOOPCALL` 上
触及执行上限。解释器按原上限停止。仅对这个带字形上下文的组合和上述 CVT 错误，
EUI 清空暂存，按同一来源、face、glyph、ppem 与 variation 无指令重画一次。
测量与 paint 共用同一轮廓入口。等宽字体的例外核对编译期字节和集合索引，外部字体
不能通过字族名或 FontId 取得资格。其它执行超限、来源、结构、路径和像素错误仍拒绝。
`backend_cache_stats().hint_compatibility_retries` 单列实际尝试次数。

锁定 Skrifa 0.44.0 的本地补丁只公开 `HintError::is_invalid_cvt_index()` 与
`HintError::is_execution_budget_exceeded()` 分类查询，不改库的 hint 算法或预算。
来源与补丁见仓库 [Skrifa 补丁说明](../../vendor/skrifa/CELL-PATCH.md)。移除条件为上游提供
等价稳定分类 API并通过同一真实字体／坏轮廓／预算回归。

## Glyf 请求的结构资格

字形首用前，EUI 以同一来源借用和公开 read-fonts Reader 校验该 Glyf 请求及复合子节点，
检查 contour／指令／点数据／组件完整性。祖先栈限制为 33 项、深度最多 32，访问次数为
`min(BackendLimits.glyphs, 4096)`，累计点数也先准入；重复引用子树按实际出现次数记账。
结构损坏和预算超限分别失败，不让惰性读取返回的空数组冒充合法空 outline。

正常 space、空 loca、零 contour 与 phantom 指令保留。read-fonts 0.41.0 的同版本补丁
将固定头最小长度修为规范允许的 10 字节，并在快速读点的 buffer 校验后直接接受零点，
避免尾部字节触发空数组越界；顶层与复合 child、phantom 指令均走原 Skrifa 流程。补丁说明
在仓库 `vendor/read-fonts/CELL-PATCH.md`。这个检查不扫描整个 face，不是完整 OpenType
验证器；CFF／CFF2／VARC 继续既有路径，不宣称新增这些格式的全面畸形输入验证。

## 当前支持与限制

默认 kern／liga／mark 由 Harfrust 执行；产品首版主要覆盖 LTR Latin、中文与数学符号。
合字内部 caret 按原文 grapheme 的数量分配，组合符与 ZWJ 字素保持完整编辑边界；
这不是字体 GDEF caret 表的完整实现。Common／Inherited 跟随相邻脚本，未纳入主要范围的
文字保留兼容诊断，不能据此宣称完整复杂脚本排版。行尾需要时重新 shaping，并维护
cluster 到原字符串 UTF-8 byte span 的映射。

仍未提供完整 Bidi、彩色 Emoji、完整 CSS weight/style/stretch 匹配及 iOS/Android provider。
这些能力应在文本布局层与 `FontManager` 之间演进，不改变 `FontAtlas` 到 WGPU 的上传协议。

本次后端迁移的阶段状态、测试与实机证据见[实施记录](https://github.com/wxohyer/cell/blob/92fdd4a8417a2a6cf4fa816f6df1a68f6a500772/docs/development/font-memory-refactor-progress.md)。
