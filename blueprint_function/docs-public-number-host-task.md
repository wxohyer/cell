# M6C3c 公开 Number 外部 Task 合同（待中心验收）

独立 profile `cell.host.public_number.task.v1` 沿用原 `UiPublicPropertyNumber` 上下文、
ImportId、公开接口完整限定身份和保留 public_target。外部 WASM 不接收 Runtime handle、
目标路径、代码来源、授权或 endpoint lease。只保留两个分别一次的 Task：read_number
零输入/一个 Number 输出/恰 `ui.public_property.read`；write_number 一个 Number 输入/
零输出/恰 `ui.public_property.write`。二者均 Invocation/None epoch、无参数/业务错误。
read Task 保守标为 Write effect（显式异步不缓存），实际只读原公开变量，且不要求 Property
具有 setter。旧 Query Function 与旧 builtin Write Task 保持原语义。

函数宏沿用 owned Task 标签，真实 `ctx.public_number_read()` / `public_number_write(value)`
驱动 SDK 请求、等待 typed acknowledgement、原 Task 再 poll Ready，不用伪造 factory。
库宏显式 guest:true/profile 新值；新 raw section 为
`cell.blueprint.functions.raw.host.public_number.v1`，魔数 CELLBNF1。旧三种 host-free profile
及 C3b progress profile 都不接受本 metadata/context/raw；C3b 的字节完全不变。

cell_host_step/alloc 复用三区布局（输入、回复16、descriptor8），但新 profile 的专用 codec
定义 request24：seq:u32恰1、op:u32=2Read/3Write、value:f64bits、reserved:u64=0。Read
value 必须正零，Write 有限且正零归一。Reply16：seq:u32恰1、status:u32、value:f64；
status0成功、1Permission、2Budget、3Cancelled、4Unavailable、5InvalidInput、6Protocol。
Read成功带有限归一 Number，Write成功及所有失败的 value 必须正零。回复无任意文本、
无 Business code。父 transport token32 不进入 guest。

精确 spec 决定允许 op；一次 Task 仅一次请求，重复或错误 op/seq、保留位、NaN/负零、
错误回执类型拒绝。Host system failure 不能被 guest 成功或业务错误掩盖；父平台须独立
保留其自身 typed failure，等真实进程/Worker退役后裁决最终候选。声明 Business 仍只可能
来自最终原候选 codec，本切片 callable 未声明任何 Business。

Runtime 通过原冻结 public endpoint 的 opaque Task permit 提供唯一 read 或原target FIFO
setter及typed ACK；读取不是 Widget 属性，写入不由 Host callback 重入 RunSession。
原 B2c QualifiedInterface/ExportId、binding owner、实际实例代际和当前读/写授权继续检查，
队列中的setter执行前仍再次检查撤权。取消/Stop/迟到恢复与原信用回收由平台及 App 原链路
保证。源码、SDK adapter、Runtime、App、Native/Web实际作品分别验收。

真实独立 SDK guest 为 `examples/public_number_guest.rs`，按 SDK host_task_guest 相同 cdylib
配方，仅替换 example 名构建；产物必须正式 pack/验证后才执行。此分支按调度约束不运行
Cargo/窗口，中心需先跑 `--test public_number_host`、原 public_number_task 与旧 raw goldens、
wasm32检查，再做真实 sealed guest、公开UI作品、Native helper与ChromeWorker门。

`public_number_vectors` example 的直接 Rust 对照不调用 guest factory：分别固定父公开变量
3.25的read，以及42.5的write/空成功ack，输出 original strict request、Host request/reply
与最终expected wire hex。真实两端必须执行同一正式封包guest再比对，oracle本身不算执行门。
