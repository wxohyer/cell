# Cell 跨平台运行器与发布格式设计

状态：用户已于 2026-10-18 批准分阶段实施，P0–P4 进行中；尚未完成的模块不代表现有能力。
设计审计基线：`bd01a96a`；实施起点：`cell_app` / `14fb6ae1`。
冻结决策见 [ADR-0032](https://github.com/wxohyer/cell/blob/cbc8b55fb8d1331aa7a8a45081074856c4b77f8c/docs/adr/0032-cell-player-and-runtime-package.md)，实际进展见
[实施记录](https://github.com/wxohyer/cell/blob/92fdd4a8417a2a6cf4fa816f6df1a68f6a500772/docs/development/cell-player-implementation-progress.md)。
执行顺序见[分阶段重构计划](https://github.com/wxohyer/cell/blob/92fdd4a8417a2a6cf4fa816f6df1a68f6a500772/docs/development/cell-player-refactor-plan.md)。

## 1. 产品目标与交付方式

`app/cell` 是面向已发布作品的轻量播放器。用户不需要编辑器、源工程、Rust 或构建工具。
一个共享运行实现支持三种交付方式：

| 方式 | 使用体验 | 项目数据来源 |
| --- | --- | --- |
| 通用 Cell | 打开发布项目文件并运行，可停止后切换项目 | 本地 `.cellapp` 文件 |
| 项目独立应用 | 双击项目应用直接运行，不先显示项目选择界面 | 与 Cell 一起打包的固定项目 |
| Web 播放器 | 网页嵌入 Canvas，点击后运行，也能在页面中切换作品 | HTTPS 项目 URL，或用户选择的浏览器 File |

Web 目标把同一 Rust 运行层编译为 WASM，外加薄 JS 接口；不把 Native 可执行文件转成 WASM。
网页可以自行提供项目列表，Cell 负责装载与运行。首版不增加商城、下载中心或在线更新系统。

“精简、小巧、灵活、快启动、流畅”由两项措施共同实现：发布时预处理内容，构建时裁剪运行器能力。
通用播放器覆盖一组明确能力；项目独立应用可以选择更小的能力组合。不能用空 `main` 的大小
代替含 UI、渲染、字体、音频、函数后端和实际项目的发行体积。

已确认的本版范围补充：Cell 只实现光栅渲染，Native、项目独立应用和 Web 均不提供 pathtrace。
光追只保留未来扩展占位，不计入本版功能、性能目标或交付门禁。

## 2. 实施前的基础与缺口

本节保留方案评审时的源码基线及迁移理由，不表示实施后的当前落点。实际模块与验收状态见
[实施记录](https://github.com/wxohyer/cell/blob/92fdd4a8417a2a6cf4fa816f6df1a68f6a500772/docs/development/cell-player-implementation-progress.md)及各模块 README。

| 当前能力 | 源码落点 | 本次设计的处理 |
| --- | --- | --- |
| 已保存入口冻结、编译核验、Native/Web 函数合同检查 | [run_release](../../app/cell_editor/src/run_release.rs) | 复用为制作侧发布构建，不复制 |
| `.cellpack` 资源交换 | [resource_package](../../project/src/resource_package.rs) | 保持现有作者资源语义 |
| VM 与程序准备、调度、Owner、事件、任务预算 | [blueprint](../../blueprint/README.md)、[runtime](../../runtime/README.md) | 保持核心职责 |
| 应用运行和 UI/Scene/函数 Host | [application_run](../../app/cell_editor/src/application_run.rs)、[application_runtime_host](../../app/cell_editor/src/application_runtime_host.rs) | 提取共享应用运行层 |
| UI 实例、Scene 状态与运行呈现 | [UI 实例](../../frontend/ui/src/runtime_instance.rs)、[实施起点的 Scene 状态](https://github.com/wxohyer/cell/blob/14fb6ae1cffe88022de4958e95076b16bd3e016d/frontend/scene_view/src/runtime_overrides.rs) | 迁移既有实现，解除 editor/frontend 依赖 |
| 纯蓝图编译、UI 模型与运行转换 | [编译器](../../editor/blueprint/src/program_compiler.rs)、[UI 文档](../../editor/ui/src/layout_document.rs) | 与编辑操作、Project Adapter 分离 |
| 资源缓存与逐步场景加载 | [资源缓存](../../editor/resources/README.md)、[场景快照](../../editor/scene/src/resource_snapshot.rs) | 提取中立输入、预算和读取接口 |

现有 publisher 最后返回原资源包字节，未写入 `CompiledProgram`；GUI 只保存包，不交付派生报告。
资源包仍保存完整作者文档、路径、标签和必要的固定版本镜像，没有独立运行入口与运行 ABI 清单。
`CompiledProgram` 是进程内对象，当前没有可直接复用的发行 codec。

[旧容器说明](project-container-format.md)将 `.cellpack` 写成待实现的只读运行包，与
[当前资源包合同](../../project/docs/resource-package.md)冲突。建议明确：`.cell/` 为作者工程，
`.cellpack` 为资源交换，新增 `.cellapp` 为发布运行包；不以扩展名猜测正文，不改变旧包语义。
本次仅记录冲突；批准实施时修正文档并登记新的真实 codec。

## 3. 架构与依赖方向

### 3.1 总体结构

```mermaid
flowchart TD
    Editor["app/cell_editor：作者、预览、发布入口"] --> Publish["cell_publish：冻结、编译、裁剪、打包"]
    Publish --> Compiler["blueprint_compiler：纯作者编译"]
    Publish --> Project["Project 与领域 Adapter：受授权读取"]
    Publish --> Release["cell_release：运行容器 codec 与范围读取"]
    Publish --> Domains["blueprint / cell_ui / cell_3d：领域运行数据"]
    Editor --> Player["cell_player：共享运行编排与 Host"]
    Cell["app/cell：Native / Web 入口"] --> Player
    Cell --> Release
    Player --> Domains
    Player --> Runtime["cell_runtime：会话、Owner、调度、预算"]
    Player --> Resources["cell_resources：只读资源与 CPU 缓存"]
    Player --> Devices["EUI / render / audio / 函数执行后端"]
    Runtime --> Blueprint["blueprint：执行语义与 PreparedProgram"]
    Release --> Storage["cell_storage：字节与范围读取"]
```

箭头表示允许的依赖方向，不是每个构建都启用所有依赖。平台服务由应用注入。
编辑器的作者冻结适配与发布包读取适配都生成相同领域运行输入，再交给同一个 Player。

### 3.2 建议物理边界

核心按六个新增 crate 边界组织；UI/Scene/音频/函数 Host 先是 `cell_player` 的子模块，
不为每个文件新建 crate。实施中另确认两个窄适配包：`cell_ui_eui` 保持 UI 数据和 EUI 依赖方向，
`blueprint_program_codec` 避免把 SDK/Serde 加进 VM 内核；它们不新增领域权威或执行器。

| 包 / 建议目录 | 职责 | 允许的主要内部依赖 | 禁止带入的职责 |
| --- | --- | --- | --- |
| `blueprint_compiler` / `editor/blueprint_compiler/` | 纯定义到程序、类型/端口/绑定/库合同编译；仍属作者工具层 | blueprint、blueprint_definition、函数 SDK、ID | Widget、Project 会话、运行设备 |
| `cell_ui` / `ui/` | UI 稳定身份、纯作者布局、纯校验、发行 UI 数据及 codec | ID、blueprint_definition、db 资源身份、math | Project、编辑命令、EUI Widget 实例 |
| `cell_resources` / `resources/` | 只读精确资源源、受预算的 CPU 载荷与缓存、领域读取准备 | ID、db、storage、cell_3d；按实际用途使用 permission | ProjectSession、作者历史、GPU submit、编辑器前端 |
| `cell_player` / `player/` | 应用生命周期、UI/Scene/Blueprint Host、函数与音频接入、运行表面 | runtime、blueprint、cell_ui、cell_3d、resources；可选 EUI/render/audio/函数后端 | compiler、ProjectSession、editor、frontend、app |
| `cell_release` / `release/` | 容器头、清单/索引、分块读取、完整性与结构预算 | ID、storage；资源键用既有 ID，不新增身份系统 | 领域编译、VM、Widget、Project、GPU、运行授权 |
| `cell_publish` / `publish/` | 保存基线冻结、闭包、领域转换、目标检查、组装运行包与报告 | Project、现有领域 Adapter、compiler、领域数据、release、资源处理工具 | app、GUI、Player 运行设备、另一套 Project 写入 |
| `cell_ui_eui` / `ui_eui/` | 中立 UI 到 EUI 的唯一 Slot/布局转换、可信组件注册与通用校验适配 | cell_ui、EUI、eui_components、math | Project、editor、Player、作者命令 |
| `blueprint_program_codec` / `blueprint_codec/` | 显式程序与实例计划 DTO、严格校验后重建同一 CompiledProgram | blueprint、blueprint_definition、函数 SDK、ID | 作者编译器（仅测试 oracle）、Project、Player、另一套 VM |

`cell_publish` 首期可依赖现有 editor 领域 Adapter 进行作者校验，这是制作侧依赖；
`cell` 的正常依赖闭包不得含这些 Adapter。之后按收益继续缩小制作工具依赖，不阻塞播放器。
`cell_publish` 接收应用注入的只读 Host/函数合同目录，不为了查询支持能力而依赖 `cell_player`。
合同目录由实际执行注册生成，禁止再手写一份不同的能力列表。

领域数据归原领域所有：Blueprint 运行语义在 `blueprint`，发行 DTO 由其单向 codec 适配；
UI 在 `cell_ui`，Scene/Prefab/动画在 `cell_3d`。容器把领域正文当作带 codec 身份的块。
运行器组合这些数据，不新增巨型跨域正文权威。
`cell_ui` 的作者到 EUI 转换中，Widget 注册表查询通过只读描述注入；EUI 物化留在 Player UI 模块。
不得把现有 `LayoutDocument` 连同 EUI/Project 依赖原样搬入“纯 UI 模块”。

UI 拆分还涉及 EUI 的 StyleSheet、UiDocument、布局类型与 Theme 校验，不只是注册表查询。
`cell_ui` 保存中立控件描述与结构规则；`cell_publish::ui_adapter` 负责作者输入的 EUI 语义验证和
制作侧转换；`cell_player::ui` 负责运行 DTO 到 Widget 的物化。控件/布局语义以 EUI 提供的同一
schema、校验和构建入口为准，中立描述由该 schema 投影，不能各自手写规则表。制作侧不调用
Player 完成验证；必要的通用校验入口在 EUI 内抽取，而不是让 EUI 反向依赖 cell_ui。
`cell_3d` 同样不反向依赖 cell_resources：领域描述归三维模块，读源/缓存/加载计划归资源模块。

`cell_runtime` 继续只有运行语义依赖。`cell_core`、`cell_storage`、`cell_project` 的现有底层边界不变。
`db`、`blueprint_definition` 暂留在运行闭包可接受：需要其身份/合同类型，不等于在运行时创建数据库
或加载作者正文。以后以链接分析决定是否继续拆分，首期不复制 ID 或全库重组。

### 3.3 迁移映射

| 现有位置 | 目标与拆分 |
| --- | --- |
| `application_run.rs`、`application_runtime_host*` | `cell_player::application/host`；输出改为窄事件出口，保留一套安装/回滚/停止逻辑 |
| `runtime_ui_host*`、`frontend/ui/runtime_instance*` | `cell_player::ui`；输入焦点、IME、Clipboard、公开 Slot 与资源子界面继续复用 |
| `frontend/ui/prepared_scene.rs` | 作者转换进入制作侧；运行数据到 EUI 的物化进入 `cell_player::ui` |
| `runtime_scene_host*`、`scene_view/runtime_overrides.rs` | `cell_player::scene`；复用 TRS/Active/Animator/Prefab 生命周期 |
| `frontend/scene/scene_execution*`、运行 surfaces | `cell_player::presentation`；消耗只读帧，不拥有第二个模拟时钟 |
| `editor/resources`、`editor/scene` 的纯快照/加载计划 | 中立快照及缓存进入 `cell_resources`/`cell_3d`；Project 授权读取 Adapter 留制作侧 |
| `frozen_resource_input`、`frozen_scene_input` | 拆为作者快照适配与共享资源准备；不在运行包中伪造 Project Catalog/Revision |
| `run_input`、`run_compile`、`run_release` | 制作侧 `cell_publish`；纯编译委托 `blueprint_compiler` |
| `builtin_function_libraries`、函数 Task/同步 Host、音频生命周期 | `cell_player::functions/audio`；复用 SDK/WASM/audio 底层；平台启动经端口注入 |
| `ui/application_run`、`application_run_control` | 留菜单、GraphTrial/UiTest/ScenePreview 政策、作者授权与 stale 提示；调用共享 Player |

实施前编译器通过 `BlueprintEditor::from_graph_data` 转换普通节点，必须连同纯 `NodeData → NodeKind`
映射一起提取。迁移期可保留转发重导出，不能保留两套算法或两条正式运行循环。
`PreparedRunInput.trial_graph`、作者游标、选区、Project 读取证明不会成为 Player 的输入字段。

## 4. 共享运行合同与装载过程

以下为设计时的接口职责草图；准确 API 以各模块源码为准：

```text
RuntimeDescriptor
  entry + exact resource directory + domain program references
  instance binding plans + required capabilities + startup resources

RuntimeAssetSource
  describe(exact_key) -> immutable metadata
  read(verified_blob, range, cancellation, budget) -> bytes

PlatformServices
  clock / wake / surface / input / clipboard / audio activation
  function backend / local execution policy / diagnostic sink

Player
  prepare(descriptor, source, services)
  start / pause / resume / stop / dispose
  drain_events / advance / render_snapshot
```

资源目录中的来源键沿用 Project/Asset/Revision 完整身份；它标识来源，不要求运行器打开 Project。
编辑器来源可包含有界内存作者快照，发行来源必须是已保存确切版本。两者进入共同校验、实例绑定与
执行路径；作者授权和作者变更观察留在编辑器入口，发行端使用包内容与运行政策。

包只声明能力需求，不能携带已授予权限或反序列化运行授权证明。编辑器提供原 Session 绑定授权，
独立运行器由宿主针对确切包/函数实现建立本地政策，Web 受宿主页与浏览器共同限制。授权与
执行后的撤销都走同一个函数 Host 和任务取消门，不通过伪造 ProjectSession 复用证明。

编辑器的冻结资产准入由 app 侧适配器持续检查：明确拒绝停止整个 Run；Busy 暂停新业务输入和
VM 推进，但仍消费后台完成/取消/退休回执，避免泄漏资源或丢失结果。Player 接收类型化准入状态，
不直接查询 Project。发行端对应检查包读取有效性和宿主政策；函数授权撤销之外，资源来源失效也
必须进入同一停止/退休通道，不能继续执行只失去部分权限的项目。

建议生命周期：`Empty → Loading → Ready → Running ↔ Paused → Stopping → Stopped`；
准备失败进入 `Failed`，释放候选；`dispose` 最终退休全部实例。Stopped 后重新启动创建新 Run。
切换作品先停止旧 Run 并切换 generation；异步回执只能归属原 generation。后台资源实际退出前
继续持有预算，不因取消票据立即退款。

公共 API 的并发规则固定为：`load` 先停止并退休旧 Run，再准备新 generation；后到的 load
取消前一个加载候选。切换失败进入 Failed，不自动恢复已退休作品。只有 Ready 可 start，
Loading 时 start 返回 InvalidState；Stopped 后须重新 prepare 才能再次 start。stop 取消加载或
停止运行，Empty/Stopped 时幂等。dispose 幂等且为终态，其后其余调用拒绝。旧新物理资源在
实际退休前短暂重叠仍计入总预算，新候选必要时等待，不隐式扩大内存限额。

Player 唯一推进模拟时间、VM 和运行状态；渲染只读取 snapshot。空闲界面按 dirty/wake 调度，
动画期间请求帧；后台页面、失焦、隐藏与恢复使用明确时间策略，禁止恢复时补跑无限积压帧。
原 Input 归一化及语义边界继续保留；运行值不写回作者文档。存档/用户设置若以后需要，通过独立
用户数据端口实现，不修改只读运行包，也不把 Runtime 快照当作作者工程保存。

## 5. 发布格式：`.cellapp` v1 草案

### 5.1 结构与编码

```text
固定 Header
未压缩的 Manifest + ChunkIndex
独立压缩的 Blueprint / UI / Scene / Prefab 运行描述块
按需读取的模型 / 纹理 / 音频 / 字体 / 函数模块等载荷块
可选诊断符号块
```

建议容器身份 `cell.runtime_package`、版本 1。制作端和读取端共享 `cell_release` codec。
v1 元数据和领域 DTO 用严格 UTF-8 JSON；JSON 不含完整作者图/文档，离线转换后的数组/枚举
可直接构建执行数据。大载荷继续使用二进制块。这样先复用当前工具链与类型校验，后续依据
启动测量决定是否引入紧凑二进制 DTO；不直接序列化 Rust 内存布局或依赖 Rust 枚举的隐式序号。

Header 冻结为 80 字节：magic `CELLAPP\0` 占 0–7；container_version u32 占 8–11（1）；
header_length u32 占 12–15（80）；package_length u64 占 16–23；manifest_offset u64 占
24–31（固定 80）；manifest_length u64 占 32–39；manifest_sha256 原始 32 字节占 40–71；
reserved 占 72–79（必须全零）。整数为 little-endian，实施时与格式登记同步。
Manifest 紧接头部，读取首段即可获得索引；
头部不可凭声明长度无界分配。

每块只支持 `none` 或独立 `deflate`（复用当前依赖）。已压缩纹理/音频可选 none，禁止整包外套 gzip。
块索引记录已存与解码长度以及两种字节的 SHA-256；块数据按 8 字节对齐，所有偏移相对于包起点。
任何平台的外壳都只向 reader 提供受验证的 `(source, package_base, package_length)`。

### 5.2 数据结构

```text
Manifest {
  schema_id, schema_version,
  content_id,
  application: { id, title, entry_resource, window_defaults },
  runtime_contract: {
    program_abi, required_domain_codecs,
    required_host_specs, exact_function_implementations,
    required_capabilities
  },
  target_profiles[],
  resources[],
  dynamic_resource_sets[],
  startup_set[],
  chunks[],
  optional_symbols[], license_chunks[]
}

ResourceRecord {
  key: { source_project, asset, revision },
  kind, domain_codec, domain_schema,
  runtime_descriptor_chunk,
  dependencies: [exact_resource_key],
  variants: [{ id, target_profile, requires, payload_chunks, fallback_order }]
}

ChunkRecord {
  id, role, offset, stored_length, decoded_length,
  codec, stored_sha256, decoded_sha256
}
```

DTO 中的数据类型、Host operation、函数引用复用现有领域合同的显式编码，不把上面的概念名直接
变成另一套字符串 RPC。独立 envelope 登记身份与版本，内部 DTO 由所属 codec 完整校验。
不支持的版本、必需字段、operation、codec 或能力在执行前明确拒绝；不猜旧格式、不静默迁移。

`content_id` 是规范化逻辑清单白名单投影的 SHA-256：覆盖 application、runtime_contract、
精确资源键/类型/codec、依赖、动态集合、startup_set、变体选择及每个运行载荷的
`(role, decoded_length, decoded_sha256)`，并包含许可内容的同类元组。运行资源到载荷的关系
必须进入投影，不能用可重编号的物理 chunk id 表示；物理 id 先解析成这些内容元组。
白名单不包含自身、offset、stored_length、stored_sha256、压缩方式、符号引用、构建时间或机器路径。
各集合按稳定语义键排序，具有业务顺序的数组保持原序，使用现有 JCS 规范编码。
它标识相同的逻辑发行内容，重压缩/块重排/增删诊断符号/移动/换壳不改变。
Header 的 `manifest_sha256` 覆盖实际完整清单（包含 content_id、索引与符号），用于固定一次读取
所用的物理版本；不另建可由用户随意覆盖的“包 ID”。更改平台变体内容会改变 content_id。
载荷字节去重不合并资源来源身份；相同块可由多个不同 ResourceKey 引用。

### 5.3 各领域的发布正文

| 数据 | 运行 DTO 的必要字段 | 发布时剔除或转换 |
| --- | --- | --- |
| BlueprintProgramData | 来源身份、类型表、执行图、入口、变量/局部值、事件/Handler、公开接口/import、绑定要求、Host/函数合同、startup | 删 GraphPresentation；保留逻辑并编译，不能删节点语义 |
| UiRuntimeData | 稳定 UI 节点、控件类型、布局 Slot、样式、文字/属性、子序、公开 Slot、资源实例/构造覆盖、行为挂载 | 删编辑选区、作者面板信息；发布时展开可确定组合和规范化样式 |
| Scene/PrefabRuntimeData | 层级、实体/组件身份、TRS/Active、组件初值、相机/Listener、材质/资源、行为和 Prefab 实例 | 删 Gizmo/作者视图；可静态烘焙几何，不删运行控制参数 |
| Animation/Effect | 时间、关键帧、插值、目标 LocalId、Animator/Effect 绑定与参数 | 可生成运行表和压缩；不保存播放时钟、当前帧缓存 |
| 资源与函数模块 | 精确载荷、格式、依赖、ABI/profile、合同/实现摘要、来源身份、许可 | 排除无运行用途的导入源和预览；保留函数必要数据与许可 |

Blueprint DTO 解码后由领域校验构造现有 `CompiledProgram`，再由 `PreparedProgram` 构建索引。
只有一次 VM 实现；加载器不重新执行作者编译器。发布时可去除作者名称，但 v1 先保留仍被当前端口
映射/校验使用的名称与来源，避免为体积破坏 ABI。`SourceMap` 最小运行部分与可选诊断部分逐项拆分，
未证明仅用于诊断的字段默认保留。保留纯定义类型依赖不代表把 presentation 字节放进产物。

资源运行描述必须显式携带 `BehaviorPlan`：所属 ResourceKey、行为 slot、确切 DefinitionSourceKey、
程序块、局部目标/公开接口绑定和变量初值/构造覆盖。共享代码与实例计划分开，一份程序可被多个
UI/Scene/Prefab 实例引用；每个实例仍按现有 `InstanceBindingPlan` 验证完整来源与目标身份。
内嵌 Blueprint 的程序块不凭空创建另一份作者资源 ID；其来源由宿主资源和定义身份确定。
这保证“只保留执行逻辑”同时保留代码到真实控件/实体的连接。

UI 外观是最终作品；蓝图外观是作者表现，两者裁剪规则不同。参数化几何若运行时不再变化可烘焙；
若当前运行能力支持相应参数变化，必须保留所需表达与生成能力，并列入 capability。发布不扩展
尚未支持的动态几何、嵌套 Prefab 或 Host 功能。

### 5.4 闭包、动态资源与准备集合

发布从已保存 main 加显式动态资源集合出发，遍历 UI 子资源、共享行为/接口、Scene/Prefab、
模型/材质/纹理/动画/音频和函数实现的完整引用；所有浮动引用在发布时解析为精确版本。
运行中只能在清单的冻结资源集合中查找、选择和加载，不能到作者目录补缺失资源。
暂不能静态证明的动态选择必须有显式集合；若集合缺失，发布报错而不是猜测删减。

旧 revision 只要被引用就保留；Undo 日志、未引用的版本、作者恢复与临时缓存排除。
资源交换所需的 ownership companion 不自动成为发行必需项，由领域构建器证明运行用途。
物理载荷可懒加载，但完整逻辑目录、绑定所需声明及依赖关系须先验证。
循环引用由领域规则判断，不能将一切环都拒绝或视为加载死循环。

`startup_set` 是发布器生成并由加载器验证的启动准备集合。v1 保守纳入入口及初始化可能使用的
全部必要内容；无法证明可延迟的保持急加载。后续按组件声明缩小准备集合。新增 UI/Prefab/Scene
安装前，所需数据必须就绪；不得为了早出首帧跳过初始化副作用或改变 Ready 事件顺序。

### 5.5 验证、预算与错误

索引阶段检查头/清单身份、版本、总长、完整性、唯一键、引用、范围溢出/重叠、平台和 ABI。
Reader 先核对实际清单字节的 manifest_sha256，再严格解析并独立重算白名单投影的 content_id；
自报 content_id 不一致必须拒绝，不能把它直接当作运行政策或缓存的可信键。
每个载荷首次使用前检查存储摘要、有界解压、精确解码长度、解码摘要与领域规则。
索引验证完成不等于所有懒加载载荷已验证；发布器必须对最终产物做一次完整读取验证。
摘要证明字节一致，不授予执行权限，也不等同发行者签名。

建议初始 reader 上限：清单 8 MiB、4096 资源、65536 块、单块解码 16 MiB、同时载荷暂存
64 MiB、发行文件 2 GiB；这些是格式读取预算草案，不扩大现有 VM/Bytes/领域预算。
超大逻辑资源由领域流式块组成；reader/领域适配/设备分别计费，并追踪峰值重叠。
Web 整包下载回退另限 64 MiB。P0 以实际夹具校准后冻结，运行宿主只能收紧受支持上限。
JSON 深度/字符串/集合计数、压缩输出和 DTO 分配必须在构建完整对象之前受限。

失败分类至少区分 UnsupportedFormat、UnsupportedCapability、InvalidReference、CorruptChunk、
BudgetExceeded、PermissionDenied、Cancelled、PlatformUnavailable，并携带资源/块/阶段上下文。
预备失败丢弃候选；动态安装失败沿既有 Owner 回滚路径。未知异步结果不得重放业务副作用。

## 6. 平台与发行装配

### 6.1 共用内容与目标配置

同一容器协议承载平台无关逻辑和平台资源变体；不分别发明 Native/Web 文件格式。
默认每次为一个目标 profile 构建，只装需要的资源；确有分发需要才将多个变体放在同一包。
target profile 描述运行能力与资源格式；OS/CPU/最低运行环境属于执行器构建描述。
不能仅以 `Native` 或 `Web` 两个标签判定所有设备支持。

本版 `pathtrace` 占位的合同：

- 能力目录标记为 Reserved / Unsupported，所有本版运行器 profile 都不宣称支持。
- 后续代码实施仅保留文档注释或返回 UnsupportedCapability 的扩展入口，不创建光追管线，
  不转发开启 `render/pathtrace`、`pathtrace-denoise-oidn` 或链接/分发 OIDN。
- 发布器排除仅供编辑器光追预览使用的配方、缓存和辅助数据；共享材质/几何中光栅需要的字段保留。
  作者工程含有光追预览信息不妨碍光栅发布，但真正声明必须 pathtrace 的运行内容应在发布或加载时
  明确拒绝，不把占位结果当成功出图，也不静默替换为不同渲染效果。
- 三模式的渲染验收采用光栅；仅验证占位能力正确报告不支持以及发行依赖没有启用光追。

占位不提前分配新文件格式或操作码；未来接入 pathtrace 时单独设计、实现与验收。

v1 先支持现有已验证的资源编码，不在运行器内引入一套模型导入器或纹理制作工具。
纹理压缩、着色器/管线缓存、几何预处理按目标逐步加入；驱动相关 GPU cache 作为可丢弃缓存，
以设备/驱动/后端/代码身份隔离，不作为可移植权威数据。选择变体按清单显式优先序，缺候选
明确拒绝；fallback 必须预先提供并经过相同功能验收。

### 6.2 Native 与项目独立应用

| 目标 | 建议交付 | 首期约束 |
| --- | --- | --- |
| macOS | 一个可双击 `.app`；项目放 Resources，helper 放 Helpers | 组装后按现有顺序签名；签名后不追加或修改包 |
| Windows | 无外部 Task helper 的能力组合，目标为项目嵌入 PE 资源的单 `.exe` | 系统依赖和外部函数能力逐项验证；不宣称已有完整支持 |
| Linux | 先自包含目录验收，再做一个可执行 AppImage | 目标发行版/架构矩阵明确；helper 随映像携带 |
| 通用文件模式 | 同一 `cell` 打开外部 `.cellapp` | 与捆绑模式通过同一 bounded reader 进入运行层 |

“一个可分发的应用”与“操作系统里只有一个裸可执行文件”分开验收。macOS 的标准应用包可同时
容纳程序与资源；Windows 可将资源链接入执行文件；AppImage 可包含内部应用目录。
依据：[Apple Bundle 结构](https://developer.apple.com/library/archive/documentation/CoreFoundation/Conceptual/CFBundles/BundleTypes/BundleTypes.html)、
[Microsoft 资源格式](https://learn.microsoft.com/en-us/windows/win32/menurc/resource-file-formats)、
[AppImage 概念](https://docs.appimage.org/introduction/concepts.html)。

外部 WASM Task 当前在 Native 使用独立 helper，其摘要、位置及终止回收是执行合同的一部分，见
[现有 helper](../../app/cell_editor/docs/native-function-helper.md)。macOS/Linux 有现有策略，Windows
需补正式平台策略和实机验收。首期保持隔离：无此能力可裁剪 helper，需要则放入应用包。
“所有能力都塞入单个裸 exe”需后续单独评估自启动子进程模式/受控展开；不能静默改为进程内执行。
这一限制必须显示在发布器的能力报告中，不能到用户运行时才暴露。

分发器由制作侧 `cell_publish` 和平台打包工具产生运行器+项目；最终用户收到的 Cell 不携带
编译器、打包器或自修改可执行文件功能。建议同时支持可复用预构建运行器与按项目裁剪的构建：
前者打包快，后者需构建环境但可进一步缩小体积。生产分发签名与本机 ad-hoc 验证分别记录，见
[Apple 签名说明](https://developer.apple.com/library/archive/technotes/tn2206/_index.html)。

### 6.3 Web 嵌入与资源传输

建议 API 形态（仅示意）：

```javascript
const player = await CellPlayer.create({ canvas, onProgress, onError });
await player.load({ url: "/projects/demo.cellapp" }); // 准备，尚不运行
playButton.onclick = () => player.start();          // 内部先同步请求音频激活
// player.pause(); player.resume(); await player.stop();
// await player.load({ url: "/projects/another.cellapp" });
// await player.dispose();
```

`load` 提前获取启动集合；`start` 在点击回调中先发起浏览器音频激活，再等待执行准备。
激活失败返回可重试状态，不伪装有声运行成功。[浏览器自动播放政策](https://developer.mozilla.org/en-US/docs/Web/Media/Guides/Autoplay)
引擎 WASM 与项目包分开缓存；WASM 服务 MIME 为 `application/wasm`，可使用流式实例化。
[WASM 流式加载](https://developer.mozilla.org/en-US/docs/WebAssembly/Reference/JavaScript_interface/instantiateStreaming_static)

HTTP reader 校验 206、Content-Range、总长度并固定 manifest 摘要和强 ETag（可用时）。
载荷逐块 hash 防止混入另一发行版本；缓存键含完整包物理清单摘要与块摘要，不能只用 URL。
服务端返回 200 时仅在预算内整包回退；跨源部署配置 CORS 与必要响应头暴露。包在服务端按原始
二进制提供，不加改变范围语义的整包 Content-Encoding；独立块已压缩。
[HTTP Range 行为](https://developer.mozilla.org/en-US/docs/Web/HTTP/Guides/Range_requests)

首版 Web 采用当前可验证的主线程渲染、异步读取与既有函数 Worker，不以 SharedArrayBuffer、
WASM 多线程或 OffscreenCanvas 为前提。GPU 能力启动时探测，WebGPU/WebGL 按现有渲染支持表
明确验证；需要某特性的项目不能静默降级成不同效果。页面 CSP、Worker 路径、iframe 和设备权限
作为部署验收项，不混进项目执行逻辑。

每个播放器实例拥有独立 Run、输入/焦点、取消代次和运行可变数据。只读模块/载荷缓存可共享；
`dispose` 解除监听、停止调度/音频、取消网络与函数任务、释放设备对象，迟到回调不得复活实例。
JS/WASM 已增长内存不一定立即缩回，验收应看重复装载后的稳定占用/预算回收，不以回到零为要求。

## 7. 精简与性能策略

首期能力组合建议 `logic`、`ui`、`scene`；`audio`、`external-functions` 为显式扩展。
Scene 渲染当前仍通过 render 引用 EUI，`ui` 也复用其渲染通道；这些是能力组合而非物理依赖完全隔离
的承诺。每个已支持组合分别在隔离的 Cargo 构建中检查 feature 闭包，避免与 editor 一起构建时
feature 合并掩盖缺失依赖。缺必需能力在 load 阶段拒绝。

本版排除光追/OIDN，只保留上述扩展占位。默认不携带编辑器图标全集、检查面板、调试 UI、
模型导入工具或未使用的媒体解码器。
函数任务队列、音频设备、非首屏资源延迟创建；不可延迟业务初始化。保留中文与运行输入的字体覆盖，
字体裁剪依据静态文字和动态输入策略，不能只为变小删掉中文回退。现有 EUI 默认字体仍有嵌入行为，
需要可注入的最小字体配置与中文/IME 实测，不可仅删除 App 的字体注册调用。

性能看板分开统计：执行器、WASM、helper、项目包、符号和完整交付体积；冷/热首帧与可交互时间；
首帧前 IO/下载/解压字节；首次音频/函数延迟；RSS/WASM/GPU 峰值；稳定帧 p50/p95/p99；
停止、重开与多实例后的资源回收。对同一项目、设备、Release 配置和缓存条件比较。
首版不填无依据的 MB/毫秒承诺；P0 建基线和目标预算，P7 按目标验收，未达标保持阶段未完成。

## 8. 取舍、风险与评审项

| 选择 | 本版建议及原因 |
| --- | --- |
| 修改 `.cellpack` 或新增运行格式 | 新增 `.cellapp`，保留资源交换的作者语义 |
| 运行器编译作者图或消费预编译逻辑 | 预编译，减少制作依赖与启动工作；仍由现有 VM 执行 |
| 所有东西进入 `cell_runtime` 或增加上层共享库 | 新增 `cell_player`，保护无窗口/纯逻辑内核 |
| 每种 Host 一个 crate 或先按模块拆 | 先按 Player 子模块与 feature 拆，必要时再独立 crate |
| 首期紧凑二进制 DTO 或严格 JSON DTO | 先严格的运行 DTO + 二进制载荷块；依据测量再优化编码 |
| 所有平台裸单文件或遵循平台应用结构 | 保留单文件目标，同时接受 macOS `.app` 与带 helper 的标准应用交付 |

主要风险是运行身份/SourceMap 被误裁剪、UI/Scene 迁移引入作者依赖、动态闭包遗漏、异步退休行为
变化、平台能力被 Native/Web 标签掩盖，以及把完整发行大小误当可执行文件大小。
对应回归、基线和退出条件见[重构计划](https://github.com/wxohyer/cell/blob/92fdd4a8417a2a6cf4fa816f6df1a68f6a500772/docs/development/cell-player-refactor-plan.md)。

三模式产品边界、六个模块职责、`.cellapp` 命名、容器/DTO 分离、平台交付范围和阶段顺序已获实施
授权。先落实 P0 协议与基线，独立基础模块可并行开发；阶段完成必须符合计划退出条件。
P4 只有发布后脱离源工程的 Native 运行闭环通过才通知用户完成，不能用容器测试或编译成功替代。
