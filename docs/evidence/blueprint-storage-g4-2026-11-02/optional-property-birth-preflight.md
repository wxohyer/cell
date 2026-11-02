# 可选旧 property-birth 新 PID 门：创建前置只读诊断

Main 冻结 4679 rows 复核全部一致，未修改测试、生产或格式；未运行 Cargo。Root 已决定该可选门不阻 wasm/package 或正式 fresh descriptor8 GUI。

QA 实际：`format_birth_save_new_process_and_branch` 父测试在 property_pin_birth_lifecycle.rs:341 的统一 panic 失败，未启动 child。目录 `s1c-20261101/qa/property-birth/format-projectcmd:01a19a3e-f302-7861-aecf-eef3df287b9d` 存在但没有文件，不能从 creationjob/history/log恢复具体 LifecycleOutcome。此失败不是 cold resident、known 丢失或通过证据。

确定源码链：

- 该测试 `Seed::create_document` 新建 `BlueprintProjectAdapter::new()` 后直接调用 `adapter.create_document(asset)`，未对该独立实例准备环境。
- `BlueprintProjectAdapter` 默认包含独立 `EnvironmentSlot { environment: OnceLock<_> }`；`create_document` 首句 `self.environment.require()?`。该调用返回 InvalidRequest 的底层消息为 `Blueprint environment must be prepared by the owning Project budget`。
- 正式 creation.rs 先准备注册 domain adapter，再调用 `template.factory.create_document_with_adapter(index,owner,domain.as_ref())`。旧 Seed 未覆写这个 hook，store.rs 默认实现回调旧 `create_document`，因此注册实例的已准备环境没有被新建实例使用。
- 生产 `BlueprintCreationTemplate::create_document_with_adapter` 已覆写并消费 Core 传入的 exact prepared adapter。正式 fresh GUI 创建不沿此旧测试工厂，不能把该前置红外推成 G4 或生产创建失败。

限制：以上是已核源码所确定的错误路径；实际 LifecycleOutcome 的枚举标签尚未在原失败运行中捕获。`ProjectLifecycleOutcome` 含 dyn Session handle，没有 Debug，不能给生产加 Debug 或直接打印整个 result。

若以后 Root 另开测试窗口，最小诊断是分别 match `Rejected(error)`、`Unknown(error)`、`CreatedNeedsOpen { record,error }` 输出真实 payload，`Migrated(_)` 单列不应出现的标签。若确认需要修旧工厂，应复用已存在 `create_document_with_adapter` 的传入 adapter；不新增权限/生产 API、不抬 quota、不解码旧项目或造兼容路径。
