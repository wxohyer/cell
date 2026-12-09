# LaTeX 数学公式 Widget 设计

当前实现需显式启用 `eui/math-formula` 或 `eui/all-widgets`，控件与公式 parser/layout 一起按需编译；
见[控件按需编译](widget-features.md)。

> 状态：已采纳；实际阶段与验收见 [实施记录](math-formula-implementation.md)。
> 基线：2026-10-21，`a2a39b0799f93fd6a239290f33b6650d8e0b90f4`。
> 本文按当前讨论的轻量自实现方向设计：支持明确的 LaTeX 数学子集，复用 EUI 字体、布局、
> 绘制和声明式入口。本文中的新增类型、方法、标签和参数均为拟议接口。

2026-10-23 字体后端迁移说明：下文“设计时的代码基线”与“需要补充的字体接口”保留
`a2a39b07` 时的 Fontdue／未保留 baseline 描述，属于设计输入。当前生产候选已改为
Skrifa／Harfrust／Vello CPU，公式 atom 使用共享 `MeasuredText`，保留真实 line metrics，
纯测量不准备像素；首次 paint 通过同一结果补 pixels。当前支持边界见[字体系统](fonts.md)，
本次候选是否通过门禁以[字体重构实施记录](https://github.com/wxohyer/cell/blob/92fdd4a8417a2a6cf4fa816f6df1a68f6a500772/docs/development/font-memory-refactor-progress.md)为准。

## 目标与范围

新增基础展示控件 `MathFormula`，用于教学页面中的函数表达式、分式、根式、上下标、
关系式及简短推导。

首版交付包含 Rust Widget、声明式标签、单向文本绑定，以及 UI Editor 的创建、属性修改、
保存重开和 Runtime 显示。各阶段分别验收，不将 Rust 示例完成等同于作品接入完成。

实施范围限定为“数学公式显示”。函数求值、绘制坐标系、求根和符号化简由已有业务或
Blueprint 能力负责。公式内部结构编辑、中文段落自动混排、完整 LaTeX 文档、宏包、
分页和 PDF 输出属于后续独立设计。

不新增第三方公式引擎或 GPU pipeline；首版复用已有字体，后续根据用户视觉参考追加两份
小型数学字体，见 [视觉优化](math-formula-visual-tuning.md)。体积控制必须通过相同 EUI 宿主的接入前后构建测量，
不能以独立空程序、源码大小或已有 `latex-rust` 样本推导实际增量。

## 设计时的代码基线（a2a39b07）

| 能力 | 当前入口 | 对本设计的影响 |
| --- | --- | --- |
| 文字与段落 | [Typography](../src/widgets/typography.rs)、[Text](../src/widgets/text.rs) | 已有样式、主题、测量和失效模式可复用；当前没有公式树或段内多样式模型 |
| 字体与字形 | [FontAtlas](https://github.com/wxohyer/cell/blob/92fdd4a8417a2a6cf4fa816f6df1a68f6a500772/eui/src/font.rs)、[FontManager](https://github.com/wxohyer/cell/blob/92fdd4a8417a2a6cf4fa816f6df1a68f6a500772/eui/src/font/manager.rs) | 统一字体来源、fallback、图集、错误和 DPI；不建立公式专用字体加载器 |
| 文字几何 | [TextGeometry](https://github.com/wxohyer/cell/blob/92fdd4a8417a2a6cf4fa816f6df1a68f6a500772/eui/src/font/text_geometry.rs) | `TextLine` 当前仅公开 top、height、boundaries，未保留公式需要的真实基线与 ascent/descent |
| 测量上下文 | [text_measure](../src/widgets/widget/text_measure.rs) | Scene 测量共享字体上下文；作者验证另有无字体的私有作用域 |
| 绘制 | [Renderer](../src/renderer.rs) | 已有 `draw_text_layout`、矩形、AA 折线和多边形，能表达字形、分数线、根号和括号 |
| 字体失效 | [UiScene](../src/widgets/scene.rs) | 字体配置改变会重排；DPI 改变当前主要标记绘制 dirty，公式尺寸缓存需补充度量失效处理 |
| 布局 | [Widget](../src/widgets/widget/widget_trait.rs)、[Slot 契约](slot-layout.md) | 控件必须实现精确 Slot 排列；当前没有可直接使用的通用行内对象基线协议 |
| 声明式 | [registry](../src/declarative/builder/registry/mod.rs)、[bindings](../src/declarative/builder/bindings.rs) | 可以注册 builtin、Text 绑定和独立样式适配器 |
| XML 文本 | [document](https://github.com/wxohyer/cell/blob/92fdd4a8417a2a6cf4fa816f6df1a68f6a500772/eui/src/declarative/document.rs) | 普通文本及实体可读取；当前 CDATA 被忽略，不能将其写成已支持用法 |
| 作者接入 | [ui_eui lowering](../../ui_eui/src/lowering.rs) | 当前作者树要求 builtin、Slot 能力及可表达子拓扑；仅注册应用 custom widget 不足以进入 UI 作品 |
| 作者正文 | [中立 UI 模型](../../ui/src/model.rs) | 复用节点 text 存源码；不增加第二份 source/latex 正文或独立作品文件 |

现有文字系统使用 fontdue 基础布局及逐字符 fallback；不具有完整数学字体的 OpenType MATH
排版算法。首版效果定义为“常用教学公式清楚、稳定且结构正确”，不承诺逐像素等同 TeX。

[字体文档](fonts.md)的“当前限制”仍列有未实现 grapheme/完整编辑模型，而
[文本编辑文档](text-editing.md)和当前 `TextGeometry` 已有字素编辑几何；本设计以当前源码为准。
该差异不代表已有数学基线或行内公式能力。

## 结构与所有权

```text
Rust 调用 / XML 文本 / Runtime 单向 Text 绑定
                       │
                  MathFormula
                       │
           有界解析 → FormulaTree
                       │
          数学盒布局 ← Scene 字体度量
                       │
            PreparedFormula（派生）
                       │
     Renderer：TextLayout + Rule/Polyline
                       │
         现有 UiMesh、字形图集与渲染后端
```

建议文件职责：

| 位置 | 职责 |
| --- | --- |
| `eui/src/formula/mod.rs` | 对外的纯语法验证、诊断和排版模式；内部树不作为持久格式公开 |
| `eui/src/formula/parser.rs` | 有界词法与递归下降解析，保留 UTF-8 字节位置 |
| `eui/src/formula/symbols.rs` | 显式命令映射、运算符分类、支持清单 |
| `eui/src/formula/layout.rs` | 公式树、数学样式和测量结果到局部绘制布局 |
| `eui/src/formula/font_adapter.rs` | 调用现有字体服务，提供基线、advance、墨迹范围与覆盖检查 |
| `eui/src/widgets/math_formula.rs` | Widget 状态、Slot、主题、缓存、诊断和渲染 |
| 现有 declarative 模块 | builtin 工厂、descriptor、样式与 Text binding |
| 现有 UI Editor/Frontend 模块 | 工具箱、Inspector、Draft 与 Project Command 接入 |

第一版都留在 `eui` 内，不为单一消费者先拆新 crate。`math` 保持通用几何与算法边界，
`cell_graphics` 继续承担中立绘制数据；两者都不拥有 LaTeX 语法。

公式布局只依赖一个窄的内部字体度量接口，纯布局测试可注入确定性度量。生产实现必须
来自 Scene 的同一 `FontManager/FontAtlas`，不能把测试度量当成运行时字体回退。

## LaTeX 子集

### 基础交付 F1/F2

| 结构 | 接受的写法与语义 |
| --- | --- |
| 数字、拉丁变量、直接 Unicode 符号 | `12.5`、`x`、`Δ`；直接字符仍需字形覆盖验证 |
| 分组 | `{...}`；花括号用于结构，不直接显示 |
| 横排与关系符 | `+ - = < > ( ) [ ] , ;`；区分普通原子、二元运算、关系、开闭括号、标点 |
| 上下标 | `x^2`、`x_{1}`、`x_i^2`、`x^2_i`；同一基底重复上标或下标报错 |
| 分式 | `\frac{a}{b}`；参数可为分组或单个合法原子，保留 `\frac12` 的常见含义 |
| 分式样式 | `\dfrac` 强制展示式，`\tfrac` 强制紧凑式 |
| 平方根 | `\sqrt{...}`；首版 `\sqrt[n]{...}` 明确不支持 |
| 常用命令 | `\alpha \beta \gamma \theta \pi \Delta \pm \times \cdot \div \le \leq \ge \geq \ne \neq \infty` |
| 定宽间距 | `\, \: \; \! \quad \qquad`；负间距有界，不能使布局或裁剪数据非法 |
| 直立内容 | `\mathrm{...}` 支持该数学子集；`\text{...}` 只含普通文本与规定的字符转义 |
| 特殊字符 | `\{ \} \_ \% \& \#` 等按显式映射解析；其余转义报错 |
| 可伸展定界符 | `\left(...\right)`、方括号、`\{ \}`、单竖线、`.` 空定界符 |

数学区普通空白作为语法分隔忽略；`\text{...}` 保留文本内部空白。
源码入口接收数学内容，不接收外层 `$...$`、`$$...$$`、`\(...\)` 或完整 document。
空源码有效，固有尺寸为零；未知命令、未闭合分组、非法控制字符及多余右定界符均返回明确错误。

首版默认数学变量使用已有直立字体；视觉优化版追加共享数学Normal/Italic face，变量按角色选择。
仍不接受 `\mathit`、`\mathcal`、`\mathbb` 等未实现字体语义，
默认数学斜体由跨平台共享字体提供；不使用系统字体偶然命中来承诺额外字形语义。

### 推导交付 F3

- `\begin{aligned} ... & ... \\ ... & ... \end{aligned}`：限定两列，以 `&` 分隔，
  第一列右对齐、第二列左对齐；不包含自动公式编号。
- `\begin{cases} ... & \text{条件} \\ ... \end{cases}`：限定两列及左花括号。
- 普通源码换行不意味着公式换行；仅上述环境的 `\\` 创建数学行。
- 环境外 `&`、`\\`，多于两列和不匹配的环境返回带位置的错误。

这些环境需要独立测试后再加入支持清单。矩阵、求和/积分上下限、任意宏展开、
`\newcommand`、`\input`、`\include`、`\usepackage`、外部资源和用户代码执行不在本轮范围。
出现不支持结构时禁止静默删除命令或输出看似正确的半条公式。

## 数学布局

### 盒子与基线

每个节点产生局部 `FormulaBox`，包含：

- `advance_width`：后续原子的水平起点依据；
- `ascent/descent`：基线上下逻辑高度，均为有限非负值；
- `ink_bounds`：包含字形外伸、线条与抗锯齿外缘的实际绘制范围；
- 有界的字形 run、分数线与装饰路径列表。

普通 Row 统一基线。分式的分子、分母按自身基线放置，并保留最小上下间距；上下标同时存在
时检查碰撞。根号横线覆盖被开方项，定界符按内容高度生成固定段数的路径。嵌套布局统一累计
节点与输出预算，不为每个子树重置额度。

根 `PreparedFormula` 的测量盒取 advance 范围和全部墨迹/AA 外缘的并集，并保存将其
平移到零起点的偏移。绘制时统一应用该偏移，基线随之平移，再按 Slot 对齐；
`formula-align` 基于这个完整显示盒。这样负 bearing、负间距和装饰线外缘不会在固有尺寸
足够时被自身裁剪，子公式之间的相对基线也保持不变。

数学轴、分式间隙、上标偏移、下标偏移、规则线宽使用内部 `MathLayoutConstants`。
这些是明确的字体大小相关规则，不是首版公开样式字段。初始参数由样例视觉回归确定。
样式级别使用 Display、Text、Script、ScriptScript；深层字号有下限且不得无限缩小。
不把普通字符任意拉长以模拟伸展括号，也不以字符数估算宽度。

### 需要补充的字体接口

当前 `TextGeometry::build` 可访问 fontdue 行的 `baseline_y/max_ascent`，但未保留这些字段。
优先在现有文字布局结果中保留行基线、ascent/descent 和 advance，再经窄适配提供给公式。
不能从 `TextLayout.bounds.height()`、字母墨迹高度或固定 `0.8 × 字号` 猜基线。

字体适配还须返回实际字形覆盖状态和墨迹范围。未覆盖的必需数学符号返回 `MissingGlyph`，
不能让缺字方框成为成功公式。当前 fallback 最终仍可能选择一个不覆盖字符的候选，
因此不能仅凭 `resolve_fallback` 返回非空判定成功，应核验实际 face 的 cmap/字形存在。
现有字体解析、共享轮廓缓存和错误处理只保留一套。

作者校验只做解析与参数校验，不调用真实字体度量；必须保留当前
`with_author_validation_font_context` 的无字体约束。不能将作者验证中的零尺寸缓存为
Runtime 的有效公式布局。测量 API 须区分“未准备”与“有效空公式”。

### 字体与跨平台

首版从 EUI 已有字体验证；视觉优化版默认Cell Math两face在Desktop/Web使用相同字节。
复用现有 `font-family`显式覆盖，不接受公式内字体文件路径。

默认字体 fallback 在 Desktop 与 Web 可能不同，尤其中文 `\text` 和未覆盖符号。
本轮先验收语义、结构及可读性，不宣称所有字符逐像素一致。若必需符号只能靠某个平台字体，
该符号不能被计入双平台验收通过；应通过统一字体配置解决，再决定是否增加最小字体资源。

### 绘制

字形沿用 `TextLayout` 和 `Renderer::draw_text_layout`；横线、根号和定界符使用现有矩形、
AA 折线或多边形。所有结果进入同一 painter order、clip 和 UiMesh。

第一版不生成中间 SVG，也不使用公式专属纹理或字体图集。不缓存裸 UV；保留有来源身份的
`TextLayout`，使用现有图集 generation/epoch 修复路径。跨图集、字体准备失败或过期布局
不能吞掉错误继续发布半份公式。

## Widget 接口

拟议 Rust 使用方式：

```rust,ignore
let mut formula = MathFormula::new(r"y=a(x-h)^2+k");
formula.set_math_style(MathStyle::Display);
formula.set_text(r"x=\frac{-b\pm\sqrt{b^2-4ac}}{2a}");

// 纯验证可在创建 Widget 之前执行；不访问字体或 GPU。
validate_formula_source(source, FormulaLimits::default())?;
```

`new/set_text` 先检查输入长度，再保存额度内的当前输入并进行有界解析；非法运行时输入
进入可诊断 Error 状态，不 panic。`text()` 返回当前额度内源码，包括语法尚不正确的源码；
超长输入不复制或截断成另一条公式，清空旧解析/布局，源码查询返回 None，
只保留超限类别和实际字节长度。调用方仍拥有原输入。诊断通过只读 `diagnostic()` 查询，
并区分语法、Unsupported、Budget、MissingGlyph 和布局错误。只读 `status()` 明确区分
Empty、Unprepared、Ready、Error，None 不被解释为有效空公式。

| 配置 | 初始设计 |
| --- | --- |
| `text` | 唯一公式源码；可单向绑定 |
| `math-style` | `text` 或 `display`，默认 `display`；控制数学大小和间距 |
| `font-size` | 继承 Theme 正文字号，可显式覆盖；初始准入建议 8..128 逻辑像素 |
| `font-family` | 复用 EUI 字体族表达及注册路径 |
| `color` | 继承 Theme text color；显式覆盖只拥有本字段 |
| `formula-align` | `start / center / end`，默认 start，控制公式在 Slot 内水平位置 |
| `semantics-label` | 可选人类可读说明；默认以有界源码作为文本语义 |

属性归属必须明确：`text` 为内容及 Text 绑定，`math-style` 和 `semantics-label` 为普通
XML/作者属性；`font-size`、`font-family`、`color`、`formula-align` 为支持 CSS 与 XML 覆盖的
样式字段。不在 descriptor 中登记尚未消费的 CSS 或绑定。初版仅 text 支持动态绑定。
`semantics-label` 最长 512 字节，不能把超大来源复制到语义快照。

上述枚举、字号范围和长度限制同步到现有
[property_discovery](../../editor/ui/src/property_discovery.rs)及 Inspector schema；
GUI、Agent/CLI discovery、作者校验和运行工厂读取同一约束。字号范围约束根公式字号，
内部 Script/ScriptScript 的缩小规则另由公式布局常量定义。

`math-style=text` 仅表示紧凑数学样式，不表示已支持中文段落内混排。后续富文本可消费
公式布局的基线数据，本轮不扩展整个 Widget 布局协议为 inline formatting。

`MathFormula` 是 leaf、`LayoutSupport::Slot`、`FocusPolicy::None`，默认不抢占指针命中。
无内部输入框、鼠标选择、菜单或复制按钮，不产生用户 Action。外部复制/编辑界面可按现有
Button、TextInput、UiAction 组合。enabled、visibility、主题传播遵守组件统一合同。

### 尺寸、溢出和失效

- `measure_with` 返回公式固有绘制尺寸经约束后的结果，`arrange_in_slot` 始终保存父级给定矩形。
- 首版公式不自动折行、不自动缩小字号；显式 aligned/cases 决定多行结构。
- 超出 Slot 时由控件在自身内容矩形与祖先 clip 的交集中裁剪。完整查看可由父级
  ScrollView 提供水平滚动；控件不另建滚动状态。
- 颜色改变仅 Paint；源码、字号、字体族和数学样式改变请求 Layout；水平对齐改变仅重绘。
- 空公式尺寸为零；语法错误使用有界、单行“公式错误”占位，详细诊断在外部 Inspector 展示。
- 布局准备失败不得保留旧公式并将其标识为新源码结果。

## 声明式与作品接入

拟议静态与动态用法：

```xml
<MathFormula
    id="quadratic"
    math-style="display"
    text="x=\frac{-b\pm\sqrt{b^2-4ac}}{2a}" />

<MathFormula id="live-formula" bind="lesson.formula" bind-property="text" />
```

拟议样式：

```css
MathFormula {
    font-size: 24;
    color: token(color.text);
}
```

XML 属性及元素文本中的 `&`、`<` 按 XML 规则转义。例如 aligned 的分隔符写成 `&amp;`，
Rust 字符串和中立 UI 节点的 `text` 则保存原始 `&`。本轮按现有实体解析使用，
不提供当前会被忽略的 CDATA 示例。错误字节范围相对解码后的公式源码，不宣称是 XML 文件偏移。

注册须一次补齐：

1. `widgets`/crate 导出及 builtin 工厂。
2. `WidgetDescriptor` 的 Text 默认绑定、实际支持属性/样式、无 Action、无子控件策略。
3. Slot layout descriptor；不能只添加标签让作者校验绕过布局要求。
4. 单向 `WidgetBindingAdapter`，复用 `BindingProperty::Text`；同值不触发重排。
5. 主题字段覆盖适配和纯作者校验。
6. UI Editor palette、Inspector 的文本/字体/样式支持范围及字段名称。
7. Showcase 与作者/Runtime 回归。

源码只存入已有 `UiLayoutNode.text`，数学模式等普通属性使用现有 attributes，
外部布局继续存于父边 Slot。无需新增领域文件类型或保存 AST、布局、字形与 GPU 数据。
旧版本不识别新标签时沿当前 Unsupported/unknown widget 路径失败；不伪造兼容降级。

静态作者源码由共享纯解析器校验，非法公式不能作为成功作者候选提交。实际显示需要的字体
检查留在 Runtime；无窗口命令无需加载字体。动态绑定值可能在运行时非法，Widget 消费当前
值并进入 Error 状态，修正后可恢复；不修改项目正文、不自行回写 ViewModel。

现有 `WidgetBindingAdapter::with_validator` 在拒绝值后跳过 apply、保留旧 Widget，
因此不能把动态公式语法校验仅挂在这个入口。MathFormula 的 in-place apply 消费新的
`UiValue::Text`，先检查长度，再由同一解析器产生 Unprepared/Error 候选；
正常字体准备后才转为 Ready。类型错误或超限也清除
旧有效几何。绑定 capture 返回 None；同值检查避免重复复制和解析，超限输入只检查长度，
同类错误不反复标记 dirty。默认缺失的 binding path 仍遵循通用绑定合同，不隐式改变公式。

UI Editor 中公式输入遵守[输入、命令与作品权威契约](../../docs/architecture/editor-interaction-command-contract.md)：

```text
TextInput 输入 → 公式字段编辑 Draft → 本地预览与诊断
                         │
                    确认有效输入
                         ↓
        ui.property_set：property_name=text
                         ↓
        Project Command → Adapter → Transaction
                         ↓
             权威 text → 重新构建显示
```

Update 不改正文、dirty、Revision 或 Undo；确认一次事务；取消和无变化为零。
静态语法错误保留在 Draft 并阻止确认。切对象、切文档或基线失效时丢弃未提交 Draft。
已发出命令的迟到 Applied 沿现有会话路径消费。GUI、Agent、CLI 使用同一属性命令/校验路径，
不允许 Formula Widget 成为作者状态或保存入口。

当前通用 Inspector 文本行只有单行 24 px 输入区，不能据此宣称多行公式已有合适的编辑体验。
F4 为“公式源码”复用 `widget.text` 字段 key，增加由现有 TextInput 和 MathFormula 组合的
多行编辑面板：换行只改变 Draft，提供显式确认/取消和逐项诊断。该面板属于 UI Frontend，
不把源码编辑、IME 或作者提交放入 MathFormula。预览只覆盖临时投影。
文字、颜色和数学模式批量确认时复用 `ui.properties_set`，遵守原基线与同一事务。

## 错误、预算与缓存

### 诊断

诊断携带稳定类别、UTF-8 字节范围和简短原因，例如 UnknownCommand、UnclosedGroup、
DuplicateScript、UnsupportedEnvironment、BudgetExceeded、MissingGlyph、InvalidMetrics。
消息不复制整份长源码；范围与字符边界一致。错误不会静默删除公式片段。

语法和公式内容错误在控件内形成可恢复 Error 状态；字体图集分配失败等基础渲染错误沿
既有 `FontLoadError` 和整帧失败协议处理，不把资源失败伪装成公式语法错误。

### 初始预算

以下为实施起点，F1 确认后统一由 `FormulaLimits` 管理，工厂、运行绑定和纯校验使用相同默认值。
公开入口可收紧但不能绕过硬上限。

| 项目 | 初始上限 |
| --- | ---: |
| UTF-8 源码 | 8 KiB |
| Token/AST 节点 | 各 2048 |
| 语法和布局深度 | 32 |
| aligned/cases 行数 | 32 |
| 文本字形数 | 2048 |
| 绘制项 | 4096 |
| 装饰路径总点数 | 8192 |
| 单个公式逻辑宽/高 | 65536 |
| 单个 PreparedFormula 保留内存估算 | 512 KiB |

预算在复制、递归、分配和路径生成之前逐步检查；不在超大构造结束后才判断。
路径使用固定或有界细分，不调用无限宏展开。所有数值运算检查有限值与尺寸边界。
这些预算限制单公式工作量；多控件总量仍受现有文档和 Scene 资源约束，不能冒称进程内存硬上限。

### 缓存与字体变化

首版每 Widget 只保留当前源码的解析结果与一个 PreparedFormula，不建立全局公式 LRU。
字形和文本布局复用已有 FontAtlas 有界缓存。替换源码或删除控件后旧派生结果应释放，
避免参数滑动把每个历史公式都保留。

缓存有效性至少包括源码/解析身份、字号、数学样式、字体请求、字体上下文身份及配置代际、
实际影响度量的 DPI 状态。颜色、位置与祖先裁剪不进入数学布局键。

当前 FontManager 没有适合本用途的公开配置代际，需在字体服务边界补窄的 stamp，
在添加/更换字体及字体配置访问入口失效；不使用 atlas 普通像素 revision 充当布局代际。
新增字形不应导致所有公式重新布局。

DPI 变化应沿通用字体/Scene 机制使受影响公式重新测量，而非在 Scene 中 downcast 识别
MathFormula。图集扩容或 trim 使用现有来源身份与 epoch 修复，不因像素存储变化重做语法解析。
作者验证的无字体上下文绝不与真实 Scene 共用有效布局缓存。

## 实施阶段与验收

每阶段单独形成可解释的提交；下表是待实施里程碑，不表示任何阶段已完成。

| 阶段 | 交付 | 验收门 |
| --- | --- | --- |
| F1：公式内核与字体度量 | 有界 parser、诊断、盒布局、字体基线接口和度量失效 | 纯语法/布局回归、必需字形覆盖、字体接口调用方回归、wasm 检查 |
| F2：基础 MathFormula Widget | 基础公式显示、Slot、主题、错误状态、缓存与示例 | Native 与 Web 实际显示，缩放/裁剪/字体切换/图集变化，观察错误恢复 |
| F3：推导与声明式 | aligned/cases、builtin 注册、Text 绑定、样式、作者纯校验 | XML 实体、同值绑定、动态非法值、两种数学样式及冷启动构建 |
| F4：作品接入与收尾 | palette/Inspector、Draft/Command、保存重开与发布运行 | GUI/无窗口等价、取消/冲突/Undo、冷开、Native/Web、体积和性能证据 |

测试样本至少包含：

```latex
y=ax^2+bx+c
y=a(x-h)^2+k
x=-\frac{b}{2a}
x_{1,2}=\frac{-b\pm\sqrt{b^2-4ac}}{2a}
\frac{1}{1+\frac{1}{x}}
\sqrt{1+\sqrt{x}}
\left(\frac{x+1}{x-1}\right)^2
\begin{aligned}y&=x^2-2x-3\\&=(x-1)^2-4\end{aligned}
\begin{cases}x^2&x\geq0\\-x&x<0\end{cases}
\text{当 }a>0
```

有意义的回归覆盖：

- 解析：嵌套、UTF-8、空源、重复脚标、不支持命令、错误环境、预算边界和错误范围。
- 几何：同排共基线、分子分母和上下标不碰撞、根号覆盖内容、墨迹外伸不误裁剪。
- 运行：连续大量更新后内存回落；同值不重排；颜色切换只重绘；跨 Scene 不复用错误图集。
- DPI：1/1.25/1.5/2 倍，图集扩容/trim/字体重新注册；测量与绘制保持一致。
- 视觉：14/24/40 px、深浅主题、分式与根式嵌套、较高定界符、中文条件、窄 Slot 与滚动。
- 作者：无字体/no-window 提交和保存校验；非法 Draft 不污染作者；确认一次事务；
  GUI/CLI 同参数完整 Diff 一致；Undo/Redo、保存、关闭重开。
- 可访问性：沿现有 Text role 提供说明，隐藏/折叠不暴露，默认不增加焦点项。
- 字体准备失败沿宿主整帧失败协议，不被占位符或缓存掩盖。

编译前执行 [环境校验](../../docs/development/build-and-test.md#验证矩阵)及 LFS 字体实体化检查；
使用锁定工具链和 `--locked`。按阶段运行受影响包测试、wasm 检查、fmt、check_docs、
diff 检查，不以依赖检查代替实际显示与作品合同验收。

体积对比必须使用相同宿主、功能开关、工具链及 Release 参数，分别报告 Native 二进制、
Web 未压缩/传输压缩体积、额外字体数据；运行内存单独测量。性能报告给出冷/热布局和
大量公式更新的分布，不预先承诺固定毫秒数。

本机日志、截图、构建缓存、QA 项目和验收包放在 `/Volumes/App/codex/cell-math-formula/`；
正式源码和需要版本管理的结论保存在仓库约定位置。

## 设计结论

采用 EUI 内部的轻量数学子集引擎和 `MathFormula` 展示 Widget，直接复用文字图集与几何绘制。
先补真实基线和受控布局，再完成声明式与项目接入。新增的只有可重建公式显示能力，
作品正文、输入语义、事务与历史继续由已有系统拥有。

若 F1/F2 发现当前字体无法达到必需公式的可读性，应记录失败样本和成本，再比较最小共享数学字体
或现成公式引擎；不在实现中悄悄扩大语法承诺或引入未审查的字体/依赖。
