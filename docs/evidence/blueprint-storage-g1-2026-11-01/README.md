# G1 通用费用、外部 SDK 与内存作者状态验收

2026-11-01，`file-storage` 分支。构建基线为 `1160f260` 加本阶段源码；
正式 GUI／CLI 构建后只有 `cfg(test)` fixture 调整，生产代码保持冻结。
本记录关闭 G1 的限定 Native 交付门，不代表 600～700 节点长历史或整体存储改造完成。

## 实现与格式边界

- 默认数据、签名 shape 与 emit 共用真实来源；移除 Float、固定 Host／Plot 目录和手写 Pin 数量费用表。
- Pin 行的测量、构造、深拷贝、typed Native、JSON owning 与 pretty 排版分别计量；原 Array 256、原预算和 allocator 断言保持。
- 内层快照保留关系及 affordance 规范化，节点全排序延迟到 Program 出口；公开顺序不变，等价回归通过。
- 继续使用唯一 ProjectSession、Project Command、作者根和历史；没有 GUI 专用作者写入。
- 唯一当前 Reference v4 包含 ImportProof、精确依赖、多角色 Saved 与冷恢复闭包；不增加旧格式读取或迁移。Program1、working2、descriptor6、SemanticDiff2 保持各自当前版本。

## 实际验收

| 门 | 证据与结果 |
| --- | --- |
| 受影响单元回归 | Semantics 4、Pin 8、raw 2、growth 1、signature metrics 6、cache budget 5、pin type／signature projection 各 1，共 28 项通过 |
| 原预算与身份边界 | Pin birth budget 5 项通过，包含原 0／1／256、hostile before-image、合法 tuple 表示与完整逆向；256 的 prepare／transition、receipt 与 allocator 门通过 |
| 真实 SDK 项目 | 正式导入、公共字段与参数、完整作者／Diff、Undo/Redo、Saved、新 OS PID 继续编辑通过；父 94624、子 94627 |
| 正式产品 | 默认 Cell Editor 编译、macOS helper 签名与摘要绑定、GUI 包、匹配 runtime CLI 均通过 |
| 回执逻辑 | 两条 Accepted／Unknown／显式 Save 回归通过；使用只读测试 profile，不代表生产 HDR Reference profile 已接入 |
| Web | 默认 Cell Editor 的 wasm32 编译通过；本轮没有真实 Web GUI／guest 运行 |
| 通用检查 | fmt、文档、diff 检查通过。格式完整自测及后续稳定源码影响补验分别保留，不拼成同一个源码窗口 |

实际外部包是未预置的 `affine_mix(left, right, weight; gain)`，输入为 2、10、0.25。
GUI 首次物理运行输出 `SDK affine=4`。gain 确认为 2 后，作者 cursor 34、Saved 只到 33，
新运行精确输出 `SDK affine=8`；运行前后未保存状态不变，三次 Run 均为零诊断、零丢弃。
原始记录为 [首次运行](run4-observe.json)、[未保存运行](run8-observe.json)、
[运行前状态](gain2-status.json)及[运行后状态](post-run8-status.json)。

GUI 完成 Title、Enabled、Move、gain、撤销与重做。五次实际编辑的 CAS 历史分别是
NodeDelta／MoveBatch，均经 `ApplySemanticAction`，没有 DomainFull fallback。
Undo/Redo 的实际 Diff 与原 entry 的 reverse／forward Diff 逐项一致，详见
[只读历史与路径证明](actual-history-path-proof.json)。

首 GUI PID 95168 保存后退出 0；新 PID 95881 冷开时完整 attachment、节点／Pin、连接、
精确包来源相同，gain 为 2，再次运行输出 8 后退出 0。最终保存和冷开都为 publication 15、
cursor／saved-through 38；最终保存回执和实际历史树均为 undo 17／redo 0。
见[保存状态](final-status.json)、[冷开状态](cold-status.json)、
[冷开运行](cold-run-observe.json)及[冷开画面](cold.jpg)。源 fixture 407 文件保持不变，
见[克隆核验](final-clone-verification.json)。

Draft 更新时曾查询完整作者，字节与 cursor 27 均不变；Escape 回显 1，随后确认 Title
只前进一个 cursor。取消后没有独立再取作者快照，保留这一观察边界。保存完成有正式
请求、持久回执与冷开证明，不凭 Cmd+S 单独推断此前后台发布的时机。

## 收据与复验

[结构化总收据](receipt.json)记录包／程序摘要、运行 ID、作者来源、历史对象引用及本目录
证据文件摘要。完整构建日志和源码窗口位于本机任务目录
`/Volumes/App/codex/cell-blueprint-storage-700-20261030/s1c-20261101/generic-redesign`，
包含 `qa-g1-final-scope`、`qa-g1-callers-precheck`、`qa-g1-hdr-fourth`、
`qa-g1-wasm-final`、`final-format` 和 `gui-final`。构建缓存、应用包及 `.cell` 项目不提交仓库。

外部 SDK 父测试为显式 ignored 门，需要该任务目录中的真实 `sdk-fixture/affine.cellfn`：

```sh
CELL_GENERIC_SDK_ROOT=/Volumes/App/codex/cell-blueprint-storage-700-20261030/s1c-20261101/generic-redesign/acceptance \
cargo +1.99.0 test --locked -j1 -p blueprint_editor --features memory-first-authoring \
  --test generic_sdk_reference generic_sdk_reference_save_new_process \
  -- --ignored --exact --nocapture --test-threads=1
```

本阶段不关闭 S2 慢盘／连续输入完整矩阵、S3-P 正常 CAS 写入默认完整回读、S3-D 持久页与
600／700 长历史冷恢复、S4 安全回收。生产 HDR Reference profile 也未在此交付。
