# UI 公开 Number 函数库

`org.cell.ui_public_property` / `cell-ui-public-property-1` 是组合根注册的精确可信 Native/Web
发行，版本 `1.0.0`，namespace `687ec3d2-3de6-4ea6-927f-0d2310deef29`。
它访问 UI 行为定义导出的 Number 公开变量。它与 `org.cell.ui_value` 的 Widget 数值能力
分别授权；作者不能用控件属性表、名字或数字推断公开变量。

## 作者操作

1. 在子 UI 的声明面板创建 Number 变量，再建立链接到该变量的公开 Property。
   `read_only` 只有输出；`read_write` 具有独立的值输入与输出。
2. 调用资源建立 Resource Binding，绑定正式 UI 资源，导入源定义的完整公开接口签名。
   保存的导入含 QualifiedInterface 的 Project、OwnerAsset、Definition、Export 身份及完整端口。
3. 从 Palette 添加“读取公开数值”或“设置公开数值”，在函数 Inspector 选择已校验的公开接口导入。
   选择值为 `blueprint.library_context = {library.import: ImportId}`；这是作者元数据。
   由真实 `UiCreate` 或资源实例查询取得的 Owner/Instance Handle 连到 `public_target`。
4. 读取是 Query Function，输出 Number；设置是真实 Write Task，输入 Number，完成流为 `completed`。
   `public_target` 是 Host 引脚，不进入 SDK ScalarValue/AuthorValue 业务参数。

UI、Scene、Prefab、独立 Blueprint 和 Blueprint Library 的 Inspector 声明元数据均从与图相同的
已授权完整作者字节派生。选择器只列出验证为 UI Resource 的导入，选择改变仍通过原 Project
Command。字段取消只丢弃 Draft，确认一次事务；运行值不会变成作者正文、dirty 或 Undo。

## 执行与权限

`UiPublicPropertyNumber` 是独立 HostContextSpec，不映射为 BoundObject，也没有捏造 ObjectKind。
Runtime 解析原导入与真实目标，冻结 QualifiedInterface、UI endpoint、DefinitionSourceKey、
BindingOwner 和 CompiledPublicSignature，要求 Ready 的 UI Owner。Object、PublicSlot、Preparing
以及过期或不匹配的来源均拒绝。

读取通过 `HostDispatcher::library_public_number_function` 和实际 SDK Query wrapper 执行。
短借用 `LibraryPublicNumberContext` 给出当前运行 Number 与 HostEpoch；App 不借用 Widget 状态。
设置在原 VM HostTask 槽中排队，SDK `start_task_exact` 调用真正工厂，Task poll 产生一次有界
Number 请求；App 将请求交给 Runtime 原目标 FIFO，再消费类型化回执。SDK 接收回执后再次
poll Ready，随后原 `complete_library_task` 恢复原 continuation。Host 回调不重入 RunSession。

`ui.public_property.read` 与 `ui.public_property.write` 是本次 Run 的独立授权。精确发行、冻结目录、
当前调用 Owner 和 Run 在准入时校验；SDK 推进前重新验证 permit，Runtime 执行目标 FIFO 前再核授权。
撤权后的失败回执仍可消费。系统错误按类型映射 Permission、Budget、Cancelled、Unavailable、Input
或 Protocol，不解析 Display，也不降格为 Business。成功写入只改变原实例运行变量。

输出面板提供“撤销公开属性读取权限”和“撤销公开属性写入权限”。Bridge/CLI 同入口：

```json
{"run":"<当前 RunId>","expected_grant_generation":1,"access":"read"}
```

工具名是 `run.public_number.revoke`，CLI 子命令是 `run-public-number-revoke`。
`access` 只能是 `read` 或 `write`。读取当前 `run.observe.public_number_access` 的授权代次；
旧 Run 或旧代次明确拒绝。撤权使同一 pending Query demand 的 HostEpoch 失效；若 checked epoch
不能推进，终止原 Run，禁止陈旧 demand 继续。已提交运行值与 Console 输出保持原结果。
Stop 退休任务和授权，新 Run 从冻结来源建立新的本次授权。

## 回归与双端 QA

源码回归位于 `src/ui/library_public_number_tests.rs`。正式 Project Command 创建 UI 变量、公开接口、
Resource Binding、导入、UiCreate/UiMount、函数节点和连线。运行冻结沿当前 Project reader/prepare，
分别检查同源两个 UI 实例隔离、SDK Task、完整作者与 history/cursor 不变、独立撤权、新 Run、只读
Property 和保存关闭后的新 Editor 重开。SDK 注册回归还检查真实 factory、Pending、请求只取一次、
成功/失败 typed ack 与 Ready。

集中验证入口（开发切片不自行并行运行 Cargo）：

```bash
cargo test --locked -p cell_editor public_number --lib -- --nocapture
```

可选导出保存后的真实 QA 项目（目标必须不存在，且位于 `/Volumes/App/codex`）：

```bash
CELL_PUBLIC_NUMBER_QA_EXPORT=/Volumes/App/codex/cell/blueprint-function-library/m6/qa-public-number.cell \
  cargo test --locked -p cell_editor export_saved_public_number_qa_project_from_formal_commands --lib -- --nocapture
```

该测试正式 Save，排空 publication/recovery，关闭唯一 writer 并等待租约退出，然后按原字节拷贝
项目文件。旁置 receipt 记录资源与定义身份、完整配方和 SHA-256；不合成或重写作者 JSON。
Native 正式 Open 导出目录，Web 用正式目录导入同一项目。Run 后激活主界面 Button 一次，应
创建挂载到 left/right 的两个同源 UI，输出 `42.5`、`0`；再分别验收撤权、停止、新 Run 和冷重开。

本开发切片的提交只确认源码与定向 rustfmt/diff 检查。编译、自动回归、Native/Web 运行与视觉结果
由中心集成验收记录分别报告，不能以本文配方代替通过证据。


## 2026-10-17 中心验收结果

本版分层测试、Native/Bridge/Web v1构建，以及Native/Web实际功能运行和保存冷重开已通过。
正式机器门、实际产品身份、关键完整Query/运行/撤权收据与原截图见
[公开UI Number本版证据](https://github.com/wxohyer/cell/blob/41343e6c11923e351eaba16f63021bcdcfe09c79/docs/evidence/blueprint-ui-public-number-2026-10-17/README.md)。
Native同选/取消、Undo/Redo/Undo+Save、不同Owner child与完整作者不变均有独立证据；
Web实际正向42.5/0、独立read/write撤权诊断、Save/reload选确切项目并新Run42.5/0已留图。
Web未做同选/UndoRedo、无完整作者Query，不能外推Native作者结论或负向数值。
Native冷开后的未知同正文事务保留且未归因，另从freshP5独立验证取消不改Query/history。
专项与App默认导出no-op/显式QA导出分列，不冒称完整App全量绿或M6C–M6E已完成。
