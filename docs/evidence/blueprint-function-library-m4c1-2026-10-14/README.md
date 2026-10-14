# M4C1 数值成员基础验收

2026-10-14。基线 M4B `e3aeaa8edb8454a94440677488ba53c8bceedfdf`。
本阶段为唯一类型声明中的 numeric 元数据、编译/构造/预算接纳和新作者值 Command 归一。
M4C2 typed SDK/derive/raw/profile/Wire 与真实双宿主尚未实现；M4D UI公开constructor持久归一
和完整typed GUI编辑/保存冷重开仍待完成。M4/M5和整体函数库未完成。

## 实现边界

Struct.numeric 与 Array.element_numeric 可选；缺省跳过序列化，显式null/重复/未知字段拒绝。
同一 NumericContract 复用 ScalarType/ScalarConstraints。Number32 有限→binary32舍入→有限→
正零→比较原bounds；整数保留i64传输与实际范围，不经f64。候选DTO只PartialEq，不给未验证
NaN伪造Eq。库type/callable摘要包括数值mode/range，bound负零/正零同JCS摘要。

Compiled同Table保留元数据，raw-layout门逐项比较，删除/放宽不能通过同冻结来源。
construct/replace在clone前校验，dry数值变化记path rebuild、items/fields复制与临时recipe；
formal reservation先于materialize。VM首次clone前保守预约完整第二payload和bounded scratch，
不声称最小费用。Runtime按实际值可达声明触发，未使用的numeric不缩小普通变量容量。

正式变量/local、inline/Shared Slot和attach初值的此次新值走同一作者normalize helper；先校验
完整候选再归一。name-only操作不改既有default，type_set同字段/类型保numeric，不兼容隐式
类型改变拒绝。Record默认和Array新增元素选合法建议值；f32区间没有可表示值则拒绝。
这些Command/codec重开是无窗口证据，没有被表述为GUI冷重开。

## 自动验证与运行

| 范围 | 最终Native | 实际Chrome专项 |
| --- | --- | --- |
| Core | 195 | numeric 4 |
| Definition | 76 | numeric 6 |
| Editor | 255，3既有ignored | Command numeric 1 |
| Frontend | 272，2既有ignored | 无browser dev测试 |
| SDK | 50（本轮all-targets默认features；不累计旧阶段额外示例） | 无typed SDK browser执行 |
| Runtime | 183 | numeric 5 |
| App | run_compile 14 | 无typed App browser GUI验收 |

最终Native批次启用blueprint_editor/memory-first-authoring；日志包含实际每包suite边界，
与默认feature首轮计数不同，旧日志不相加。Chrome明确Running headless tests in Chrome。
workspace all-targets、App wasm32、fmt、依赖、格式登记71/77与docs/diff通过。
Cargo.lock没有变化，使用Rust1.99.0、locked/offline和统一专用缓存。

真实Definition-only public signal fixture持相同exporting来源/完整numeric声明，两个receiver
各有自身冻结代码来源，不使用同source不同numeric。成功完整两值tuple经订阅/稳定Port映射/
队列/两个handler VM进入变量，f32与正零bits一致，临时credits回到仍持lease的基线。
晚fanout capacity失败在全部receiver候选完成后、首次enqueue前拒绝；完整旧队列/Arc/sequence/
bytes/group保持，copy/control信用和livebytes恢复，外层emit源事件也回滚。真实除零fault与
Owner退休使旧订阅失效，无关source/event不被阻断。Native与Chrome同体运行三项。

300个普通Float变量、unused Number32表、512容量回归通过，原-0bits保持。VM专项容量仅容
原构造copy时，在新增scratch预约处拒绝且first-clone计数为0；恢复正常额度后输出f32规范值。
它不是所有nested/shared成本组合的穷尽性能证据。

## 回执与限制

[源码指纹](source-sha256.json)、[精选日志清单](manifest.json)给出当前改动与原始/evidence SHA。
原始全量日志、首次失败、修正与缓存位于 `/Volumes/App/codex/cell/blueprint-function-library/m4c`。
fanout首轮缺trait/真实receiver source、随后将持久lease信用误当零的测试前提修正已保存；
最后Native/Chrome日志才是通过证据。所有生产身份/容量guard保留。

[M4B](../blueprint-function-library-m4b-2026-10-14/README.md)中的完整App门仍开放：原1133/4/35，
专项14通过不能替代完整回归。公开UI constructor source-aware新值持久归一属于M4D；目前
校验与Core归一不作持久canonical证明。C1没有SDK derive、typed guest或GUI验收包。
