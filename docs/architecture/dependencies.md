# 依赖规则

本页同时记录当前事实和目标约束。两者不得混写：Cargo manifest 是当前依赖的最终
权威，目标约束用于评审新依赖。

## 当前内部依赖

完整声明边只在[生成依赖图](workspace-dependencies.md)维护。该图包含 normal/dev/build、
可选 feature 与 target 条件；当前事实由 Cargo manifest 决定。允许的层间依赖由
[`workspace-policy.json`](../../scripts/workspace-policy.json)独立约束，重新生成图不会批准违规边。

```bash
python3 scripts/workspace_dependencies.py --check
```

## 目标约束

- `cell_id` 是不依赖其它 Cell crate 的最低层 ID 基础节点；需要持久身份的领域模块
  按迁移阶段直接依赖它。
- `cell_semantics` 只依赖 `cell_id`，不得反向依赖领域、UI、存储、权限或应用 crate；
  领域模块通过 Provider 适配公共协议。
- `cell_permission` 只允许依赖 `cell_id`。
- `cell_storage` 提供跨平台字节存储，不依赖 UI、渲染、`db` 或应用。
- `cell_project` 是 UI 无关的项目会话编排层；允许依赖 ID、权限、存储、语义协议和 `db`，
  不得依赖 EUI、渲染、应用或 Blueprint/UI/Scene 具体实现。
- `cell_core` 只依赖 `cell_id` 和 `cell_permission`，不得依赖其它 Cell crate。
- `cell_icons` 只允许依赖 Cell 的 `cell_graphics` CPU SVG 后端；`eui` 只依赖图标机制，应用选择 `builtin` feature
  并显式注册内置包。图标源的文件或网络加载不进入图标注册表。
- 只有使用 ECS/Control 的模块才依赖 `cell_core`；math/blueprint 不依赖 core，input 通过 ecs feature 可选依赖。
- 数学及其它基础模块不得让 `cell_core` 反向引用其类型；需要扩展值类型时由上层适配。
- `blueprint` 不依赖 `blueprint_editor`；运行时语义不能引用画布表现类型。
- `blueprint_editor` 不拥有窗口、surface 或平台主循环。
- `blueprint_definition → cell_id` 用于保留领域持久身份，纯定义只另依赖 serde。
  `blueprint_editor → blueprint_definition` 用于编辑投影、校验与编译输入，不建立第二份作者正文。
  `frontend_shared → cell_id` 用于容器/子文档视图租约；共享层不解释 Blueprint 领域类型。
- `cell_3d / ui_editor → blueprint_definition` 保存资源内嵌的纯作者定义与宿主类型化绑定。
  `cell_3d → cell_ui` 复用 UI 表面引用的稳定节点身份及资源复制时的身份映射。
  `ui_editor / scene_editor → blueprint_editor` 仅委托共享作者 reducer、语义投影与校验，
  由所属资源 Adapter 编码整份文档并经统一 Project Command 提交；不持有 Blueprint Widget 或独立历史。
  `scene_editor → blueprint_definition` 使用纯预算、事件声明和复制身份映射，保持定义类型归属。
- 正式 crate 的 normal/dev/build 和平台条件依赖均不得指向 `app/*`、`arena/*`、`examples/*`。
- `eui_components` 可以依赖 `eui` 和 `math`，不得依赖 `eui_winit`、领域服务、
  `app/*` 或 `arena/*`；领域数据由应用适配为组件 ViewModel。
- `eui_project` 是项目到 UI 的适配层，允许依赖 `cell_project`、`cell_storage`、`db`、
  `eui`、`eui_components`；以上被依赖模块不能反向依赖它，领域 Adapter 由组合根传入。
- `eui_control` 是可选的 Control/宿主策略适配层；允许依赖 `cell_core` 和 `render`，
  但 `render`、`eui` 和 `eui_winit` 不得反向依赖它。
- 应用层负责选择 feature 和具体适配器。
- 新增跨 crate 边须更新独立政策并说明责任归属；测试例外必须标注用途，build 边默认拒绝。
- 需要权限判定的模块依赖 `cell_permission`；纯算法或纯数据模块不为满足形式统一而
  强制增加该依赖。
- `db` 可以依赖 `cell_permission` 并持久化其策略类型，`cell_permission` 不得反向
  依赖 `db`。
- `db` 可以依赖 `cell_storage`，后者不得反向依赖 `db` 或资源领域类型。
- `cell_console` 依赖 Control 的结构化客户端接口，不得拥有另一套设置或命令注册表；
  远程传输位于独立适配层。
- `animation` 的正式 API 保持 UI/窗口/GPU 无关，使 `eui` 可以复用缓动与补间而不
  形成循环依赖；相关集成由 `examples/animation` 独立应用组合，不使用
  `animation` 的 dev-dependencies 反向引入 EUI。

## 第三方依赖

- 公共版本在根 `Cargo.toml` 的 `[workspace.dependencies]` 中声明。
- 子 crate 使用 `{ workspace = true }`，只在本地声明必要 feature。
- 平台专属依赖放入对应的 target dependency 表。
- Markdown 不重复记录精确第三方版本；版本事实只保存在 Cargo manifest 和锁文件。

## EUI 输入边界

`input` 不依赖 `eui`。平台事件先在 `input` 中归一化为 `UiInputFrame`，再由 `eui` 或
其它消费者读取；窗口循环、剪贴板和 GPU surface 仍由 `eui_winit` 等组合层拥有。

## 正式 UI 控件注册与 Plot

`cell_ui_eui → eui_components`用于作者、发布和Player共享的代码注册表与窄投影。
Plot保留在独立组件库，math中的采样器不持有函数来源或执行器；运行变量与有界VM工作由
Player/Runtime编排。基础EUI只增加通用纯作者属性合同，不反向依赖组件或UI领域。
`cell_ui`只保存稳定绑定身份、声明式元数据和发行DTO，不持有Widget或运行能力。
这一依赖边的理由同时由workspace-policy登记；不能据此让组件依赖Player/Project。

## 图标依赖理由

`eui → cell_icons` 用于共享稳定引用、注册校验和 CPU 光栅结果。EUI 的资源上下文负责
设备像素倍率、图集身份和绘制前准备，图标注册表无需直接引用 Widget、`math` 或 wgpu。
应用直接依赖 `cell_icons` 的 `builtin` feature，用于选择和注册 Cell 公共资源；
`eui_components` 通过 EUI 公开的 `IconRef` 接入，不另建包管理层。
`cell_editor` 也通过该入口取得品牌窗口图标 RGBA；winit 接入仍由各应用
宿主负责，`cell_icons` 不依赖平台窗口库。

SVG 解析与光栅化复用 resvg，关闭默认字体、系统字体和外部位图能力；PNG 解码只开启
必要格式。第三方版本统一锁在 workspace manifest 与锁文件。相比把 SVG 字符串继续分散
到 Widget 内部，此依赖将格式校验、复杂度预算、颜色模式与 CPU 缓存集中在一个可测试层。
`render` 继续消费 EUI 图集，不新增对图标注册表的直接依赖。共享路径不调用平台字体发现、
文件系统或网络，Desktop/Web 由相同字节入口装配，平台验证仍分别执行。

二维 SVG/UI Mesh 已迁入 graphics；三维 Mesh 尚未迁移。首期原有约定见
[图标资源 ADR](https://github.com/wxohyer/cell/blob/cbc8b55fb8d1331aa7a8a45081074856c4b77f8c/docs/adr/0025-icon-resources.md)。

## 二维绘制依赖理由

`cell_graphics → math` 使用基础几何、颜色与路径。`eui`、`eui_components` 和 `render`
直接使用迁出的二维绘制与兼容 SVG 类型；应用/Console 的 UiMesh 消费方也改为直接引用。
math 不重导出 graphics，不存在反向依赖。G1 保留旧行为，SVG 语义与矢量后端分批实现。
迁移决策见 [ADR-0026](https://github.com/wxohyer/cell/blob/cbc8b55fb8d1331aa7a8a45081074856c4b77f8c/docs/adr/0026-cpu-graphics.md)。

`cell_icons → cell_graphics` 共享一次规范化文档及严格 SVG 校验，保持注册/修订与几何算法分工。
`ui_showcase → cell_graphics` 用于同源 Vector Lab 验证，`cell_editor → cell_graphics` 用于节点标题表现；
两者均属于应用组合，Blueprint 运行时与 editor 模型没有新增图形依赖。

## 三维文档内核

`cell_3d → cell_id/db` 分别用于持久 typed ID 和既有 AssetId；不引入第二套资产身份。
`cell_3d → math` 只消费无状态 f64 仿射数学，静态实例展开保留父子变换产生的剪切；
相机相对 f32 转换在渲染边界进行，math 不反向依赖领域资源。
`scene_editor → cell_3d` 消费纯文档与校验，保留 Project Adapter/语义 Action/项目错误映射。
cell_3d 不依赖 project、editor、UI 或 render；通用 storage/project 不反向依赖三维格式。
详见[三维内核](../../three_d/README.md)和[模块边界](module-boundaries.md)。

`cell_editor → cell_3d_tools` 由来源 Host 实现 `SourceResolver`，向正式领域导入提供有界字节；
模型预览读取任务也使用 tools 对 Session 授权的 Gaussian 来源字节执行有界解析，生成可重建显示数据。
Mac Host 继承 workspace 的 `libc`，以目录 FD/no-follow 读取授权包；格式规则、来源身份和转换仍在 tools，
项目发布仍在 scene_editor/Project Command。应用生成验收工程复用同一端口，没有正式模块反向依赖应用。

## Cell Editor 蓝图运行接入

函数库 SDK `cell_blueprint_function` 依赖纯 `blueprint_definition` 与 `cell_id`，复用声明和身份规则；
默认 macros feature 重导出 `cell_blueprint_function_macros`。宏包只依赖编译期 Rust 语法工具，
不依赖 VM、Project 或 UI。共享宏工具和 JCS 编码版本集中在 workspace.dependencies。
SDK 使用正式 JCS 编码与 SHA-256 构造契约摘要；不以宿主 JSON 输出顺序代替规范编码。
M4B 的 `blueprint_editor → cell_blueprint_function` 为正式静态依赖：读取已验证的同一
类型/函数契约 JCS 摘要，不运行 SDK callable 或 Native/Web 后端。库类型解析不另建
SHA/类型声明编码器；生产编译关闭 macros feature，测试若需宏沿必要 dev feature 开启。

M6D3 的 `blueprint_editor → cell_blueprint_function` dev 边只为正式作者回归启用 SDK 的
`macros` feature：用同一闭集 `blueprint_sync_number!` 生成受限 Number guest，经过原包导入、
Command、保存和新会话重开检查。它不增加生产依赖；普通 SDK 静态契约边仍关闭默认 feature，
编辑器不执行 SDK callable 或引擎，也不获得 App/Runtime 的运行授权。
D3 的 Web 原包准备沿适配器现有 `web-backend` feature 使用 workspace 中的
`wasm-bindgen-futures`，只 await 不可变 Module 编译；同步 Function 求值不返回 Promise。
该第三方条件边没有新增内部 crate 图边，不改变基础层、Editor、Project 或 App 的依赖方向。


`blueprint` 只定义库调用协议，`cell_runtime` 通过正式 HostDispatcher 执行；它们的生产依赖
不指向具体 SDK 函数库。`cell_runtime → cell_blueprint_function` 仅为 dev 边，用真实 Rust
算法验证 RunSession/RuntimeHost 的授权、epoch、错误和效果次数，不作为生产函数注册入口。

`cell_editor → blueprint` 由正式应用组合根持有当前授权蓝图编译后的执行状态，沿用
运行时的步数、深度和内存预算及非阻塞 Delay。运行目标绑定项目、资源和修订；
作者修改继续通过 `editor → cell_project` 的领域 Adapter、事务和共享历史发布，
运行器不读取 Widget 状态，也不增加独立的资源仓库或撤销栈。

## Cell Editor 本机代理授权

`cell_editor → cell_permission` 由应用组合根使用类型化 ScopePath / CapabilityId 检查
本机委派的明确操作集合及每一个准备结果的完整授权要求。该范围是当前 ProjectSession
权限的子集；ProjectSession 仍在原 Principal 下重新校验实际权限、版本、事务和恢复。
不在 UI / transport 中另建 PolicySet 或作者会话。应用组合根依赖正式模块的政策仍适用，
生成图同步记录该边；permission 不反向依赖 app。

## 音频设备边界

`cell_audio` 不依赖其他 Cell crate：只接收有界字节、纯配置、位置与临时 Owner/Source key。
Kira/CPAL/Symphonia 版本集中在 workspace.dependencies，Native/Web 设备差异留在窄后端。
`cell_editor → cell_audio` 负责授权快照到设备的绑定、独立试听、运行 Owner 退休及结束事件；
`cell_3d`/Scene Adapter 只拥有作者配置和作品 Command，Project、Storage、Blueprint VM
不依赖音频设备。运行器消费已冻结来源，不读取 Inspector 状态。


教案作者配方仅通过ui_editor的dev依赖读取Player已注册builtin目录，避免复制数学函数合同；
生产ui_editor不反向依赖Player。多项式纯计算留在math，Player的functions feature显式启用math
用于org.cell.polynomial包装；不引入Widget/Project依赖或新的第三方库。
