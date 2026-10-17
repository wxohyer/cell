# M4C1 Core numeric 中间实现只读复核

日期：2026-10-14。仓库 `/Volumes/App/worktrees/09ff/Cell`，基线 HEAD `e3aeaa8edb8454a94440677488ba53c8bceedfdf`，分支 `codex/blueprint-function-library`。现场 M4C1 工作树未提交，Root 在复核期间继续修改。本文最后复读包括 actual-closure numeric predicate、300普通Float变量回归、public numeric fanout 与 faulted/无关订阅扫描修复；不把前一快照的已修项继续当作当前缺陷。

本次只读源码、diff 和现有日志；未修改仓库文件，未运行 Cargo。以下为源码推导，不以编译成功替代预算、完成门或作者验收。行号是读取时位置，后续可能漂移。

## 最后复读结论

核心 numeric admission、dry rebuild、sealed Recipe::Number、owned/shared materialization 与接收方 frozen layout 目前未发现可证实的 numeric 绕过或新增正式分配低估。之前的 Library-only Runtime 路由、fanout 全批预检和 binding plan copy credit 已补 numeric。table-wide predicate也已改为actual reachable closure，先前P2已关闭，不再是当前未修问题。

最后一次只读搜索确认 `runtime/src/numeric_fanout_tests.rs:253,260` 已使用 `type_requires_numeric(actual root)` 与 `values_require_numeric(actual values)`；中途发现的已移除helper引用也已由owner修复，不再是当前未修问题。本次不运行Cargo，不据此推断最后构建结果。

## 已关闭 P2：未使用 numeric 不再降低普通变量容量

`blueprint/src/controlled_value.rs:44-65` 新增无堆 `type_requires_numeric` 与 `values_require_numeric`：从实际Typed root查唯一TypeTable，只沿Array.element/Struct.field Typed边访问，只有可达成员Some才触发。普通Int/Float值直接false，不受表中unused numeric影响。Library Source授权继续由独立路径负责。

现场真实回归 `runtime/src/library_type_tests.rs:937-945` 使用300个普通Float(-0.0)变量、unused Definition Number32 Array表、`variables_per_instance=512`，经正式RunSession.register_instance创建成功，变量数量300且读回-0的to_bits保持。`root/runtime-unused-numeric-first.log`记录1通过/0失败；本次只读取该原始结果，没有重跑。

调用点已更新：`runtime/src/canonical_admission.rs:16,110,179,265`使用本批actual values；`binding_plan.rs:323`使用actual initial values；public source与有效实际receiver的payload predicate在 `public.rs:1118,1125`。VM `invocation/collections.rs:19,26`改为constructor TypeKey，Make/Set对应`:74,122,141,186`在first clone前收费；get/enum等非constructor传None。无关None容器不再因为unused Some额外收第二payload/scratch。

### 可达扫描的失败开口与费用复核

- `walk`使用固定 `[Option<&TypeKey>;64]`，无key clone、Vec/Map/String分配；64-key seen使DAG只扫描每个可达声明一次，重复key返回false只表示已扫过而无numeric。当前正式Prepared表已限制≤64、成员≤256、无环/深度≤32，访问次数有现存声明预算上界。
- 单独helper对缺key或超过seen容量返回false (`controlled_value.rs:46-48`)，因此它是**工作predicate，不是验证器或授权证明**。在正式路径中超64/递归/missing child表先被Prepared/type validation拒绝，64已见之后不可能再有第65个合法未见key。VM在predicate前已有complete preflight，Runtime在schema/instance/public发布前保留完整typed validation。没有找到利用这些false分支发布错误numeric值的正式入口。
- 接收方numeric若位于Definition外壳的Nested Named子声明，Array/Struct Typed边会继续查到，不要求value含Library source；scope缩小没有恢复旧Library-only漏洞。public predicate仍查每个有效receiver actual table，完整fanout门仍 `library||numeric`。
- predicate不分配正文或recipe，因此新增扫描本身无copy credit；进入numeric work后仍dry→retained/copy/temp/projection门→reserve→plan→materialize。VM仍在first clone前预留保守完整第二payload+按nodes recipe scratch，缩小predicate只去掉无numeric closure的附加费用，没有删掉受约束路径预约。
- actual numeric批次保留既有256 roots限额；没有把plain批次强行塞进它，也没有通过提高root上限取消资源预算。已可达但空Array仍可能保守预留，因为closure有numeric；这是当前合法的保守reservation，不是unused declaration干扰。

## 本次复读确认已修的问题

- `runtime/src/library_types.rs:89-115` 的Array比较包含 `element_numeric==actual_numeric`，Struct比较包含 `a.numeric==field.numeric`。删除numeric或Number32→Number/放宽约束不能仅凭相同Source通过。`type_source_boundary.rs:190-192`仍调用正式layout门。
- `runtime/src/canonical_admission.rs:15-17,109-112,177-181,263-267` 已使用 `library || values_require_numeric(actual program.types, actual values)`。Definition显式numeric不再跳过Core candidate，无关scalar不误触发。
- `runtime/src/public.rs` 的subscription copy credit、fanout credit和全部receiver预检均使用 `library||numeric`（复读全批分支在`:1232`）。numeric-only不再落到未经全批预检的逐receiver投递。
- public预扫描已只检查 `subscription.target==source`，使用同 `validate_endpoint` continue规则，只匹配Event.local==event，失效caller继续跳过 (`public.rs:1119-1125`)。本次初读发现的“无关/faulted订阅通过?阻断source”回归已修，不再是当前发现。原故障机制在 `scheduler.rs:1071-1122`；`session.rs:651-661`拒绝faulted实例。
- `runtime/src/binding_plan.rs:322-324` copy credit已含actual initial-values numeric closure；前面的`:307-309`接纳已numeric-aware，后续initialization与vars接纳继续同门。
- `blueprint_definition/src/controlled_types.rs:319-387`新增author normalize先验证完整值再写canonical数字。variable/local/slot正式Command入口见 `editor/blueprint/src/behavior.rs:2929,2981,3012`，`local_authoring.rs:188,240`，`attachment_authoring.rs:615,835`。不再只丢弃normalize返回值。

## 成本顺序、低估与绕过检查

| 链路 | 观察与结论 |
| --- | --- |
| Compiled元数据 | `controlled_value.rs:22-39`携带同Definition NumericContract；`type_source.rs:642-659`和`typed_compiler.rs:116-134`两条投影均clone完整metadata。没有SDK-only规则副本。 |
| borrowed preflight | Array `controlled_value.rs:197-204`、Struct`:299-311`调用numeric_number并逐层typed check。越界Integer、f32overflow、舍入后越bound均发生在with/new正文复制前；预检返回结果暂不写输入，后续sealed归一。 |
| 表校验 | `controlled_value.rs:408-440`限制numeric只能配Int/Float并委托NumericContract.validate_for。不会借Some把String、Named、Bytes变成numeric；dynamic dry仍检查exact nested ValueType。 |
| 数字归一 | helper `controlled_value.rs:53-74`只做Int/Float↔廉价ScalarValue桥接；整数不转f64。Float的Number/Number32由既有scalar policy归一，bits不同才生成变换。 |
| dry成本 | `canonicalization.rs:642-647`数值变化canonical=false且rebuilds=1；Array`:708-718`因此重建items计费，Struct`:764-774`计field/header/String路径；过去header-only低估原因已经移除。 |
| sealed plan | `canonicalization.rs:281-335`从接收表读取element_numeric/field.numeric并生成Recipe::Number；准备期间table不可变，正文与recipe私有。非法numeric不存在plan/apply绕过。
| copy/materialize | Number recipe copy=0 (`canonicalization.rs:381`)，apply仅写sealed f64 (`:430,486`)；包含路径仍付Vec/map/Arc费用。owned record移动成员，shared record复制String按原dry收费，未把numeric变换当“整个container零copy”。 |
| 真实VM first clone前门 | `invocation/collections.rs:19-42`按nodes先step，再预留原payload+保守第二payload+`nodes*(size_of Recipe+192)` scratch；ArrayMake/Set、StructMake/Set在`:73,122,141,186`调用charge后才clone。观察到路径顺序正确；未找到可以证明新实际allocation超出全部已有refs/payload/scratch reservation的向量。 |
| VM统一边界 | `invocation.rs:2772-2929`仍dry→combined capacity gate/reserve→prepare→materialize。numeric加入既有same-table算法，没有在task结果、return或effect缓存后另加未计费clamp。 |
| Runtime信用 | canonical admission先检查retained+copy+temp/projection峰值，再reserve_bytes_copy，后建candidate与materialize；既有数据/source权限校验独立。未发现budgetguard后又改变numeric合同。 |
| Prepared scratch | typed validatorstack新增numeric借用(`controlled_value.rs:675-719`)；`prepared_program/scratch.rs:419`仍用较大的 `(ValueType,&Value,usize)` 并4倍slack计行。实际stack元素是引用+引用+Option借用，因此没有证实新增指针导致该现估算变小。不要把之前“应检查stack宽度”的审计建议误写成现已证实低估。 |
| 固定numericmetadata费用 | NumericContract/ScalarConstraints是inline固定体积，无String/Vec backing；Compiled/raw费用采用size_of/size_of_val，新Option体积自然计入。Source backing不按每个字段重复收。 |

直接 `TypedArrayValue::new/with_item`、`TypedStructValue::new/with_field`只接受有界Core limits，没有Run credit；正式VM已先扣其保守费用。不能把Core构造器“默认可构造”解释为Runtime授权。此边界是原设计的一部分，不是本次新增旁路。

## Definition None、Eq与hash

- `numeric_number(None,...)`直接返回None (`controlled_value.rs:57-59`)；dry/plan只有Some产生numberrecipe。旧DefinitionNone的Float保留f64精度及负零，未发现被默认套Number32/额外range。Color/Vector目前仍只校验有限，M4C1没有私自更改其legacy行为。
- 纯没有Some的Program保持旧Runtime快路径；混合表也按actual reachable值决定，unused Some不再改变普通变量容量或None叶子正文，见已关闭P2及300变量日志。
- Definition TypeDeclaration/StructField/NumericContract与Compiled描述保持PartialEq，没有为未验证NaN候选伪造Eq。TypeKey/TypeSource继续完整source identity，Arc只代表物理共享。
- SDK canonical仍serialize完整types投影，numeric自然进入types/callable digest。`library_type_contract.rs:384-455`新增测试覆盖Number32/Number、range变化和bounds -0/+0同digest。JCS formatter (`serde_json_canonicalizer-0.3.2/src/jcs.rs:205-217`)委托ryu-js的finite规范格式，并拒非有限，不对bounds按Number32舍入。已有rawless None序列化跳过numeric，未发现新持久字段强行写None。

## 从现有日志观察到的测试范围

这里只读取Root日志，没有重跑；这些日志没有绑定本次最后源码SHA，不能视作最终冻结快照验收。

- `root/core-numeric-tests-second.log`：3条Core numeric Native通过（Array new/update、dry rebuild/复制前拒绝、窄integer拒绝）。
- `root/core-numeric-chrome-first.log`：实际headless Chrome相同3条通过，日志含Running headless tests in Chrome。
- `root/core-vm-numeric-correct-env.log`：1条VM低预算first-clone前拒绝通过；该用例仅单元素Number32 ArrayMake，不能覆盖所有nested/shared/capacity案例。
- `root/runtime-numeric-layout-first.log`：1条frozen numeric删除/放宽拒绝通过，失败后instances/prepared registry为空。
- `root/runtime-unused-numeric-first.log`：1条真实RunSession的300普通Float变量/unused Number32声明/512容量回归通过，-0bits保留。
- `root/sdk-numeric-digest-second.log`：1条numeric mode/range/digest测试通过；first日志曾失败，不能引用first作通过证据。

建议在冻结前确认真正针对路径的回归，而非镜像实现：Definition-only public signal完整fanout后receiver失败无prefix；新增VM预算门在shared Record含大String、nested List路径中的零复制拒绝/成功canonical body。普通变量容量回归已由300变量正式Runtime用例覆盖，不再建议接受旧table-wide scope限制。

## 阶段边界与只读关闭

本次范围为C1 numeric合同、同一TypeTable、variable/local/slot Command规范化与合法默认建议基础。public UI constructor持久归一明确留M4D，typedSDK执行留M4C2；未把这两项列成C1已实现能力，也未将它们当作本轮新增绕过证据。

本次预算/规范化核心复核可以关闭：没有独立确认的新低估或numeric绕过待修，table-wide scope P2已修且有正式Runtime回归，已移除helper测试引用也已同步。源码继续变化、广泛Native/Web与实际作者验收均由Root完成，本审计不授权用编译代替这些门。
