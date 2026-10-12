# RT4d：16-bin SAH 草稿恢复前独立复核

## 基线与权限

- 仓库 `/Volumes/App/worktrees/ca75/Cell`；当前分支 `raytrace`。
- HEAD `d37c991a8ece5320af3018ca8d2f98bffbd5ff57`，开始时工作区干净。
- 当前历史包含 `155f0a31`（来源身份固定随机 Alpha）及后续 main 合并；不能沿用上一轮“Blend 依赖 prepared index”的旧结论。
- 审计草稿 `/Volumes/App/codex/Cell-raytrace-qa/rt4a/bvh-sah-draft.rs`。它当前未接入生产 builder；生产仍为 `render/src/pathtrace/prepare.rs:761–806` 的 median。
- 仓库只读；未运行 Cargo、GPU、CUA 或提交。唯一写入为本报告。

## 结论

静态复核未发现 heap、partition、深度或取消上的阻断问题。可以恢复该 CPU builder，并由主代理完成 `memory` 的 checked `2n-1` 预留和 profile 接线。首版应保留取消与叶上限；性能收益需要独立实测。

建议恢复时增加一次 **扩张后的 node bounds 有限性校验**，并增加直接 median 排序正确性测试；二者均不需要扩大算法范围。当前正常生产输入的坐标限制覆盖前者，但 helper 自身还未保证它。

## 1. Heap / partition

草稿 `partition:195–218` 与 `bin_index:67–72`：

- count scan 与 partition 使用相同 f64 bin 表达式，最后一 bin clamp 正确，避免最大 centroid 落入16。
- 双指针每次循环令 `first` 增加或 `end` 减少，必然终止；swap 移动完整 `(Bounds,T)`，不丢失 source ordinal、UV、alpha、normal/tangent 或 instance payload。
- 最终长度必须等于 cost scan 记录的 `left_count`，并拒绝空边；右 base 加实际分区长度正确。
- partition 不稳定，但对相同输入/算法具有固定执行顺序。它不承诺 source-order 稳定，也不需要为稳定 Alpha 随机地址而变成 stable partition。

草稿 `compare/checked_compare/sift:220–272` 与 `median_partition:275–305`：

- heap 为最大堆；`root < end/2` 恰是有 child 的节点范围，`root*2+1` 和右 child 条件合法。每次 sift 下移 root，底部终止。
- 提取最大值到数组尾部得到升序；取 `len/2` 的 split 可保证两侧大小 floor/ceil，满足深度证明。
- compare 依次比较选轴 centroid、另外两轴 centroid、三轴 min/max，使用 total_cmp；无序 hash、平台随机 pivot 或 T 的内容不参与比较。
- all centroids 相同时直接平分现有次序合法，也避免昂贵无效排序。
- 没有 heap bins/额外全量数组；只有 caller 的 items 和已准入 nodes。每轴固定两个16项 Bin数组在 `choose_split` 中，返回 split 后才进入子树递归，因此逻辑上不会递归保活整套 SAH数组。编译器最终栈布局仍未测量。

**测试补强：**当前草稿的 tree invariants 保证项唯一、bounds包含、深度合法，但并不直接证明 fallback 的有序 median。建议对 odd/even、反序、重复 centroid 但不同 bounds、已排序、随机小输入，比较 fallback 与独立标准排序参考的 key 前后关系及完整 payload 集合；不必要求 equal-key payload 稳定排列。

## 2. 深度与取消

草稿 `median_levels/median_fits:81–94`、候选 guard `165–171`、递归入口 `315–317`：

- `median_levels(n)` 对 ceil(n/2) 递归直到 n<=4，等价于使最大叶容量<=4所需的平衡层数。
- 每个可选 SAH child 要求 `child_depth + median_levels(child_count) <= 47`；之后若 SAH 无可用候选，median一定能完成。该性质在每次递归保留，最大 node depth<=47。
- median 本身对子树 floor/ceil 分割，仍保持这一性质。当前有效顶层数量（200k triangles / 65,536 instances）从depth0均可完成；不会因为 SAH 偏斜到depth48才拒绝旧有效来源。
- 64-entry shader DFS stack 的 pending 数上界为 depth+1，且 TLAS/BLAS分开使用；47层限制有余量。
- 不改善 cost 或无可行 split 时仍继续平衡到叶<=4，未用巨大叶规避深度问题。

取消入口、bounds scan、三轴 bin scan、partition、checked heap comparison及提取 swap均有检查。大循环每至多1024个相关操作检查一次；一个 compare 中的固定少量轴检查不是可变长扫描。固定16-bin prefix/suffix和候选循环不是取消长盲区。

它保证的是有限操作间隔，不是 wall-clock毫秒限额。一次 tuple swap的成本、线程调度及 allocator在caller预留时的延迟不在这个周期保证中。取消后 scratch items/nodes可能已经部分重排；核心调用方必须放弃整个 prepared candidate，不能发布部分树。作者源是借用输入，不会被此 scratch mutation改变。

## 3. Bounds 与容量

草稿本地 component-wise `union:42–47` 对 empty 中性，`Bin::append`跳过count0；不会调用 empty center。f64面积支持 planar/极薄bounds，不因一个extent为0错误判空。scan拒绝NaN、Inf、反转或empty item bounds。

**有限性防御缺口：**草稿 `327–342` 在有限原 bounds 上进行 f32 epsilon扩张后直接push。以直接helper的 `f32::MAX` bounds为例，扩张可溢出Inf，虽然scan通过。当前生产 mesh abs<=1e8、rebased scene extent<=1e8及transform校验应排除此例；建议仍在push前检查 expanded min/max有限，并加有限极大边界回归，明确helper合同而不依赖调用方隐式假设。

`nodes.len()==nodes.capacity()` 返回错误，禁止 Vec自动扩容；item count、base和node index有u32转换/溢出检查。恢复时需保证整体forest一次预留 `sum_BLAS(2*n_filtered-1) + (2*n_instances-1)`，typed node capacity及packed records capacity均计入forecast。不能只提高 `estimate.bvh_nodes` 的数值，却保留旧record_bytes/retained_bytes；Host admission由正式estimate复用。

当前 `memory::bvh_nodes` 仍是median精确数，未满足此接线条件。节点上界常有闲置capacity；实际len变少不表示CPU retained bytes变少。512MiB CPU/128MiB binding等限额无需提高，失败保留旧owner的合同继续有效。

当前parent `Bounds::union`仍非empty中性；SAH草稿内部独立安全，生产mesh bounds fold当前只接收非空item，暂不因此触发。但若主代理统一整理Bounds helper，应同步测试empty身份，不让未来统计/算法代码重新误用。

## 4. 确定性 / 当前来源身份

固定轴X/Y/Z与低到高split bin；strict cost <保留先到tie。f64表达式和in-place分区固定，当前草稿重复运行测试比较 node bytes与payload顺序。相同输入顺序可确定；重排作者输入、跨编译target或不同浮点优化不能仅由源码审查宣称bytes完全相同，严格回放仍应校验摘要。

当前 `prepare.rs:526–528` 将过滤前raw primitive ordinal写入 `normals[0].w`，instance `meta[3]`保留原source instance，shader `trace.wgsl:257–259`用这些source地址生成Blend key。SAH完整tuple移动保持这一合同；无需再为Alpha修改shader。

树/leaf顺序、发光表/CDF及严格prepared digest仍会改变。按最终prepared `(instance,triangle)`顺序构建emitter并进行reverse二分查找的合同要保持，profile由主代理更新。等距离不同材质的first-hit winner仍可能随遍历改变，这不由source RNG稳定解决；不能将source identity修复表述为所有旧新像素逐位一致。

## 5. 性能成本

每节点有bounds/centroid scan、最多三次bin scan以及最多一次partition；固定bins部分是小常量。纯SAH扫描部分可按 O(n*D) 分析，D<=47。

median fallback对当前整段items执行完整heapsort，单次 O(k log k)。若强重叠且centroid略有差异使各层SAH均不改善，平衡树累计可能达到 O(n log²n)，不是原先expected-linear nth selection的成本。草稿测试的“高度重叠但微小centroid差异”就是应测的fallback压力类型。

`(Bounds,GpuTriangle)`在当前表示约312B，heap的大量随机完整swap会放大内存带宽成本；TLAS tuple较小但仍移动整个instance。这个取舍换来了确定性、无新heap scratch和取消保证，不是实现错误，但不能从节点数下降推出prepare更快。

首版可保留此fallback。不要为性能把它悄悄换回无取消callback的std nth。实测若发现退化，再单独考虑可取消selection；不必在恢复时扩大算法设计。

建议报告至少列：CPU prepare wall-time、SAH split数、median fallback数与涉及items总量/最大段、node actual len/capacity、max depth、leaf size histogram、真实GPU job完成时间。后两者不能用CPU build elapsed替代；benchmark需同来源/冻结镜头/SPP/seed/尺寸并串行多次。

## 6. 无heap的forest统计方案

当前builder按 preorder追加父节点、完整左子树、完整右子树；所有mesh BLAS先后追加，TLAS最后追加。利用此layout可以一次 O(nodes.len) 检查/统计，不需要BTreeSet dedup每个instance的BLAS root。

使用固定 `[Entry { node:u32, depth:u32 }; 64]` DFS栈与scalar cursor：

1. cursor=0；每当栈为空且cursor<nodes.len，将cursor视为下一forest root，depth=0；root==tlas_root时标记TLAS，其余标记BLAS。
2. pop要求entry.node==cursor且cursor有效，然后cursor++。这验证preorder连续性，拒绝回环、重复/跳过index，无需visited heap bitmap。
3. leaf (`links.w>0`)：增加leaf计数、leaf item总数、固定 `[u64;5]` 叶大小histogram；验证count<=4。
4. internal：验证两child index有效、depth+1<=47、stack有两个空位，先push right再push left。更新per-kind max depth、固定 `[u64;48]` depth histogram。
5. 一个root的栈耗尽时，它的contiguous subtree已完整消费；下次cursor自然是下一个root。直到cursor==nodes.len，可核对node总计；如果仍持有构建输入，核对 `root_count==scene.meshes.len()+1`。现有 `PreparedScene::blas_count()`按instances引用去重，只计被引用的root；存在未实例化mesh时不能拿它作forest总root数的相等断言。

可分别返回BLAS与TLAS的nodes/leaves/items/max_depth，并返回forest totals；shared instance不重复计BLAS。注意当前所有声明mesh均建BLAS，包含未实例化mesh；统计不应假称只计visible或used BLAS。

这是约1KiB量级的固定栈/直方图状态，无heap；按每1024访问节点检查取消。诊断stats可计算后用于报告，不加入GPUrecords、作者参数或render digest。若记录左先DFS stack peak，应命名为该遍历顺序的peak，不能冒充所有ray近远排序的真实最大pending；全排序安全界仍用depth+1。

若未来改为非preorder/非contiguous node layout，这个方案必须同步调整；不要删除entry.node==cursor校验后继续声称一次遍历覆盖forest。

## 待运行验证

恢复后需先跑草稿7项CPU测试、补充direct median oracle及expanded finite guard测试、更新forecast容量测试和Source Alpha重排回归；再由主代理串行运行真实GPU nearest/shadow/emitter pairing及冻结场景性能。

本轮没有执行以上验证，没有Native当前bug或SAH收益结论。报告不覆盖修改后的memory/profile接线、跨平台浮点bytes一致性、实际stack frame布局或真实资产fallback比例。
