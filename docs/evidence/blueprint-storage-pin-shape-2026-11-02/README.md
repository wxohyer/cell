# PinShape 通用签名变化与真实 SDK 文件闭环

2026-11-02，Main 基线 `d909f3d7`。本限定阶段将普通 Inline Program 的签名变化改为
局部 PinShape1，复用稳定节点顺序、当前附属根及同一个 wire 删除／恢复内核。
Native、共享 wasm、真实 Chrome 与同源新包的文件导入、模式编辑、历史、运行、保存、
新进程冷开已验；不将本片称为700节点长历史、S3持久页、GC或S5完成。

## 实现与唯一当前格式

- 语义签名计算从原完整 Definition 处理器抽出纯的目标节点 recipe；Host、行为入口、
  类型参数和外部函数库依然使用所属领域规则，存储不按节点名或库名选择算法。
- PinShape1 记录实际存活／新增／退休 Pin、原出生身份、受影响边／route、groupPins
  与目标正文。正反路径共用 wire kernel、邻接和反向定位，保留 known Pin 与原身份；
  恢复不得借同裸 ID 接纳新对象。源绑定、权限、原 cause、完整双 Diff 保持。
- 费用使用当前节点／签名／真实闭包，先原预算预付再 clone／构造；业务错误默认字段
  缺失按原 serde 语义解释为 Propagate，显式非法值继续拒绝。原 descriptor 已声明的
  `blueprint.library_error_mode` 补齐 Program source requirement 登记，不改预算或语义。
- 当前 standalone descriptor **6→7**，新增唯一 PinShape1，旧 PropertyTopology1
  producer／reader 与旧测试文件物理删除。Program1、working2、Reference4 不变；不做
  descriptor6 回退、迁移或双 reader。新 GUI 验收项目从当前格式创建。

Main 三方接入保留 S2 的单字段读取、value-effects、字段分级投影及全部 App scheduler
修复。受影响的 S2 Inspector 差异单独保全；原48路径冻结包含41生产／格式路径和7个
正式 SDK fixture 文件，测试包新增没有改变已验生产 App 字节。

## 完整 Diff 与费用证据

原两项 property 测试先失败：旧 Full oracle 输出 attachment／graph 全文聚合记录，
PinShape 输出完整 node／presentation 局部记录，公共语义项实际一致。没有在生产
重加全文，也没有只过滤断言。新独立 oracle 从 before／Full-after DTO 枚举所有真实
变化行，精确比较全部公共项、identity、canonical 值与重复集合，并把 **actual Diff**
双向回填到独立正文，要求逐字得到 Full-after／before；原 Undo、Redo、cold 硬断保留。
canonical 文本比较保留 `±0`。见[oracle 来源](property-oracle-cause.json)及
[独立复核](property-oracle-review.md)。

Main 实际 Native：PinShape9项、property10项、birth预算5项、显式 ignored wire集成1项、
正式 SDK Command1项通过。原 wire 首次0 passed／1 ignored不算运行通过；随后显式
`--ignored` 实际执行1项。100/700同闭包、真实 SDK mode与正反 upper计量属于这9项
限定读数，不报告稳定 p95/p99 或整个图容量。共享 wasm通过，真实Chrome PinShape2项
与正式Web SDK Command1项通过；普通 property 的浏览器filter只返回 no tests to run，
仅记目标构建。具体原命令、退出码及真实计数见[验证收据](verification-receipts.json)。

全格式检查与完整静态 self-test 最终实际 exit0：140 format families／119 header types。
22 PinShape 源绑定负例、原Reference／registry／enum及新增精确 import负例均通过。
原27条基线失败实际是已存在 helper import及G2 JSON callsite迁移的登记漂移；仅更新
精确 inventory/review key，没有改Project／Core／函数库生产Rust、通配或跳过校验。
原失败与修正证明见[源码审计](format-closure-audit.json)及
[原 self-test 退出收据](format-self-test-receipt.json)。

## 实际外部 portable SDK

[正式 fixture](../../../editor/blueprint/tests/fixtures/pin-shape-sdk/README.md) 包含原归档、
源码／锁、CC0、来源和重建配方。不是重命名内置节点或测试合成 zip。

- `pin-shape-sdk.cellfn`：252722 B，物理 SHA256
  `80030fe346b194686f5597356d0c25aec1c167cd1b23994e226f35410e6c04a0`。
- 库 `org.qa.pinshape.dynamic 1.0.0`，一个 bounded Task，Number value默认2、Number
  result、声明 Range 业务错；portable profile `cell.host.task.v1`，必需 capability
  `cell.host.progress`。Native support 的 capability 列表为空，二者 exact contract 不混用。
- 逻辑 package digest `3e20b827ce80a3f250e103c1a2b56f49166c1b4c4ea815be2dbf74c9618f82aa`；
  module digest `6684332a3747d94faedfe470bd37e3e9bef2355b7857fce4290e7ca1cf6455d8`。
  实际 memory 最小18、最大512页（32 MiB）。

首次 guest 因缺该必需 capability被正式SDK拒绝；pack配方又因大写路径和未支持的src
角色前缀失败。仅改合法声明和包内 docs/source 路径，未修改SDK／packer规则。最终
build、seal、pack、inspect各自通过；原失败不改写成成功，见[SDK身份](sdk-artifacts.json)。

## 同源新包 GUI、保存与新 PID

App `dev.cell.pin7.qa20261102` SHA256
`80a63c2d861eb264c29936304a28812703e8b824a1515e36a65e98ccad2c0b38`，
helper `9bdc316b1cf9e9173159190a22de99974a32f9c0aa987452b2885616a1fc3be6`，
7文件 tree `d06637f38e268d39348c28b7d4ceed3da6995665e78d2fa74ea5e4db22e90e75`。
原Cargo产物到签名包的身份分别记录在[构建收据](build-artifacts.json)。

GUI 新建当前项目，经文件菜单导入上述实际归档、保存包、从节点库创建SDK调用并接线。
第一次文件选择后未观察到导入，原错误已被后续状态覆盖，不能断定原因；第二次明确
选择列表行后实际成功。模式 Propagate→CaptureBusiness，全图 Pin refs13→17，原集合
保留；Undo13／Redo17分别与对应状态严格相同，两条原执行线的四端点与顺序全同。

接 Task result→Format Text→Print String 后，实际输出 `Value: 2`，screen／console各
一条、diagnostics/faulted/dropped均0；先前常量Hello只证明执行线，不当作数值输出。
Saved16／revision17、fully_published后PID12572正常退出0；新PID14217冷开完整语义
快照188118 B、SHA256
`3a96146ac6087129084a33635b20d53d47123dcb885e60262ebfe29062e5443f`
与保存前一致，模式、节点顺序、Pin、4条线及imports一致。重新授权运行仍Value2、零
错误，第二进程正常退出0。见[GUI](gui-result.md)、[运行](gui-run.json)、
[冷开运行](gui-cold-run.json)及[Saved状态](gui-saved-status.json)。旧 runtime CLI只读
观察不变协议，不称同源CLI；作者动作均实际GUI，没有迁移旧descriptor历史。

GUI未在冷开后再次切换模式证明退休ID不复用；该专项自动测试与窗口结果分别报告。
未验系统IME、GUI ACK重叠、700长历史、最终Release性能、S4回收或P/D联合门。
原Main和fixture源身份见[生产清单](production-source-manifest.json)及
[最终清单](source-manifest.json)。完整本机日志留在
`/Volumes/App/codex/cell-blueprint-storage-700-20261030/s1-g3-pinshape-20261102/`。
