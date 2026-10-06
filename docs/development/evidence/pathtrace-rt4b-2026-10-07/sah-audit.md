# RT4 binned SAH 独立源码审计

## 基线与范围

- 审计时间：2026-10-07。
- 仓库：`/Volumes/App/worktrees/ca75/Cell`，分支 `raytrace`。
- HEAD：`ec5fc02b6b14cf7d220f1b42666acd80c6fdeee7`。
- 开始时工作区已有 `arena/raytrace/src/bin/headless.rs` 修改；该文件未修改，本报告未修改任何仓库文件。
- 审计对象：当前 median BLAS/TLAS builder、准备布局估算、shader 的索引消费及严格快照。尚未存在本轮 SAH 实现，以下是实施约束，不是实现验收。
- 未执行 Cargo、CPU/GPU 测试、CUA 或 Native 应用；唯一写入为本报告。

## 结论

可以把 binned SAH 收敛为 CPU 准备算法变更：复用现有 contiguous leaf、完整 item 重排、共享 BLAS、48 层约束与原 shader wire layout。实施前必须同步修正节点容量上界及空 Bounds 合并；明确重排对 Blend 随机地址、发光 CDF 和严格回放的影响。不能仅替换 `select_nth_unstable_by` 后沿用当前精确 median 数量估算。

## 1. 节点容量与 managed peak

源码位置：`render/src/pathtrace/prepare/memory.rs:63–84,120,162,215–257`；`prepare.rs:270–280,524–527,619–622,672–709`；`arena/raytrace/src/cpu_prepare.rs:12–45`。

当前 `bvh_nodes(n)` 按相等中位分割递归，计算的是该算法的精确节点数，不是任意二叉树上界。例如 n=8 当前为3节点；若 SAH 连续选择 1+7、1+6、1+5、1+4，仍保留叶最多4项，却会产生9节点。直接沿用估算会使 nodes push 扩容，最终可能被 actual capacity 检查拒绝；packed records 的预留及 Host 的先行 admission 同时失真。

最小安全处理：

1. 每个非空 BLAS/TLAS 使用 checked 的二叉树上界，通用 `2*n-1` 足够；若只允许 n>4 分割，可证明更紧的 `n<=4 ? 1 : 2*n-7`。选择并测试一种，不继续假称 median 精确数。
2. 依此预留 `nodes.capacity` 与 `records.capacity`，预算仍计算 typed records 和 packed records 两份；不能按实际 len 省略已预留容量。
3. 现有 200,000 filtered triangles、65,536 instances、128MiB 单 binding、512MiB CPU 输出限额保持。保守 capacity 会改变准入边界；小树实际 len 下降不等于 retained capacity 下降。
4. 保留“之前 filtered 面 + 本 mesh raw 面”的 admission 规则及严格零面积过滤；不要改成全场景 raw 总量限制。
5. 固定 bin/prefix/suffix 数组可放栈上，无新 heap 即不新增 managed array；当前 estimate 明确排除递归栈，但须单独记录新栈布局与最大深度。如果增加 primitive ordinal、centroid 数组或稳定 partition 临时 Vec，必须按真实 `size_of` 和同时存活阶段增加 scratch，而不是认为算法名称变化无需预算。
6. `PreparationEstimate.bvh_nodes` 及现有 exact-count 测试（`render/tests/pathtrace_preparation.rs:87`）需明确变成上界语义。Host 已复用正式 estimate，无需新建另一套 SAH 估算器。

## 2. Bounds empty 与数值

源码位置：`prepare.rs:715–751,763–780`。

**现有 `Bounds::union` 不适合直接合并空 bin。** 它依次 add(other.min)、add(other.max)。有限 bounds 与 empty 的 `[+inf,-inf]` 合并，会扩展为 `[-inf,+inf]`；empty 与 empty 也不是 empty。当前 fold 只接收非空 item，所以正常路径尚未触发这个问题。

SAH 的 prefix/suffix 必须采用 component-wise min/max 的中性 union，或只合并 count>0 的 bin；空 bin area 必须是0，不调用中心/尺寸/归一化。禁止把空 bounds 写进实际 GPU node。

建议在未扩张的 primitive bounds 上计算 cost，使用 f64 的面积与归一化；GPU node 仍保持原 epsilon 扩张。轴上 centroid 范围为0、parent area 非有限/非正、bin 切分任一侧为空时，进入确定的 median fallback。平面 bounds 不是 empty，不能仅因一个尺寸为0就当空或全退化。

最小 cost 可为固定 `Ct + Ci*(Al*Nl + Ar*Nr)/Ap`。首版固定 bin 数和固定轴/分割 tie 顺序即可；不引入按材质、透明率、光源重要性等加权。所有 bin 归属使用同一计算函数：cost pass 与 partition pass 不允许各用略不同的 f32/f64 边界。最大 centroid 必须 clamp 到最后一个 bin。

## 3. 深度、支持集与取消

源码位置：`prepare.rs:752–795`；`shaders/trace.wgsl:212–219,269–295,315–349`。

当前 depth>=48 返回错误；median 在现有计数限额内自然很浅，SAH 单侧偏斜可能使本来有效场景突然超过深度。shader 的 TLAS 与 BLAS 分别使用64项栈，无运行时溢出检查；CPU 深度界是必要安全条件。

最小设计是接近剩余深度预算时强制 median，不能等递归调用到48才整体拒绝，也不能以一个巨大叶逃避约束。可按剩余深度是否足够容纳 median 叶容量判断，或在足够早的固定 depth 后统一 median；需证明最深 node<=47，待处理 sibling 数量<64。

SAH 不应改变所有有限非零几何的支持集；同 centroid、重复 bounds、稀疏远离 primitive、planar 与极不均衡分布均应 fallback 成功。禁止 spatial split/复制 primitive，以免改变当前唯一索引、发光计数和内存模型。

当前取消只在递归入口检查一次，节点整体 bounds fold 和 median selection 中间不检查。新 SAH 的多个 O(n) 扫描和 partition 应每至多1024项检查一次，轴/候选循环保持固定小预算；fallback 的排序/selection 也要记录最大不可中断步骤。检查失败返回既有 cancellation 错误并由 Host 释放 reservation，source 不被改变。深度封顶同时令累计扫描量有 O(n*D) 上界；“线性 SAH”不等于总构建时间严格线性。

## 4. 重排、identity 与 Blend

源码位置：`prepare.rs:22–42,471–525,563–622`；`shaders/trace.wgsl:247–258,274–276`。

- 当前重排的是 `(Bounds,GpuTriangle)` 整体或 `(Bounds,GpuInstance)` 整体。SAH 必须继续移动完整 payload，保持 positions/normals/tangents/UV0..3/colors、material、determinant、transform 的绑定关系；不要只重排 bounds。
- 每个 mesh 仍只生成一个共享 BLAS。叶 `[base,first,count]` 必须对应最终 contiguous items；右子树 base 加实际左侧长度，不使用旧的 n/2。
- Instance `meta[3]` 保留原 source instance ordinal，CPU emitter construction 用它查 source mesh/material。它必须随着 TLAS payload 移动，不能写成新的 prepared index。
- 当前 Triangle 没有保留原 source primitive ordinal。shader Blend hash 使用 **prepared triangle_index 和 prepared instance_index**，不是 `meta[3]`。故仅改 SAH 重排也会改变相同 seed 的 alpha 接受、guides 与后续路径；这不是单纯遍历顺序不影响 RNG 的情况。
- 首个最小边界可以保持现有 hash 语义、明确 profile 变化并接受固定 seed 噪声路径变化；需要 analytic/multi-seed 分布验证，不要求旧新像素逐位相同。若目标要求 source 随机身份跨 builder 稳定，则需另明确 source primitive ordinal 的储存位置、scratch/ABI、shader 与 profile 变更，不能把原 prepared index 冒充 source identity。
- 等距离 coplanar 命中目前 `distance>=maximum` 拒绝后来的候选，首个命中胜出。新遍历/叶序可能改变等距不同材质 winner；要明示 tie policy 或单独测试，不能宣称所有 source 都物理/逐位完全不变。

## 5. 发光、CDF 与严格配方

源码位置：`prepare.rs:623–670`；`prepare/lights.rs:85–185`；`shaders/trace.wgsl:431–479`；`prepare.rs:123–165`；`arena/raytrace/src/snapshot.rs:311–318,549–550`。

保持先 analytic lights、后按最终 `(prepared instance_index,prepared triangle_index)` 递增生成 emitter 的顺序。`emissive_pdf` 对此执行二分查找；源顺序/CDF权重排序不能覆盖这个索引合同。Emitter geometry、材质 UV/alpha 查询和 hit reverse 查找必须都引用同一最终数组。

CDF 在重排后重新生成。f64 权重总和与 prefix 的累积顺序及 stored f32 差值可改变；NEE categorical 划分和随机路径也会改变。完整面积/PDF支持与 Mask/Blend radiance contract 保持，不能借 SAH 给 PDF 乘 coverage。现有 CPU/GPU light pairing 回归应重跑，不能用单张不透明截图替代。

Prepared digest 包含 triangles、packed records、light CDF、offsets 等实际 bytes，所以 BVH/topology/order 改动会改变摘要，即使作者来源完全相同。**必须更新 `PREPARED_INPUT_PROFILE`**，使旧严格配方在前期明确拒绝；不要移除 digest 比较以求旧配方继续运行。若改 shader/random identity，也同步相应 renderer/shader 档案。作者 recipe 参数不需要增加 BVH 字段；固定 CPU builder 可以是内部 profile 的组成部分。

重复准备、Native/wasm 的相同源重建要保持确定性，bin 数、轴遍历、cost tie、fallback tie 规则固定。若加入原 ordinal 作为 tie-break，纳入第1节预算。严格回放所需 profile 变更应与本算法同一提交边界。

## 可实施的首版边界

固定 bins 的 object split；叶上限4；BLAS/TLAS共用 CPU builder；不改变作者 scene/material/recipe、不 spatial split、不增 GPU storage binding、不同时做 node compression 或 traversal shader 优化。保留现有布局、epsilon 与 source rebasing；新增中性 Bounds、可证明 node capacity/depth fallback、扫描取消；重建 emitter table/CDF并更新 Prepared profile。

对于固定seed变化，首版采用上文明确的 profile 边界；若主代理选择 stable source RNG，则应将它单列为更大的 shader/identity边界，而不是隐含加入性能优化。

## 必须验证的最小矩阵

| 层次 | Fixture/检查 | 验收 |
| --- | --- | --- |
| CPU Bounds | empty+empty、valid+empty、empty+valid、planar、finite大/小范围 | empty中性；非空有限；area空为0、平面非误判 |
| CPU tree | n=1..9、同centroid、空bin、最大centroid、多个远离outlier、48层风险链 | 全部item一次；leaf范围无空/越界；bounds包含全部后代；深度<=47；无额外复制 |
| CPU budget | SAH偏斜n=8及较大skew、多mesh、共享instances、filtered/raw旧规则 | nodes.len/capacity与packed capacity不超过forecast；Host峰值/失败退款；旧限额不提高 |
| CPU cancel | bounds/bin扫描、partition、fallback、深层递归中取消 | 有界检查间隔；source不变；Host旧Prepared Arc保留、reservation退款 |
| CPU identity | mesh含不同UV/alpha/colors/tangent，多个材质与负det实例 | 完整payload仍对应source；meta[3]正确；emitter最终索引有序且引用有效 |
| CPU digest/recipe | 同源反复prepare、元数据改名、旧profile、固定recipe新回放 | 新digest确定；改名不变；旧profile明确拒绝；新同路径回放吻合 |
| GPU ray oracle | SAH与暴力triangle hit/visibility，轴平行ray、背面、负scale、深树、source transforms | 独立几何/最近hit oracle，明确等距tie范围；shadow与nearest保持合同 |
| GPU Blend/Mask | 同seed重复运行、解析两层alpha、多seedSEM、mip政策/receiver/guide | 新builder内部确定；coverage与解析值一致；不把旧新像素差当新bias证据 |
| GPU emission | 多instance共享mesh、多贴图Mask/Blend、analytic prefix、PDF pairing | 前反PDF配对；完整面积支持；不遗漏 emitter/不coverage乘PDF |
| 性能 | 同冻结来源/镜头/SPP/seed/profile/尺寸，分别测prepare wall-time与真实GPU job | 报node数、depth、capacity、CPU峰值、构建时长与完成时长；小scene退化单列；GPU需预热/串行多次 |

已有 `pathtrace_preparation` 覆盖源不变、共享BLAS、预算、摘要和部分取消；`pathtrace_job`/sampling与light测试覆盖Blend、guides、receiver/PDF。它们没有专门证明SAH分割、空bin、深度最坏例或独立ray oracle；不能沿用历史通过数作为新增算法验收。

## 未验证范围

SAH尚未实现，本报告没有编译/测试/性能数字。未独立复查外部源转换器或当前Native窗口；CPU stacked arrays 的实际布局、最大不可取消fallback耗时、跨平台bytes确定性与重排后的多seed相关性均需实现后验证。源码不证明 SAH 对 Rover 或其它实际资产必然更快，也不证明预算 forecast 包含 allocator/decoder/递归栈/driver 工作集。
