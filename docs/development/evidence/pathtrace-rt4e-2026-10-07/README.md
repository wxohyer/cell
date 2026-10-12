# RT4e：BVH工作项改为来源引用

日期2026-10-07，基线`9f4beb0a`，Apple M4 / Metal。

## 实现

建BLAS时只排序`(Bounds, rawOrdinal:u32)`28B，原来为`(Bounds,GpuTriangle)`312B。
先做相同f64退化过滤，再同一SAH排序；之后按ordinal回读借用原geometry填最终288B数组。
有authored normals时无需再次求面法线；无normal时保留原f64 face→f32 unit路径，
不引入平滑法线。扫描／排序后填充每1024项检查取消。完整normal、tangent、UV0–3、color
及过滤前source ordinal继续对应原primitive，来源不变。

GPU wire、builder、shader、4storage／256B参数、profile和digest资格都保持。
forecast mesh工作项按实际28B计算，原512MiB CPU／128MiB binding和Host2GiB限额不提高。
Rover最大raw mesh43200面，mesh临时数组13,478,400→1,209,600B；
总体phase还取max(TLAS临时实例、HDR权重)，因此实际phase上界13,478,400→4,194,304B，
减少9,284,096B，不把它当GPU驻留或进程RSS下降。所有最终GPU数组容量未改。

## 等价与取消验证

- [CPU6项](cpu.log)：legacy312B tuple先pack＋同SAH为byte oracle，核对triangles、BLASnodes、
  packed typed records、重复digest；完整属性／退化空洞／6共享实例与发光材质。
  tiny1e-30非零面用独立f64法线参考；28B scratch差分；遍历全部callback取消及第1024后填充取消；
  used／unused／degenerate normal与tangent原错误规则保持。
- [准备9项](preparation.log)、[真实GPU3项](gpu.log)通过，含2598ray全扫描、3072ray
  source Alpha重排差异0、4个f64简单三角形例。
- [Arena109通过／5ignored](arena.log)，包含候选晚取消退款与旧owner保留。
- [Native build](native-build.log)、[Core wasm](core-wasm.log)、[Arena wasm](arena-wasm.log)通过。
- 30次实际新进程：Cornell／Rover／100共享实例各5旧新对，256²16SPP seed81。
  [runner](compare.py)对全部kernel／profile／prepared digest／来源receipt／参数加门禁，
  所有PNG、recipe和4类NPY跨variant／重复逐字节一致，invalid samples=0。
  见[执行计划](plan.json)及[分析](analysis.json)。没有只依赖SHA或0tests的通过声明。

## Host来源加载与准备观察

p50 [min,max]秒，每variant n=5，已有转换缓存；不是纯BVH时间：

| 场景 | 312B工作项 | 28B工作项 |
| --- | --- | --- |
| cornell | 0.0676 [0.0324, 0.0708] | 0.0609 [0.0378, 0.0713] |
| rover | 1.2756 [1.0728, 1.6288] | 1.2610 [1.1092, 1.5783] |
| instances | 0.0698 [0.0603, 0.0770] | 0.0740 [0.0612, 0.0900] |

范围显著重叠，包含IO／解码／纹理／BVH等；本轮不宣称可靠总加载／GPU提速。
源无normal时还需再次求面法线，不能由工作项字节下降保证所有来源CPU耗时下降。
采用本改动的明确收益是临时布局与搬移宽度下降，等价已实际验证。

## 后续与生成物

[索引布局审计](indexed-geometry-audit.md)指出Rover转换缓存已全部展开；
固定96B共享顶点＋16B triangle按原索引会增内存，完整属性去重是另一项有成本的算法。
[估算](geometry-layout-estimates.json)只是模型，未实现冷热或索引布局。
后续先验证同binding冷热区域，复用当前来源引用排序；未实测收益不默认开启。

完整生成物／NPY／冻结bins／日志在`/Volumes/App/codex/Cell-raytrace-qa/rt4e/`。
本段无新Native视觉／输入p95、浏览器GPU、Windows／Linux、HDR作者格式或时域实现；
RT3剩余、RT4后续与RT5–RT9继续。
