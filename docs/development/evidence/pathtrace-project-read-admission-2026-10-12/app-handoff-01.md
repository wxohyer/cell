# V06a2.1 App samekeeper交接

基线f33f4c28；App/cache窄scope已冻结，完整5文件SHA与日志见同名JSON。已放Cargo给Project owner；不提交、不GPU/Native、不再编辑。

## 实现

- ManagedCliAdmission入口先构造严格Cache/keeper并真实原子合并entry+C0；entry consumed后provider/IO才开始。freeze复用这个cache，既有inactive-entry分支只grow，不再次消费receipt。
- Project private adapter仅持samekeeper；actualArc Layout先atomic追加后创建，Handle只包装该已有Arc。freshReadonly provider用new_with_read_admission并同步Result未来准入；同handle由实际Session保留，不给旧None/foreignSession回溯资格。
- Scope.atomic_add_known仅增加此method和2小tests：一个receipt mutex内读真实amount、checkedadd、cover替换；失败原子，consumed witness锁外drop，不snapshot再加。没有修改cache producer/LRU/retirement。
- 原P还是max existingowned/阶段峰，不P+C0或先退旧费。JobCLI生产代码不需改；原typed failure已有ManagedCliAdmission字段，自动保持新增Cache/port owner。

## 验证

sharedrt5 target，所有命令--locked --offline、TMPDIR=Q/v06a21/tmp。

- atomic scope2passed；包含quota/overflow不变和16线程追加无丢费用。
- CLI17passed/1ignored，含实际savedReadonly source/session同keeper保活、provider早配额拒绝、adapter精确54byte累计、作者/项目内容不变。
- JobCLI15passed/4ignored，含原镜面小准备/数值边界/取消前置/原保留owner。
- 共34distinct passed、0failed、5ignored；新5tests已包含，未运行ignored GPU。日志见cache-atomic-cpu-01/app-cpu-01/app-cpu-02。
- Rustfmt/diff通过；shader/sampling与JobCLI生产字节保持baseline。本轮Project最终source/CPU classification/wasm/featureoff由其他owner与Root补齐，不能把中间Project编译当final证书。

## 限制

原512MiB、ReadBudget8MiB/64MiB、作者256KiB、HEAD原64KiB（manifest不新增该cap）、质量/作者格式和11Missing保持。Selected rawVec与Knowncontrol不是JSON/catalog/session/recovery/descriptor heap；DB其他路径/canonicalPath/privateRuntime/WebJS/public逃逸与async尾部仍Missing，不输入N当heap或unknown0。原实际GPU/Native门由Root独占。
