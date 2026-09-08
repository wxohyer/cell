# D2i 稳定材质绑定实施方案

状态：D2i-1/2/3 实现与自动化回归完成；D2i-4 原生运行、视觉及 Metal/Chrome GPU 计量通过，
实际 Web 页面因管理策略校验阻断，完整退出门禁待验。
见[协议](../../project/docs/domain-relations.md)、[v2 格式](../../three_d/docs/material-bindings-v2.md)及
[最新验证证据](evidence/three-d-d2i-4-2026-09-09/README.md)。
初始代码审计基线 `c534e69`，D2h Mac 验收记录提交 `825d740`。
三维 Adapter 已启用关系校验；Scene/Prefab v2 显式迁移至 epoch 5 后可使用材质绑定界面与预览。
本批只操作隔离 demo；最终属性区、重开后的精确版本固定与独立只读窗口均已实际复验。
上位范围见[三维实施计划 D2](three-d-implementation-plan.md)，
已完成能力见[实施进度](three-d-implementation-progress.md)。

## 目标与范围

在正式 Cell Editor 中替换一个 Scene 对象的材质，其他共享同一 Model 的实例保持原样。
支持继承、指定 Material 和明确无材质三种状态；保存、撤销、复制和重开保持相同语义。
绑定采用完整稳定身份，模型槽重排不得改变绑定目标，删除目标不得误绑到新的对象。

本批覆盖静态 MeshRenderer 和单根、非嵌套 Prefab。Model/Material/Texture 描述仍为 v1；
Scene/Prefab 新绑定需要显式 v2。SkinnedMeshRenderer、任意属性路径覆盖、Prefab variants、
重导入 UI 和 PBR 仍属于各自后续批次，不借本次迁移扩大支持声明。

## 初始审计的正式入口与缺口

| 当前入口 | 已有保障 | 本次需要补充 |
| --- | --- | --- |
| `three_d/src/document/scene.rs`、`prefab.rs` | Scene/Prefab v1、稳定实体/组件 ID | 稳定槽绑定、明确版本分派和本地不变量 |
| `scene_editor/src/project_adapter.rs`、`prefab.rs` | Scene/Prefab 语义投影、Action、确定性复制 | 新字段的 Diff、引用枚举、迁移和复制 |
| `project/src/domain.rs` | 单文档验证、引用种类/版本、迁移与复制钩子 | 有预算的跨资源描述读取与领域关系验证 |
| `project/src/history.rs`、`import_prepare.rs` | 完整候选变更、权限、Head、原子发布 | 校验完整候选图及受影响的未修改引用方 |
| `project/src/domain_query.rs`、`author_read.rs` | 作者文档读取、版本/权限验证 | 重开采用与提交相同的关系不变量 |
| `project/src/publication.rs` | 发布对象校验和恢复 | 纳入关系校验读取的旧描述对象及版本屏障 |

设计审计时 `ProjectDomainAdapter::validate_commit` 只获得单份文档字节；
`referenced_assets` 的元数据检查不验证 Model 的 LocalId 或 Prefab Definition 的成员归属。
D2i-1 已补充独立的 opt-in 关系协议，D2i-2 已接入三维成员校验；不能只在 Scene UI
helper 中检查目标，否则无法保证通过保存的文档在重开时仍成立。

## 绑定身份与版本迁移

复用现有类型化 ID 与 `AssetRef`，不新增项目级 Scene 实体身份协议。

| 位置 | 稳定目标 | 覆盖值 |
| --- | --- | --- |
| MeshRenderer | 所属 Model AssetId + material slot LocalId | `Option<AssetRef>`，必须为 Material |
| PrefabInstance | Definition Prefab AssetId + Definition EntityId + ComponentId + Model AssetId + slot LocalId | `Option<AssetRef>`，必须为 Material |

没有该目标记录表示继承；记录存在且值为空表示明确无材质。移除记录恢复继承。
同一组件内目标不得重复，Model 身份必须与 MeshRenderer 一致；实例绑定的 Definition
必须与当前 PrefabInstance 一致。Definition 实体、组件及槽是否存在由跨资源校验确认。
首期不展开嵌套实例路径。Material 可以保留外部精确 revision 引用，不能丢弃 pin。

迁移规则：

1. 保留现有 Scene v1 常量、新建默认值及固定字节夹具。新增字段在为空时不序列化；
   新编解码器必须拒绝 v1 携带非空新绑定，新绑定只能编码为 v2。现存旧解码器仍会忽略
   未知字段，不能追溯改变其行为；旧客户端写入由下面的项目版本屏障阻止。
2. v2 使用独立稳定绑定字段；旧 `materials` 顺序数组和旧 `PrefabOverride` 列表必须为空。
   Prefab 外层版本与内嵌 Scene 版本同步，拒绝不一致组合。
3. v1 的这些旧字段均为空时，可确定性升级到 v2，实体、组件、Model/槽 ID 不改变；
   重复迁移无操作。非空旧数组和字符串路径没有可靠槽映射，保留 v1 并拒绝猜测迁移。
4. 复用 `prepare_domain_migration` / `apply_domain_migration` 的保存基线、草稿、备份、
   新 Revision 和历史屏障；不在打开项目时批量重写文档。迁移失败保留原字节与已保存修改。
5. Scene 根语义投影纳入 `schema_version`，新绑定纳入组件投影及引用枚举；
   Diff 必须描述实际版本与绑定变化，删除保护覆盖新增 Material 引用。

旧客户端限制也必须解决：仅 Scene v2 拒绝旧读取还不够，旧客户端仍可能修改 Model v1，
绕过新增的入边关系校验。D2i-2 已增加项目 epoch 5 屏障；初始版本只接受 2–4，
epoch 4 不代表本协议。采用 v2 的项目复用正式迁移及发布恢复流程显式升级，
未采用新绑定的项目不自动升级。迁移 intent schema 3 固定 target_epoch=5，第一条屏障
Journal 的 after Head 已为 5；恢复拒绝目标版本错误或版本降低。旧客户端范围检查的
冻结回归与故障边界测试见本批证据，不将其表述为实际运行旧应用的验收。

## Project 通用关系校验

`cell_project` 只编排资源身份、授权、版本和字节读取。领域 Adapter 声明有限的描述依赖，
接收已验证的只读描述集合并判断关系；Model LocalId、Definition entity/component 的解释
仍归 `cell_3d` / `scene_editor`。不向 Project 引入 3D 类型、UI 或渲染依赖。

校验采用完整候选状态，当前作者正文由候选提供；依赖必须按候选 Catalog 的保存 revision
或精确 pin 读取，与渲染快照一致，不能使用 Prefab 的未保存草稿替代保存 Definition。
依次读取候选 `new_objects`、摘要和长度确实匹配所选 revision 的候选正文、对象存储。
联合导入必须等全部 canonical 描述和 revision 完成后校验，不能依赖资源遍历顺序。

校验器累计描述字节、资源数、关系数及多跳深度，去重并检查取消。沿用已有读取权限、
摘要和长度检查；槽校验不加载几何或纹理数据块。预算不足明确拒绝整次候选变更。

校验结果包含已读取资产、revision、描述摘要与长度。准备时固定这些输入，应用时重查
权限、状态和 Head，并将这些对象纳入发布与恢复的 retained 校验；不能仅保护新对象。
描述在准备后遭替换时，应用拒绝且旧成功状态仍可恢复。

必须覆盖以下路径，之后才能开放 v2 写入口：

- Action、Save、ImportFiles、复制和外部修改接收：完成依赖后校验候选，dry-run 与应用一致。
- 候选图导入：完整图准备完毕后校验，使用尚未落盘的新对象。
- Undo/Redo：在恢复后的候选状态上验证，失败不移动历史游标。
- 作者文档读取及文档重开：返回正文前采用同一关系校验。
- Model 或保存 Prefab 改动：重验受影响的未修改 Scene，不能仅验证被写入的资源。
- 保存 baseline 与 dirty draft：两份根均受保护；旧引用索引缺失时进行有预算的保守扫描，
  不能把缺失索引解释为没有引用。

`ProjectSession::open` 当前在 Adapter 注册前完成，不具备全领域正文校验能力。
本批承诺文档读取和写入前校验；若增加“项目打开即全量领域验收”，须另设注册后的异步
激活入口并明确预算，不将现有 MetadataOnly 打开冒充该保证。

## 复制映射

继续使用 Project 已建立的完整 AssetId 映射和现有确定性 Scene/Prefab 复制公式。
目标 Prefab 的实体为 `Namespaced(Prefab').derive("entity/{旧EntityId}")`，组件为
`Namespaced(Prefab').derive("component/{旧ComponentId}")`。不能使用新建 Prefab 的
`prefab/root` 派生标签推算复制后的身份。

| 复制集合 | Definition 身份 | Model/槽目标 |
| --- | --- | --- |
| 仅 Scene | 保留外部 Prefab 及 Definition 实体/组件 | 保留外部 Model 与 slot |
| Scene + Prefab + Model | 查 AssetId 映射并按既有公式派生实体/组件 | 重映射 Model，保留 slot LocalId |
| Scene + Model，未复制 Prefab | 保留外部 Definition | 保留 Definition 使用的原 Model，不随独立 Model 副本换绑 |
| 仅 Prefab 或直接 MeshRenderer 所在文档 | 本文档身份按已有复制规则更新 | 与被复制的直接 Model 引用一致 |

Material 覆盖值单独使用资产映射。复制集合内的 pinned Material 引用继续明确拒绝：
现有 Adapter 不接收 Project 内部 revision 映射，不能捏造新 pin。集合外 pin 原样保留。
相同旧身份在保存基线与草稿中必须映射为相同新身份。

## 分批提交与退出门禁

| 批次 | 可审查产物 | 退出要求 |
| --- | --- | --- |
| D2i-1 项目关系校验（已完成） | 通用协议、候选/读取/发布/历史接入、预算与证据 | 小型测试领域与真实 IndexedDB 回归通过；尚不开放新绑定写入 |
| D2i-2 领域格式与迁移（已完成） | Scene/Prefab v2、纯校验、引用/Diff、复制、项目版本屏障 | v1 字节保持；迁移与恢复、错误目标、入边失效、pin 和联合复制回归通过 |
| D2i-3 快照与编辑（实现与自动化完成） | 继承/覆盖解析、正式 Action、沿用现有风格的属性区视觉稿与实现 | 单实例修改；Undo/Redo/保存/重开一致；资源删除保护有效 |
| D2i-4 完整验收（原生流程与 GPU 通过，Web 页面门禁待验） | [实际交互修复与共享资源计量](evidence/three-d-d2i-4-2026-09-09/README.md)；最终布局、重开精确 pin 与只读窗口已复验，Web 页面策略仍阻断 | 槽重排不换绑，材质修改不重传共享几何；如 Web 页面仍受阻则保留未通过状态 |

必要回归包括：联合导入顺序无关、保存 Definition 与草稿不同、重复/错属/不存在的目标、
更新 Model/Prefab 导致未修改 Scene 失效、旧索引缺失、两份正文的复制与 Undo/Redo、
准备后对象篡改、迁移中断和旧客户端拒绝。故障测试检查先前成功状态、历史与对象可达性。
来源身份回归还须覆盖槽删除、恢复和重导入时的 ID 复用；正式重导入写入口在 D5 接入时
必须承接该不变量，不能仅因候选图内同名 ID 存在就判定它仍是原槽。

Rust 批次使用锁定依赖，运行格式、受影响 crate 及调用方测试；共享代码增加 wasm 检查。
项目持久化修改按风险补 workspace 门禁，GUI 批次另行实际运行与视觉验收。
每批以一个可解释且可回退的边界提交，文档检查不代替格式、迁移、运行或视觉证据。

## 主要风险与处置

- 跨资源校验放在 UI 会漏过导入、历史和外部写入：先完成 Project 共用门禁。
- 校验使用草稿而渲染使用保存版本：固定保存依赖和精确 pin 的读取语义。
- 改 Model 后遗漏未修改 Scene：检查受影响入边及两份作者根，索引缺失不能跳过。
- v2 只升级 Scene 却允许旧 Project 写入者：先完成项目版本屏障，再开放绑定 Action。
- 按数组或名字猜测迁移：非空旧覆盖无明确映射时保留 v1，失败不改原文档。
- LocalId 被另一对象跨版本复用：当前 Model 校验只拒绝文档内重复 ID，关系存在性校验
  无法独自识别冒用原 ID 的新槽。继续由来源身份与历史规则保障不复用；本批稳定绑定保证
  以该规则成立为前提，不声称仅靠候选图验证就解决任意来源重导入的身份复用。
- 校验范围放大导致无界读取：累计预算、描述级读取和去重，不扫描几何/纹理块。
- 复制外部 Prefab 的绑定目标被独立 Model 副本带走：遵循 Definition 身份锚定规则。
