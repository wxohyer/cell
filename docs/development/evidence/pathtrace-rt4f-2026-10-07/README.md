# RT4f：单binding冷热候选，性能拒绝采用

日期2026-10-07，生产基线`fed3f34f`。本段只提交实验记录；候选已从生产撤出，
保留SAH与28B工作项。不是当前已启用的geometry能力。

## 候选与预算

一次exact分配GeometryStream：header[T,1,1+3T,HC01]16B、位置热区48T、属性冷区240T；
CPU只持同一Vec，以288B栈上逻辑Triangle facade读灯光／验证，不保留旧AoS全量副本。
A0 sorted raw ordinal直接写两区，独立written cursor避免预分配总长度误判准入。
4storage／256B参数、数学求交与BSDF不变；shader position helper只读热区，完整loader
读取normal/tangent/UV0–3/color及sourceAlpha ordinal。每1024records可取消零初始化。
上传包含16B header，最小有效scene304B，原512MiB／128MiB上限未升。

实际geometry加16B，PreparedScene结构大小不变，三场景retained CPU均只加16B；
总量仍288T＋16，不是内存压缩。Prepared／Renderer profile更新、旧profile拒绝。
设计[原稿](design.md)为拟定tag1/借用facade，候选实际采用HC01 tag0x31304348及owned
栈上facade，两者与实际候选区别已在此说明。

## 验证通过与性能失败

- [prepare35项](prepare.log)：34 CPU＋1选光GPU，含5个新stream全属性bit／header／空值／
  overflow／越界set／取消初始化回归；原workitem／normal／UV／sourceidentity规则保持。
- [遍历GPU3](gpu.log)通过，原2598ray全扫描及3072ray源Alpha置换保持。
- [Core](core.log)：Job17／prepare9／vertexcolor1／shader1通过。
- [Arena109通过／5ignored](arena.log)、[Core wasm](core-wasm.log)、[Arena wasm](arena-wasm.log)通过。
- 30次真实Metal：3场景各5 AoS→冷热对，新进程、256²64SPP seed81、Raw，原输入路径与
  已有转换缓存。每variant重复稳定，跨variant PNG／四NPY逐字节一致；invalid samples=0。
  recipe因布局身份不同有意不同，全部参数／model/environment/camera receipt一致。
  trace／profile／prepared digest按预期不同、resolve SHA相同，见[计划](plan.json)、[分析](analysis.json)。

采样至目标＋最终读回Host墙钟p50 [min,max]，秒，n=5：

| 场景 | AoS | 热冷候选 | p50变化 |
| --- | --- | --- | --- |
| cornell | 3.7937 [3.7112, 3.9819] | 4.3371 [4.2600, 4.3558] | +14.3% |
| rover | 1.2228 [1.2030, 1.2486] | 1.2340 [1.2053, 1.2445] | +0.9% |
| instances | 0.5506 [0.5164, 0.5861] | 0.6337 [0.5897, 0.6405] | +15.1% |

Cornell／共享实例明显退化，Rover范围重叠且无可靠收益。整体run至PNG约
+14.0%／-0.1%／+12.4%。没有纯GPU timestamp／纯traversal测量，不能用缓存局部性理论
解释成已确认瓶颈；这三组局部实验足以拒绝默认采用，但不证明所有设备/来源都会退化。

## 回退与复现

所有候选tracked source先保存[patch](candidate.patch)；新增模块完整保存
[geometry-candidate.rs](geometry-candidate.rs)，随后只恢复本任务拥有的source至fed3f34f，
没有覆盖用户其它修改。candidate不是生产第二套算法或feature。
复现应在隔离快照应用patch并放入新geometry模块，再locked构建；不可用旧snapshot
修改hash绕过renderer资格核对。运行bins／NPY／日志保持在
`/Volumes/App/codex/Cell-raytrace-qa/rt4f/`，见[回退记录](rejection.json)。

下一段考察真正减少冗余字段的打包与8槽布局；本段没有索引共享／属性去重、Native新窗口
验收、Cell Web GPU、输入p95或时域实现。原A0／SAH生产路径继续保留。
