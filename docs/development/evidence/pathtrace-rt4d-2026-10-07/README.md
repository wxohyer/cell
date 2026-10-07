# RT4d：有界 SAH、容量收尾与同着色器对照

日期2026-10-07。开始基线`d37c991a`，同着色器冻结基线为随后已有合并`064dc18b`；
本段保留合并中的UV插值／LUT／宿主清理，不撤销其它工作。Apple M4 / Metal。

## 实现

BLAS／TLAS同一固定16-bin object SAH，三轴扫描，f64面积／cost，空bin跳过，轴／切点tie固定。
不优／退化划分回到balanced median，leaf最多4；确定性原地heapsort支持取消，避免
不可中断的大select_nth。对子节点检查剩余深度能否由median完成，限制depth≤47，
维持生产64-entry stack安全界。扫描／分区／排序每至多1024操作检查；node epsilon保持，
扩张后非有限bounds明确拒绝。无spatial split／新依赖／8槽／GPU traversal算法变更。

Bounds union改为空集的中性合并。节点预留由median精确数改为checked 2n-1上界，
forest累计所有声明mesh与TLAS。typed＋packed、spare capacity和原scratch都计账；
512 MiB CPU layout／128 MiB单binding限额不提高，上界也可能拒绝原先接近限额的来源。

packed records延到末尾再分配；packed容量为0时，将实际nodes分块复制到exact容量，
释放旧typed上界，再分配exact packed。设上界U、实际N≤U、其它记录R：
压缩时U+N+R≤2(U+R)，仍被原双副本forecast覆盖，Host按upper peak准入。
compaction每16384node检查取消，与BVH1024操作周期分开。无未发布候选可被GUI观察；
晚取消退款并保留旧Prepared owner。此账式排除allocator／栈／输入／驱动，不是进程RSS。

来源Alpha ordinal随完整payload保留。Prepared／Renderer profile更新，旧快照严格拒绝；
实际node／leaf／depth／SAH／median fallback计数作为派生诊断，不进入render digest。
四storage和256B参数ABI保持。三角形仍展开288B，索引布局与TLAS refit尚未实施。

## 基线纠正与身份门禁

首次performance-01／quality-01期间已有其它工作合并了UV插值修正，旧median与SAH
trace shader SHA不同。数据保留于生成目录，**排除SAH单项收益和图像等价归因**。
随后以git archive冻结064dc18b、实体化现有LFS、独立缓存重新构建median，源码与原树分离。
新runner逐对强制trace／resolve shader SHA、全部冻结参数、model/environment/camera receipt一致；
compiled binary、source、runner SHA另校验。比较的是相同kernel和来源下的CPU builder／布局收尾。
完整执行身份见[binary-identity.json](binary-identity.json)、[计划](performance-plan.json)。

## 实际性能与图像对照

30次交替新进程：每场景5对median→SAH，256²64SPP seed81、Raw、6bounces，固定已用的来源路径
和转换缓存；没有OS／GPU／driver冷缓存声明。每binary/scene/seed的PNG／NPY／配方重复逐bit一致，
invalid samples=0，所有像素64SPP。dev opt-level1（Arena crate2）、debug0；不外推release性能。

下表为Host墙钟p50，秒；每variant n=5，median→SAH：

| 场景 | 来源加载／准备 | 采样至目标＋最终读回 | run入口至PNG发布 |
| --- | --- | --- | --- |
| cornell | 0.0150 → 0.0156 (+3.5%) | 3.3293 → 3.3908 (+1.8%) | 3.6001 → 3.5277 (-2.0%) |
| rover | 0.5223 → 0.5957 (+14.1%) | 1.6603 → 1.1732 (-29.3%) | 2.3242 → 1.9053 (-18.0%) |
| instances | 0.0346 → 0.0348 (+0.6%) | 0.7248 → 0.7443 (+2.7%) | 0.8482 → 0.8710 (+2.7%) |

Rover速度收益支持保留SAH默认；两个小场景采样轻微退化且range重叠，未见可靠收益。
加载段包含IO／解码／组合／纹理／BVH等，采样段包含Host pump／GPU／读回；
不能将29%理解为纯traversal提升，也不能由加载14%归因纯BVH。均值、范围与原始值见
[完整性能分析](performance-analysis.json)。没有时序随机化、CPU利用率、GPU timestamps、
纯BVH时钟、峰值RSS、大室内、GUI p95、Windows／Linux或Cell Web验收。

SAH实际forest：Cornell1386 nodes／697 leaves／depth11；Rover129696／64973／18；
100共享实例912／457／10（1 BLAS）。Rover有1071 median fallback，累计6292 items进入
排序；heapsort在强重叠极端来源可能更贵，不作通用速度承诺。
保留CPU布局：Cornell1043090→1046410B；Rover153522234→153050546B；
实例9164538→9147890B。布局统计包含容量与typed/packed，不能当整个作业峰值。

另24次四个独立seed82–85对照，详见[质量分析](quality-analysis.json)。
coverage／samples始终一致；Cornell beauty逐bit一致；实例差异接近f32舍入。
Rover相对有限SPP median的RGB RMSE最大约0.0001769，四seed平均亮度差
约3.71e-7、seed SEM约1.72e-7；这是有限配对观测，不是无偏性证明或误差上界。
prepared digest／recipe有意不同，距离平局可有不同合法winner，不强求一般beauty逐bit等价。
实际PNG：[Cornell](cornell-sah.png)、[Rover](rover-sah.png)、[共享实例](instances-sah.png)。
未以更快或一张图宣称画质优于DropMesh。

## 验证与运行

- [prepare](prepare.log)：24通过，其中23 CPU＋1实际选光GPU；3遍历GPU显式ignored另执行。
  包括9项SAH专用不变量、overflow预算、原始source ordinal、压缩容量／digest不受spare影响。
- [GPU](gpu-traversal.log)：3通过，2598ray对全扫描、3072ray源Alpha重排差异0、4个f64简单例。
- [core](core.log)：Job17、preparation9、shader1通过。
- [Arena](arena.log)：109通过／5ignored，含compaction首个copy检查取消后退款／旧owner保留。
- Rover严格配方另实际回放，PNG／配方／四NPY逐bit一致，见[证明](strict-replay-proof.json)。
- [feature-off](feature-off.log)、[Core wasm](core-wasm.log)、[Arena wasm](arena-wasm.log)：编译通过。
- [Native构建](native-build.log)通过；独立应用Computer Use实际加载NASA Rover，
  768²64SPP完成，OIDN开启、UI采样10.4秒；[截图](native-rover-complete.png)与
  [AX](native-rover-complete.txt)可核对。它不是受控旧新Native计时，也不是输入→帧p95。
- 独立[审计](sah-review.md)与压缩账式复核；docs／fmt／diff在提交前执行。

生成物全部在`/Volumes/App/codex/Cell-raytrace-qa/rt4d/`，含完整NPY／日志／冻结bins／源码快照／
专用构建缓存及Native应用包；本目录为版本控制的必要证据。

## 后续边界

Bevy Solari的历史引用退休经验另见[设计约束](../../../architecture/path-tracing-temporal-resource-lifetime.md)。
本段无时域复用或ReSTIR实现。RT3 secondary footprint／真实模型运动、RT4几何冷热／索引布局／
8槽／refit、RT5–RT9继续；不把这些子项因SAH门禁通过而标为完成。
