# 图标、二维图形与三维资源实施方案

日期：2026-09-07。状态：**待评审实施里程碑，尚未开始生产代码迁移**。

范围更新：用户已明确先完成图标资源管理及 UI 验收，再推进其它工作。
当前执行顺序以[图标资源管理首期实施方案](icon-resource-management-plan.md)的 R0–R5 为准。
本文保留总体路线供后续评审；下面的 P0/I1–I5/D0–D6 不代表当前待执行清单，
尤其不能先进行 math Mesh 整体迁移或并行启动三维实现。

图标首期及产品接入的当前结果见[验收记录](icon-resource-management-followup.md)。
接续二维工作已单独细化为[可缩放 SVG 下一阶段方案](canvas-svg-implementation-plan.md)，
状态仍为提案；下面的历史阶段表不能替代该方案的具体范围和退出条件。

依据：[源码审计与验证](../history/icon-and-graphics-audit-2026-09-07.md)、
[图标与二维图形目标](../architecture/icon-and-graphics-system.md)、
[三维中间格式、场景与蓝图目标](../architecture/three-d-asset-system.md)。

三维范围已于 2026-09-08 被[三维与课件特效实施步骤](three-d-implementation-plan.md)替代并获准开工。
下面旧表中的保留实验、整体迁移和 re-export 建议仅供追溯；当前执行直接退役实验、提取纯内核、
调用方改新路径的方案，实际状态见[三维实施记录](three-d-implementation-progress.md)。

## 1. 推进方式

先按首期方案完成图标 UI 闭环。验收后再评审本文的其它工作包；未来三维线以
“glTF → Cell 描述 → Prefab/Scene → 蓝图控制”的最小完整场景为目标，
复杂 Unity 转换、高级材质与完整动画图不阻塞其第一版场景。

先批准职责、身份与格式，再按下面工作包独立提交。每个提交应可编译、可解释、可回退；
搬迁、修 bug、改持久格式和换渲染结果分开。正式实施前重新核对 HEAD/工作区，保留用户修改。
本轮不预估虚假的日历工期；以第一批真实变更、构建和视觉回归耗时校准后续排期。

可以并行：二维/三维源码审计、资源清单整理、fixture、文档、来源适配研究。
必须串行整合：workspace manifest/政策、共享 math::Path、EUI 资源上下文、Project 原子批次接口。
每个生产文件同一阶段只有一个写入负责人，独立审阅者核查证据。

## 2. P0：批准契约与固定基线

交付：架构 ADR、图标清单/规格与三维 schema 初稿、可运行 fixture、受影响调用方清单。

- 确认新域库 `cell_graphics`、`cell_icons`、`cell_3d` 和外围 `cell_3d_tools`。
- 批准 IconKey/来源/颜色/尺寸/渲染策略与资源生命周期；明确 3D 顶层 Asset 与 Model 子资源。
- 保留 `.scene/.prefab` v1、现有 AssetId、ProjectSession。新模型格式与 BlueprintBehaviour
  属于后续明确 schema 增量；不在搬文件时引入。
- 将审计中的空白资产、圆弧、孔洞、close/回折曲线等输入转为有预期值的回归。
- 记录真实 UI 图标页：16/20/24/32 px，浅深主题、1/1.25/1.5/2/3 DPR。
- 建立静态 PBR、带非单位 root/mesh 的蒙皮、非 joint 祖先、STEP/CUBICSPLINE、morph、
  同源重导入和两个相同 Prefab 实例等小型 3D fixture。
- 依赖选择先检查现有 toolchain/lock，验证 usvg/resvg/lyon 的兼容版本与 feature；
  不在本阶段升级全工作区工具链或顺带更新其它依赖。

退出条件：schema/迁移范围可评审；旧缺陷回归能明确区分旧行为与预期，环境失败有原始记录。

## 3. 图标与二维线

| 阶段 | 代码/文档范围 | 交付与退出条件 |
| --- | --- | --- |
| I1 所有权迁移 | math::uimesh、SVG、UiMesh OBJ 导出 → cell_graphics；切换 EUI/Render/所有直接消费者 | 不改变帧顺序/UV/裁剪/shader 数据；原测试跟随所有权迁移；math 不反向 re-export |
| I2 图标资源及 SVG 正确性 | cell_icons 清单/包/注册；cell_graphics::svg 统一解析；math 通用 Path 缺陷独立修复 | 40 份已批准资源能完整解析/光栅显示；重复/缺失/非法输入可诊断；不保留两套可写 SVG 语义 |
| I3 UI raster 闭环 | EUI IconPainter/资源上下文；Icon、Tree、Menu、Collapse、Activity、Sidebar、Tab/View；XML/Rust 调用方 | 同一 IconRef 支持位图/SVG；主题/DPI/尺寸正确；非叶文件夹图标；无业务内嵌 path；空闲帧不重复解析/上传 |
| I4 Canvas vector | 简单 SVG fill/stroke 三角化、LOD/cache、AA 对照；蓝图/画布消费者 | 凹形/孔洞/圆弧正确；0.25 物理 px 误差目标经测量；缩放分档无突跳，复杂特性按明确策略处理 |
| I5 管理与收尾 | icon_catalog 示例、清单生成/校验、文档与兼容 API 清理 | 可按分类/名字检索，切尺寸/主题/倍率，对照源/raster/vector，复制引用；正式消费者迁完后删旧入口 |

I2/I3 可先完成 raster 产品闭环；I4 不以“所有 SVG 纯网格化”为目标。
迁移期 `from_svg`/`icon-path` 可由单一新实现适配，并给出替换诊断；明确截止阶段，
新增业务禁止继续使用旧入口。程序生成的简单布局标记不强制资产化，测试 fixture 保留原始 path。

### 资源迁移表

| 当前 | 目标 | 注意 |
| --- | --- | --- |
| eui/assets/icons 的已批准 SVG | icons/packs/cell | 移动资产及来源/许可，设计总览引用或生成；不迁入未批准候选 |
| XML icon-path / svg-path | 稳定命名键 | 带来源行号盘点、语义去重；不能以不同参数的同一路径强行合并 |
| Rust 常量/OnceLock SvgIcon | 注册包 + 共享 IconRef | 首先确认来源语义；业务类型到图标映射留在展示适配层 |
| TreeNodeIcon / ActivityIcon / Collapse SVG模式 | 统一 IconRef + IconPresentation | Tree 箭头单独槽；虚拟行用公共绘制函数，不强制创建海量子 Widget |
| ImageHandle 图标引用 | IconRef；资源层解析临时 owner-checked handle | 普通图片/NineSlice 保持原语义 |
| math SVG/UiMesh API | cell_graphics 的正式 API | 同一提交切换所有编译调用方；EUI 可限期上层 re-export |

### I3 必须一同完成的图集保护

先增加受检插入、物理尺寸上限、图标内容去重、padding 与边缘扩展、atlas owner 验证，
再把大量 SVG 变体导入 atlas。当前单调增长 atlas 的 CPU LRU 不能释放 GPU 空间；
首版硬限与 fallback 必须真实生效。后续回收/重排单列实现并保留旧帧采样版本，
不得让一个窗口消费 dirty 后另一个窗口错过上传。

## 4. 三维线

| 阶段 | 范围 | 验收结果 |
| --- | --- | --- |
| D0 数据所有权与格式 | scene_editor Scene/Prefab 内核、math Mesh3d；确定 Cell Model/Material/Texture/rig/clip schema | 现有 Scene/Prefab v1 字节、ID、domain key、复制与 Undo 不变；没有第二 Scene 或第二 Catalog |
| D1 静态导入/展示闭环 | glTF/GLB importer、原子候选资产批次、Model 子资源、material/texture adapters、Prefab resolver、Render CPU数据消费 | 导入 → 资源/子资源 → Prefab实例 → 场景保存重开 → 正确显示；来源映射从首次导入保留 |
| D2 3D动画闭环 | skeletal 从 animation 迁入 cell_3d，glTF 动画并入同次导入；完整层级/skin/clip/morph | STEP/LINEAR/CUBICSPLINE、非joint祖先、非单位mesh变换、两个实例独立播放、非循环停末帧 |
| D3 重导入与引用升级 | 来源映射、三方差异、override、稳定 material slot/skin 引用 | 节点重排/改名不换对象身份；歧义/删除显式处理；失败保留旧成功版本；schema 升级可迁移恢复 |
| D4 场景与蓝图执行 | HostCall/节点 schema/编译、类型化引用、BlueprintBehaviour、SceneRuntimePort、Play/Stop | 场景可挂蓝图，Self/实例绑定正确；移动/显隐/生成/动画节点工作；Stop 不污染作者文档 |
| D5 DCC 来源桥 | Blender 自动导出；Unity Editor 静态与动画导出；版本/能力配置 | 指定来源样例与基准 glTF 的 Cell 语义一致；材质/动画损失报告可审阅；重导入保留 ID |
| D6 生成与加工 | 参数化资源、校验/schema工具、缩略图、mip/压缩/LOD；高级能力按需 | 同参数/seed/工具版本可复现；生成走相同格式/事务；运行产物可删除重建 |

D4 的基础 Transform/显隐闭环可在 D1 后提前做，Animation.Play 等等待 D2；
D5 的静态 Blender 样例可在 D1 期间先用手动导出验证。D3 自动重导入依赖从 D1 开始
保留来源数据，不能先随意分配子身份后再补。

### D1 必须补齐的事务与 Prefab 能力

- 扩展通用领域无关的资产批次 prepare/apply API，支持候选资源、多个 blob、依赖、
  稳定子资源映射及旧版本前置条件。三维适配器不能构造私有 PreparedProjectCommand，
  也不能分多次 ImportFiles/ReplaceAssetContent 冒充原子三维导入。
- Model/Material/Texture/Animation adapters 提供 schema 验证、引用枚举、Diff 和迁移入口；
  db 中存在 AssetKind 不代表这些领域能力已经完成。
- Prefab resolver 在当前单根/非嵌套范围内解析定义、应用支持的覆盖并投影实例；
  身份映射含 SceneInstance 和 PrefabInstancePath，不能只按定义 EntityId。
- 动画进入 D2 前，来源中的 morph/skin/动画按准入 profile 拒绝或显式静态烘焙并报告，
  不自动丢弃后宣称导入完整。

### D4 是一个明确的扩展工作包

当前固定 NodeKind/NodeTemplate 不支持直接外部注册执行逻辑。先完成通用宿主操作与
可视编译映射，定义副作用、状态查询缓存、异步恢复/取消和输入资源预算。
Value::Object(String) 升级为受检外部引用时要保留作者绑定与运行句柄差异。

然后迁移 Scene/Prefab schema 加入 BlueprintBehaviour，声明 Blueprint AssetId、
初始参数、Self/外部对象绑定和生命周期，纳入项目依赖与删除保护。
运行时每个行为实例拥有独立 ExecutionContext；Stop/Destroy 后回来的异步任务必须失效。
通用 Blueprint 不引入 EUI/Render/三维资产依赖，桥接层注册具体场景行为。

### 三维代码迁移表

| 当前位置 | 目标 | 兼容/删除条件 |
| --- | --- | --- |
| scene_editor 文档/ID/Prefab 内核 | cell_3d::document | scene_editor 向下 re-export 合法；原schema/语义域先不变 |
| scene_editor Project/语义适配 | 留 scene_editor | 改为消费 cell_3d；项目不反依赖三维 |
| math::Mesh3d/Material/Texture | cell_3d mesh/asset/material/texture | 旧简化类型只作迁移输入，不能直接宣称完整中间格式 |
| math OBJ/glTF I/O | cell_3d_tools 的 codec/import | 字节与 resolver 入口替代隐式文件访问；宿主 convenience 在外层 |
| animation::skeletal | cell_3d::rig/animation | 保留通用 animation；不得反向 re-export 形成环 |
| animation glTF + render glTF读取/修复 | 统一 cell_3d_tools importer | 规范化数据能被正式预览消费后删除重复读取 |
| render CPU材质参数/源纹理引用 | cell_3d 材质语义与规范资源引用 | GPU uniform、shader/纹理创建仍在 render |
| render SceneGraph/GPU model | 运行投影/Render 私有数据 | 不作为持久 Scene/Prefab；正式消费者完成后再清理旧演示路径 |
| eui Widget层级 glTF快照 | 仍归 eui::export | UI层级诊断不是三维作者资源；可复用编码工具，不倒置依赖 |

## 5. 验证矩阵

实施前使用仓库[环境与验证入口](validation-matrix.md)，EUI 构建先验证 LFS 资源。
Cargo 使用锁定工具链和 `--locked`。下面新包命令仅在对应 crate 已创建后运行。

| 层 | 验证内容 |
| --- | --- |
| 文档/依赖 | check_docs、workspace_dependencies 政策/生成图、diff --check；新增 normal/dev/build/target 边都有理由 |
| math/graphics/icons | 几何性质与审计反例、源文件能力、注册冲突/alias/失效、raster alpha、矢量孔洞/AA/误差预算 |
| EUI/Render | 受影响包与调用方；图层顺序、glyph/image混合、atlas版本/增长、多Renderer、缺失和超限 |
| 三维数据/项目 | schema roundtrip、来源/局部ID、引用类型、完整Diff、原子导入、故障注入、Undo/保存/重开 |
| 动画/场景/蓝图 | 完整层级、插值/末帧/morph/蒙皮、多实例、Prefab展开、HostCall副作用与取消、Play不回写作者态 |
| 格式/来源 | glTF规范样本与Validator；Blender/Unity指定工具版本的真实导出；Loss report 与预期一致 |
| 平台 | 共享库 wasm check；macOS优先实际运行，Web验证资源获取/首帧/交互；Windows单列真实门禁 |
| 视觉 | 原色/单色、细线/孔洞/非正方形、DPR、Light/Dark、alpha边缘、缩放；PBR/法线/蒙皮/双实例与源参考对照 |
| 性能 | 同fixture记录冷加载、热命中、CPU mesh/raster、GPU上传字节、内存上限；不以draw call计数冒充GPU耗时 |

示意命令：

```bash
python3 scripts/check_environment.py
python3 scripts/check_docs.py
python3 scripts/workspace_dependencies.py --check
cargo fmt --all -- --check
cargo test --locked -p cell_graphics -p cell_icons -p eui -p eui_components -p render
cargo test --locked -p cell_3d -p cell_3d_tools -p scene_editor -p cell_project -p blueprint -p blueprint_editor
cargo check --locked -p cell_graphics -p cell_icons -p cell_3d --target wasm32-unknown-unknown
git diff --check
```

每批按实际影响面选择测试。全工作区/all-targets 门禁在所有权迁移批与最终整合时运行；
不把当前某包已有失败算作新改动结果，也不在完成必要门禁后反复扩大测试。

## 6. 风险、回退与交付

- **视觉变化**：修正 SVG fill/shape/arc 会改变旧错误画面；使用源 SVG 语义及已批准设计作基准，
  逐资源核对，不能拿“像以前的 bug”作为保真目标。
- **依赖环/构建膨胀**：禁止 math/animation 对新上层库 re-export；DCC/codec/CLI feature
  不进入 EUI 默认依赖；三维 ID 复用现有 db 类型的成本单列后续抽取决策。
- **格式迁移**：源码所有权迁移可单独回退；新schema用版本化 migrate，旧格式支持/备份策略明确。
  已写新格式后不能简单回滚二进制并假定旧程序能读；先在临时项目演练再开放写入。
- **重新导入错绑**：遇到不可靠来源身份时保留上次成功资源并产生冲突，不自动按名字重绑。
- **运行数据混版**：Model/skin/clip/材质及其依赖按一致快照切换，旧GPU资源等帧不再引用后释放。
- **外部转换损失**：复杂材质、约束、行为、模拟逐项 unsupported/baked/approximated 报告，
  不把第三方工具成功退出当视觉/行为一致。

每阶段交付：范围/提交、数据与API变化、自动检查日志、实际运行结果、视觉证据、未验证平台。
本次审计和方案文件本身不是任何阶段的实现完成证明。
