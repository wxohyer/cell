# cell_ui_eui

`cell_ui_eui` 是 `cell_ui` 纯值与 EUI 正式控件/布局合同之间的共享适配器。
依赖为 `cell_ui`、`eui`、`eui_components`、`math`；不依赖 Project、编辑器、Frontend 或 Player。

`widget_registry`是作者、发布与Player共用的代码注册表。基础控件保留EUI自有合同；
Plot仍是独立的eui_components控件，以custom身份注册纯属性校验和正式Slot布局合同。
没有纯作者合同的其他custom控件继续拒绝进入作者文档，文档不能自行注册Factory或伪装builtin。

- `slot` 拥有 Slot 数值到 EUI 的唯一转换、EUI 正式数值校验，以及父边到 EUI 属性的 lowering。
- `lowering::UiTree` 借用中立 UI 节点，复用 EUI 注册表/CSS/布局验证，生成原有来源映射、
  隐藏包装、Dock 区域和资源挂载分区。作者与运行准备使用同一份算法。
  `render-surface` 按通用属性降低，发布器保留该字面值；挂载时经来源映射找到真实绘制边界。
- `validate_public_slots` 复用真实容器描述，检查公开槽的布局、基数、目标与默认空内容。
- `plot::set_saved_curve_legend` 在只读预览中显示已保存的曲线名称、颜色和「运行时绘制」状态。
  曲线点由运行实例计算并投影到同一 Plot 控件。

`ProgressBar` 的形态、状态、尺寸及值沿同一注册表校验和运行投影，`size` 保留为控件档位，
不被误当作父 Slot 几何剥离。它只读展示数值；正式合同见[EUI Progress](../eui/docs/progress.md)。

`BorderBeam` 使用同一注册表的单内容装饰容器合同，不建立另一套 UI 数据或作品写入路径。
其 `size` 是移动渐变方块的边长，lowering 保留该字段；容器几何仍由正式 Slot 决定。
数量、颜色、时长和外扩等属性在纯作者校验与实际构建中共用有界解析器；它不提供值绑定或业务事件。

资源授权、精确版本闭包、构造属性的来源核验、行为编译与 Project Command 不归本包。
`UiTree::lower_root_with_keys` 是已验证树的内部组合接口；外部运行数据须经过
`UiTree::validate/parts`，不能直接把未验证树传入 unchecked lowering。

编辑器对原 Slot 适配入口保留重导出；运行器直接依赖本包，EUI 基础库没有反向依赖 UI 领域。
制作/发布工具可依赖本适配器而无需链接 Player 或作者 Frontend。

默认不启用可选复杂控件。本包以同名 feature 转发 `border-beam`、`color-picker`、
`date-picker`、`time-picker`、`math-formula`、`inspector`、`floating-window`、`retainer`、
`descriptions`，`all-widgets` 聚合这九项；未启用的标签不在正式注册表、作者目录或运行构建能力中。
`UiTree` 校验会指出所需 feature，不将缺失控件降级为空内容。
能力来自本次二进制实际编译集合，不由项目文件自行注册或开启；完整规则见
[EUI 条件编译合同](../eui/docs/widget-features.md)。

`plot`是窄的运行投影端口：从声明纯解析配置、按物理绘图区归一化范围，收取ViewChanged
输入意图，并投影已接受的视图、分段曲线、状态、通用标记与有界轨迹。它不拥有运行变量、
版本、时钟、任务、函数资格或求值器；这些由外部消费者持有。
