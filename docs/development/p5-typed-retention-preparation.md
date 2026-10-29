# P5-A typed retention 只读准备工具

本文记录 P5-A-prep1 的工具范围和可复核接口。共享合同已独立提交于 `9f878a84`；
登记绑定该候选的实际源码字节。当前是静态 inventory、明确缺口和显式 Native ObjectRef
字节探针，**不是完整 typed walker，不满足 P5-A 全部根退出门，不实现 P5-B/C**。
合同见[对象生存期](../architecture/project-object-liveness-contract.md)，阶段门见
[大文档实施计划](large-document-authoring-implementation-plan.md#7-p5根合同前置真实删除分阶段开放)。

## 所有权与固定边界

[工具](../../scripts/check_reference_liveness_inventory.py)和
[专用登记](../../scripts/data/reference-liveness-inventory.json)独立于现有 format baseline
checker，不调用生产 HistoryLedger，不修改 Project Core、项目 schema、retention 报告或
后端 remove。登记 JSON 是源码审计资料，不是项目文件格式或第二份作品权威。

所有结果固定 `root_coverage="BLOCKED"`、`deletion_authorized=false`。工具不输出
可删除、orphan、sweep 或 quarantine 集合，不扫描目录发现对象，不递归跟随探针中
读到的任何引用。Root coverage 的两个固定阻断原因是缺少统一 Session 根与 reader/
maintenance 协议，以及本工具没有实现 typed retained closure。未来完整阶段必须另行交付，
不能把本工具的 BLOCKED 字段改成通过来替代该阶段。

`inventory_status=PASS` 仅表示本轮显式登记与已审阅源码相同；`probe_status=PASS` 仅表示
被明确点名的文件原字节与 envelope 身份相符。它们不证明根完整、领域语义、canonical
重编码、独占快照、可回收字节、运行时生命周期或实际 IndexedDB。

## 静态登记

登记包含 22 Role，其中 `RawBody` 按 exact bytes 单列，21 个 typed 对象核 Envelope
身份；两种计数不矛盾。各 Role 登记正式名字、Rust variant、原上限、payload 名称、
使用上下文、证据源。边按用途解释：

- 当前 author、logical Saved、physical Saved、Archive、history、chooser、result 与
  latest Save proof 独立 union；ImageId 必须在所属 index/owner/codec/revision 中解析。
- Archive 保留 exact ImageRef，Saved canonical 由 immutable revision.content 锚定；
  不能按当前 ImageId 别名取旧字节，稀疏 Saved 不表示其它来源退休。
- membership 路径/value 的浅验证与 sibling 的弱承诺按 proof 用途解释，不能扩大整个
  witness header；其它 current 强路径也不能被它降级。
- 结果详情水位仅解除本结果用途的 Request/Diff，Terminal fact 与其它 history/WAL/
  latest proof 用途保留。最新 proof 真读直接 parent、原 Request、冻结 N 和 tail/M。
- HistoryLedger 的 baseline 信用、账内浅边、VerifiedRefs/Coverage 和 `new_objects`
  声明均不充当全局生存图或全量根证明。

登记同时列出 15 类已知或未知 holder：磁盘 HEAD/Intent、Runtime、accepted pending、
projection、flush flight、save flight、Unknown/晚完成、原创建恢复、import/staging、
Saved/history/Archive、pins、resident author lease、外部 readers、旧 retention 入口和
未来未登记来源。每项均保留 owner、状态、generation/ordinal、取得/移交、持久或 volatile、
后续 CAS 读取和缺口。`DOCUMENTED_ONLY` 只表示找到源码，不能解释为生产根枚举已接通；
`BLOCKED` 和 `UNKNOWN` 明确保留尚未闭合的政策、路径或消费者。该清单不声称全部根完整。

source binding 核**整份已审阅源文件的 SHA-256**和显式声明/行为 anchor，另外核 Role
闭集、顺序、登记字段及类型。整文件绑定刻意保守；它不是 Rust 语义解析器。文件、结构、
Role、版本或上下文任何漂移都会要求人工复核，即使只是无关源码调整也不能自动换 hash。
工具没有自动 refresh、approve 或 ignore 开关。后续 P4 manifest/page/chunk 出现时必须先
审阅所有者、边与消费者，再同步登记及工具支持；未知项不能默认作叶子继续。

## 显式 Native CAS 字节探针

路径来源为 `project/src/reference_format/codec.rs::read_raw` 调用的正式
`project/src/publication.rs::resource_object_path`：

```text
.cell/objects/{digest_hex 的前两位}/{完整 digest_hex}
```

探针只接受 ObjectRef 数组；每项必须恰有 `role/version/project/digest/length` 五字段。
version 必须是整数 1，length 必须为正整数，布尔值不能冒充整数。project 是 `project:`
加小写标准 UUID，digest 是 `blob:` 加 64 位小写 SHA-256。每个完整身份核原角色上限；
一批只能包含同一项目，相同 digest 的身份冲突拒绝。未知 role/version 拒绝，不解析任意
BlobId 字符串，也不读取 `.cell/publication/objects` 的旧私有编码来冒充 reference CAS。

在打开 CAS 前先对整批 object count、单对象 bytes、累计 bytes 准入；重复请求也重复计费。
默认上限为 1024 项、单项 64 MiB、合计 128 MiB。合法 RawBody 的生产上限大于默认探针
上限时，探针会拒绝；这不是生产格式失效。调用者可以显式给出有限数值预算。

路径每一级通过 descriptor-relative `O_NOFOLLOW` 打开，拒绝 project 根、父目录、分片
目录或对象路径上的 symlink，包括指向项目内文件的 symlink。只接普通文件，fstat 长度和
预算在分配/读取前核验；按有限块读到获准长度，末尾复核长度/mtime/ctime，并核 SHA-256。
同一文件探测期间改变则拒绝。该检查仍不是跨进程原子快照或维护屏障。

21 typed 对象额外要求 Envelope 恰有 `role/version/project/payload`，前三项与 ObjectRef
一致。JSON 任意层拒绝重复 key、NaN、Infinity、溢出到非有限浮点数和无效 UTF-8；
`RawBody` 完全保留原字节，不尝试解析。探针**不验证 payload 的领域结构/语义或正式
codec 的 canonical 重编码**，报告分别写 `payload_semantics=NOT_VALIDATED` 和
`canonical_encoding=NOT_VALIDATED`。这种浅字节证据不扩大任何生存边信用。

缺块、损坏、身份冲突、超预算、非普通文件、symlink、未知身份或读取变化均返回结构化
FAIL。已成功读出的部分记录可保留供诊断，但 FAIL 不能解释为部分根完成。Native 文件
结果固定 `backend=NATIVE_FILES_ONLY`，导出文件也不能写成真实 IndexedDB 在线验收。

## API 与报告

Python 标准库接口保持独立，供统一 QA 编写正负例：

```python
check_inventory(repo_root: Path, registry_path: Path | None = None) -> dict
probe_references(project_root: Path, references: list[dict], *,
                 max_objects=1024, max_object_bytes=64 * 1024 * 1024,
                 max_total_bytes=128 * 1024 * 1024) -> dict
loads_strict(text: str) -> Any
```

`check_inventory` 和 `probe_references` 对输入/IO/格式失败返回 FAIL 和
`blockers=[{"code": ..., "message": ...}]`；`loads_strict` 直接抛带 `code` 的
`InventoryError`。两类报告的固定覆盖原因单列 `coverage_blockers`。probe 对象记录包含
`identity/path/bytes_verified/envelope_verified`；RawBody 的 `envelope_verified=false`
表示该验证不适用，并非原字节失败。probe 顶层 `bytes_verified` 为实际已核字节总数。

CLI 将静态和可选探针合并，顶层保留 `inventory_status`、`cas_probe_status`
（`NOT_REQUESTED/PASS/FAIL`）、`blockers` 和固定覆盖边界。exit 0 只表示请求的准备检查
没有新错误；固定 BLOCKED 不因 exit 0 消失。输出不覆盖已有报告，且拒绝写进被探测项目。

```bash
python3 scripts/check_reference_liveness_inventory.py \
  --repo-root /Volumes/App/worktrees/86d3/Cell \
  --project-root /path/to/isolated-qa.cell \
  --refs-json /Volumes/App/codex/cell-p4-p6-prep-20261029/p5-a/explicit-refs.json \
  --max-objects 2 --max-object-bytes 1048576 --max-total-bytes 2097152 \
  --output /Volumes/App/codex/cell-p4-p6-prep-20261029/p5-a/inventory-report.json
```

例中项目路径是占位符；应使用本轮明确授权的隔离 QA 项目，不能遍历用户正式项目。
ObjectRef 应从已存在的真实 HEAD 明确选出 published_commit/checkpoint 等项写到新生成物
目录；不得改写旧项目或生成 writer。HEAD 前后相同仅作诊断。真实 smoke 的 QA 还需保存
原项目全部文件内容 hash 的 before/after 清单，证明这次工具没有修改项目文件内容。

## 独立 oracle 与验证交接

测试源码由统一 Sol low QA 单独拥有；工具实施者不编写或执行该测试文件。本准备工具
不实现 graph oracle；QA 的独立 fixtures 可以解释 strong/shallow/weak union 和先浅后强
升级的期望模型，但不能用该模型自证生产 walker 已实现。

必留正负规格：

- 零收费 baseline raw 仍活、先 shallow 后 strong 必须升级、proof sibling 不扩大闭包、
  其它 current 强根不被浅 proof 降级。
- Archive exact 旧 Image 与当前别名不同、logical/physical Saved 分离、稀疏选择、
  latest proof 直接 parent/N/tail/M、原 prefix ACK 与后续 tail。
- 结果详情退休后其它用途继续保留、Unknown/pre-journal/Intent/原创建恢复/晚完成。
- 22/21 登记一致；source/Role 漂移要求人工复核；malformed registry 的字段集与类型拒绝，
  包括 bool version/cap、非字符串 path、空 evidence 和伪造 holder coverage。
- ObjectRef 的布尔整数、未知 role/version、缺/多字段、不同项目、身份冲突、缺块、
  digest/length 错误、symlink、重复 JSON key、非有限数及预算拒绝。
- 任意 PASS/FAIL 都保持 BLOCKED/false，不跟随内嵌引用、不写原项目；真实 Native smoke
  保存 before/after 内容 hash，不把文件读取称为 Web/IDB、GUI 或删除验收。

本页描述实施规格与源码能力，不预填测试通过。编译、测试、Native 实际探针、Web/IDB、
GUI/视觉和真实删除的实际执行状态，由统一 QA 在 Root release 后分别给出记录；工具
实施交接时这些门均为 NOT RUN。真实删除不在本片范围内。

## 本片实际验收

11项定向回归、当前源码inventory及显式published_commit/checkpoint真实Native探针均通过，
证据位于`/Volumes/App/codex/cell-p4-p6-prep-20261029/qa/p5-r1/`。实际读2对象2252字节，
原275项目文件含HEAD内容hash前后不变。登记及探针PASS不改变BLOCKED/false，未验证
全根/领域语义/canonical/真实IDB/GUI/删除；本prep1片的graph oracle仅为规格；后续独立实现见[显式声明图oracle](p5-declared-graph-oracle.md)，仍不代表生产全图已接。
