# M4D4B Inspector AuthorValue schema / queue 只读审计

日期：2026-10-15。HEAD：`054a5c511a0a64316e246d6e7a363bc82100b33a`；当前dirty为Root授权实施中的D4B修改。本审计只读schema新增两个helper、frontend submit入口，并追踪metadata/context/既有field queue及正式override reducer。只写本报告，未改生产/测试，未运行Cargo，不争用build锁。

## 当前结论

**当前目标范围未发现可证实的Source、候选验证或原revision/single queue生产阻塞。** 新helper在候选clone前执行借用完整类型/预算验证，归一使用Definition唯一合同；Frontend提交持有原完整Context并复用既有queue_field，不创建第二条作品写入或私有作者图。

审计中指出过一个有界成本问题：library_edit为试跑reducer克隆整个node.property，连同无关compound overrides。Root已在当前源码改为保留actual import/function_id的空override临时候选，再调用同正式apply_override；此项已关闭，不能继续当作当前未修。它此前受有效Definition全局上限约束，未证明是无界或Source提权。

## 1. 类型来源与稳定字段归属

- BlueprintInspectorMetadata::new按context.graph检验definition id/graph，再完整Definition.validate；set_author_metadata对新输入重新构造该metadata，对旧同Arc仅作不可变快照memoization。Arc身份在此用于避免重复验证，不授予Runtime Source或实现安装权限。
- schema.library_context要求Inspector graph与实际Definition匹配，实际graph中存在该node；template/property/dynamic_pins/稳定pin序列必须与视图投影一致。不会以仅同NodeId或UUID文字接受过期投影。
- library_field从actual Definition.library_callable解析retained import/spec/reference，输入按namespace/function/role/key派生PortId、parameter按namespace/function/key派生FieldId匹配；foreign函数、方向、旧field无匹配即拒。
- contract default使用Library-local NamedType，override使用当前Definition的LibraryType{import,type_id}。library_author_field_with_context先按各自实际context验证，default归一后仅将已验证的内部Named地址递归限定到实际import。override不做任意来源替换。
- 返回的LibraryAuthorField只是有界display/draft候选，ty是作者地址，既不构造Runtime TypeSource，也不证明后端实现已安装。Diagnostic明确将运行可用性交给编译核验，允许编辑retained合同不等于执行授权。

## 2. 借用预算、完整验证与归一

library_author_field_with_context在value.clone之前调用validate_library_field：override经Definition.validate_library_call_value，default经validate_library_author_field和actual import.library.types。两者都复用有限copy_cost、完整Record/List/Enum布局、真实nested numeric与finite规则；Bytes明确拒绝。

author_field_edit_with_context对新&AuthorValue先按actual field/import完整验证，再clone、normalize_library_call_value；之后才构造semantic edit。invalid类型、foreign import address、missing/unknown成员、List上限、非法variant、窄整数/f32溢出、深度/nodes/正文超限不会在归一前被当成合法新值复制。

借用验证确认完整树后，后续qualify只改地址、normalize只改数值，不增加结构。普通Default语义不被虚构None/零值填充；parameter-only Named可得到None候选，实际提交仍需合法完整值。

最后library_edit现在调用library_context取得actual call，仅复制短function_id和import identity进入空override临时LibraryCallProperty。它仍复用正式apply_override校验所选field及semantic envelope，避免复制无关旧payload；真实Command保持对原完整作者状态的操作和最终整体预算检查。

这里的1MiB/16k nodes/depth32/String64KiB是既有AuthorValue copy plan/field门，不能把它写成整个GUI所有临时semantic DTO/控件的精确总heap上限。Semantic转换、队列与当前值候选仍有有限额外拷贝。本轮未做allocator峰值测量；没有据有限field验证声称全GUI零分配。

## 3. 原revision lease与单队列

submit_inspector_author_value在任何schema候选构造前要求：

- state.context和author_context均与调用方传入context完全相等；完整Context含Project、Asset、Definition/Graph、ProjectRevision、document_revision。
- 当前选择仍是原node，read_only/busy为false，pending_field/pending_wire/pending_move均为空。
- 当前actual inspector field仍为FieldEditorKind::AuthorValue；已连接input等Readonly展示门不能通过这条提交入口。
- metadata.context匹配原context，schema进一步检查actual node/property/pins及稳定字段归属。

helper返回normalized value后，当前值也通过同bounded schema读取/归一；两者相等则不queue，不把合法no-op变成无意义事务。比较发生在规范化后，finite/positive-zero已检查，不靠浮点Eq来代替归一验证。

需要写入时只调用一次既有queue_field，FieldLease保存传入的原context/node/field。queue_field将同kind放进PendingField和既有BlueprintEditAction队列，action.context就是lease.context；没有替换新revision、自动重试或第二条写路径。前置pending门防止第二次structured提交并行入队。Some(value)表示接纳/规范化后的预期候选，不是已持久Applied回执；None不应被caller当成写入成功。

后续reject/sync_author_snapshot保留已有correlation行为：新revision正式图到达才退休pending，旧context变更不能让这里产生隐式rebase。结构化Draft如何呈现busy/conflict/late Applied由新增rows层负责，本审计未把它当成已经跑过的UI证据。

## 4. 已关闭的有界clone放大问题

旧library_edit的`let mut candidate=node.property.clone()`复制该节点全部旧override，即使只编辑一个小field。实际frontend metadata先完整Definition.validate，所以旧结构有全局16MiB/131072node门，但一次小编辑仍会复制无关正文，所选新值的1MiB门不能被描述为覆盖这些额外副本。

当前改法是合适的最窄修：实际import/function_id+空maps临时验证candidate，继续调用同正式reducer。无关旧值不再复制；没有引入替代声明、绕过所选字段校验或把临时候选当作品。当前报告不留未修项；最新改法是否编译/回归通过需Root日志，本轮没有Cargo。

## 5. 待验证边界与有意义回归

以下是应由Root当前测试/实际运行提供的证据，不是本轮已通过counts：

1. Named输入contract default显示候选转为actual import-qualified地址；parameter-only Named无默认可编辑Enum/完整值，Reset恢复absence而非伪造零值。
2. foreign import同TypeId、foreign FieldId/PortId、旧node pins/property、另graph/asset/revision context拒绝；无新edit且作者图不变。
3. late malformed成员、窄整数、f32舍入/溢出、Color/Vector finite/+0、bytes/depth/nodes/string上限在clone/queue前失败；ordinary数字展示不把binary64误缩成f32。
4. pending/busy/read-only/connectedinput时不新入队；确认一次恰有一个原lease Action，重复confirm不双发；冲突后Draft保留原lease、需显式刷新，取消零作品写入。
5. 选择新node或切换context后，旧Draft不能写向新节点；late Applied仍按原receipt消费，不能造成重试或新revision替换。
6. 最后临时reducer改法在包含大量其它合法compound overrides的node上保持单field输出相同且不clone其它payload；整个Definition超aggregate预算仍由正式Command拒绝，不能把前端预检当作Project批准。

## 限制

本次只读核对两个schema helper和submit queue链；未运行新inspector_compound_tests，未验证真实ProjectSession执行/Undo/保存冷重开、实际Native/Web GUI点击、弹窗布局和输入焦点。也未将retained库合同当成SDK/Runtime安装或来源授权。原有Input→Draft→ProjectCommand权威边界没有因本次候选API被替换。

## 最后源receipt

7文件集合（按path排序，每行`sha256  path\n`后SHA256）：`cd1c1ed031f43fccc7c7d08dbd1ad1b6b575e72d9ecd3c70d74dd2d45b894c14`。含Root刚收窄的library_edit临时候选，不代表未提交D4B全部源码冻结。

| 文件 | SHA256 |
| --- | --- |
| editor/blueprint/src/inspector_schema.rs | fe6501da974606197420797c96f25fb0b3d5c5e12550ac040dcab3be00eda48e |
| editor/blueprint/src/function_library.rs | c63eb0bce007af7adc570f0f2b04485aca3ca2ab6b1d489527240cb511b1625f |
| frontend/blueprint/src/blueprint_surface.rs | 05d5bbe8f0c5f2a159378fdf3f49ed585de84280906267cc1aab99a20461a0d0 |
| frontend/blueprint/src/blueprint_field_feedback.rs | 1d290a6b1d2e95ead6f958be57e1e96801b4939d3cb909551a8fbab1d668288b |
| frontend/blueprint/src/blueprint_actions.rs | 08a2d8df5d62ac43d3e69e6bbb35e4bf39aa9c2109e18ef9684bf843e3b4c4b4 |
| frontend/blueprint/src/inspector_metadata.rs | d2b619c73ca70d954a02bec419d084f3e14942709f8ab332e48d39ad7d79129a |
| blueprint_definition/src/library_call.rs | c89059514fe67b06f62a41250578d30afb861733e369a32cdf1d6d0adfa00348 |
