# ADR-0033：按需字体轮廓、统一 Shaping 与灰度字形图集

- 状态：Accepted（设计已批准；实现按阶段验收）
- 日期：2026-10-22
- 范围：[详细设计](../architecture/font-memory-refactor-design.md)、[施工方案](https://github.com/wxohyer/cell/blob/92fdd4a8417a2a6cf4fa816f6df1a68f6a500772/docs/development/font-memory-refactor-plan.md)
- 进度：[实施记录](https://github.com/wxohyer/cell/blob/92fdd4a8417a2a6cf4fa816f6df1a68f6a500772/docs/development/font-memory-refactor-progress.md)

## 背景

EUI 已将字体目录与 Fontdue face 解析分离，并只准备实际使用的 face；首次需要大型 CJK face 时，
Fontdue 仍展开其中大量可访问字形轮廓。当前测量路径还会生成字形像素，默认测量入口可能持有
多个独立 atlas。按 face 懒加载和软缓存不能消除单个大 face 的准备成本。

用户要求降低启动内存、缩短启动与首次使用等待，并明确批准直接采用
`skrifa + harfrust + vello_cpu`，按阶段测试、实际运行、同步文档并独立提交。

## 决策

1. 字体来源、系统发现、family/weight/style、fallback 和稳定 FontId 继续由 EUI 字体管理层拥有。
   字体集合共享原始来源，face 以来源身份与 collection index 区分。
2. Skrifa 负责 metrics、按需轮廓与 hinting；Harfrust 负责明确定义的 run shaping；Vello CPU
   负责单 glyph path 的像素准备。生产路径最终移除 Fontdue Font/Layout，不保留永久双后端开关。
3. EUI 拥有 run 切分、fallback、换行、cluster 到 UTF-8/grapheme 的映射和编辑几何。
   初期验收为现有主要 LTR 中文／拉丁 UI，不把 shaper 库能力等同于完整 Bidi 产品能力。
4. 测量与绘制共用逻辑结果；纯测量不分配 bitmap、不修改 atlas。公式所需 ink bounds 可以触发
   单 glyph 轮廓／hint 准备，成本纳入首次测量与绘制的总时间和峰值。
5. 保留 R8 字形图集、TextureVersion、多消费者上传、保留网格失效与 Host 整候选失败协议。
   Vello RGBA 暂存提取 alpha coverage，不替换现有 WGPU 界面和 Scene 渲染器。
6. 来源、shaper/hinting 元数据、布局、glyph pixels 与临时 scratch 分别有预算和退役边界。
   初始化不预热所有系统 face；不能将缓存上限或库名宣传为进程硬内存上限。
7. 默认 shaping 引入的字距／合字变化通过独立 golden 与差异审阅验收；字体、字号、画质、
   UTF-8 安全、caret/IME 一致性和作者状态保护不因性能目标而降低。

## F2 实现细化（2026-10-23）

完整 Showcase 回归发现内置 Inter 的 `↺` 在 26 物理像素触发严格 hint CVT 索引错误。
同一字体／glyph／字号由独立 FreeType 默认加载成功，严格模式失败，不能将其分类为
不可绘制轮廓。保留严格默认，只对 typed `InvalidCvtIndex` 做同 glyph 的显式局部
unhinted compatibility retry，测量／paint 共用结果，并记录次数。

Skrifa 0.44.0 当前未暴露可命名的内部错误种类，因此沿既有 vendor 补丁方式，只增加
`HintError::is_invalid_cvt_index()` 查询。库算法、VM 预算与依赖版本保持；其它 hint、
结构、来源和资源错误仍拒绝，避免使用 non-pedantic 模式吞掉执行预算失败。
这不增加字体选择器或运行时双后端。真实轮廓、A→↺→A 状态隔离、坏 glyf、预算与画质
回归必须随最终冻结候选通过，来源与移除条件记录于补丁说明。

请求级 Glyf 结构资格使用公开 Reader、有界子节点遍历和点数预算，防止损坏数据被静默
当成空轮廓；不另建完整解析器。read-fonts 0.41.0 的本地补丁把零 contour 固定头最小值
从 12 改为规范允许的 10 字节，并在快速读点的既有 buffer 长度校验后对零点直接成功，
避免把尾部字节当成不存在的点 flag 而越界。真实顶层／复合子节点、phantom 指令与非零点
路径保持；版本及其它读取算法不变。

## QA-13 等宽字形兼容（2026-12-14）

蓝图输出中的单个 `→` 或 `≠` 会使整个窗口进入字体故障门。内置 JetBrains Mono 的
76 个符号在 11 和 22 物理像素下均于 `LOOPCALL` 触及严格 hint 的执行上限，关闭指令的
对照均有可读轮廓。Skrifa 增加 `HintError::is_execution_budget_exceeded()` 分类查询。
解释器仍在原上限终止。仅当该错误发生于带字形上下文的 `LOOPCALL` 且来源为编译期
等宽字体时，复用前述单字形无指令重画。该例外按静态字节和集合索引核实，独立注册
的外来来源、其它执行超限及路径和像素预算失败仍拒绝。详见 [Skrifa 补丁说明](../../vendor/skrifa/CELL-PATCH.md)。

## F3 工作集细化（2026-10-23）

严格保留热路径P95不回退超过10%的原门。为避免全命中绘制重复构造backend请求和查表，
成功paint可在原逻辑LRU项中附带一份有预算的sampling projection；它只保存索引／像素矩形
与完整来源和atlas资格，逻辑结果仅保留Weak locator，不另建永久第二套布局或像素缓存。
内容epoch、limits、DPR stamp、来源／face身份不匹配时回到原准备路径，atlas退役撤销其投影。
逻辑命中不取得backend lease；实际准备按来源批次借用，scope结束后统一退役闲置face。

默认空variation坐标没有堆owner；非空坐标为不可变共享值，保持内容Eq/Hash与完整instance身份。
逻辑／Formula预算以checked运算计入payload capacity和共享块的保守费用；诊断不重复相加旧capacity。
这些是内部成本与所有权调整，不增加公开variable-axis作者能力，不放宽失败或作者状态规则。

## 与既有决策的关系

[ADR-0013](0013-eui-font-resource-system.md) 的目录、平台适配、错误与 UI 共享上下文边界继续有效。
本 ADR 补充按 glyph 后端、shaping、测量分离和内存生命周期决策，不引入作品格式迁移。
运行中的真实实现和未完成范围以阶段记录为准，设计 Accepted 不代表所有平台与性能门已通过。

## 后果

需要适配文本编辑、数学公式、布局缓存与 Renderer，按阶段冻结新旧基线。应用输入和作品 Command
仍遵守原契约。新依赖成组检查 read-fonts/font-types 兼容性，定向更新锁文件，不顺带升级工作区。
按真实 Release、Native/Web、首次使用和生命周期验收确认收益，允许报告未达目标及其证据。

## 替代方案

继续缩减 Fontdue face 缓存无法限制单 face 展开；ab_glyph 是较小迁移方案，但用户选择直接建设
包含 shaping/hinting 的底层。整体引入 epaint/cosmic-text 会重叠 EUI 已有目录、图集和编辑权威；
分平台原生文字栈扩大 Native/Web 差异；长期 fork Fontdue 增加内部耦合维护成本，均不采用。
