# RT4e：索引几何与冷热分离只读审计

## 结论与基线

**不建议直接换成固定 96 B 共享顶点＋16 B 三角形索引。** Rover 转换缓存已全部展开，按原索引共享不会压缩，反而增加几何字节。
建议顺序：先缩小 CPU BVH 工作项；需要改善 GPU 读取局部性时做单 binding 内冷热分离；真正压缩再评估按存在属性打包；完整属性内容去重另立阶段。
审计开始为 `3da49e6c`＋SAH WIP，收尾基线为已提交且干净的 `9f4beb0a`。本轮未修改仓库，未运行 Cargo/GPU/CUA。
统计依据是纠正后的 `performance-current-01` 配方与同一已转换 cache；不把最初 shader 不同的对照归因于 SAH。

## Rover 的有界 CPU 统计

缓存：`/Volumes/App/codex/Cell-raytrace-target/asset-cache/f78693650a8d855ec964c73d95ff12e7df59de3e813f477b93c87cf12946f254.glb`。
大小 **32,913,964 B**；SHA-256 **8511aee982c302470d3d3afc6498d308656ca40ed65df36874949562b866e1b1**，与该配方一致。

| 量 | 结果 |
| --- | ---: |
| glTF mesh／primitive（TraceMesh）／instance | 65／249／249 |
| 有显式 indices 的 primitive | **0** |
| 源 POSITION count／原始三角形 | 597,921／199,307 |
| 严格零面积过滤／有效三角形 T | 62／**199,245** |
| 有效面唯一引用的源顶点索引 U | **597,735＝3T** |
| 仅因过滤而不再引用的源顶点 | 186 |
| 同 primitive 内完整 48 B 属性字节唯一组 V | **212,018** |
| 单 primitive 最大源顶点／原始面数 R | 129,600／43,200 |

所有 primitive 都有 Float32 POSITION、NORMAL、TANGENT、UV0；没有 COLOR_0、UV1–3。正式导入器为非索引 primitive 生成顺序 u32 indices，不产生复用。
[完整逐 mesh／primitive 统计](rover-indexed-geometry-stats.json)共 213,667 B。先验证 GLB/chunk/accessor/view/stride/长度，再 mmap 读取；f64 严格零面积结果与实际 Core 面数一致。
标记／排序逐 primitive 分配，受已验证 count 约束；审计 allowance 上限128 MiB，本缓存保守工作量上界74,010,412 B；这不是 Python RSS 实测。
V 只比较同 primitive 的原始 POSITION/NORMAL/TANGENT/UV0 字节；不跨 primitive，不做容差焊接，**不等于已有索引复用**。

## 四槽下的最小布局选择

当前 `GpuTriangle` 为18个vec4＝288 B。Compact4为 geometry、packed records、texels 三个只读 storage，加一个 pixels storage。
不能给 position/index/cold 各增 storage；也不要挪入 texels 吞纹理/HDR配额，或挪入 records 造成 typed/packed 双份膨胀。

| 候选 | 最小组织与限制 |
| --- | --- |
| A0：CPU工作项先缩小 | `(Bounds,GpuTriangle)`312 B改为`(Bounds,rawOrdinal:u32)`28 B；SAH排列ordinal后填最终288 B数组。GPU wire不变，可独立验证字节等价。 |
| A1：expanded冷热分离 | 同一 geometry backing 内放48T位置区＋240T冷属性区；仅改变位置局部性，总字节仍288T。偏移需明确版本化，不偷偷复用有语义字段。 |
| B：存在属性紧凑打包 | 一个canonical `array<u32>` word stream：64 B header、每面20 B（3索引＋raw ordinal＋descriptor）、每mesh64 B descriptor、紧凑顶点属性。 |
| C：完整属性字节去重 | 在B上合并完整属性位模式相同的引用；排序、代表元、映射与count/fill规则均确定且有界。新增CPU工作，不能隐含为免费收益。 |

B的顶点stride为`12 position + optional12 normal + optional16 tangent +8×UV集合数 + optional16 color`，最多88 B，Rover为48 B。
缺 authored normal 时另存每面12 B flat normal：保留现有f64 face-normal计算及随后相同`unit()`处理，不改成共享平滑法线或GPU重算。
缺 tangent／UV／color 保留原默认值；normal-map仍要求authored normals/tangents；UV0–3、color、tangent handedness/seams全部保留。
raw triangle ordinal仍是过滤前ordinal，保留退化面留下的空洞；source instance仍取`meta[3]`。不要把source ordinal用于light/leaf的prepared索引。
BLAS与vertex pool按TraceMesh/正式primitive共享，不按instance复制。禁止为CPU lights永久再保留一份旧288T数组，否则下面收益不成立。

## 消费者与ABI入口

| 路径 | 需要处理的边界 |
| --- | --- |
| `render/src/pathtrace/prepare.rs` | GpuTriangle/PreparedScene、验证过滤、face normals、source ordinal、发光面位置/面积、triangle_count、render_input_digest。 |
| `prepare/bvh.rs`、`prepare/memory.rs` | 完整payload排序改为有界ordinal引用；所有capacity、remap/plan/sort/compaction峰值提前预留。 |
| `prepare/lights.rs::sample/emitter_mean` | CPU位置、UV0–3和color alpha读取；只改取数，不改插值、cutoff、空间过滤或功率模型。 |
| `shaders/trace.wgsl` | triangle_hit最热位置读取；accepted_triangle的Mask/Blend；surface、uv/plane_bary/footprint；sample_light、emissive_pdf。 |
| `tracer.rs::scene_bytes`、buffer创建、advance_upload | 一个canonical geometry stream、最小绑定尺寸、upload_total和分块source；保留4 MiB上传、FramePins、receipt。 |
| `TraceUniform/Parameters`、digest/profiles | 当前256 B；新header/offset/count必须明确资格化。摘要含真实geometry字节，不含capacity/诊断文字；旧快照不得改hash硬过。 |
| `arena/raytrace/src/cpu_prepare.rs` | Host现只预留原计数数组；新preflight必须同步，不能在预留外先创建map或plan。 |
| `cpu_scene.rs`、`cpu_resources.rs`、`adapters.rs` | 既有源DecodedPrimitive/canonical/proof的独立owner仍收费；adapter按primitive身份复用。 |
| `source_identity_tests.rs`、`bvh_gpu_tests.rs`、`light_gpu_tests.rs` | 288/160 B断言、源ordinal读取、实际buffer上传和重排helper随新wire更新，保持命中/Alpha/PDF门禁。 |
| vertex-color、shader validation、Job/Mask/normal/radiometry/sampling测试 | 逻辑Triangle可保留，但不能与storage wire混淆；现有通过不等于新布局通过。 |

来源：[当前prepare](../../../../render/src/pathtrace/prepare.rs)、[tracer](../../../../render/src/pathtrace/tracer.rs)、shader（`../../../../render/src/pathtrace/shaders/trace.wgsl`）、[Core设计](../../../../render/docs/path-tracing.md)。

## 字节与峰值：模型，不是新运行结果

| Rover候选 | 几何流字节 | MiB | 相对当前 |
| --- | ---: | ---: | ---: |
| 当前288T | 57,382,560 | 54.724 | — |
| 固定96U＋16T＋64，仅原索引 | 60,570,544 | 57.765 | **+3,187,984 B** |
| A1：48T hot＋240T cold | 57,382,560 | 54.724 | 0 |
| B：48U＋20T＋64M＋64 | 32,692,180 | 31.178 | −24,690,380 B |
| C：48V＋20T＋64M＋64 | 14,177,764 | 13.521 | −43,204,796 B |

一般B还加`12*T_missing_normals`，并按各mesh实际stride求和；固定96 B方案无normal时也不能直接共享一份顶点法线。
[完整模型](geometry-layout-estimates.json)：实测旧retained锚点153,050,546 B，实际nodes129,696，上界398,738；typed＋packed节点forecast相对实际多25,828,032 B。
64-bit当前公式：`R=G+2*(48*Nupper+160*I+320*materials+80*lights)+16*texels+metadata_upper`。
共同scratch：`C=48*M+568*(texture_variants+1)+8*lights`；阶段scratch：`S=max(312*Rmax,184*I,8*E)`；总peak为`max(preflight,R+C+S)`。
本例Rmax=43,200、E=524,288，旧最大阶段13,478,400 B；A的28Rmax为1,209,600 B，HDR阶段转为主项4,194,304 B。
B/C可用最多3Rmax个8 B `(source_index,destination)`记录，即24Rmax；与28Rmax工作项同时存在共2,246,400 B，仍小于HDR阶段。
再保守计临时MeshPlan≤64M＝15,936 B、新Prepared字段≤64 B的设计allowance，B/C相对当前forecast峰值模型差约−33,958,476／−52,472,892 B。
B/C actual-retained锚点约128,360,166／109,845,750 B，另加新结构实际增长；不是Host全量峰值。源输入、canonical/proof、旧Prepared/image仍另外收费。
报告没有全部forecast字段，因此共同scratch及metadata slack保留公式，不伪造精确总峰值。实施必须用实际`size_of`确认allowance，32-bit重新计算。

## 不可省略的准入与回滚

- 不按整个源POSITION count或`max(index)+1`新增map。Arena importer的600,000 vertices/indices上限不等于公开Core对借用TraceScene的限制；unused vertices不能改变原接受语义。
- 保留全部源属性的原验证；位置finite/abs≤1e8先于origin重基。越界索引（包括典型u32::MAX）在派生寻址/按索引规模分配前拒绝。紧凑映射仅依赖≤3×有效面引用数。
- 保留“此前filtered＋当前mesh raw”的200,000面规则、严格零面积过滤、非零薄面、源ordinal空洞和缺属性原规则；新扫描/排序/重映射/pack均须取消检查。
- header、descriptor、face normals、triangle metadata、remap/mark/sort、MeshPlan、flattened nodes/records和旧新capacity重叠，全部在分配前计费；末尾actual≤estimate只是防线。
- Count/fill必须共享相同过滤/去重/split/tie/leaf/depth规则。若以后做两遍拓扑，`Int32 nodeInfo[4*N]`就是额外16N，须第一遍前准入；本建议沿用checked 2n−1上界，不新增此缓存。
- 保持Core retained512 MiB、每binding128 MiB及GPU consumer512 MiB；Host已有owner一起计入。小mesh/全属性/无共享可能受descriptor开销影响，不能承诺每个旧源更省；保持原接受集合需明确预算选择策略，本文不批准无条件索引替换。
- 当前Host先reserve counting，再reserve peak，成功后`bind_arc`原子转移实际retained收费；余量退出退款。已登记Arc不可改布局后重新计费；候选失败应丢弃新缓冲、保留旧owner。
- 当前node compaction利用延迟packed-record分配覆盖旧typed＋新compact重叠；不能自动推广给geometry。直接填已精确预留的唯一canonical stream最容易审计；两份geometry并存必须额外收费。

## 收尾与未验证

本轮只证明缓存统计和布局字节模型。未验证新ABI、Metal/wasm、gather/cache收益、CPU排序成本、新admission峰值、回滚故障、配方replay或新Raw/guides等价。
后续应延续缺normal、unused/非法index、source Alpha重排、BVH/brute-force、发光/PDF、UV/Mask与实际Job门禁；不能用本统计代替。
索引/冷热布局的设计审阅、实现和运行验收留下一段推进；本轮止于上述三个审计生成物。
