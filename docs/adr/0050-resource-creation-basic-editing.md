# ADR-0050：普通资源创建与基础编辑复用现有项目权威

- 状态：Accepted，2026-10-29，用户明确选择“创建及基础编辑闭环”。
- 基线：`59b2f13a26f5e6c4bf791035bdb72feca3e4709e`。
- 实施和实际门禁见[交付记录](https://github.com/wxohyer/cell/blob/92fdd4a8417a2a6cf4fa816f6df1a68f6a500772/docs/development/resource-creation-basic-editing.md)。

## 范围与分阶段接入

复用现有五类模板：Blueprint、UI、Scene、Prefab、RenderRecipe。文件菜单与资源
浏览器使用同一创建意图，均经 `ProjectCommand::CreateAsset`；不新增 GUI 专属工厂、
写入、保存或历史。模型、纹理、动画、音频、图像、外部函数包等保留正式导入路径。

先成组扩展有界多 owner 创建／复制／路径／历史／选存／保存证明与冷加载，再为各
领域补 canonical、确定性初始工厂上界和真正 owning root，最后接基础编辑及界面。
验证同一默认项目创建五类及重复类型，不用每类另开项目掩盖旧两资源限制。

## 项目共享边界

本阶段 active owner 上限为 16，依据现有 Index 单 leaf 容量与 complete-table 证明，
不借此开放多层索引全集证明。来源和目标各最多 16，Saved 稀疏差集可到 32；
selection 先删后加，最终物理集合仍最多 16。known identity 仍受 2048 上界及原字节／
工作量预算约束，跨资源依赖拓扑保持原限制。

拓扑准备如需更多 metadata visits，只在捕获阶段从同一原 cold job 的 history 余量
一次分配；总池守恒，不提高全局 Hot、Cold 或字节预算，不失败后重新充值。
相同 leaf 已完整核验的事实可在同一作用域复用，但不跳过实际对象、角色、身份、
key/value/path 和完整集合校验，不新增缓存权威。

长历史冷恢复按实际复制结构预留受控 native 费用。完整 Catalog clone 使用固定工具链
容器结构和全部堆字段的闭合上界；承担反序列化费用的调用点仍保留原保守预留。
归档恢复按实际输出的墓碑、ID、路径、依赖、入口和正文引用计费，不把没有复制的
完整资源记录当作新分配。完整编码上限、规范化审计、工作量和全局预算均保留；
该计费不等同于操作系统 RSS 或任意分配器内存沙箱。

## 领域与输入合同

UI 保留原 typed 属性快路，结构操作复用原 owning root 和 reducer；Scene／Prefab
允许无 Blueprint 附件的普通 typed root，原 embedded 路径继续委派；Recipe 使用其
原小正文 codec。完整结构增量冻结请求及 canonical 前后像，冷准入、正向和 Undo
均重放同一个正式 reducer并精确比较，不接受任意前后像。

正式结构分配的 Widget／Entity／Component ID 包含 request、owner、实际作者修订及
角色；新修订不复用退休身份。Prefab 保留唯一根，通用空间视图的缺省创建容器映射
到正式根 Entity 入口，不开放第二根或伪装成 Scene 文档。

No-op 不能只信空 Diff；沿原语义验证，并使用 typed 局部判断或绑定当前不可变 root
的有界私有 witness。验证 hook 不编码正文，临时 proof 不进入历史。

创建能力按 kind 经原 Session 查询，不调用工厂、读正文或分配 ID。界面未知能力
关闭入口；最终命令仍复核权限、来源、路径、容量、工厂及预算。资源正文、事务、
Undo/Redo、Revision 和发布结果继续由唯一 ProjectSession 拥有。

新资源和目录变更沿原“保存项目”发布；已发布资源才可独立保存。不能把一次 UI
选存偷偷扩大成 SaveAll，也不能把明确 Unsupported 或已结算详情过期误报为冲突。

## 格式与交付限制

不迁移作者正文或项目格式；新 typed delta 使用严格新变体，旧 decoder 遇未知变体
应拒绝。声明操作仅限实际 resident producer，不能将旧完整 schema 全部标成可写。
本阶段不声称导入、跨资产引用或完整正常项目能力完成，`normal_project_ready` 保持 false。
