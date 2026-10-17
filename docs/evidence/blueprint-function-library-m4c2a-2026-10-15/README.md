# M4C2A Native typed SDK基础验收

2026-10-15，基线 `82237e1e03a5d4c0c5d0bb0168d4651be3129b9d`。本阶段仅Native基础；
整个M4C、M4D、M5仍未完成。typed guest/raw/Wire/后端执行与typed GUI冷重开尚未接入，
`guest:true`在typed宏分支明确拒绝。Native直接Rust执行不作为WASM双宿主证据。

## 结果

SDK复用AuthorValue候选和唯一TypeDeclaration，不生成持久值家族/DefinitionId/运行来源。
public BlueprintData只供应候选转换；实际LibrarySpec/完整exact ref/target与in/out全部核验。
immutable AuthorTypeContext取真实Definition或纯Library slice，借用递归验证深度32/node有界，
没有可变callback/whole-work heap Vec。Color=[f32;4]、Vector=[f64;3]有限/正零，无clamp。
新primitive字段不扩sealed Scalar；旧scalar/buffer/raw拒绝Named/Color/Vector，旧golden通过。

三种derive要求稳定key，List有限newtype，tag Enum无payload。真实traits决定alias f32和窄
整数；类型/字段/变体沿Definition现派生helper。typed函数与显式types库表生成同一static
描述、Native元数据及invoker；共用检查器的规范default被保留。手写trait不授予来源；
缺失/重复/递归闭包由正式LibrarySpec工厂拒绝，没有把derive展开成功视作库已发布。

SDK共享预算覆盖DTO capacity、String/List/Record/tuple/key、metadata及ID生成工作。
完整defaults/given tuple先借用预检再复制，后项缺失不会clone先前String default。
公开官方single/tuple conversion入口也先预约Vec；output库存/keys先于转换，NodeResult仅
委托。任意手写trait/Native业务私有分配仍属既有可信Native代码边界，不冒称SDK隔离任意Rust。
最终输出完整验收后才返回，无部分tuple。审计中发现并修补的费用、resolver稳定性、default
规范与宏遮蔽问题见精选只读报告；当前报告的最新结论与历史原文明确分开。

## 验证

Native SDK all-targets 60，Macro unit9，Definition76，Core196；调用方Editor255/3既有ignored、
Frontend272/2既有ignored、Runtime183。App run_compile14实际测试通过，包含真实Shared reader/
CompositeHost安装；不能替代完整App门。最终workspace all-targets与SDK/App wasm32编译通过。
Core同体实际Chrome组件专项1通过（有限/位宽/+0）；没有SDK direct browser/typed guest运行。

实际业务对照验证typed Record/List/Enum、tuple5输出、primitive参数、Colour/Vector与f32alias。
Native默认描述与调用的0.1、-0位模式一致，static同值传播源码同时核验。错误名义身份、
越界/溢出在业务前拒绝；metadata/decode额度不足、错误output slots/长keys复制前拒绝。
真实macro consumer编译验证依赖改名、shadow Prelude/assert及函数名__cell_inputs正例，
shadow assert也不能关闭错输出数量的const门；generic/payload/空整数交集/匿名Vec负例拒绝。

Cargo.lock无改动，Rust1.99.0/locked/offline与统一专用缓存。fmt/diff/docs/格式/依赖门通过。
[来源日志](manifest.json)、[源码指纹](source-sha256.json)保留基线和独立SHA；原始失败、
修复前读数和缓存仍在 `/Volumes/App/codex/cell/blueprint-function-library/m4c2`。
Core组件fixture首次错误复用in/out key，在保留唯一key生产guard下修正并Native/Chrome复验。

## 尚未完成

typed raw/profile/Wire/真正guest Native与Web执行属于M4C2B；compound callable defaults/
parameters/author overrides与UI public constructor持久归一、实际typed GUI author/run/冷重开
属于M4D。M5仍需发行/离线/故障恢复/性能和完整App门（原1133/4/35）。基础提交不表述为
M4完成；此前M4A Native保留用户节点后重开、M3D Bytes Web证据仍是各自原阶段结果。
