# EUI 字体系统

## 责任边界

EUI 的文本资源由 `FontManager` 统一管理。Widget、Theme 和声明式样式只表达字体角色或
字体族列表，不引用字体文件路径。

```text
Cell Bundled Fonts + Application Fonts + System Fonts + Cell Built-in Fallback
                         ↓
              FontDatabase / FontManager
                         ↓
        fontdue layout + per-character fallback runs
                         ↓
                 FontAtlas glyph cache
                         ↓
               UiMesh GlyphQuad → WGPU
```

`FontDatabase` 保存已解析 face、字体族别名和来源。`FontManager` 负责默认字体族、匹配和
fallback；`FontAtlas` 只负责布局结果的字形栅格化和纹理缓存。渲染后端仍只读取 atlas
尺寸、灰度像素和 dirty 状态。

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

默认 UI 文本按以下顺序逐字符解析：

1. 样式或应用显式指定的字体族；
2. Cell 内置 Inter UI 字体或 JetBrains Mono 等宽字体；
3. 平台 UI 字体；
4. 平台文字 fallback；
5. Cell 内置 SimSun fallback。

Inter Regular/SemiBold 与 JetBrains Mono Regular/SemiBold 会同时编入桌面和 Web 构建，并
分别作为 `system-ui` 与 `monospace` 的首选 face。这样 EUI 自己的 fontdue/WGPU 文本管线
在两个后端使用相同字体文件、字宽和字重，而不是让 Web 因无法读取系统字体而退回 SimSun。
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
完整来源、SHA-256 和授权见 [字体资源说明](../assets/fonts/katex/README.md)。实际 TTF 的
name table 标记为 SIL OFL 1.1，相关版权和完整许可证随资源分发；npm 包的 MIT 许可证也
单独保留。

数学 face 在现有 Inter、JetBrains Mono 和 SimSun 的 5 个 identity 之后追加，不改变
现有 FontId 顺序。注册仍只保存静态字节与元数据，按需通过原有缓存准备轮廓；未显示公式
时不会提前栅格化或展开完整数学字体。

## Web

浏览器不会把 CSS `system-ui` 的字体二进制暴露给当前 fontdue/WGPU 字形管线。因此 WASM
构建不会扫描文件系统；`system-ui` 和 `monospace` 在 Web 上解析为上述 Cell 内置字体，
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

## 当前限制

第一阶段只按字符覆盖范围建立 fallback runs，并继续使用 fontdue 的基础布局。尚未实现：

- HarfBuzz/rustybuzz 级 shaping；
- Bidi；
- grapheme、复杂 caret 和完整编辑模型；
- 彩色 Emoji；
- 完整 CSS weight/style/stretch 匹配；
- iOS/Android provider。

这些能力应在文本布局层与 `FontManager` 之间演进，不改变 `FontAtlas` 到 WGPU 的上传协议。
