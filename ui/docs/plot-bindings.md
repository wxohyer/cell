# Plot 作者绑定与名义协议

当前P3已接入正式作者与发行数据，运行采样协调和Host后台在P4验收。
实施证据见[阶段记录](https://github.com/wxohyer/cell/blob/92fdd4a8417a2a6cf4fa816f6df1a68f6a500772/docs/development/plot-implementation-progress.md)。

`cell_ui::plot::PlotCurveBinding`是版本1的纯作者DTO。它保存稳定系列、目标UiNode、
当前BehaviorSlot/Definition/Function Export和x/y/valid PortId，以及其余输入到Number变量的映射。
最多128个绑定、每Plot最多4个系列；函数最多32个Number输入，输出为Number及可选Boolean有效性。
标签、样式及定义域有界。参数必须完整、不能包含自变量，身份不按名称猜测。

UI作者文档缺少plot_curves字段时读为空，未知绑定版本、重复系列、非Plot目标、错误附件和不完整
签名均拒绝。正式`ui.plot_curve_set/remove`通过同一Project Command修改，快照含完整列表，
Diff、Undo/Redo和保存重开共用ProjectSession。函数签名修改若破坏现有绑定，先解绑再修改。
有曲线绑定的文档暂走完整Blueprint reducer；字号缓存保留完整绑定。

完整资源复制根据真实来源分别映射UI、系列、附件、Definition/Export/Port/Variable。
Shared Library未复制时保留外部符号，随库复制则采用库的目的命名空间。
带行为的局部子树剪贴板继续明确拒绝，避免只复制外观而丢逻辑；完整资源复制支持正式重映射。

Plot仍是eui_components中的custom控件。共享cell_ui_eui注册表给它登记纯属性校验与精确Slot合同，
Palette、Inspector、作者校验、发布与Player复用该注册表；未登记纯作者合同的custom控件拒绝。
作者Inspector保留一次性的函数/角色/系数草稿，取消不写作者，确认才发完整绑定命令。

共享函数目录是只读查询投影，包含候选签名与Number变量，不含图、默认值或运行变量。
Project Adapter从真实授权来源生成目录，App通过Project查询租约读取；完整context、作者cursor、
目录token和目标均匹配后才接纳。确认再次校验来源，目录本身不授予调用或写权限。
发布编译还会递归检查实际冻结程序的数值资格；Pure声明和签名候选不替代闭包资格。

发行UI数据schema版本为2，只携带绑定元数据，不保存作者图或运行时函数能力；不将旧发行版本
静默当成新格式读取。Native与wasm共享同一DTO、严格codec和编译路径。

`org.cell.plot`以现有SDK注册AnnotationKind、Annotation和最多128项的Annotations名义数组，
提供点、竖线、横线及空列表/追加构造器。Core固定的类型源包含身份、版本、完整类型摘要、
Builtin release和Native/Web目标，实际SDK probe核对该摘要，未知来源不能只凭同名类型接入。
Host端口在实际ResolvedTypeContext中反解为作者的LibraryType地址，发布codec保持完整类型源。
所有标记仍需运行Host检查有限坐标、单标签256字节及整批32KiB；不使用Any或JSON字符串通道。

Player对正式绑定的实际受控视图、参数快照、多字段事件、标记与轨迹合同见
[运行适配](../../player/docs/plot-runtime.md)。运行交互只改变Run-owned状态，不写作者默认值。
