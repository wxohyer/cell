# M4A 类型来源基础验收（2026-10-14）

## 范围与来源

正式生产基线为 `5f07fdd955b55bfcc2bd3ec9787aad45c6b85751`（M3D）。
测试基线修正另提交为 `92d40564` 与 `a1fd7a20`；没有改变生产自动保存或导航策略。
本阶段只建立完整不可变类型来源、Clone/borrow API、唯一 TypeTable 和有限复制/元数据预算，
并完成 Editor/App 调用方迁移。作者格式、SDK raw/profile、公开接口和函数默认值格式没有扩张。

DefinitionSourceKey、持久 ID、代码与调试来源保留原身份；Library source 包含完整
id/namespace/version、类型合同版本/摘要、具体发布身份和真实项目包 provenance，
内容相同的独立 Arc 身份相等，但保留的 source backing 分别计费。
LibraryTypeSource 工厂只校验元数据形状，不能授予可信目录或运行授权。

Runtime 在共享 prepared cache 查找前和每个入值边界明确拒绝 Library source。
M4B 必须完成可信 manifest、合同重算/冻结与动态 source backing 的规范共享或 delta 记账，
再开放 Library 值；本阶段的 Core synthetic 示例不能冒充产品库类型接入。

## 自动验证与实际执行

| 入口 | 本次结果 | 原始证据 |
| --- | --- | --- |
| blueprint Native all-targets | 178 通过，0 失败；165 单元、13 集成 | `core-native.log.txt` |
| blueprint 实际 Chrome | 25 通过，含 11 个 M4 用例和 14 个既有 Bytes 用例 | `core-chrome.log.txt` |
| blueprint compile-fail rustdoc | 5 通过，含两项稳定引用 slice preflight 边界 | `core-doc-tests.log.txt` |
| cell_runtime Native all-targets | 169 通过，0 失败 | `runtime-native.log.txt` |
| cell_runtime 实际 Chrome | 5 通过，0 失败 | `runtime-chrome.log.txt` |
| blueprint_definition | 60 通过，0 失败 | `definition-tests.log.txt` |
| blueprint_editor / frontend all-targets | 222 / 263 通过；frontend 保留 2 项既有显式跳过 | `editor-frontend-tests.log.txt` |
| App 实际 scalar/buffer Host 回归 | 18 通过，0 失败，使用原同一 guest | `app-buffer-regression.log.txt` |
| workspace all-targets、Core/Runtime/App wasm32 | 编译通过；Runtime/App wasm 保留两个既有测试 helper 警告 | 相应 `*-check.log.txt` 与 `*-wasm.log.txt` |
| 完整 App 最终受控回归 | 1134 通过、3 失败、35 跳过，未记为通过 | `app-lib-final.log.txt` |

Core Native 与 Chrome 都通过真实 VM 的 EnumConst → StructMake(amount=2.5,state=ready)
→ ArrayMake → ArrayGet → StructGet → Return，输出 `2.5`，Host 查询/命令为 0。
单表总量 64、深度 32、成员 256、数组 4096；单 source allocation 至多 2 KiB，
frozen Program source 元数据总费用至多 1 MiB，扫描工作量有界。来源 String/Vec 按实际容量收费，
表外 pins、node kind、entries、defaults、spec/signature 也必须归于同一表。

Array/Struct 公开预检接受稳定引用 slice；VM 在 payload clone 前预留有限引用快照、
复制工作和结果费用。原 Definition 的 Handle/Resource/Bytes scope、冻结清单及退休校验保留。
实际 Chrome 日志含 `Running headless tests in Chrome`，不是仅 wasm 编译证据。

## Native 产品回归与作者保存重开

通过正常菜单退出旧进程 29971，再用本阶段新应用包启动 PID 53120，
新 build 为 `cell_editor 0.1.0:350392032:1791976303403852841`。
项目为 `project:01a13967-d95f-7f02-95c8-ebff2d36711d`，
蓝图为 `asset:01a13980-06cd-70a1-b9c5-ebcfec5f5ab0`。

用户手动新增的文本常量、字符串常量与连线完整保留：重开前后均为 8 节点、10 连线，
project revision 27、document revision 51、clean。完整作者查询只在会话 `read_only`
观测字段变化，逐节点正文、身份、参数、Schema 与修订号均一致；
`native-author-equality.json` 明确列出排除的操作性观测字段，未截断或抽样比较。

新应用重新打开精确函数包，GUI 显示“允许本次执行”，授权没有持久化为作品数据。
本次授权后运行当前图，真实 gzip/gunzip 输出用户的字符串“这是一个压缩,解压缩的测试”。
结束试跑后完整作者查询与新进程运行前 exact 相等，未改变作者事实。
包 digest 保持 `2ebba84761efa4a00fdcd2d0a65a99860a7c8c68e20b19bdd48fb1cb7210c9e0`。

![M4A Native 重开保留用户节点并运行压缩图](native-m4a-output.png)

这里验证原 M3D buffer 产品图在 M4A API 迁移后的实际回归，
不是库 Record/List/tag Enum 的作者、SDK guest 或 Web GUI 验收。
新 M4A Web App GUI 未另重建；实际 Chrome Core/Runtime 与 App wasm 检查分别记账。
后续 M4C/M4D 必须重新做同 guest 双宿主与作者冷重开闭环。

## 全量失败与限制

完整 App 原始三轮记录全部保留：首轮默认并发 1131/6/35，第二轮受控 1136/1/35，
最终受控 1134/3/35。最终失败为冷 thumbnail lookup timeout、蓝图保存重开时旧 Session
写租约仍被原进程持有、gizmo released pose 显示断言。单线程精确复跑前两项通过，
gizmo 同位置仍失败，不能拿精确通过改写整套门禁为全绿。

冻结 M3D 独立源码、LFS、锁定依赖和 binary receipt 见 `baseline-report.json`。
基线 gizmo 同位置失败；UI32 同一冻结 binary 第二次复现 Author/Draft 断言失败，
临时诊断显示正常 autosave 发布 PR1→PR2 改变只读用例前提。
UI32 和三级导航已通过真实 save/drain 固定 setup，并保留原完整正文/历史/版本/Draft 断言；
两项精确通过，未留下生产诊断 hook。

三项测试修补已单独提交 `a1fd7a20`，各精确通过：cache-only 读取沿真实 App 每帧
调度保持原有限 retry 与 10 秒期限；保存重开等待现成最后 Session owner 退休；
gizmo 用现成 first-writer gate 固定观察窗口后再释放真实 Applied。
原所有强断言保留，生产政策没有改变。详情见 `app-final-failure-source-audit.txt` 与
`fixture-repairs.json`。独立冻结基线各两次 thumbnail/connect 通过，未因此将当前全量失败
归为已证实旧缺陷。修后完整套件复验还在运行，本页不声明 App 全量通过，也不声明 M4/M5 完成。
源指纹见 `source-fingerprints.json`，Core/Runtime 35 个冻结文件由主代理独立复算。
本机完整生成物位于 `/Volumes/App/codex/cell/blueprint-function-library/m4/`；
正式精选证据保存在本目录。工具链保持 Rust 1.99.0 与 Cargo.lock，使用 locked/offline。


## M4A 修后全套复验补记

同一 M4A 冻结代码的修后全套为 **1133 通过、4 失败、35 跳过，1080.75 秒**，
原修补的 thumbnail/connect/gizmo/UI32/navigation 均在本轮通过；
新失败分别为 UI clipboard 作者只读读取 Busy、Scene preview 的正常发布元数据变化、
prefab pointer drop 的旧目标退休、UI logic titlebar 保存后 dirty 观测。
原始输出见 `app-lib-fixed-all.log.txt`。本轮仍未达到全套通过。

本机冻结本轮实际测试二进制 SHA 为
`ae2b64f384ded825403c94cd6cc3e43a9384e5546d400da4721757262e69bc5d`；
四项在同一冻结二进制的独立单线程各通过，后三项在冻结 M3D 的同一 binary 也各通过，
clipboard 的 M3D 单独通过已另记录。全部原 stdout/stderr、命令和源快照见
`/Volumes/App/codex/cell/blueprint-function-library/m4/baseline/four-cases-audit-report.json`。
这些隔离结果没有被解释为已证明全量失败都是旧问题或都由负载导致。

只读源码核查发现 UI refresh 没有复用已存在的 immutable read retry，Busy 直接成为
Loaded 失败；后续整合会仅为捕获的同一 request/cursor/context 加入原有有限读取重试，
写请求、Unknown/Applied 与跨资源迟到完成保持原严格语义。另三项的具体等待/发布和目标
退休条件仍分别核查，不能先把生产 stale-target check 放宽。完整 App 门禁仍待关闭，
M4B/M4C/M4D 功能接入继续分开验证，最终交付前统一复核。
