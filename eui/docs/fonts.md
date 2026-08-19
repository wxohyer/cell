# EUI 字体系统

## 责任边界

EUI 的文本资源由 `FontManager` 统一管理。Widget、Theme 和声明式样式只表达字体角色或
字体族列表，不引用字体文件路径。

```text
Application Fonts + System Fonts + Cell Built-in Fallback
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

## 默认优先级

默认 UI 文本按以下顺序逐字符解析：

1. 样式或应用显式指定的字体族；
2. 平台 UI 字体；
3. 平台文字 fallback；
4. Cell 内置 SimSun fallback。

macOS 候选包含 SF Pro Text、Helvetica Neue 和 PingFang SC；Windows 候选包含 Segoe UI
和 Microsoft YaHei UI；Linux 使用系统 sans-serif，并尝试 Noto、DejaVu、Liberation 和
常见 CJK sans。候选是字体族名称，不是系统字体文件路径。

系统字体发现失败是可恢复状态。`FontRegistrationReport` 记录已注册、跳过和警告项，
不会阻止内置 fallback 启动。

## Web

浏览器不会把 CSS `system-ui` 的字体二进制暴露给当前 fontdue/WGPU 字形管线。因此 WASM
构建不会扫描文件系统；`system-ui` 在 Web 上是逻辑族，依次解析应用注册字体和 Cell
内置 fallback。未来可以通过独立 Web font provider 接入下载字体或浏览器字体 API，而
无需修改 Widget、TextLayout 或 WGPU 接口。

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
