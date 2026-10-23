# 项目历史的无损精简

## 问题与范围

Parabola 课件的当前 UI 正文约 2.07 MiB，但旧 publication 恢复历史、重复目录和正文快照
使项目达到约 2.47 GB。具体旧记录包含全文语义 Diff、反复内嵌的 Undo seed，及一条把
`ReplaceAssetContent` 调试字节数组写进 revision message 的超长说明。

本轮不删除版本、撤销／重做记录、恢复帧或资源，也不改作者格式、ID、引用或 Head。
旧历史说明保留原字节，避免改变既有版本身份；正式生成器改用短操作标签，新 Project
Command 的 label 与 merge_key 各限制 1024 UTF-8 字节，超限拒绝而非静默截断。

## 存储合同

仅 `.cell/publication/objects` 私有 CAS 允许使用 `CELLOBZ1` 有界 zlib 物理表示。
对象名、BlobId、引用长度和内容校验仍基于完整解压后字节，`.cell/objects` 资源 CAS 和
Content 文件保持原样。小对象和压缩无收益对象仍原样保存。读取先核 legacy raw 摘要，
再尝试新封装，因此 raw 正文即使恰以魔数开头也兼容。

共享 codec 位于 db 的元数据层，供 db 受管 Catalog 打开和 Project publication 共同使用；
Storage Port 仍只理解字节。读取检查物理和解码预算、声明长度、真实长度、摘要及尾部数据。
普通逻辑对象最多 512 MiB，项目 header/Catalog 保持 64 MiB 限额；有界调用继续使用
调用方更小的长度、取消及预算，不通过压缩降低逻辑计费。

新 reader 能读旧 raw 与压缩混合对象；**旧 binary 不能读新物理编码**。
迁移前必须完整备份并部署本轮 reader。回退需要恢复完整备份，不能只切回旧 binary。

## 维护入口与安全步骤

```sh
cargo build --locked -p cell_project --example compact_project
cargo run --locked -p cell_project --example compact_project -- /absolute/BackedUp.cell \
  --expect-manifest /absolute/backup-manifest.json
```

[维护示例](../../project/examples/compact_project.rs) 取得原生 Project writer lease，逐对象检查
健康和 heartbeat；可选 `--expect-manifest` 在取得租约后按备份清单复核全部逻辑字节，
原件维护必须使用该选项，防止备份后已发生作者修改。随后调用 `ProjectPublisher::compact_objects`。它只做物理编码，不形成作者命令，
不分配项目／资源／版本身份，不改变 Undo 边界，不提供历史删除能力。

入口、每次替换之前及结束核对确切 Head，并拒绝未决 publication intent。
每对象使用 Storage 原子替换、读回验证；中断或失败后已完成对象和未处理 raw 对象仍可
由新版共同读取。不存在必须全批完成才能解释的中间格式。

原项目流程为：

1. 全项目逐文件 SHA-256 盘点、完整复制、备份 hash 及原件再读核对；发现变化即停止。
2. 在副本执行维护，独立解码逐个比较备份原始 hash；非 publication 文件逐字节一致。
3. 另建 QA 副本，通过正式 Session 验证保存、冷开、Undo／Redo 和显式恢复，GUI 验证独立记录。
4. 确认新版 reader 可用、原件没有写会话，重新核对原件 hash；对原路径取得现有写租约，
   执行同一维护，再核对全部逻辑字节。不把包含 QA 编辑的副本覆盖用户作品。
5. 保留旧格式完整备份和原始报告，失败停止，不盲重试未知作者写入。

## 减少未来冗余

[增量作者正文](../../project/docs/session-incremental-authoring.md) 的共享 Blueprint Adapter
对无折叠组且只改变节点位置的 AutoArrange／Align／Distribute，先用现有纯 reducer 验证，
然后复用既有 `nodes_move` typed delta。涉及注释、分组、路由或其它持久字段时继续完整回退。
含 Plot 绑定的 UI 只为几何移动开放 typed shell，函数绑定相关的其它修改仍走原 owning
Adapter 校验；重放同样限制 delta 形态，不能用恢复绕过该边界。

## 验证语义

默认底层 Desktop 冷开本来不自动恢复会话 Undo 栈，本轮不更改此产品合同。
分别验证新会话内完整 Undo／Redo、Preserve 与 Checkpoint 保存、冷开正文一致，以及
显式 recovery candidate 恢复旧 seed／frame 后的 Undo／Redo。
逻辑对象逐字节等价证明物理迁移保留全部旧历史，并不冒充 GUI 自动恢复了撤销栈。

验证入口包括 Project/db codec、损坏与预算、原子失败、旧 raw 的 Desktop 迁移与历史恢复、
Blueprint 组织小 Diff，以及真实 Parabola 含 Plot 文档的正反变换回归。
Native 应用、Computer Use、wasm 编译与自动测试分别记录，编译不替代实际操作。

## Parabola 本轮证据

2026-10-23，源码基线 `d3292e8b`，在实际课件副本执行无损迁移。
完整备份先后对原件与复制件的 222 个文件逐一比较 SHA-256。
publication 共 158 个对象，其中 104 个重编码：2,415,146,085 → 188,514,944 字节；
项目总量 2,465,382,770 → 238,751,629 字节，约减少 90.3%。
独立 Python zlib 解码后的每个原始 hash、Head 和 Content 均精确一致。

自动测试与 Computer Use 由 GPT-6.1 sol low 独立执行：

- Project/db 全包 523 项通过、0 失败、2 项忽略，含新旧 codec、畸形/预算、故障注入和恢复。
- Blueprint Project 会话 18 项通过，UI Project 会话与 Plot 11 项通过；组织小 Diff 与读取
  真实含 Plot 课件的正反变换另行通过。
- db/Project/Blueprint/UI 的 wasm 检查通过；实际精简副本正式 Desktop 只读打开成功，Head 不变。
- 错误备份清单拒绝且全部物理 hash 不变；正确清单再次精简 rewritten=0，物理 hash 不变。
- Native QA 副本：标题字段确认、Undo、Redo、保存、正常退出、冷开保存值、新会话 Undo/Redo，
  运行窗口实际显示曲线、根与顶点。3930 个持久 ID 保持一致，唯一作者差异为验收标题。
- 另一个真实 Recovery 副本：原 3 段日志提示、恢复、Undo/Redo、保存、正常退出、冷开无恢复
  提示、原课件标题及 Clean 状态。保存后作者 JSON 与纯候选完全一致，身份集保持。

早期尝试的 Recovery 手工复制包空窗被单列为失败尝试；后来使用显式启动路径与隔离用户目录
完成实际恢复和正常退出。运行测试界面的交点式点击一次超时，不计为该交互的通过证据，
也不将曲线截图扩大为本轮未改控件的全功能验收。

本机完整备份、逻辑验证清单、原始日志、独立 QA 报告及应用包均在
`/Volumes/App/codex/cell-project-compaction`，不作为源码运行依赖。

原路径维护随后以真实备份清单保护、正式 writer lease 执行成功；原件也为
238,751,629 字节、222 文件、104 个压缩对象。独立解码与备份原 SHA 逐一一致，
Head、Content 和全部旧恢复旁车字节保持，未将任何 QA 作者编辑带回原件。
最终正式 Desktop ReadOnly 对实际原路径冷开通过：ProjectId 与 revision 26 保持，
前后 222 文件物理 SHA 完全一致，changed_paths 为空；没有恢复或改写原件的旧旁车。
