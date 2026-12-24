# 数学公式视觉优化

本轮以 `f8ceee57` 为代码基线，依据用户提供的两张标准数学排版截图和
[KaTeX 官方页面](https://katex.org/)在 Chrome 的实际显示，优化公式字形与几何。
范围是已有 MathFormula 的显示，不改变公式源码、语法支持或项目作者格式。

## 对照观察

原版把字体完整 ascent/descent 当作公式内容边界，导致字形上方留白参与脚标、
分式和根号布局。Inter 的 x 实际高度约0.546em，但整字体ascent约0.969em；
旧规则可将24px公式的上标基线抬高约21px，数字与基底之间出现可见空隙。

用户参考和 Chrome 官方示例使用数学衬线、变量斜体，脚标字号约正文0.7倍。
本轮先保留0.7/0.5的脚标层级，调整实际附着位置，不通过任意缩小脚标掩盖空隙。
参考与实际显示记录在 `/Volumes/App/codex/cell-math-formula/visual-v2/`。

## 调整

1. 字体行基线仍来自真实字体布局，但数学盒高度、碰撞和结构间距只读当前字形墨迹。
2. 单上标起始抬升0.40em、下标0.22em；高基底按实际墨迹避让，同时上下标保留0.12em间隔。
   上标保留字形实际italic overhang，下标使用本身附着位置；不额外增加固定前置间距。
3. 分式按分子/分母可见轮廓居中，收紧上下空隙并统一线条重量；根号顶部留白约0.08em。
4. 把结构墨迹与最终抗锯齿绘制包络分开，避免嵌套结构反复积累安全外扩。
5. graphics提供 `open_polyline_aa_bounds`，复用真实miter算法计算Flat/butt cap包络；
   结构使用feather=0，最终尺寸使用实际feather，保持全部实际mesh顶点可见。
6. Showcase增加28px“上下标排版基准”，并排展示x²、x₁、xᵢ²、(x−h)²、f²和y₁，
   原10例、实时源码和字号/样式/主题/滚动入口继续可用。

## 数学字体

默认公式使用专用运行时族 `Cell Math`：数字、运算符和定界符使用KaTeX Main Regular，
Latin/小写Greek变量使用KaTeX Math Italic；`\mathrm`、`\text`走直立字形。
显式font-family覆盖仍优先，普通UI默认、等宽字体和fallback链不加入数学face。
Native/Web注册相同字节，不依赖系统数学字体。

只追加两份锁定 `katex@0.16.22` 的原始TTF：

| 文件 | 字节 |
| --- | ---: |
| KaTeX_Main-Regular.ttf | 53580 |
| KaTeX_Math-Italic.ttf | 31308 |
| 合计 | 84888（约82.9 KiB） |

两个字体的真实name表标记SIL OFL1.1，保留原版权、保留名称和完整许可；
软件包的MIT许可另行保留，不把它混作字体许可。来源及SHA-256见
[字体资产说明](../../cell_content/runtime/fonts/katex/README.md)。字体没有改名或裁剪，Cell Math仅是运行时别名。
不新增LaTeX引擎、第三方crate或GPU pipeline。

## 验证

自动化与Computer Use继续由GPT-6.1 sol / low执行。

- graphics实际AA mesh顶点包络与非法输入回归：61库测试+9集成测试通过。
- EUI完整包：804通过、0失败、3忽略；库测试693通过、0失败、1忽略。
- 新增真实墨迹脚标位置/碰撞、分式/根号间隙、DPI/字体矩阵、字体覆盖和普通UI隔离回归。
- EUI、Showcase和graphics wasm检查通过。
- Showcase完整库41通过、0失败、1忽略，包含28px基准行与原10案例、错误恢复和大字号滚动。
- Native及Chrome Web实际检查：上下标贴合、斜体f无碰撞、10案例可读、14/24/40px、
  Text/Display、深浅主题、错误清屏与恢复均通过。
- 两端载入三行推导并切40px后，在预览父ScrollView中向下滚动可看完整末行，
  上方标题、源码输入和按钮保持不动。两端最终恢复Light/24px/Display求根演示。
- Chrome官方参考字号较小，本轮做归一化比例和观感对照，不当作同CSS字号逐像素比较。

脚标的数值规则是当前教学子集的布局政策，不表示实现OpenType MATH全表、数学kern或
任意TeX宏包。Chrome参考用于比对字形角色、紧凑程度和附着关系，不宣称逐像素相等。

## 交付与成本

- Native验收包：`/Volumes/App/codex/cell-math-formula/visual-v2/Cell Math Formula V2.app`，
  bundle id `dev.cell.ui-showcase.math-formula-v2`。
- Chrome Web本地预览：`http://127.0.0.1:18787/`。
- 签名后二进制SHA-256：`f0cecba257550eed5de11547566ad687560e950c2762b3a3351d8e195d06956e`。
- wasm SHA-256：`b3ff3d835f423fbae448de9a3e835510b06b3198e12e221e11c2885a322cd80c`。

相对前一版f8ceee57，使用相同宿主与锁定工具链/Release设置：

| 项目 | 前版字节 | 本版字节 | 增量字节 |
| --- | ---: | ---: | ---: |
| Native签名前二进制 | 29981008 | 30080624 | 99616（约97.3 KiB） |
| wasm | 25041114 | 25129425 | 88311（约86.2 KiB） |

该增量包含两份数学字体及本轮布局/基准改动；没有新增依赖引擎。
签名包另外记录大小，不混入签名前对照。实际文件hash与数据见生成物的
`logs/final-size-comparison.json`、`logs/candidate-artifacts.json`。
截图由CUA捕获，从本任务精确执行记录归档，原始参考也原样保留在`references/`。

视觉版验收时仍发现：极长单行式子在40px下可能撑宽整个数学内容pane，需要使用
外层横向滚动查看。当时未宣称预览框独立横向滚动；后续修复见下节。

## 极长公式的视口约束修复

以 `9a1e55a8` 为基线，修复 Showcase 内容区把公式自然宽度升级为整页宽度的问题。
原 `showcase-content-host` 是自动双向滚动 Panel，其子节点宽度取 TabView 自然宽度与
视口宽度的较大值。预览 ScrollView 的百分比宽度尚未解析时，长公式宽度沿父级传递，
使整页变宽，标题、输入框和按钮跟随外层横向滚动。

内容宿主改用已有的 AnchorPanel，内部 SizeBox 以宽高100%承接 Dock 分配的视口，
再将确定尺寸交给 TabView。原 Message 仍留在宿主中，独立采用 overlay 布局。
预览 ScrollView 增加稳定 ID `formula-preview-scroll`，继续保持160px高度与内部双向滚动；
外层 `formula-page-scroll` 仅纵向滚动。没有改变通用 ScrollView 的自然尺寸语义，
也没有缩小、截断 MathFormula 或新增依赖。

回归输入为 `y=`、60个 `x^2+` 与末尾 `1`，覆盖1600×1000、1180×720和14/24/40px。
比较长短公式前后全部 Label/Button/TextInput、预览视口和外层滚动状态；验证内部滚至
最右端后末项可见、恢复短公式后偏移归零，以及大字号推导仍能纵向滚至末行。
本轮自动化、运行日志与截图存放在 `/Volumes/App/codex/cell-math-formula/scroll-fix/`。

验证由 GPT-6.1 sol / low 执行，结果如下：

- 同一新增回归在基线上失败，修复后六组尺寸/字号组合全部通过。
- `cargo test --locked -p ui_showcase`：42通过、0失败、1忽略；保留原显式性能走查的忽略状态。
  Slot缩放、主题往返、反馈Overlay、错误恢复和40px推导滚动均通过。
- eui/ui_showcase的wasm检查、Native/Web Release构建、Native签名校验、fmt、
  834份Markdown文档检查与diff检查通过。
- Native和Chrome实际拖动预览横条至末项`+123`可见，标题、源码、按钮与案例卡位置固定，
  外层不出现横条。Chrome另外确认了预览内横向滚轮；Native横向以拖动验收。
- Chrome1180×720下按钮正常换为两行，短式恢复后横条消失；两端的预览推导滚动、
  外页纵向滚动及Feedback成功提示继续可用。
- 全库环境脚本仍因无关LFS资源未实体化而失败；本次必需7项字体/fixture的大小与SHA-256均匹配，
  本轮没有将环境检查报告为全库通过。

验收应用为 `scroll-fix/Cell Math Formula Scroll Fix.app`，bundle id
`dev.cell.ui-showcase.scroll-fix`；Web预览为 `http://127.0.0.1:8769/`。
生成物根目录下的 `logs/candidate-artifacts.json` 记录候选文件指纹，
`screenshots/manifest.json` 记录本任务CUA截图及捕获动作。
