# M4B 类型声明、可信接纳与公开转发验收

2026-10-14，源码基线 `d5d42afd03b013364614c153cf96de14aa63f6fd` 加本阶段改动。
原始日志与专用缓存位于 `/Volumes/App/codex/cell/blueprint-function-library/m4b`。
精选证据见 [manifest](manifest.json)，各来源指纹由 Root 与当前源码逐项核对，六组均零差异。

## 结果和边界

LibrarySpec.types 是唯一声明，有限 Record/List/tag Enum 沿同一 TypeTable 编译；库引用与
公开转发保留完整来源、合同、实际代码 owner、publication 与 package provenance。
整库类型摘要进入 Named callable 合同；旧 scalar/buffer bytes、raw、Wire 保持，旧 ABI
继续明确拒绝 Named 和非空类型表。

Run 在 Owner 创建前由正式 Host 批准实际 catalog 完整来源/布局，默认拒绝。类型专用图
也须核验，不能通过没有 LibraryCall 绕过。候选在无堆借用预检、完整容量预约后规范到
接收 Program 的实际 TypeTable；同内容不同 Arc 不成为不同身份。Endpoint 以共享不可变
lease 持有正文和信用，最后别名释放才退款，StopOwner 后不可访问。来源费用采用每
Prepared 保守记账，没有声称整个 Run 的物理分配去重。

App 实际 type-only ApplicationRun/CompositeHost 安装 3 项通过；正式 Shared Reader、
公开缓存/BindingPlan、forwarded ResourceInstance constructor 安装进 child VM 属于
run_compile 14 项中的真实测试。手写测试 Program 没有被表述为 typed SDK 或 GUI 验收。
UI 只读 refresh 的 Busy 重试有界且只对查询生效，Permission/RevisionConflict 不重放；
写入、基线和作者权威边界不改变。

## 自动验证

| 层 | Native | 实际 Chrome | 编译 |
| --- | --- | --- | --- |
| Definition | 70 | 10 | wasm all-targets |
| SDK | 58，另 2 doctest | 本阶段无 SDK browser 执行 | wasm；tagged_library 实际示例 |
| Core | 191，另 7 compile-fail doctest | 38 | wasm all-targets |
| Runtime | 178 | 26 | wasm all-targets |
| Editor | 254，保留 3 既有 ignored | 8 | wasm all-targets |
| Frontend | 271，保留 2 既有 ignored | 未配置 browser dev 测试 | wasm |
| App | type authority 3、run_compile 14；此前 Host 29 / 9 ignored、UI clipboard 2 | 本阶段无 typed App browser 验收 | 最终 workspace all-targets、App wasm |

Chrome 日志明确记录 Running headless tests in Chrome，不把 wasm 编译计为运行。
专项可能交叉，不将不同批次/专项相加成去重产品数量。Core 的 191 为 lib 与三个 integration
suite；Editor 254 按所属 Editor suites 统计，日志同一命令附带的 App 专项另列。
fmt、依赖政策、格式登记 71 families / 77 headers、diff 与文档检查通过。

## 尚未关闭

M4A 完整 App 修后套件为 1133 passed / 4 failed / 35 ignored；四项在冻结 binary 独立
运行通过仍不能替代完整门禁。详见 [M4A 原始验收](../blueprint-function-library-m4a-2026-10-14/README.md)。
本阶段修 UI readonly Busy，另外 scene-preview author handoff、prefab stale-generation、
titlebar UiSave 三项仍待因果审计与完整复验。

typed derive/static raw/profile/Wire 与同一个真实 guest 双宿主属于 M4C；compound callable
默认值/参数/override 的单 AuthorValue 权威、typed GUI 编辑和保存冷重开属于 M4D；
干净发行、离线、故障恢复、性能与完整 App 门禁属于 M5。M4/M5 和整个函数库未完成。
Native M4A 保留用户新增节点后重开 8 节点/10 连线、gzip/gunzip 实际运行的证据在 M4A，
不能作为本阶段 typed GUI 证据。Web M3D 保存重开是原 Bytes 阶段证据。
