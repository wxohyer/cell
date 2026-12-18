# 历史条目的生产来源

状态：2026-10-26，生产内存 origin 接缝已完成实现和源码审查，Native 十项与真实 Chrome
同组九项测试通过；广覆盖 Native 库、实际对象传输和配置检查结果见阶段记录。
它把实际新条目的 command 生产关联保留到现有 ProjectSession 历史中，不启用新的持久
Entry／effect／WAL，也不替代当前权限、source guard 或接受回执。

## 三种身份

`ProjectCommandId` 标识一次请求，`ChangeSetId` 是逻辑历史身份，将来的 immutable EntryId
标识确切对象字节。Undo／Redo 有自己的请求 ID，不能用它覆盖被移动条目的 creator。
成功 merge 也可能保留逻辑 ID 而改变 payload；仅凭 ID 相等不能判断创建者或重试。

origin 位于 ProjectChangeSet wrapper 的小型共享元数据中，与原 Data Arc 分开。绑定来源
不应单独触发 operations／完整 Diff 的深克隆、全文编码或 H 遍历。Clone 继续共享 payload。

- 新构造但尚未绑定的条目为 Constructed/unproven。
- 正式 fresh-entry 路径从原始、未经过 save alias 调整的请求取得实际 CID、Project、
  principal 和原 expected revision／cursor，形成 Single 关联。
- 普通 recovery／retained 导入保持 RecoveryRecord/unproven；旧 wire 没有这些证据。
- merge 成功使用固定大小 MergedUnproven，保留现有 merge 粒度，不伪造一个单 creator，
  不建立第二条贡献者日志。未来持久表达需单独冻结。

producer 关联不证明 payload hash、完整参数、当前授权或“已接受”。Detached candidate
即使带有 Single，也必须经过原命令验证、来源 CAS 与安装屏障才能进入当前历史。
DerefMut／publication rebase 可保留历史关联，不表示新的字节已封存于旧 EntryId。

## 正式生产接点

durable 执行的 commit 汇合点保留完整原请求，而不是只传 principal；绑定放在 dry-run／
no-op 等退出之后、history prepare 之前。memory incremental／fallback／catalog／reviewed
新条目同样在 recovery-frame capture 和 history prepare 前绑定，始终使用未 alias 的
request。no-op 不新增 creator leaf，seq 耗尽时的合法 no-op 继续遵守原规则。

Undo／Redo 移动原条目，不重新绑定。显式非空 Save checkpoint 是新效果，使用 Save CID；
Preserve 不新增条目。保存 tail 的 metadata 重构会经过正式 recovery record 投影，该投影
没有 origin；因此仅受审的进程内 recontextualization 显式继承原条目关联。逻辑 ID 相等
只是检查条件，不能让普通磁盘导入借此升格。

保存清掉旧 Redo 分支后，已接受 Redo 可按原行为成为 suffix execution；它仍保留旧 target
的来源，当前 tail/frame CID 只属于这次 move。merge scratch 若随后因 estimated charge
超限被丢弃，旧 Single、新输入 Single 和旧快照都不能受其 Merged 标记影响。

## 持久格式与后续门

本片只接入生产内存，不改变当前 recovery、retained 和 transport 的编码。当前记录读回
没有 producer 证据，仍保持 unproven；不能由逻辑 ID 或当前请求补造原创建者。
按 [ADR-0035](https://github.com/wxohyer/cell/blob/cbc8b55fb8d1331aa7a8a45081074856c4b77f8c/docs/adr/0035-single-project-format-baseline.md)，后续持久 Entry、
WAL 和项目布局采用新的单一格式，允许直接替换尚未启用的原型 codec。无需保留旧项目
读取或转换路径，也不以旧 EntryWithOriginV1 的字段限制新协议；新协议必须如实表达
Single、Merged 或未知来源，不能把历史关联当作 payload 封印或当前授权。

本片使用实际 ProjectSession Command／prepare／apply／accept 和 SaveFlight 执行 Native／
真实 Chrome 测试：fresh 多入口、move／Save／Preserve／late tail、merge 超限与失败、
当前 recovery 导入、payload Arc 共享及本片未改的 recovery 投影。不会以手工 tail 或独立
toy history 替代正式接受路径。本阶段不验证新格式 WAL 耐久或进程／浏览器冷重开，
预览优化不动。

九项共享用例使用 Core 的 MemoryStorage 语义夹具；Chrome 执行证明同一 Core 在 Wasm
下的行为，不代表文件或 IndexedDB 耐久。额外一项 Native 用例在实际委托的 Head 写入处
阻塞并接受 Execute／Undo／Redo，再完成 SaveFlight；它不是进程 kill 或电源故障测试。
瞬态 CreateCheckpoint 的 creator 无公开查询口，仅以源码接点和实际回执／状态／历史
叶数量联合验证，未声称直接运行观察到该私有字段。
