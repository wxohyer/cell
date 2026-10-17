# M4C2B typed WASM 编译记录、Wire 与双宿主执行器验收

2026-10-15，基线 `9ddcb7d9706bf5603e997d5770a2ec3906b6e7b3`。本阶段只关闭 SDK/raw/Wire/
静态封包及双宿主执行器。M4C2C 的 App typed dispatch、M4D 作者值与实际编辑器冷重开、
M5 完整发行/故障/性能门仍未完成；本阶段没有改动用户的 NativeBufferQA 作品。

## 结果与权威

同一函数标签和显式 TypeDeclaration 表生成 Native 元数据、`CELLBTF1` 编译记录、
零 imports ABI 和最终 JCS section；stable IDs 与 numeric metadata 沿唯一 Definition helpers。
Record/List/无载荷 Enum、Color/Vector、f32与窄整数进入实际 guest，integer 为规范 i64 字符串。
DTO 仍是 AuthorValue 候选，没有 Runtime TypeSource、Project 事实或执行授权。

const 检查类型数、成员/函数/跨组端口重复键、缺失引用、循环和深度，真实 consumer 编译
负例证明不能靠 shadow assert 关闭门。手写 StaticTypedLibrary 的完整 header/label/text
仍经动态 LibrarySpec 门复核，不把 const 关键闭包检查说成完全替代动态验证。

Section 对模块全部函数使用 Definition profile wrapper；Exact/LibraryImport 对实际解析
callable 使用共享 callable-in-library 门，保留无关 Native Function 的原语义。不同实现发布
不能混成同一 import。scalar/buffer 拒绝非空 types、Named/Color/Vector；typed 拒 Bytes。
多模块与 nodes 必须保持完整类型表等价，篡改 layout/numeric 后即使重建 digest/index 仍拒绝；
合法 type/field/variant 排序等价通过。

## 分配与退出

Wire 完整输入、输出或已声明业务错误才可见。JSON 深度/节点/String/byte 先限制，key Seed
在 owned copy 前限制64字节，JSON树16MiB分配预算逐项预约。编码结果也过同一收紧门。
Native request backing capacity 在入队前限制2MiB；响应复制前按 JSON16MiB+DTO16MiB+
Wire/parser scratch4MiB预约36MiB，typed pool64MiB。NativeTypedOutput 保留费用至drop，
因此一份held output可使第二份受控Budget拒绝，不把2并发宣传成能保留两份typed输出。

Native typed task 的 terminal receipt 等实际 TaskJob/Store 退出，取消与迟到结果不发布
部分tuple。Web 沿同一缓存、队列、许可/截止/取消逻辑，在typed response验证前terminate
实际Worker；同步接纳后归还36MiB transient费用，Promise后的JS值仍需App/Runtime计费。
这些额度是保守分配预约，不是编译器或浏览器进程RSS隔离。

## 验证

Native SDK all-targets65、Definition原76加 scoped profile新回归共77、Macro unit9、
WASM crate all-targets52通过。Node宿主43通过；其中 typed Lifecycle/显式profile/响应上限
由doubles验证，实际浏览器门另列。包/profile独立回归5，旧scalar Bytes负例1通过。
完整workspace all-targets编译、App wasm编译、App run_compile14通过。fmt/diff/docs、
73格式类/77header登记、依赖边界与LFS实体化检查通过。Cargo.lock仅新增本机typed fixture
的8行package stanza，没有第三方依赖或工具链升级。

最终guest在 scoped profile修复后重新构建/封包，实际摘要为
`sha256:914eaaa0311a96c8f53397fb85efbd84cb349898484c7cfb28c5af78ef585470`。
[Native原始报告](typed-native-scoped-final.json)与
[Chrome可见报告](typed-web-scoped-final-report.json)
均引用这份字节：6个向量全部通过，10次热调用逐项一致。三项是真实guest的嵌套数据、
正零和完整业务错误，三项是缺参数、合法但不存在TypeId及窄整数越界的Host前置拒绝。
[实际Chrome WBT](typed-chrome-scoped-final.log.txt)为1passed/0failed/0ignored，强校验profile、
全部6cases、同一模块SHA及队列/staging归零。Chrome155.0.8059.79可见窗口的截图如下。
未执行Safari/Firefox；10次样本仅是当前路径观测，不作M5发行性能结论。

![最终Chrome探针](typed-web-scoped-final.png)

两份[Wire/Native审计](typed-wire-native-audit.md)、[raw/macro审计](typed-raw-macro-audit.md)
保留各自源码快照和历史候选；Root最后源验证以上述914摘要、实际Scope回归和双端报告为准。
[manifest](manifest.json)记录原始路径/来源SHA及选中证据SHA，
[源码指纹](source-sha256.json)记录本提交对应改动。原始失败及生成物在
`/Volumes/App/codex/cell/blueprint-function-library/m4c2b`保留。

首次guest未限制memory max512pages，按既有配方补32MiB重建；首次WBT用--ignored实际
0执行，改--include-ignored后执行；测试iframe需COEP/CORP响应头及正确parent origin，
这两处fixture配置修正后通过。首次all-targets遇旧Bytes诊断断言，统一准确profile措辞；
首次scoped import fixture混了Native/WASM publication，被原guard正确拒绝，修fixture只
导入实际WASM subset后通过。所有错误原文保留，没有以guard放宽换通过。

## 继续工作

App当前仍明确只dispatch scalar/buffer，不能只改profile白名单或沿用scalar1MiB reservation。
M4C2C须经Core共享Value↔AuthorValue投影和Runtime实际ticket/manifest/credit接入，
保持来源/执行grant、实际退出及原completion FIFO。M4D须统一default/parameter/override
的AuthorValue权威并保持库字段i64十进制codec，完成public constructor持久归一与GUI
保存冷重开。M5原完整App门1133/4/35尚未关闭，不能用run_compile14替代。
