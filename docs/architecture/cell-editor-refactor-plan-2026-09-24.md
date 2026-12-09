# Cell Editor 功能模块、声明式界面与共享资源重构方案

> **第三版已获批准；M0–M6 已分阶段提交，M7 总体验进行中。** M5 的 Host 收薄
> 与 M6 的全部动态字段声明式化仍未达到本方案退出条件，不能把目录迁移视为最终完成。
> 修订日期 2026-09-25，源码基线
> `main@df456436`，审查开始时工作区干净。用户基本认同第二版的功能划分；本版纳入目录、
> 三层编辑界面、专属 Inspector、异步持久缩略图、CPU/GPU 资源复用和性能不得退步的要求，
> 替代同路径前两版施工顺序。沿用原路径供评审，历史版本保留于 Git。

2026-09-26 的第二轮源码走查与剩余实施顺序见
[模块化与声明式界面补全实施计划](https://github.com/wxohyer/cell/blob/92fdd4a8417a2a6cf4fa816f6df1a68f6a500772/docs/development/cell-editor-modularization-implementation-plan-2026-09-26.md)。
它细化未完成阶段、修正动态字段身份合同；下文初始源码描述需按该计划与当前源码区分历史和现状。

评审阅读顺序：第 3 节目录/模块责任 → 第 4 节三层界面 → 第 5 节 UMG/Unity Inspector 与
设计流程 → 第 6–7 节资源和缩略图 → 第 8–9 节性能门禁与施工。

## 1. 本轮确定的架构方向

`cell_editor` 收敛为启动与装配层，管理唯一 ProjectSession、平台 Host、Workbench、文档
页签、功能注册和跨模块路由。Blueprint、UI、Scene 前端分别负责自身完整编辑体验；资源
浏览与资源预览单独封装。通用界面机制放共用前端层/组件库，授权资源读取与 CPU 缓存放
中立资源层，GPU 对象复用继续归 `render`。每种状态有一个明确所有者。

| 用户要求 | 本版具体决策 | 验收时观察什么 |
| --- | --- | --- |
| 模块功能单一、共用能力独立 | 三个领域核心、三个前端、Browser、Preview 分工；模板挂载、通用控件、CPU 资源读取、GPU 池分别归一处 | 修改某编辑器字段主要落在对应模块；没有复制的会话、历史、缓存或 UI 构建器 |
| 三前端与三核心分别归档 | 前端统一放 `frontend/`，核心统一放 `editor/`；保持现有核心 Cargo 包名 | 目录一眼可辨；无循环/反向依赖；Native/Web 路径、资源和脚本均可用 |
| 三层编辑界面，尽量声明式 | `OverlayPanel` 叠层根 → EditorView 内容 → 顶层 `AnchorPanel` 工具层；复用并扩展 `ViewportTools` | XML/CSS 中能看清布局和工具位置；工具不误触画布，空白不挡输入 |
| 专属 Inspector、先设计 | UI 参考 UMG 布局小控件，Scene 参考 Unity Transform/Mesh/材质槽；用 Figma 等先做设计评审，各领域拥有模型和命令，共用字段组件/租约 | 字段符合领域、焦点稳定、多选/继承/覆盖语义清楚；设计稿与实际界面对照 |
| 缩略图后台生成并存盘 | Browser 提交兴趣；独立 ThumbnailService 查内存/磁盘，缺失、损坏或版本过期自动生成 | 重开命中不重读模型/纹理；依赖变化仅刷新受影响资源；失败不阻塞编辑 |
| 代码和资源都复用 | 复用现有 CPU/GPU 池，补材质不可变绑定共享、精确表示键与文档驻留租约 | 同一模型跨场景/预览复用；实例动画和相机不串；最后引用释放且在途完成才回收 |
| 响应只能改善、不能退步 | 每阶段保留同输入基线；以端到端长尾、构建/读取/上传计数和资源峰值共同卡门禁 | 平均值改善不能掩盖 P99 退步；缩略图开关对比不引入长帧 |

模块化继续遵守[输入、命令与作品权威契约](editor-interaction-command-contract.md)。
已批准的[内存优先作者会话](editor-memory-first-authoring-proposal-2026-09-23.md)是编辑响应的
底层依赖；其[施工记录](https://github.com/wxohyer/cell/blob/92fdd4a8417a2a6cf4fa816f6df1a68f6a500772/docs/development/editor-memory-first-implementation.md)仍有应用接入、
保存并发和 Worker 门禁，本版不把这些未完成能力当作现状。

## 2. 当前代码中保留、迁移和补齐的能力

| 源码事实 | 本版处理 |
| --- | --- |
| `blueprint_editor`、`ui_editor`、`scene_editor` 已拥有作者模型/Adapter；真正画布、Inspector、Palette、Gizmo、预览仍集中在 `app/cell_editor` | 核心保持无窗口；将完整前端功能连同 XML/CSS 和测试迁出，而非只移动辅助函数 |
| [ViewportTools](../../eui_components/src/viewport_tools.rs) 已使用 `OverlayPanel` 加 Editor content 和 `AnchorPanel`；[声明式工厂](https://github.com/wxohyer/cell/blob/92fdd4a8417a2a6cf4fa816f6df1a68f6a500772/eui_components/src/declarative.rs) 当前仅支持单一 Content/Tools，额外固定工具由 Rust 添加 | 扩展已有工厂支持显式工具层/多锚定工具；不建立另一套平行三层容器 |
| 基线中的 EditorToolbar 是 app 私有通用包装（现已下沉到 [EditToolbar](../../eui_components/src/edit_toolbar.rs)，旧转发文件已删除）；[EditorDocuments](../../app/cell_editor/src/editor_documents.rs) 逐个创建领域工具条 | 通用包装下沉 `eui_components::EditToolbar`，按钮与布局改由各前端声明式模板提供 |
| [BuildOutput](../../eui/src/declarative/builder.rs) 保留 ID/命令/绑定；根 DeclarativeUi 不自动接收动态子模板命令，主题 prepare/apply 当前为 crate 内部 API | 做一次共用模板实例挂载；EUI 仅补通用最小接入 API，保留焦点和 Widget 身份 |
| [缩略图控制器](../../app/cell_editor/src/project_controller/asset_thumbnails.rs) 当前只有 16 MiB/128 项内存缓存；[请求键](../../frontend/asset_preview/src/asset_thumbnail.rs) 含全局 ProjectRevision，默认输出 192×192 | 新增派生文件缓存；分开内容键与授权/请求键，取消无关项目修订造成的整批失效 |
| [ResourceCache](../../resources/src/resource_cache.rs) 已供 Scene、Model、Material、Effect、缩略图共享，具有内容证明、single-flight、预算与取消；[AssetResourceSnapshot](../../editor/scene/src/asset_resource_snapshot.rs) 已解析精确依赖 | 提升到中立 `editor_resources`；复用一套读取/解码，不在每个前端复制 cache |
| [DeviceResources](../../render/src/core/device_resources.rs)、[静态辅助池](../../render/src/three_d/auxiliary.rs) 已共享几何、纹理、采样器、部分 pipeline/layout/studio；[material_key](../../render/src/three_d/shared_resources.rs) 仍分配 serial | 保留现有 GPU 基础，逐步补不可变材质 uniform/bind group 共池；不笼统宣称 GPU 已全量共享 |
| Model/Material 文档 inactive 时释放预览资源，Scene 已有按文档缓存 | 统一“隐藏暂停、打开保留租约、关闭退租”的规则，并保留内存压力下明确降级 |
| Prefab 只读预览没有实际文档分支；已有 Prefab Project Adapter 属于作者能力 | Prefab 预览单独补齐；预览归 `asset_preview`，Definition 编辑归 Scene 前端 |

现有 CPU/GPU 合同见[共享 CPU 资源](../../editor/scene/docs/shared-cpu-resources.md)、
[设备资源域](../../render/docs/device-resources.md)及[静态 GPU 共享](../../render/docs/shared-static-resources.md)。
文档中早期阶段的覆盖说明需与当前源码核对，不能因为旧文档说“后续实现”就重复建设已有池。

## 3. 目标目录与依赖边界

以下是**目标目录**，M1 已开始迁移。`editor/` 与 `frontend/` 是 workspace 分组目录，
不是各自一个巨型 crate，也不恢复曾经名为 `editor` 的旧蓝图包。

```text
app/cell_editor/                 # 唯一产品启动、平台 Host、Workbench 装配和集成测试
editor/
  blueprint/                    # package: blueprint_editor，现 blueprint_editor/
  ui/                           # package: ui_editor，现 ui_editor/
  scene/                        # package: scene_editor，现 scene_editor/
  resources/                    # 拟新增 package: editor_resources，共用授权读取/CPU 资源
frontend/
  blueprint/                    # blueprint_editor_frontend
  ui/                           # ui_editor_frontend
  scene/                        # scene_editor_frontend
  resource_browser/             # resource_browser
  asset_preview/                # asset_preview，含 thumbnail/ 独立子模块
  shared/                       # editor_ui_shared，有限的前端合同/模板挂载
eui_components/                 # EditToolbar、ViewportTools、通用属性表现组件
eui/                           # 布局、Widget、声明式构建与输入路由
render/                        # DeviceResources、GPU 对象池、上传与帧保活
project/                       # ProjectSession、作品命令/历史/保存/恢复权威
storage/                       # 虚拟路径与字节存储
```

三个核心包名保持不变。目录迁移单独提交，更新 Cargo workspace/path 依赖、当前文档链接、
`include_str!`/fixture/Trunk 资源路径、CI 工作目录、审计与 benchmark 脚本、依赖政策和生成图。
历史 evidence 内的源码路径/hash 保留原始事实；检查当前脚本里的历史 `editor/` 是指旧蓝图包
还是新分组目录，不能盲目替换。`frontend/*` 仍是正式 library，不能加入 app 豁免名单绕过依赖检查。

```mermaid
flowchart TD
    App[cell_editor 装配]
    BP[frontend/blueprint]
    UI[frontend/ui]
    SC[frontend/scene]
    Browser[frontend/resource_browser]
    Preview[frontend/asset_preview]
    Shared[frontend/shared]
    Cores[editor/blueprint ui scene]
    Resources[editor/resources]
    Project[cell_project]
    Components[eui_components / eui]
    Render[render 设备资源与帧]
    App --> BP
    App --> UI
    App --> SC
    App --> Browser
    App --> Preview
    BP --> Cores
    UI --> Cores
    SC --> Cores
    BP --> Shared
    UI --> Shared
    SC --> Shared
    Shared --> Components
    Shared --> Project
    Browser --> Project
    Browser --> Components
    Preview --> Resources
    Preview --> Components
    Preview --> Render
    Cores --> Resources
    Resources --> Project
    SC --> Render
```

图中 Cores 为归组，实际只给需要资源读取的核心增加 `editor_resources` 依赖，首期主要是
Scene；Blueprint/UI 不为形式统一强加依赖。`editor_resources` 可以依赖规范资源格式与
Project 查询端口，不依赖 frontend/EUI/render；`render` 不查询 Project，也不拥有授权。
Browser 与 Preview 通过兴趣/结果端口由 Shell 连接，三个前端互不依赖。

资源层不是直接移动几个文件：当前 AssetResourceSnapshot 还依赖 SceneSnapshotLimits/
Stats、Loader/Pending 和 `effect_resources::validate`。M2 先分开通用读取限额/统计、
资源依赖队列与 Scene 实例/组件遍历，FX 资源一致性校验提升为单一无 UI 共用实现，供提交
Adapter 与只读加载器共同调用。`editor_resources` 不反向依赖其他领域核心，也不复制
FX 校验来掩盖依赖环；权限和作品提交规则仍归 ProjectSession/Adapter。

| 所有者 | 单一职责及迁移内容 |
| --- | --- |
| 三个 `editor/*` 核心 | 领域文档、语义操作、Project Adapter、可逆 Diff；不持窗口或 GPU。SceneLoadPlan 与实例展开仍在 Scene 核心，组合共用资源读取 |
| 三个 `frontend/*` | 各自画布、输入 Draft、Hierarchy/Palette、专属 Inspector、工具/运行控制、领域意图到命令映射和回执投影；各有 `ui/`、`src/`、`tests/` |
| `frontend/shared` | 模板实例挂载、ViewId/请求/字段租约、统一回执交接与共用 UI 适配；不存作者正文、历史或全局资源池 |
| `resource_browser` | 导航、选择、授权目录投影、资源动作与拖放意图、缩略图兴趣；复用 `eui_project` 和 ProjectBrowser Widget |
| `asset_preview` | Image/Model/Gaussian/Material/Effect/Prefab 的只读预览、播放、缩略图生成策略与派生缓存；不改作品、不拥有设备或 submit |
| `editor_resources` | 从 Scene 提升通用 AssetResourceSnapshot、依赖描述解析、ResourceCache/PreparedResources 与内容证明；只读、有预算、同 key 去重 |
| `render` | 一个设备域内的 GPU 表示共享、准入、上传、消费者责任账和在途帧保活；不增加第二套资源管理器 |
| `cell_editor` | 一次初始化/注入 Session、CPU cache、DeviceResources、Host 服务和模块注册；通用 Tab/ToolView/Inspector 槽位、跨模块路由、整体验收 |

Shell 不把自身 `ProjectController` 可变引用传给各模块。模块接收受限的 Session/读取/调度/
窗口服务端口，贡献静态注册描述、View 工厂、模板、命令和 Inspector provider；首期采用
编译期注册，暂不引入动态插件 ABI。

### 3.1 可控、可扩展、可复用必须能被检查

每个模块 README 声明“负责/不负责”、状态所有者、公开入口、允许依赖和单独验证方法。
公共协议放 `frontend/shared`，实现留所属模块；共享层只收具有明确多个消费者的机制，不接受
按 Blueprint/UI/Scene 分支的万能控制器。通用域外类型通过端口传递，禁止反向导入 app 或
传入可任意调用的全局 Controller/ServiceLocator。

| 合同/扩展示例 | 应有的修改范围 |
| --- | --- |
| 功能模块注册 | 声明支持资源、文档/工具视图工厂、命令贡献与 Inspector provider；Shell 只装配描述，不写另一份领域类型 switch |
| 文档生命周期 | `open/activate/deactivate/close` 绑定同一 ViewId，反复激活不重建作者/资源；关闭撤销视图订阅，已发作品命令仍由共用回执桥消费 |
| 新增 UI 属性或布局小控件 | 对应前端 schema/模板和必要的领域 Action；仅真正通用的外观/交互进入组件库，不修改其他编辑器 |
| 新增一种预览 | 新增 asset_preview 内生成器/视图并注册；Browser 继续用同一兴趣/缩略图回执，无须学习新格式 |
| 更换缓存后端 | 实现 DerivedCacheStore/Host 字节适配，缩略图内容键、权限、失效和业务规则保持同一实现 |

模块间使用有身份、有界的命令/回执/兴趣协议，避免无类型事件总线的隐式依赖。依赖检查器
和模块测试落实边界，应用集成测试验证装配；不能让所有回归都必须启动完整 cell_editor。
“可扩展”的交付包含上述扩展路径示例；“可复用”同时用代码依赖和资源命中计数证明。

## 4. 三个编辑器统一的三层声明式结构

将用户的 overlayer 落为已有的 **OverlayPanel**。这是三层责任关系：外层叠放根、中间编辑
内容、上层工具 UI；OverlayPanel 不额外生成一张纹理或一个窗口。

```text
ViewportTools（复用的三层装配组件）
└─ OverlayPanel：整张文档局部视口、背景/裁剪、稳定根 ID
   ├─ EditorView：BlueprintCanvas / UiAuthorCanvas / SceneViewport
   └─ AnchorPanel：铺满文档视口的交互 UI 层，ChildrenOnly
      ├─ FloatingToolPanel → EditToolbar
      ├─ 固定锚点的浮动按钮、缩放/导航/播放控件
      └─ 进度、提示等局部状态 UI
```

`ViewportTools` 的新声明式入口接受具名工具层，和旧 `<Tools>` 入口互斥，实际树只保留一
个 AnchorPanel。工具分组、顺序、锚点、尺寸、边距、可见性与状态绑定写进各模块 XML/CSS。
下面是**拟议接口示意**；`ToolLayer`、声明式 FloatingToolPanel/EditToolbar 及绑定能力必须
在共用基础阶段补齐 descriptor、样式适配和回归，不能视作今天即可直接编译的模板。

```xml
<ViewportTools id="editor-view">
  <Content><BlueprintCanvas id="canvas"/></Content>
  <ToolLayer>
    <AnchorPanel id="interaction-layer">
      <FloatingToolPanel id="main-tools">
        <EditToolbar><WrapBox><!-- 本编辑器声明的真实 Button/Select --></WrapBox></EditToolbar>
      </FloatingToolPanel>
      <Button id="fit-view" text="适应视图" slot-x="point(1, -12px)" slot-pivot-x="1"/>
    </AnchorPanel>
  </ToolLayer>
</ViewportTools>
```

必须保留以下交互约束：

- 工具层空白穿透到 EditorView，仅真实工具区域阻断指针、滚轮、pinch 和资源投放；禁用
  按钮仍阻断其区域。捕获后的拖动归原工具，失焦/取消/视口身份改变按原租约结束。
- 工具位置使用文档局部屏幕坐标，不随世界相机或画布缩放移动。选择框、节点连线、场景
  Gizmo 等内容相关图形仍归中层画布；工具移动只改视图偏好，不推进作品 dirty/Undo。
- 分屏内各层受各自 viewport 裁剪。Popup/Modal 继续由全局 OverlayManager 管理，工具
  本体留在文档局部层，不能漂到另一文档。资源投放复用 `tool_region_bounds` 的实际边界。
- 三编辑器 Shell、工具、Inspector、Hierarchy 挂在主 UiScene，不为每层建立独立循环或
  GPU surface。**UI 作品预览已有的隔离 UiScene 保留**，它负责被编辑作品的真实排版与
  运行输入，继续共享字体/图像资源；不能把它和编辑器外壳的重复 Scene 混为一谈。

### 声明式最大化与一次构建

每个前端拥有 `ui/document.eui.xml`、`ui/toolbar.eui.xml`、`ui/inspector.eui.xml`、
Hierarchy/Palette 模板及自己的 CSS。Shell 仅声明通用槽位。结构、普通字段、分组、按钮和
状态尽量声明式；画布、Gizmo 绘制等特殊能力用注册的叶 Widget。动态字段用稳定 field key
选择可复用字段模板，不能借“动态”回到逐帧手写整棵 Widget 树。

共用 `DocumentTemplateInstance` 复用已有 UiDocument/StyleSheet/BuildOutput：解析模板
按版本缓存，文档首次挂载时构建一次，每个 View 保留命令/绑定/主题/源 ID 映射。更新只安装
字段值或有变化的子树；滚动、拖拽、busy、缩略图回执不能重新解析 XML/CSS。局部 XML id
可在不同 Tab 重复，但 WidgetId 和 Project/Asset/View/template-generation 作用域唯一。
EUI 补最小的外部 BuildOutput 主题/绑定挂载接口，禁止复制声明式构建器。

## 5. Inspector：共享机制，按领域分别设计

每个前端提供自己的 `InspectorProvider`、字段 schema、模板、命令映射和测试。Shell 只
挂载活动 provider，不继续膨胀一个认识所有领域的 InspectorOwner 大分支。

| Inspector | 后续针对性设计范围 |
| --- | --- |
| Blueprint | 节点元信息、节点族专属属性、变量类型、Pin 默认值、连线后默认值的可编辑性、运行诊断；保持 bool 复选框和数值 step/format 规则 |
| UI | 当前父容器对应的 Slot/Anchor、尺寸/边距/约束、控件属性/样式/事件绑定；区分作者值、继承值与计算值；根控件无父 Slot，多选仅展示共同可编辑字段 |
| Scene/Prefab | Transform 单位与坐标空间、组件分组、模型/材质槽、资源精确版本、Prefab 来源/实例覆盖、动画/特效与灯光；世界变换展示和转局部提交须有明确语义 |

共用属性行/折叠组/验证提示/资源选择表现放 `eui_components`，只接受展示模型；字段编辑
租约与 Begin/Update/Commit/Cancel 适配放 `frontend/shared`。字段身份至少绑定项目、
文档、对象/组件、field key、作者基线和选择 generation，不能只用属性名称。
每个字段显式描述值类型、单位、精度、范围、只读、mixed value、继承/覆盖/重置状态，
不再把所有值降成 `(String, String)` 再猜输入类型。

迁移第一步保持现有 Inspector 功能和外观；**之后每个 Inspector 单独出交互/声明式设计稿
并评审，再实现增强**。多选只允许已有语义支持的原子批量操作；更换选择取消旧 Draft，
确认与 Undo 仍进唯一 ProjectSession。字段更新保留真实 InputNumber/TextInput 的焦点、
光标、IME 和编辑缓冲，不能通过重建整个 Inspector 回显。

### 5.1 UI Inspector：参考 UMG 的 Slot 与布局小编辑控件

UMG 的 Slot 类型由父容器决定，并在 Details 中显示所属 Slot 类别；Anchor 提供预设与
Min/Max/offset 等参数，HorizontalBoxSlot 分开对齐、Padding 和沿布局方向的 Size。
参考官方 [UMG Slots](https://dev.epicgames.com/documentation/en-us/unreal-engine/umg-slots-in-unreal-engine)、
[Anchors](https://dev.epicgames.com/documentation/en-us/unreal-engine/umg-anchors-in-unreal-engine-ui)、
[HorizontalBoxSlot](https://dev.epicgames.com/documentation/en-us/unreal-engine/API/Runtime/UMG/UHorizontalBoxSlot)。
下面是 **Cell 拟采用的设计**，字段仍映射现有 EUI Slot/`StoredAnchorAxis`，不复制 UE 类型或
序列化格式；Cell 的 Canvas/AnchorPanel 命名也不能直接等同 UMG CanvasPanel。

| 小编辑控件 | 设计要求与 Cell 语义 |
| --- | --- |
| `Slot (父容器类型)` 分组 | 放在布局属性首部，显示真实父容器及布局槽类型；Slot 修改指向父子关系，控件自身属性另列。切父容器立即切换可编辑字段；根节点不显示虚构 Slot |
| 横向/纵向对齐按钮组 | 左/中/右/拉伸与上/中/下/拉伸图标按钮，具备 tooltip、键盘导航、选中/混合/不可用态；只有对应容器支持的模式可用，明确区别布局对齐与 Pivot |
| Anchor 预设面板 | 用小图展示定位点、水平/垂直/双向拉伸；旁列锚点/Pivot、位置尺寸或四边偏移。切预设提供明确“保持当前矩形”/“重置偏移”行为，依赖有效几何租约；不可只藏在修饰键里 |
| 四边距编辑器 | 四侧数值和示意图，支持逐侧/关联输入；标题清楚区分父 Slot margin 与容器 padding，不能同名写错所有者；一次确认原子提交关联变化 |
| 尺寸/填充编辑器 | 数值与 `px/%/Auto` 联合显示，线性容器的 grow/fill 权重单独呈现；不把 Auto、Stretch、Grow 当同义词。转换时核验父容器几何基准，非法组合显示原因 |
| 父容器专用槽字段 | Grid 行列/跨度、Dock 区域、Wrap/线性布局等按当前 schema/registry 能力展示；不支持的字段不产生假写入；Anchor 预设不出现在无 Anchor 语义的父容器下 |

布局小控件的纯展示与编辑手势可封装在 `eui_components`，前端提供 `SlotFieldSpec` 和
领域值转换/校验；`frontend/shared` 管字段租约。设计稿覆盖窄 Inspector、多选 mixed、
父容器改变、非法单位组合、保留矩形与取消；实现时只更新相应布局分支，预览与确认结果
必须相同。不以 UMG 截图中有该字段为由扩展 Cell 作者 schema。

### 5.2 Scene Inspector：参考 Unity 的 Transform、Mesh 与材质槽

Unity Transform 将位置/旋转/缩放按 XYZ 编辑，默认相对父对象，并支持保持缩放比例；
Mesh Filter 显示网格引用，Mesh Renderer 用材质列表表达渲染绑定。参考官方
[Transform](https://docs.unity3d.com/6000.0/Documentation/Manual/class-Transform.html)、
[Mesh Filter](https://docs.unity3d.com/6000.0/Documentation/Manual/class-MeshFilter.html)、
[Mesh Renderer](https://docs.unity3d.com/6000.0/Documentation/Manual/class-MeshRenderer.html)。
采用其专用控件和组件分组思路，保持 Cell 的深色 Workbench 风格与稳定对象/槽位身份。

| 专用区域 | Cell 的目标设计与边界 |
| --- | --- |
| Transform 编辑器 | 三行 Position/Rotation/Scale，各行 XYZ，轴颜色并辅文字标识；支持输入、拖动数值、步进、行级重置和缩放比例锁。默认明确标注 Local；若扩展 World 编辑，先定义父变换换算及非均匀缩放/不可逆情况，不能悄悄切坐标空间 |
| Transform 一致性 | 旋转显示用度，作者 quaternion 保留原精度；仅改位置/缩放不往返重算未编辑旋转。Inspector 与 Gizmo 共用同一完整 TRS Draft/确认路径，多轴一次 Undo；负缩放/零值按已有领域规则，不因联动控件放宽 |
| Mesh/Model 区 | 资源引用、定位/预览/选择入口；显示可用的子网格/primitive、顶点三角形数量、bounds 等只读摘要。此处“网格”是 Mesh，地面网格仍是视口偏好。以显示分组映射现有 Cell 组件，不为模仿 Unity 强行拆成新的持久 MeshFilter |
| Renderer/材质槽区 | 按 Model 稳定槽 key 展示槽名、当前材质/缩略图、继承来源、版本 pin 与覆盖状态；可拖入/选择 Material。`继承`、`明确无材质`、`覆盖材质` 是三个不同动作；槽序号只做显示，不能把数组下标变成持久身份 |
| 组件与 Prefab 来源 | 组件分组可折叠，开关/重置只在领域支持时提供；来源材质与实例覆盖分开。更换模型时检测槽映射变化，不静默错绑；Prefab Definition 和实例修改目标明确 |

材质引用默认共享，不因每个对象显示 Inspector 就复制 Material 或建独立 GPU 副本。编辑
共享 Material 资产应显式进入该资产的作者操作并影响所有合法消费者；修改一个实例的覆盖
只改当前完整槽目标。沿用[Cell 稳定材质绑定](../../three_d/docs/material-bindings.md)，
不照搬“任意扩展材质数组并重复绘制最后子网格”的其他引擎行为。多选时绝对赋值、相对
增量和重置的差异须在设计稿中说明，未支持的批量操作不可假装成功。

`Vector3Field`、比例锁外观、资源引用行等纯控件可共用；Transform 的坐标换算、Quaternion、
Mesh 约束和材质槽业务留在 `scene_editor_frontend`/领域核心。组件区不能直接获取可写
GPU 对象来模拟作者修改。

### 5.3 先设计、评审，再声明式实现

实施使用 Figma 或适合的设计软件，遵循“现有界面基线 → 结构/交互设计 → 用户评审 →
XML/CSS/组件实现 → Native/Web 截图与交互对照”的流程。UMG/Unity 是功能交互参考，
不是替换 Cell 品牌、色彩、字体和 Workbench 布局的整套皮肤。
这里的“现有界面基线”专指当前程序实际运行的 Blueprint、UI、Scene 界面；
以 [M0 运行截图](https://github.com/wxohyer/cell/blob/92fdd4a8417a2a6cf4fa816f6df1a68f6a500772/docs/development/cell-editor-modularization-m0-baseline-2026-09-25.md#运行界面与交互基线)
和原生窗口交互为准。历史设计图与当前实现有差异，不能作为迁移后的外观验收标准。

先设计共用三层模板、EditToolbar/浮动工具、属性行和布局/向量小编辑器，再分别设计三域
Inspector 与预览/Browser 状态。每份交付包含默认/hover/disabled/mixed/错误/加载状态、
键盘与拖拽交互、窄栏/分屏布局、字段精度单位、命令/绑定/组件对应表和性能注意项。
使用 Figma 时记录文件与节点链接、导出审阅图及简短设计说明到
`design/products/cell-editor-family/`，实现不得依赖设计软件运行时或外部文件联网。
仅做目录搬迁可先进行；新布局、新控件和 Inspector 增强须有已评审设计再写界面代码。

## 6. 资源复用：授权句柄、CPU 数据、GPU 表示分别管理

资源服务由 Shell 注入同一实例，不由模块各自 `new ResourceCache/DeviceResources`。
资源版本/依赖变化只影响引用它的消费者，切 Tab、变换对象、缩放画布不修改静态资源身份。

### 6.1 共享与隔离

| 可共享的不可变对象 | 必须独立或按完整输入索引的可变状态 |
| --- | --- |
| 原始内容块、规范网格、贴图 mips、动画曲线/骨架定义 | 每实例 Transform、播放时间、骨骼姿态、临时编辑覆盖 |
| Mesh 顶点/索引、兼容 GPU texture allocation、sampler | 相机、视口、Gizmo、hover/selection、对象级 uniform |
| 材质参数/已解析纹理与采样器的不可变绑定包 | UV 动画、动态材质参数、各实例覆写；变化时建立新包或保留私有动态区 |
| shader、layout、兼容 pipeline、IBL 派生结果 | 同时活动视图的 HDR/depth/picking/history target，不得共用可写内容 |
| Gaussian 不变数据、FX 静态纹理/几何 | Gaussian 相机排序和变换结果、每实例粒子时间/seed/模拟 buffer |

相同纹理切 Repeat/Clamp 只改变 sampler/binding，不能重复上传像素。sRGB/linear 在设备
允许的兼容 dual-view allocation 上复用像素，解释差异放 TextureView/binding；不同格式、
尺寸或用途不兼容时建立不同 GPU 表示。不同 DeviceResources 域绝不共享 wgpu 对象。

### 6.2 缓存键与失效边界

| 层 | 键至少包含 |
| --- | --- |
| 授权快照/句柄 | Project/Session、根资产与精确版本、解析后的依赖版本指纹、需求集合/格式版本；授权租约单独核验 |
| Raw/CPU decoded | 已验证内容 digest/长度，或 primitive/mip/布局指纹及 decoder 表示版本；skinning 等 typed 校验继续包含骨架 joint count 等上下文 |
| GPU geometry | 设备域 + 规范几何内容 + vertex/index/skin ABI、usage/表示版本 |
| GPU texture / view | 设备域 + mip 内容/布局 + format/dimension/extent/layers/mip/sample/usage/view-format；**不把 sampler 纳入 texture allocation 键** |
| GPU sampler | 设备域 + wrap U/V/W、min/mag/mipmap、LOD、anisotropy、compare/border 与表示版本 |
| GPU material | 设备域 + 实际参数/变体 + 每槽已解析 texture 物理表示/view/sampler + bind-layout ABI + 实际需求/降级方案 |
| Pipeline / IBL | shader/布局/顶点 ABI、颜色与深度格式、MSAA、blend/depth/cull、能力档位；IBL 加环境内容、分辨率和生成算法版本 |

**内容键与授权/请求键分离**：全局 Head 修订只参与当前请求/权限重验，不能让一次无关属性
修改冲掉全部静态数据。缓存命中不授予权限；授权拒绝、Session 切换、旧 generation 的结果
不安装到当前视图。保留已验证的内容证明以避免重复扫描大 Blob，不能用 Arc 相同替代授权
或完整 typed 上下文验证。所有 GPU PhysicalKey 需在跨类型池的设备账本中唯一且有版本。
ReadLease/独立权限 epoch 是目标协议，不是当前已公开的捷径；新增窄查询证明等价前继续
使用现有授权与完成时的版本复核，不能只删掉 ProjectRevision 检查。
当前辅助 shadow 与某些 sampler 的 key 空间有潜在重合（[auxiliary.rs](../../render/src/three_d/auxiliary.rs)
的 `key(11,0)` 与 [scene.rs](../../render/src/three_d/scene.rs) 的 `sampler_signature`），
M2 必须先补跨池身份回归并核对；本轮未执行 GPU 复现。

### 6.3 驻留、预算和退租

- 每个打开文档持 `ResourceLeaseSet`，多个 View 可共享同一文档消费者责任账；每个 Scene
  仍按完整去重工作集计责任，设备物理表示只计一次，不能用多 View 绕单消费者上限。
- 隐藏保留静态租约，暂停不必要播放/帧准备；关闭只退该消费者。最后使用者离开后可将
  无引用对象交 LRU 回收，已提交 GPU 命令仍由 FramePins 保活到 completion。
- 共享材质包强持有其纹理/view/sampler 及物理保活，消费者责任账与 FramePins 覆盖实际
  使用的完整依赖。不能只缓存 bind group 而先退掉后端仍引用的纹理计账；池内也不能保留
  已关闭文档的 ConsumerLease，物理所有权与文档责任分别释放。
- 活跃编辑资源优先于后台缩略图。CPU raw/decoded/scratch、GPU 物理池/消费者账、视图
  targets、在途上传与磁盘缩略图分别设字节和条目限额；锁内只处理索引/预留，解码与 IO
  锁外执行。已有 single-flight 的一个订阅取消不能破坏其他消费者。
- 先复用现有预算，测量后调整；不能为得到“缓存命中”而提高限额掩盖资源增长，也不能
  把预算账本称为驱动实际 VRAM。压力下先停后台、回收无人引用对象；仍不足则显式拒绝/
  降低非关键预览质量，不能暗中清活跃资源再反复加载。
- Device lost 创建新域；CPU 合法数据可重上传。普通 resize/surface 重配只重建相关
  target，不清空整设备静态池。共享材质包一旦发布不可原位改写其他实例正在用的 buffer。

GPU handle 只在活跃设备域内共享，不能直接保存到磁盘跨进程复用。磁盘持久化的是派生
缩略图等可验证字节；新进程/新设备的必要 GPU 对象仍要建立。

## 7. Project Browser 缩略图：异步、持久、按版本后台再生

### 7.1 模块所有者与存储

`resource_browser` 只提交可见/邻近可见兴趣和显示占位/图片。
`asset_preview::thumbnail` 独立负责生成器注册、内容键、内存 LRU、持久索引、作业去重、
优先级和失败状态；它调用同一 `editor_resources` 与渲染资源池。平台 Host 注入窄
`DerivedCacheStore`，用现成 `cell_storage::AsyncStorage` 存字节，Storage 不理解缩略图语义。

- **Native**：`cache://thumbnails/<schema>/<user-project-namespace>/<digest>.cthumb`，
  Host 映射系统缓存目录，例如 macOS `~/Library/Caches/Cell`，位于 `.cell` 工程外。
- **Web**：独立的浏览器 IndexedDB 派生缓存数据库；这是浏览器管理的持久磁盘缓存，受
  origin/配额/清理策略约束，不承诺任意本地目录。首期无需新建 OPFS 镜像；现有
  WebHybridStorage 的 `Content/**` 镜像不等于缩略图后端。
- 缓存不进入 Catalog/Head、Undo、自动恢复日志、项目版本或 `.cellpack`；只读工程仍可
  写自己的本地缓存。Browser 用户偏好 JSON 保持独立，不能借该接口存批量图像。

建议初始派生缓存上限：Native 512 MiB/20,000 项，Web 128 MiB/5,000 项，以先达到者为准，
可配置并在 M0 样本上校准；内存 RGBA 与生成 scratch 另计，先沿用既有 16 MiB/128 项策略
作对照。容量不足不提高预算自救，删除缓存后项目仍能正常打开并渐进重建。

### 7.2 两类键，四种版本变化

```text
ThumbnailContentKey = hash(
  cache-format version, user/project namespace,
  root AssetId + exact AssetRevision,
  sorted resolved dependency fingerprint,
  generator id + generator version,
  preview profile hash + output representation
)
ThumbnailRequestToken = Project/Session + authorization/read lease
                       + interest generation + requested content key
```

依赖指纹覆盖实际影响图片的递归闭包。浮动引用在一次冻结目录中解析成精确版本；固定版本
不换成 latest。Profile 包含尺寸档位/输出像素、相机取景、背景/地面、灯光/环境、曝光/
色彩空间/色调映射、渲染能力档位。动画与 FX 用明确固定时间点、seed；不能抓取活动预览的
随机一帧。默认保留 192×192 作为对照，未来尺寸档位改变纳入 key。

| 变化 | 应有行为 |
| --- | --- |
| 根资源保存出新版本 | 新 key 缺失后后台生成，旧版本缓存仍可服务合法的精确引用 |
| 根版本未变、浮动材质/贴图等依赖升级 | 仅相关依赖闭包指纹改变，重新生成受影响缩略图 |
| 生成器/解码或渲染配方改变 | 相应 generator/profile version 改变，按可见范围渐进更新；普通软件升级不整库重算 |
| 文件被删、浏览器回收、索引损坏或 payload 校验失败 | 作为 miss/损坏缓存处理，占位并后台生成，不报工程损坏 |

改资源显示名、移动文件夹、切 Tab、移动 Scene 实例或修改不影响该资产的蓝图属性不能
改变此内容键。当前全局 ProjectRevision 清缓存的路径须删除；其授权保护由请求租约重验
接替，不能直接删检查。
持久 key 不包含进程内 DeviceGeneration、Arc 地址或随机 ViewId；有输出差异时只加入稳定
能力档位/渲染配方版本。Browser 的持久缩略图默认对应已发布资源；未保存文档显示 dirty
标记，若提供当前草稿预览，另用 `(SessionId, AssetId, EditSeq, profile)` 内存键，不能把
草稿像素写到旧 AssetRevision 的持久缓存。保存后再以新正式版本生成/提升合法缓存。

### 7.3 有界异步流水线

```text
兴趣请求 → 授权的轻量根/依赖版本清单 → 内存命中 / 异步磁盘命中
                                        ↓ 缺失/过期/损坏
            同 key 合并排队 → 共享读取/解码 → Host 低优先级 GPU 编码/异步读回
                                        → 当前有效订阅者回显
                                        → 后台压缩并原子写持久缓存
```

磁盘查缓存之前只能核验有预算的 descriptor/依赖版本清单，复用 Project/资源读取器；不能
先下载几何和贴图再宣布“缓存命中”。共用读取层需提供 descriptor-only 签名入口与按 Diff
更新的依赖索引，未知依赖安全回退，不能每个 tile 遍历全项目或重新 hash 大文件。

优先级固定为输入/作者回显 → 活动视口/预览 → 可见磁盘命中 → 可见缺失生成 → 预取 → 清理。
打开目录不渲染全库；生成保留现有 300 ms 空闲且无手势的门槛，缓存读取可提前异步进行。
Native worker 或 Web Worker 做 CPU 解码/压缩，不能把 `spawn_local` 当 CPU 隔离；Web
消息传递的缓冲复制/转移同样纳入预算，不另开可写 ProjectSession。GPU 仍借唯一 Host 帧和
DeviceResources，不私自 submit/同步 wait。字节预算外增加可测的单批 CPU 时间与检查点，
后台作业不能长期持作者锁。

同 key 只生成一次，多订阅者共享作业。快速滚动只取消自己的兴趣；无订阅的排队任务可
取消，已提交 GPU 作业必须排空回执后退租。完成时重验 Session、权限、依赖 key 和当前
interest generation；晚到旧图不能覆盖新图。合法旧版本可存入自己的不可变 key，但不能
推进新版“当前”索引。只有版本仍匹配且授权有效的旧图可继续显示；已过期图片用占位或
明确的“待更新”状态，不冒充当前结果。

### 7.4 缓存文件、并发与失败

单个有预算 envelope 保存 schema、完整 key/依赖摘要、尺寸/编码、payload 长度与校验和、
压缩图像；v1 建议使用现有 PNG 编解码保留 alpha/明确 sRGB，避免再加一套格式依赖。
Native 临时文件原子替换，Web 单事务写入，避免 metadata 与 PNG 半笔成功。
索引是可重建的加速数据，检查文件仍存在；多个进程/Tab 同 key 写入需每键 claim 或幂等
原子 put，崩溃留下的临时文件/过期 claim 按规则清理，不能用它锁住作者编辑。

读取限制编码/解码字节和像素尺寸，损坏条目隔离后重建。磁盘 LRU 按字节/条目淘汰，优先
旧生成器和无引用项，访问时间批量落盘而非每帧写。配额/磁盘失败保留已生成内存图、退避
并提供非阻断诊断；Busy/IO 有限重试，确定不支持按内容 key+generator 做短期负缓存，
版本变化或手动刷新解除。权限拒绝不能走磁盘捷径。退出/账号切换停止旧结果展示，持久
目录按用户/项目隔离；这些缓存不构成加密存储或跨用户授权凭据。

## 8. 性能必须改善：把要求变成发布门禁

每阶段保留迁移前后相同工程、同机/同浏览器/同质量、同工具链与优化级别对照；dev 与 release
数据不混用。纯路径搬迁只要求行为和性能等价，最终功能重构必须显示可归因的改善。不能
为通过基准静默降画质、减少字段、缩小资源预算或跳过校验。

样本含真实内燃机工程副本、两个 Scene 加多个预览共享模型/材质/贴图、动画/Gaussian/FX，
以及小/中/边界规模三编辑器。Blueprint 用 200/1,000/4,096 节点覆盖当前合法范围；10,000
仅在对应领域预算允许时使用，不能为跑指标悄悄放大现有资源上限。

| 门禁 | 度量与判断 |
| --- | --- |
| 端到端编辑 | 分别测输入→Draft 可见、确认→Session 接受、回执→局部可见帧；P50/P95/P99/最长帧都不退步。沿用暖态 Session P99 <1 ms、可见反馈 P95≤1帧/P99≤2帧目标；旧基线已更快时按旧基线卡门禁 |
| 后台任务干扰 | 缩略图开启/关闭、冷生成/热缓存交错对照；无 Project/缓存同步工作导致的 Web >50 ms 长任务，持续拖动/输入/IME不增加卡顿；CPU/GPU后台工作受帧预算 |
| 声明式重建 | 同一修订只构建一次文档前端；普通字段只更新对应绑定/子树，拖动每帧不 parse XML/CSS、不做全作品 clone/校验，确认仍一次正式命令 |
| 热切换与静态共享 | 在兼容表示已驻留且未发生预算驱逐时，100 次切 Tab、移动对象和无关属性修改不新增 payload 读取/解码/静态 geometry、texture 上传；新增显示需求允许只补实际缺失表示 |
| 精确更新 | 改 sampler 不上传像素；改 Transform 不重建 mesh/material；改一张贴图只重建它及受影响绑定/缩略图；固定旧版本仍可正确显示 |
| 跨启动缩略图 | 重开热目录只读取合法缓存及轻量元数据，模型解码与 GPU 缩略图重渲染次数为零；删缓存、依赖/生成器升级能自动再生 |
| 共享隔离/回收 | 同模型不同动画时间、不同 Gaussian 相机、不同 FX seed 不串实例；关闭一文档不破坏其他消费者，最后租约与 fence 完成后计账回落；低预算和 device loss有回归 |

用现有 `cell_perf`/渲染与读取统计记录 cache hit、disk hit、生成/失效原因、队列等待、
payload IO/hash/decode、GPU创建/上传、重复构建和CPU/设备/在途峰值。Native/Web 各做
至少5轮交错对照，单属性沿用足够样本的长尾统计；冷启动重复独立进程，热缓存重复真实项目。
跨 Worker 时间戳只在统一时钟/明确标定下比较；GPU submit 或执行完成不等于实际呈现延迟。
出现可重复 P95/P99 或长帧恶化则阶段失败；差异落在噪声内且证据不足时补样本，不凭平均值
宣布通过。“零重复工作”的计数门禁同时成立，避免用更大缓存或硬件噪声掩盖结构问题。

磁盘命中仍需解压小图并上传 UI 图集，不能把这部分必要成本报成零；零模型解码/重渲染
只针对不必重新加载的大资源和缩略图生成场景。

## 9. 实施顺序、迁移映射与阶段交付

下面是已批准的施工路径，不是已实现清单。每一步都有可回退提交；同一功能迁移
后删除 app 旧入口，避免保留两套作者命令。目录、功能、缓存协议/行为变化分别提交以便定位。

| 阶段 | 内容 | 退出条件 |
| --- | --- | --- |
| M0 基线/合同 | 固定文件归属、模块接口、依赖边、真实项目/样本和性能计数；校准旧测试工具区数量等夹具，再执行实际断言；建立 Figma 等设计基线和交付清单 | Native/Web 功能与性能基线可复跑；明确已有失败，未测试不得标绿；共用模板/Inspector 设计有评审入口 |
| M1 目录与共用 UI | 核心移 `editor/`、前端建 `frontend/`，包名保持；按已评审设计将 EditToolbar 下沉，ViewportTools 三层多工具声明式化；模板挂载/注册/Inspector provider 合同 | 路径与依赖检查、主UiScene动态模板、主题/焦点、工具遮挡/空白穿透、分屏通过；设计与截图对照，迁移本身无性能下降 |
| M2 资源共用底座 | 提升通用 CPU 读取/缓存到 `editor/resources`；保留 SceneLoadPlan；复核设备跨池键、材质不可变绑定共池、租约和指标 | 同资源跨 Scene/Preview 的读取/解码/上传去重可证实；权限、取消、预算、设备丢失与实例隔离正确 |
| M3 三前端逐个迁移 | 3a Blueprint：`blueprint_*`+author控制器；3b UI：`ui_author_*`/palette+author控制器；3c Scene：scene视图/Gizmo/tools/display/execution和Scene控制分支。各带自身 XML/CSS/当前 Inspector 与测试 | 每个子阶段单独验收三层结构、Draft/Undo/保存重开、输入与性能；核心作者规则不被复制，Shell 删除对应实现 |
| M4 资源预览与 ThumbnailService | 迁 `image_*`、model/material/effect文档与预览、缩略图读取/GPU Host适配；加持久缓存/依赖键/后台调度；Prefab只读预览作为明确新增切片 | 磁盘热命中不加载大payload；缺失/升级/损坏/配额/快速滚动自动处理；相同CPU/GPU池用于Scene和预览 |
| M5 Browser 与装配层收薄 | 迁 Browser 导航/选择/菜单意图/状态，复用 eui_project；接 ThumbnailInterest；用注册工厂替代 Surface 大枚举与三域 Controller 状态 | cell_editor 仅启动/Workbench/Session/Host/路由；资源投放、导入导出、Tab/分屏和项目切换行为一致 |
| M6 专属 Inspector 设计与增强 | Figma 等工具先出设计并评审；UI 重点落 UMG Slot/对齐/Anchor 小控件，Scene 落 Unity 风格 Transform/Mesh/材质槽，Blueprint 按节点族设计；复用共享行与租约后实现 | 各领域设计稿、声明式模板、截图和交互测试相互对应；输入不跳焦点/回旧值，槽身份、多选事务与保存结果正确 |
| M7 总体验与默认切换 | Native/Web真实窗口、共享资源和磁盘缓存压力、异常退出、保存期间继续编辑、外改/多Tab、性能与视觉总验收；清理替代路径 | 功能和长尾门禁同时通过；不达标不默认启用新行为，旧耐久路径只按已有批准门禁退出 |

M2 的资源拆分使用逐步转接，允许短期类型 re-export 兼容，但只能指向同一实现/同一实例，
不能复制读写规则。三编辑器 shell 和 author 代码迁出时同时移走相应测试；app 保留跨模块
集成、平台和视觉测试。正式包新增边更新 `workspace-policy.json` 和依赖理由，不将
frontend 视为可任意反向依赖 app 的例外。

M3 暂时迁走原手绘 Inspector 只算功能归属迁移；三前端“最大化声明式”必须到 M6 的专属
模板/小控件/设计对照通过才算完成，M7 不允许把文件搬家代替这项验收。

与内存优先施工衔接：Session/Command 的唯一入口继续保留，共用前端桥消费明确的
AcceptedInSession/RecoverySynced/Published；Save 冻结/重基、自动恢复和退出门禁未完成
前不把feature改为默认。读取、缩略图与 GPU 队列可并行，作品命令仍严格串行，不能为提速
并发改同一作者状态。本重构不迁移 `.cell` 作者格式，只新增可丢弃的派生缓存格式。

## 10. 本版评审范围与证据边界

已批准的评审范围：上述目录归属、三层声明式约束、Inspector 的共同机制与专属设计、
`editor_resources`/`render` 的资源所有权、缩略图版本与持久缓存协议，以及性能门禁。
缓存容量是待基线校准的建议初值；模块名是本方案拟议名称，代码尚不存在。

初始源码核对和文档设计不代表目标已完成。实际施工进度及每阶段编译、自动回归、
真实 Native/Web 交互、视觉和性能证据见
[M0 基线](https://github.com/wxohyer/cell/blob/92fdd4a8417a2a6cf4fa816f6df1a68f6a500772/docs/development/cell-editor-modularization-m0-baseline-2026-09-25.md)、
[M1 目录与共用 UI](https://github.com/wxohyer/cell/blob/92fdd4a8417a2a6cf4fa816f6df1a68f6a500772/docs/development/cell-editor-modularization-m1-2026-09-25.md)和
[M2 共享资源](https://github.com/wxohyer/cell/blob/92fdd4a8417a2a6cf4fa816f6df1a68f6a500772/docs/development/cell-editor-modularization-m2-2026-09-25.md)，以及
[M3 UI 前端](https://github.com/wxohyer/cell/blob/92fdd4a8417a2a6cf4fa816f6df1a68f6a500772/docs/development/cell-editor-modularization-m3-ui-2026-09-25.md)与
[M3 Blueprint 前端](https://github.com/wxohyer/cell/blob/92fdd4a8417a2a6cf4fa816f6df1a68f6a500772/docs/development/cell-editor-modularization-m3-blueprint-2026-09-25.md)与
[M3 Scene 前端](https://github.com/wxohyer/cell/blob/92fdd4a8417a2a6cf4fa816f6df1a68f6a500772/docs/development/cell-editor-modularization-m3-scene-2026-09-25.md)和
[M4 资源预览与缩略图](https://github.com/wxohyer/cell/blob/92fdd4a8417a2a6cf4fa816f6df1a68f6a500772/docs/development/cell-editor-modularization-m4-2026-09-25.md)及
[M5 Browser](https://github.com/wxohyer/cell/blob/92fdd4a8417a2a6cf4fa816f6df1a68f6a500772/docs/development/cell-editor-modularization-m5-browser-2026-09-25.md)与
[M5 文档 Host](https://github.com/wxohyer/cell/blob/92fdd4a8417a2a6cf4fa816f6df1a68f6a500772/docs/development/cell-editor-modularization-m5-host-2026-09-25.md)。
