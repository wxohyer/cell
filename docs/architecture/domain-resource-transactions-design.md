# 领域正文与精确依赖的统一资源事务

2026-11-01，实施基线 `87a56099`。按用户“先完成主要核心框架，业务细节下放”的要求，
本片只补 Project 通用事务接缝，以中立 Adapter 验证；不增加 Blueprint 业务节点规则。
该设计已对照现有格式审查，复用当前 Reference v4，不增加 effect 变体、持久字段、
角色、第二会话或旧格式兼容。

实施状态：通用 producer、权限及恢复接线已完成，正式中立 Native／Web、多角色来源、
N/M／Unknown、新PID可写恢复及普通SDK回归已通过，见
[阶段证据](https://github.com/wxohyer/cell/blob/41343e6c11923e351eaba16f63021bcdcfe09c79/docs/evidence/domain-resource-transactions-2026-11-01/README.md)。本片不交付具体
Blueprint 创建业务；后续域实现消费该通用接缝。

## 范围与入口

现有纯 Domain delta 适合普通字段／移动，却不包含 Catalog 前后态。首次引用、改绑或
移除精确来源必须同时更新正文、Catalog 依赖和 pin 闭包，不能只改 Working 或预置依赖。

复用 `ProjectCommand::ApplySemanticAction`。Adapter 显式声明依赖结构动作，并提供
原预算下可检查的上界、来源需求和准备结果；Project 经原资源准备/finalizer产生一次
`ApplyResourceTopology`，原 Session 安装一次作者事务。普通 Domain 动作继续原增量
路径，不以 typed 失败触发 Full fallback，不按业务库名或节点名选择机制。

限定一个既有 owner：身份、kind、路径不变；新来源是本项目已存在的精确 revision。
不顺带支持新资源分配、floating/未保存来源或辅助文件修改。受影响正文允许一次
有界 Full image，其成本必须真实预付；后续业务的局部创建计划再接同一框架。

## 持久映射与恢复

| 事实 | 现有承载／校验 |
| --- | --- |
| 原 CID、principal、动作、source cursor | `Entry.origin` 的原 Author request；提交与重演使用同一上下文 |
| 原作者／目录／资源来源 | `FrozenResourceSource`、before metadata 根和 before owners；before image 必须有 source membership |
| 新正文 | `ResourceImageProof` 的 Full body／semantic digest；由原请求重演核 canonical、revision 与确定性 ImageId |
| 前后依赖 | before／after Catalog 根；从合法新 root 的 `referenced_assets` 得出准确 `domain:{domain}` 边 |
| 精确来源与多角色 | 冻结 Catalog 的 revision/blob，加通用 pin resolver；新 root 重算完整 pin 闭包，不能复制旧 pins |
| 正反变化 | 原 forward/reverse Diff；提交、Undo/Redo、cold 核对相同完整修改 |
| 资源分配 | `allocation=None`，因为 owner 已存在；领域内部身份仍由原 CID/source 确定性产生 |

existing-owner 的新 after image 本来不在 before source 中，不能把它作为旧来源直接
通过，也不能因此一律拒绝。只允许原请求重演所得的唯一目标，重算 body、codec、
`before_revision+1` 和 `resource_image_id`；before/source 的原 membership 不放松。
`source_content/output_content` 保持其 Copy 职责，不用于隐藏新动作载荷。

Saved、历史、ledger、尾部 replay 继续现有 ResourceTopology 分支。未知完成沿原任务
核实，不能重发逻辑动作。新正文与既有 owner auxiliary 的兼容性须在接受前核验，
不能仅沿用旧 blob 元数据。

## 预算与权限

- 来源发现和执行前先用原 Budget 支付声明上界；限制实际输入、输出、Diff、引用数量，
  元数据复制、读取、解析、canonical 与 pin 闭包均计入，不提高原配额。
- 新 Full 的 canonical admission 来自该动作有界计划，不用 `None → 文档最大值`。
- 既有 owner 正文变更要求 `project.domain.edit`，保持原 action lane 不额外要求
  owner 的 `asset.view`；真正读取的精确依赖另外要求 `asset.view`。
- 正反历史的最低权限完整推导，不能以旧 entry 曾获授权绕过当前撤权；创建、删除和
  Restore 的原权限不因本片扩大。

## 中立退出门

中立资源 A 无引用，命令更新正文并绑定 B@r1；B 保存 r2 后 A 仍为 r1，显式改绑、
移除、Undo/Redo 恢复准确正文／依赖／pins。每个确认只产生一次事务。缺来源、错误
身份/kind/revision、撤权、篡改 auxiliary 或超预算不产生半态；cold 对坏 after body、
ImageId、revision、Catalog 依赖和不足 pin 闭包必须拒绝。

正式 Native/Web Provider 保存、冷开及 N/M／Unknown 与原动作交错历史分别验收。
普通 typed 动作仍产生原 Domain effect，既有资源生命周期不退化。
本片通过后只称 Project 通用事务骨干完成，不称 Blueprint SDK 创建或整个存储工程完成。
