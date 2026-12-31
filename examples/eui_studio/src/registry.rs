//! EUI Studio 组件与页面注册表（单一数据源）。
//!
//! 统一驱动：
//! - 左侧 9 大固定导航分组（已实现页面可跳转，规划中页面禁用并标注「规划中」）
//! - 顶部搜索栏的中英文与别名匹配
//! - 旧环境变量 `UI_SHOWCASE_PAGE` 的 16 条路由兼容映射
//! - 与 `eui_components/src/lib.rs` 公开导出的双向对账测试

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CategoryId {
    Overview,
    General,
    Layout,
    Navigation,
    DataEntry,
    DataDisplay,
    Feedback,
    EditorComponents,
    Labs,
}

#[derive(Clone, Copy, Debug)]
pub struct CategorySpec {
    pub id: CategoryId,
    pub key: &'static str,
    pub label_zh: &'static str,
    pub label_en: &'static str,
    pub summary: &'static str,
}

pub const CATEGORIES: &[CategorySpec] = &[
    CategorySpec {
        id: CategoryId::Overview,
        key: "overview",
        label_zh: "概览",
        label_en: "Overview",
        summary: "组件库总览、实时演练入口与 Design Tokens 语言规范",
    },
    CategorySpec {
        id: CategoryId::General,
        key: "general",
        label_zh: "通用",
        label_en: "General",
        summary: "按钮、图标、排版与分隔线等最高频基础原语",
    },
    CategorySpec {
        id: CategoryId::Layout,
        key: "layout",
        label_zh: "布局",
        label_en: "Layout",
        summary: "DockPanel、Grid、Flex、Split、ScrollView 与自适应 Slot",
    },
    CategorySpec {
        id: CategoryId::Navigation,
        key: "navigation",
        label_zh: "导航",
        label_en: "Navigation",
        summary: "面包屑、下拉菜单、标签页、分段控制器与侧边栏导航",
    },
    CategorySpec {
        id: CategoryId::DataEntry,
        key: "data-entry",
        label_zh: "数据录入",
        label_en: "Data Entry",
        summary: "文本输入、选择器、多选框、开关、滑块与拾色器",
    },
    CategorySpec {
        id: CategoryId::DataDisplay,
        key: "data-display",
        label_zh: "数据展示",
        label_en: "Data Display",
        summary: "函数绘图 Plot、描述列表、折叠面板、徽标与检视器",
    },
    CategorySpec {
        id: CategoryId::Feedback,
        key: "feedback",
        label_zh: "反馈",
        label_en: "Feedback",
        summary: "进度条、全局提示 Message、对话框 Modal 与抽屉浮层",
    },
    CategorySpec {
        id: CategoryId::EditorComponents,
        key: "editor-components",
        label_zh: "编辑器组件",
        label_en: "Editor Components",
        summary: "eui_components 提供的 IDE / 工作台级复合控件",
    },
    CategorySpec {
        id: CategoryId::Labs,
        key: "labs",
        label_zh: "实验室",
        label_en: "Labs",
        summary: "二维矢量、数学公式、边框流光与运行时诊断实验场",
    },
];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PageStatus {
    /// Phase 1 已实现并可交互浏览
    Ready,
    /// Phase 2 / 3 规划中（侧边栏置灰并标注「规划中」，点击不进入空页）
    Planned,
}

#[derive(Clone, Copy, Debug)]
pub struct ComponentEntry {
    pub route: &'static str,
    pub category: CategoryId,
    pub title_zh: &'static str,
    pub title_en: &'static str,
    pub status: PageStatus,
    /// Phase 1 页面在 `<TabView id="page-tabs">` 中的稳定下标；Planned 为 None
    pub tab_index: Option<usize>,
    pub summary: &'static str,
    pub aliases: &'static [&'static str],
    /// 对应 `eui_components/src/lib.rs` 中由该条目承载（含合并展示）的公开模块/类型名
    pub eui_component_exports: &'static [&'static str],
}

pub const ENTRIES: &[ComponentEntry] = &[
    // ── 1. 概览 ──────────────────────────────────────────────────────────────
    ComponentEntry {
        route: "overview/components",
        category: CategoryId::Overview,
        title_zh: "组件总览",
        title_en: "Overview",
        status: PageStatus::Ready,
        tab_index: Some(0),
        summary: "EUI 声明式组件库入口、分类卡片墙与实时函数绘图展示",
        aliases: &["overview", "home", "总览", "首页", "组件总览", "components"],
        eui_component_exports: &[],
    },
    ComponentEntry {
        route: "overview/design-language",
        category: CategoryId::Overview,
        title_zh: "设计语言",
        title_en: "Design Language",
        status: PageStatus::Ready,
        tab_index: Some(1),
        summary: "实时读取 eui::Theme 的语义色板、排版阶梯、间距与圆角 Token",
        aliases: &["design-language", "foundations", "token", "tokens", "theme", "设计语言", "主题", "色板", "基础"],
        eui_component_exports: &[],
    },
    // ── 2. 通用 ──────────────────────────────────────────────────────────────
    ComponentEntry {
        route: "general/button",
        category: CategoryId::General,
        title_zh: "按钮",
        title_en: "Button",
        status: PageStatus::Ready,
        tab_index: Some(2),
        summary: "Primary/Default/Dashed/Text/Link 类型、尺寸、危险态、加载态与图标按钮",
        aliases: &["button", "btn", "按钮", "general", "border-beam", "borderbeam"],
        eui_component_exports: &[],
    },
    ComponentEntry {
        route: "general/icon",
        category: CategoryId::General,
        title_zh: "图标",
        title_en: "Icon",
        status: PageStatus::Ready,
        tab_index: Some(3),
        summary: "浏览 cell_icons::builtin 内置矢量图标库、切换尺寸并一键复制 icon-ref",
        aliases: &["icon", "icons", "图标", "矢量图标", "cell_icons"],
        eui_component_exports: &[],
    },
    ComponentEntry {
        route: "general/typography",
        category: CategoryId::General,
        title_zh: "排版",
        title_en: "Typography",
        status: PageStatus::Ready,
        tab_index: Some(13),
        summary: "H1–H5 标题阶梯、语义着色、代码/键盘装饰、可复制、可编辑与多行省略展开",
        aliases: &["typography", "text", "label", "排版", "文字"],
        eui_component_exports: &[],
    },
    ComponentEntry {
        route: "general/divider",
        category: CategoryId::General,
        title_zh: "分割线",
        title_en: "Divider",
        status: PageStatus::Ready,
        tab_index: Some(14),
        summary: "水平与垂直语义分隔线，自动继承 Theme 边框色 Token",
        aliases: &["divider", "分割线", "分隔线"],
        eui_component_exports: &[],
    },
    // ── 3. 布局 ──────────────────────────────────────────────────────────────
    ComponentEntry {
        route: "layout/dock-panel",
        category: CategoryId::Layout,
        title_zh: "停靠面板",
        title_en: "DockPanel",
        status: PageStatus::Ready,
        tab_index: Some(15),
        summary: "五区停靠布局容器与可拖拽分隔条（Studio 自身外壳即由 DockPanel 驱动）",
        aliases: &["dock", "dockpanel", "停靠", "layout"],
        eui_component_exports: &[],
    },
    ComponentEntry {
        route: "layout/flex-grid",
        category: CategoryId::Layout,
        title_zh: "弹性与网格",
        title_en: "Flex & Grid",
        status: PageStatus::Ready,
        tab_index: Some(16),
        summary: "HBox / VBox / WrapBox / GridPanel 与 UniformGridPanel 动态列数重排",
        aliases: &["flex", "grid", "hbox", "vbox", "wrap", "网格", "布局"],
        eui_component_exports: &[],
    },
    ComponentEntry {
        route: "layout/splitter",
        category: CategoryId::Layout,
        title_zh: "可拖分栏",
        title_en: "Splitter",
        status: PageStatus::Ready,
        tab_index: Some(17),
        summary: "支持水平/垂直拖拽调整比例、lazy 延迟提交与折叠按钮的分隔容器",
        aliases: &["splitter", "分栏", "分隔"],
        eui_component_exports: &[],
    },
    // ── 4. 导航 ──────────────────────────────────────────────────────────────
    ComponentEntry {
        route: "navigation/breadcrumb",
        category: CategoryId::Navigation,
        title_zh: "面包屑",
        title_en: "Breadcrumb",
        status: PageStatus::Ready,
        tab_index: Some(18),
        summary: "层级路径指示、稳定 key 激活反馈与祖先路由直连跳转",
        aliases: &["breadcrumb", "面包屑", "navigation"],
        eui_component_exports: &[],
    },
    ComponentEntry {
        route: "navigation/tabs-segmented",
        category: CategoryId::Navigation,
        title_zh: "标签页与分段",
        title_en: "Tabs & Segmented",
        status: PageStatus::Ready,
        tab_index: Some(19),
        summary: "TabView 图标/禁用页签与 SegmentedControl 双向绑定视图切换",
        aliases: &["tabs", "tabview", "segmented", "标签页", "分段"],
        eui_component_exports: &[],
    },
    ComponentEntry {
        route: "navigation/dropdown-menu",
        category: CategoryId::Navigation,
        title_zh: "下拉与菜单",
        title_en: "Dropdown & Menu",
        status: PageStatus::Ready,
        tab_index: Some(20),
        summary: "Dropdown 点击/悬停下拉菜单与 Menu 内联多级导航菜单",
        aliases: &["dropdown", "menu", "contextmenu", "下拉", "菜单"],
        eui_component_exports: &[],
    },
    ComponentEntry {
        route: "navigation/toolbar-split-button",
        category: CategoryId::Navigation,
        title_zh: "工具栏与分裂按钮",
        title_en: "Toolbar & SplitButton",
        status: PageStatus::Ready,
        tab_index: Some(40),
        summary: "Toolbar 分组工具栏（切换态、窄宽自动溢出菜单与漫游键盘导航）与 SplitButton 分裂按钮",
        aliases: &[
            "toolbar",
            "splitbutton",
            "split-button",
            "split",
            "overflow",
            "工具栏",
            "分裂按钮",
            "溢出菜单",
        ],
        eui_component_exports: &[],
    },
    ComponentEntry {
        route: "navigation/input-action-controls",
        category: CategoryId::Navigation,
        title_zh: "组合操作与输入",
        title_en: "Actions & Inputs",
        status: PageStatus::Ready,
        tab_index: Some(41),
        summary: "ButtonGroup、Kbd、StatusBar、SearchBox、ComboBox、KeyBindingEditor 与 TagInput/MultiSelect",
        aliases: &[
            "buttongroup",
            "togglegroup",
            "kbd",
            "statusbar",
            "searchbox",
            "findbar",
            "combobox",
            "keybinding",
            "hotkey",
            "taginput",
            "multiselect",
            "按钮组",
            "键帽",
            "状态栏",
            "搜索框",
            "组合框",
            "快捷键",
            "多选标签",
        ],
        eui_component_exports: &[],
    },
    // ── 5. 数据录入 ──────────────────────────────────────────────────────────
    ComponentEntry {
        route: "data-entry/text-input",
        category: CategoryId::DataEntry,
        title_zh: "输入框",
        title_en: "TextInput",
        status: PageStatus::Ready,
        tab_index: Some(4),
        summary: "变体样式、前后缀图标、清除按钮、字数统计、密码框与校验状态",
        aliases: &["text-input", "textinput", "input", "输入框", "文本框", "data-entry"],
        eui_component_exports: &[],
    },
    ComponentEntry {
        route: "data-entry/select",
        category: CategoryId::DataEntry,
        title_zh: "选择器",
        title_en: "Select",
        status: PageStatus::Ready,
        tab_index: Some(5),
        summary: "单选下拉、可清空、搜索过滤、禁用选项与绑定状态同步",
        aliases: &["select", "选择器", "下拉选择", "combobox"],
        eui_component_exports: &[],
    },
    ComponentEntry {
        route: "data-entry/checkbox",
        category: CategoryId::DataEntry,
        title_zh: "多选框",
        title_en: "Checkbox",
        status: PageStatus::Ready,
        tab_index: Some(6),
        summary: "基础勾选、禁用态与全选/半选（indeterminate）联动示例",
        aliases: &["checkbox", "多选框", "复选框", "indeterminate"],
        eui_component_exports: &[],
    },
    ComponentEntry {
        route: "data-entry/switch",
        category: CategoryId::DataEntry,
        title_zh: "开关",
        title_en: "Switch",
        status: PageStatus::Ready,
        tab_index: Some(7),
        summary: "中/小尺寸、开关文案与图标、加载中与只读/禁用状态",
        aliases: &["switch", "开关", "toggle"],
        eui_component_exports: &[],
    },
    ComponentEntry {
        route: "data-entry/slider",
        category: CategoryId::DataEntry,
        title_zh: "滑动输入条",
        title_en: "Slider",
        status: PageStatus::Ready,
        tab_index: Some(8),
        summary: "单值步进、双端范围选择、刻度标记、反向与气泡提示",
        aliases: &["slider", "滑块", "滑动输入条", "range"],
        eui_component_exports: &[],
    },
    ComponentEntry {
        route: "data-entry/pickers",
        category: CategoryId::DataEntry,
        title_zh: "日期时间与取色",
        title_en: "Date / Time / ColorPicker",
        status: PageStatus::Ready,
        tab_index: Some(21),
        summary: "DatePicker、TimePicker 与 ColorPicker 复合录入与 ViewModel 双向绑定",
        aliases: &["datepicker", "timepicker", "colorpicker", "日期", "时间", "取色"],
        eui_component_exports: &[],
    },
    // ── 6. 数据展示 ──────────────────────────────────────────────────────────
    ComponentEntry {
        route: "data-display/plot",
        category: CategoryId::DataDisplay,
        title_zh: "函数绘图",
        title_en: "Plot",
        status: PageStatus::Ready,
        tab_index: Some(9),
        summary: "eui_components::Plot 实时函数采样、缩放平移、多曲线对比与坐标刻度模式",
        aliases: &["plot", "plots", "chart", "函数绘图", "绘图", "曲线", "data-display", "formulas"],
        eui_component_exports: &["Plot"],
    },
    ComponentEntry {
        route: "data-display/descriptions",
        category: CategoryId::DataDisplay,
        title_zh: "描述列表",
        title_en: "Descriptions",
        status: PageStatus::Ready,
        tab_index: Some(22),
        summary: "键值网格、带边框样式、垂直布局、跨列 span 与 DescriptionItem 原生 bind",
        aliases: &["descriptions", "描述列表"],
        eui_component_exports: &[],
    },
    ComponentEntry {
        route: "data-display/collapse-badge",
        category: CategoryId::DataDisplay,
        title_zh: "折叠面板与徽标",
        title_en: "Collapse & Badge",
        status: PageStatus::Ready,
        tab_index: Some(23),
        summary: "手风琴折叠容器、数字绑定徽标、状态点与 BadgeRibbon 角标丝带",
        aliases: &["collapse", "badge", "折叠面板", "徽标"],
        eui_component_exports: &[],
    },
    ComponentEntry {
        route: "data-display/grid-tree",
        category: CategoryId::DataDisplay,
        title_zh: "树形表格",
        title_en: "TreeGrid",
        status: PageStatus::Ready,
        tab_index: Some(30),
        summary: "固定表头与行高的虚拟树形表格，支持多列调宽、节点展开/折叠与悬停动作",
        aliases: &["treegrid", "gridtree", "grid-tree", "树形表格", "大纲表格"],
        eui_component_exports: &[],
    },
    // ── 7. 反馈 ──────────────────────────────────────────────────────────────
    ComponentEntry {
        route: "feedback/progress",
        category: CategoryId::Feedback,
        title_zh: "进度条",
        title_en: "Progress",
        status: PageStatus::Ready,
        tab_index: Some(10),
        summary: "线形、环形、仪表盘三种形态，支持分段步骤、渐变色与异常/完成状态",
        aliases: &["progress", "progressbar", "进度条", "进度", "feedback", "tooltip"],
        eui_component_exports: &[],
    },
    ComponentEntry {
        route: "feedback/message",
        category: CategoryId::Feedback,
        title_zh: "全局提示",
        title_en: "Message",
        status: PageStatus::Ready,
        tab_index: Some(11),
        summary: "Info / Success / Warning / Error 轻量顶部通知队列与自动关闭",
        aliases: &["message", "toast", "全局提示", "通知", "提示"],
        eui_component_exports: &["ScopedMessageHost"],
    },
    ComponentEntry {
        route: "feedback/modal",
        category: CategoryId::Feedback,
        title_zh: "对话框",
        title_en: "Modal",
        status: PageStatus::Ready,
        tab_index: Some(12),
        summary: "阻塞式模态浮层、焦点域锁定、背景点击与 Escape 快捷键关闭策略",
        aliases: &["modal", "dialog", "对话框", "弹窗", "模态"],
        eui_component_exports: &[],
    },
    ComponentEntry {
        route: "feedback/drawer-popover",
        category: CategoryId::Feedback,
        title_zh: "抽屉与气泡",
        title_en: "Drawer & Popover",
        status: PageStatus::Ready,
        tab_index: Some(24),
        summary: "侧边抽屉 Drawer、Popover 气泡提示与 Popconfirm 二次确认浮层",
        aliases: &["drawer", "popover", "popconfirm", "抽屉", "气泡"],
        eui_component_exports: &[],
    },
    ComponentEntry {
        route: "feedback/ux-primitives",
        category: CategoryId::Feedback,
        title_zh: "提示与状态",
        title_en: "Alert & UX",
        status: PageStatus::Ready,
        tab_index: Some(35),
        summary: "Alert 内联横幅、Tag 胶囊标签、Empty 空状态占位与 Spinner 加载指示器",
        aliases: &["alert", "tag", "empty", "spinner", "chip", "loading", "提示", "标签", "空状态", "加载"],
        eui_component_exports: &[],
    },
    ComponentEntry {
        route: "data-display/form-richtext",
        category: CategoryId::DataDisplay,
        title_zh: "表单与富文本",
        title_en: "Form & RichText",
        status: PageStatus::Ready,
        tab_index: Some(36),
        summary: "Form 水平/垂直校验表单与 RichText Markdown + 行内公式混排",
        aliases: &["form", "richtext", "markdown", "formula", "表单", "校验", "富文本"],
        eui_component_exports: &[],
    },
    ComponentEntry {
        route: "data-display/list-tree",
        category: CategoryId::DataDisplay,
        title_zh: "列表与树视图",
        title_en: "List & Tree",
        status: PageStatus::Ready,
        tab_index: Some(37),
        summary: "ListView 二分裁剪列表、TreeView 多级树与 RadioGroup/RadioButton 单选组",
        aliases: &["list", "listview", "tree", "treeview", "radio", "radiogroup", "radiobutton", "列表", "树", "单选"],
        eui_component_exports: &[],
    },
    ComponentEntry {
        route: "feedback/overlays-more",
        category: CategoryId::Feedback,
        title_zh: "图片、气泡与原语",
        title_en: "Image, Tooltip & More",
        status: PageStatus::Ready,
        tab_index: Some(38),
        summary: "Image 图片绘制（Cover/Contain/Stretch/Tiled）、Tooltip、ContextMenu、Window 浮窗、Visibility、Canvas、Panel 与 Text",
        aliases: &["image", "img", "picture", "tooltip", "contextmenu", "window", "visibility", "canvas", "panel", "text", "图片", "气泡", "浮窗", "画布"],
        eui_component_exports: &[],
    },
    // ── 8. 编辑器组件（覆盖 eui_components/src/lib.rs 全部公开导出）───────────
    ComponentEntry {
        route: "editor-components/workbench-shell",
        category: CategoryId::EditorComponents,
        title_zh: "工作台外壳",
        title_en: "Workbench & Shell",
        status: PageStatus::Ready,
        tab_index: Some(25),
        summary: "工作台框架、活动栏、侧边栏宿主、视图网格与标题/底栏",
        aliases: &["workbench", "activitybar", "sidebar", "editor-workspace", "composites", "工作台"],
        eui_component_exports: &[
            "ActivityBar",
            "EditorWorkspaceShell",
            "SideBarHost",
            "Workbench",
            "WorkbenchTitleBar",
            "WorkbenchBottomBar",
            "WorkbenchViewGrid",
            "ViewNavigation",
            "ViewSwitcher",
        ],
    },
    ComponentEntry {
        route: "editor-components/inspector-palette",
        category: CategoryId::EditorComponents,
        title_zh: "属性检视与素材板",
        title_en: "Inspector & Palette",
        status: PageStatus::Ready,
        tab_index: Some(26),
        summary: "属性检视器、三轴坐标输入、对齐条与 9 点锚点预设选择器",
        aliases: &["inspector", "palette", "anchor", "alignment", "检视器", "属性面板"],
        eui_component_exports: &[
            "Inspector",
            "AlignmentStripWidget",
            "AnchorPresetPicker",
            "VariableInspector",
            "PaletteCardGrid",
            "PaletteList",
        ],
    },
    ComponentEntry {
        route: "editor-components/viewport-tools",
        category: CategoryId::EditorComponents,
        title_zh: "视口与画布工具",
        title_en: "Viewport & Canvas",
        status: PageStatus::Ready,
        tab_index: Some(27),
        summary: "ImageViewport 图像视口、ViewportTools 图层、浮动工具栏与编辑工具条",
        aliases: &["viewport", "canvas", "toolbar", "视口", "画布"],
        eui_component_exports: &[
            "CanvasOverscroll",
            "EditToolbar",
            "FloatingToolPanel",
            "ImageViewport",
            "ViewportTools",
            "ViewportTransformInput",
        ],
    },
    ComponentEntry {
        route: "editor-components/console-project",
        category: CategoryId::EditorComponents,
        title_zh: "控制台与工程浏览",
        title_en: "Console & Project",
        status: PageStatus::Ready,
        tab_index: Some(28),
        summary: "命令输入、虚拟化日志视图、性能统计浮层与项目资源浏览器",
        aliases: &["console", "logview", "project", "statoverlay", "diagnostics", "控制台", "日志", "工程"],
        eui_component_exports: &[
            "CommandInput",
            "ConsoleDrawer",
            "LogView",
            "ProjectBrowser",
            "ProjectExplorer",
            "StatOverlay",
        ],
    },
    ComponentEntry {
        route: "editor-components/palette-timeline-code",
        category: CategoryId::EditorComponents,
        title_zh: "命令面板·时间轴·代码",
        title_en: "Palette, Timeline & Code",
        status: PageStatus::Ready,
        tab_index: Some(42),
        summary: "CommandPalette 模糊命令面板、Timeline 多轨道关键帧时间轴与 CodeView 语法高亮/Diff 视图",
        aliases: &[
            "commandpalette",
            "palette",
            "timeline",
            "scrubber",
            "codeview",
            "diffview",
            "命令面板",
            "时间轴",
            "代码视图",
        ],
        eui_component_exports: &["CommandPalette", "Timeline", "CodeView"],
    },
    // ── 9. 实验室 ────────────────────────────────────────────────────────────
    ComponentEntry {
        route: "labs/vectors-formulas",
        category: CategoryId::Labs,
        title_zh: "矢量与公式实验",
        title_en: "Vectors & Formulas",
        status: PageStatus::Ready,
        tab_index: Some(29),
        summary: "LaTeX 数学公式、BorderBeam 流光边框与虚拟化 TreeView / ListView 实验场",
        aliases: &["vectors", "formula", "formulas", "border-beam", "borderbeam", "实验室", "矢量", "公式", "流光"],
        eui_component_exports: &[],
    },
    ComponentEntry {
        route: "labs/math-formula",
        category: CategoryId::Labs,
        title_zh: "数学公式",
        title_en: "MathFormula",
        status: PageStatus::Ready,
        tab_index: Some(31),
        summary: "EUI 原生 LaTeX 数学公式排版、Display / Text 风格、对齐方程组与错误诊断",
        aliases: &["math", "mathformula", "latex", "公式", "数学公式"],
        eui_component_exports: &[],
    },
    ComponentEntry {
        route: "labs/border-beam",
        category: CategoryId::Labs,
        title_zh: "流光边框",
        title_en: "BorderBeam",
        status: PageStatus::Ready,
        tab_index: Some(32),
        summary: "多光束动态流光边框装饰包装器，支持渐变配色、速度、线宽与悬停激活",
        aliases: &["beam", "borderbeam", "border-beam", "流光", "流光边框"],
        eui_component_exports: &[],
    },
    ComponentEntry {
        route: "labs/svg-vector",
        category: CategoryId::Labs,
        title_zh: "SVG 矢量图",
        title_en: "SVG Vector",
        status: PageStatus::Ready,
        tab_index: Some(33),
        summary: "基于 cell_graphics 的 SVG 矢量几何解析、孔洞/渐变/圆弧画廊与无损缩放",
        aliases: &["svg", "vector", "矢量图", "svg矢量图"],
        eui_component_exports: &[],
    },
    ComponentEntry {
        route: "labs/frame-effects",
        category: CategoryId::Labs,
        title_zh: "Frame 特效实验室",
        title_en: "Frame Effects",
        status: PageStatus::Ready,
        tab_index: Some(34),
        summary: "7 种官方 Frame 视觉特效实时调参、拖拽背景穿透对比、7 卡总览与 XML 代码生成",
        aliases: &[
            "frame",
            "frame-effects",
            "effects",
            "glass",
            "blur",
            "shadow",
            "noise",
            "texture",
            "特效",
            "玻璃",
            "毛玻璃",
            "阴影",
            "噪点",
            "纹理",
        ],
        eui_component_exports: &[],
    },
    ComponentEntry {
        route: "labs/surface",
        category: CategoryId::Labs,
        title_zh: "Surface 表面实验室",
        title_en: "Surface",
        status: PageStatus::Ready,
        tab_index: Some(39),
        summary: "新一代单 Pass 解析 SDF Surface 控件：四角超椭圆、方向性渐变描边、1px 发丝线、内外发光、第 3 代 erf() 环境色阴影与统一 Motion 弹簧",
        aliases: &[
            "surface",
            "sdf",
            "squircle",
            "shadow",
            "erf",
            "glow",
            "concentric",
            "表面",
            "超椭圆",
            "阴影",
            "同心圆角",
        ],
        eui_component_exports: &[],
    },
];

pub fn category_spec(id: CategoryId) -> &'static CategorySpec {
    CATEGORIES
        .iter()
        .find(|c| c.id == id)
        .expect("all CategoryId variants must exist in CATEGORIES")
}

pub fn ready_entries() -> impl Iterator<Item = &'static ComponentEntry> {
    ENTRIES
        .iter()
        .filter(|entry| entry.status == PageStatus::Ready)
}

pub fn entry_by_route(route: &str) -> Option<&'static ComponentEntry> {
    ENTRIES.iter().find(|entry| entry.route == route)
}

pub fn entry_by_tab_index(index: usize) -> Option<&'static ComponentEntry> {
    ENTRIES.iter().find(|entry| entry.tab_index == Some(index))
}

pub fn entries_in_category(category: CategoryId) -> impl Iterator<Item = &'static ComponentEntry> {
    ENTRIES
        .iter()
        .filter(move |entry| entry.category == category)
}

/// 返回指定 Ready 页面的上一页 / 下一页（用于页面底部 Prev/Next 导航）。
pub fn prev_next_ready(route: &str) -> (Option<&'static ComponentEntry>, Option<&'static ComponentEntry>) {
    let mut prev = None;
    let mut iter = ready_entries();
    while let Some(entry) = iter.next() {
        if entry.route == route {
            return (prev, iter.next());
        }
        prev = Some(entry);
    }
    (None, None)
}

/// 兼容旧 `UI_SHOWCASE_PAGE` 环境变量（大小写不敏感、自动裁剪空白）映射到新路由。
/// 完整覆盖 `EUI_SHOWCASE_DESIGN.md` 第 5 节的 16 个历史值。
pub fn resolve_legacy_showcase_page(raw: &str) -> Option<&'static ComponentEntry> {
    let normalized = raw.trim().to_ascii_lowercase();
    if normalized.is_empty() {
        return None;
    }
    if let Some(exact) = entry_by_route(&normalized)
        && exact.status == PageStatus::Ready
    {
        return Some(exact);
    }
    let route = match normalized.as_str() {
        "overview" => "overview/components",
        "foundations" => "overview/design-language",
        "general" => "general/button",
        "navigation" => "navigation/tabs-segmented",
        "data-entry" => "data-entry/text-input",
        "data-display" => "data-display/plot",
        "descriptions" => "data-display/descriptions",
        "feedback" | "progress" | "tooltip" => "feedback/progress",
        "layout" => "layout/dock-panel",
        "composites" => "editor-components/workbench-shell",
        "diagnostics" => "editor-components/console-project",
        "icons" => "general/icon",
        "vectors" => "labs/vectors-formulas",
        "slot-layout" => "layout/flex-grid",
        "formulas" => "labs/vectors-formulas",
        "plots" => "data-display/plot",
        "border-beam" | "borderbeam" => "labs/vectors-formulas",
        _ => return None,
    };
    entry_by_route(route)
}

/// 搜索匹配（支持中文名、英文名、路由 ID 与别名），按相关度与就绪状态排序。
pub fn search_entries(query: &str) -> Vec<&'static ComponentEntry> {
    let q = query.trim().to_lowercase();
    if q.is_empty() {
        return Vec::new();
    }
    let mut scored: Vec<(u8, usize, &'static ComponentEntry)> = Vec::new();
    let q_is_ascii = q.is_ascii();
    let eq_ci = |s: &str| {
        if q_is_ascii && s.is_ascii() {
            s.eq_ignore_ascii_case(&q)
        } else {
            s.to_lowercase() == q
        }
    };
    let contains_ci = |s: &str| {
        if q_is_ascii && s.is_ascii() {
            let qb = q.as_bytes();
            s.as_bytes()
                .windows(qb.len())
                .any(|w| w.eq_ignore_ascii_case(qb))
        } else {
            s.to_lowercase().contains(&q)
        }
    };
    for (idx, entry) in ENTRIES.iter().enumerate() {
        let rank = if eq_ci(entry.title_zh)
            || eq_ci(entry.title_en)
            || eq_ci(entry.route)
            || entry.aliases.iter().any(|a| eq_ci(a))
        {
            0
        } else if contains_ci(entry.title_zh)
            || contains_ci(entry.title_en)
            || contains_ci(entry.route)
            || entry.aliases.iter().any(|a| contains_ci(a))
        {
            1
        } else if contains_ci(entry.summary) {
            2
        } else {
            continue;
        };
        let status_bucket = u8::from(entry.status != PageStatus::Ready);
        scored.push((status_bucket * 4 + rank, idx, entry));
    }
    scored.sort_by_key(|(score, idx, _)| (*score, *idx));
    scored.into_iter().map(|(_, _, entry)| entry).collect()
}

/// 返回第一个可跳转的已实现匹配页面（用于搜索框实时过滤或按 Enter 跳转）。
pub fn first_ready_search_match(query: &str) -> Option<&'static ComponentEntry> {
    search_entries(query)
        .into_iter()
        .find(|entry| entry.status == PageStatus::Ready)
}
