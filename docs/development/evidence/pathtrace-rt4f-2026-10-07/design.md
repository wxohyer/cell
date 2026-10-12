# Compact4 expanded geometry 单 stream 冷热分离设计

日期：2026-10-07。只读设计起点 `9f4beb0a566ce1098c22a755ed12be96ed527309`；读取时主代理在改prepare.rs/memory.rs的A0 ordinal workitem。交付前主代理报告A0已提交 `fed3f34f`、工作树干净。本设计承接A0，不把A0的CPU节省或拟定冷热收益写成冷热布局实测。

唯一生成物为本文件。没有仓库修改、Cargo、GPU、CUA或提交。

## 1. 推荐：一个最终wire Vec，CPU用借用facade

保持expanded数据，不在同一提交引入共享顶点/indexed geometry、预计算edge或算术改变：

- `PreparedScene.geometry: Vec<[u32;4]>` 替换永久 `triangles: Vec<GpuTriangle>`。
- geometry的一个16B header记录 `[triangle_count, hot_vec4_offset, cold_vec4_offset, layout_tag]`。
- 固定首版：`[T, 1, 1+3*T, 1]`。所有offset均以16B vec4为单位，包含header。
- 热区每三角3个vec4，共48T bytes；存原始p0/p1/p2，保持现positions.w与f32 bit pattern。
- 冷区每三角15个vec4，共240T bytes；每组三个vec4，顺序是normals、tangents、uv01、uv23、colors。
- 最终长度精确为 `1+18*T` records。**总量是16+288T，不是48T**；没有每三角额外padding。
- 64B header若日后确有收益必须另计64 bytes、hot_offset=4/cold_offset=4+3T，并更新ABI档案；首版不并行保留两种无收益证据的变体，也不宣称64B header使整个冷区64B对齐。

`GpuTriangle` 可以保留为288B逻辑类型和逐三角栈上builder，但不得与完整geometry Vec同时成为PreparedScene的常驻owner。建议新增私有 `TriangleRef<'a>`／等价借用facade：positions引用hot的3 records，属性引用cold的15 records；借由有界slice和bytemuck逐字段提供原typed读法。CPU读取不能偷偷重建整份Vec<GpuTriangle>。

保留WGSL逻辑`struct Triangle`供alpha/footprint/surface函数使用；storage声明改为`geometry: array<vec4<u32>>`。新增最小的position loader和完整Triangle loader，各字段bitcast回原f32，不改几何求交算式。

## 2. A0排序后直接填最终位置

当前A0已经使用 `(Bounds,u32)` workitem：其u32是mesh内过滤前raw triangle ordinal，所有属性继续借用原DecodedPrimitive。

推荐准备顺序：

1. 沿用现有有界preflight，得到过滤后总T、节点/实例/材质/纹理/灯的forecast。
2. checked计算`1+18T`并用现有exact-capacity分配入口准入最终geometry。安全零初始化即可；初始化写流量要计入性能风险，不为省一次memset贸然新增unsafe未初始化内存。
3. 保留独立`written_triangles=0`。每mesh的`start=written_triangles`；原来的`prior FILTERED + this mesh RAW <= MAX_TRIANGLES`准入规则使用此游标，**不能用预分配geometry.len或header总T替代已写数量**。
4. A0收集bounds/raw ordinal并构建BVH，保留原leaf的prepared triangle index与排序。
5. 遍历sorted workitems，按raw ordinal重新读取原positions/normal/tangent/colors/UV，沿用A0现有缺normal时的f64 face→f32 unit路径。可构造一个栈上GpuTriangle，再把3个hot records及15个cold records复制到`start+ordered`的最终两段。
6. 每mesh只更新游标和mesh_ranges；不保留所有mesh的额外全量permutation，不生成全AoS中间Vec，不在尾部再transpose一次全量几何。
7. 完成时要求written_triangles等于preflight T，header/offset/长度一致后才返回PreparedScene；取消或失败丢掉完整候选，不能发布部分数据。

原有每1024个候选/输出的取消检查继续保留。大零初始化本身只有有界内存写、不是硬实时取消承诺；如需分块初始化，使用固定小零块和已有cancel检查，不增加另一个全量scratch。

## 3. 实际函数/字段落点

| 位置 | 最小修改 |
|---|---|
| `render/src/pathtrace/prepare.rs`：GpuTriangle、PreparedScene、构建循环 | 添加内部geometry wire/facade，替换永久triangle Vec；单triangle栈类型可继续存在；triangle_count改从受验证header/显式count取得。 |
| `prepare.rs::render_input_digest` | binding1必须hash实际geometry全字节，包括header和冷热两段；沿用长度前缀、little-endian u32处理。不能继续hash逻辑AoS而上传另一种布局。 |
| `prepare.rs` emitter生成循环 | 用facade.positions计算世界面积；light.meta保持prepared instance/triangle索引。 |
| `prepare/lights.rs::sample`、`emitter_mean` | 改接收借用facade或其所需UV/color视图；沿用原运算顺序、alpha策略、16 strata与PMF。 |
| `prepare/memory.rs` | forecast binding1 bytes=`16+288T`；retained根据geometry.capacity×16实际计费；PreparedScene结构自身仍用size_of，不漏新增metadata。 |
| `tracer.rs::scene_bytes` | index0返回geometry原始bytes，index1仍records，index2仍texels。现有三只scene buffer及分块上传逻辑可以保持。 |
| `tracer.rs::new` | 审核旧minimum `[288,16,16]`：有效scene至少1 triangle，geometry至少304B；真实长度/设备max_storage_buffer_binding_size/max_buffer_size和consumer额度照常检查。 |
| `tracer.rs::advance_upload` | 保持现有最多4MiB、4B对齐分块和FramePins；因source已是最终连续wire，不新建全量packing buffer。upload_total包括header。 |
| `trace.wgsl` binding1 / `triangle_hit` | storage改raw geometry；triangle_hit只加载3个position records。求交和single-sided判断不读cold、不改算法。 |
| `trace.wgsl::accepted_triangle` | 仅确认命中的Mask/Blend才取逻辑Triangle；保留其原footprint/opacity和source ordinal随机键。 |
| `trace.wgsl::surface`、`sample_light`、`emissive_pdf` | 用同一loader/facade替换直接triangles[index]。先保证表示等价，不在本提交重写法线/BSDF/NEE。 |

Opaque求交在当前9f4已只声明读取position字段；新变化是这些字段的物理相邻性。不能把它描述成“首次避免读取全部288B”。Alpha命中和surface需要冷数据，可能跨段多取一次热数据；是否被cache或编译器消除必须测量。

仍为四个storage binding：geometry、records、texels、pixels；Parameters/TraceUniform仍16 vec4、256B。header不放进binding2 record_offsets，不新增第五槽，也不挪用随机采样维度或uniform保留位。

## 4. 预算证明

令T为过滤后总三角数，R为最大单mesh raw三角数，H=16：

- 旧AoS常驻三角payload=`288T`。
- 新最终geometry=`H+48T+240T = 16+288T`，只增加16B；Vec元数据改变按实际size_of(PreparedScene)计入。
- A0的BLAS workitem scratch=`sizeof((Bounds,u32))*R`，当前布局为28R；冷热分离不能再引入288T或288R的临时/常驻数组。
- 主峰值仍按现有模型：`new_retained + common_scratch + max(28R, TLAS_workitems, environment_CDF_scratch)`，并与preflight阶段取max。各乘加checked，实际capacity核对forecast。
- 当前T上限200000时，geometry=57,600,016B；H=64变体则57,600,064B。两者都受原128MiB binding限额约束，而不是提高限额。
- 原512MiB CPU retained-layout门槛、GPU consumer上限及Host既有准入总额不变；managed_peak仍按原合同另加scratch并由Host准入，不把512MiB写成RSS或整个准备峰值上限。16B新增也必须真实准入；不能承诺任何恰好卡在原上限的输入仍无条件接受。
- existing typed+packed node/instance/material/light records依旧双份计费，不将它们的既有冗余误算为冷热优化收益。
- borrowed来源几何、allocator/page overhead、栈、Driver/GPU额外工作集仍遵循原统计边界。GPU staging继续按原分块独立计费与回执退休。

首版采用单stream的原因是tracer现有`scene_bytes()->&[u8]`、digest和有界上传可以直接复用。另一种“CPU hot/cold两个typed Vec、GPU虚拟拼接上传”的方案也可避免重复payload并省零初始化，但需新增分段byte-source/跨段上传与digest逻辑；不作为本次最小落点。

## 5. 身份与profile

- hot/cold同一prepared triangle index必须同步；raw source triangle ordinal仍在cold `normals[0].w`，保持过滤前空洞；Instance.header.w仍是输入instance ordinal。
- Alpha随机键不得改用geometry offset或BVH排序index。emitter/hit lookup依旧使用prepared索引，不能与source ordinal混用。
- GpuTriangle保持288B只表示逻辑字段集合；不得由此推断新binding1仍是`array<Triangle>`或按288B stride寻址。
- 更新PREPARED_INPUT_PROFILE和Arena RENDERER_PROFILE以明确hot-cold/H16布局，trace shader digest自然改变；snapshot保留本次旧profile的严格拒绝回归，不删除旧档拒绝项。没有作者格式迁移或兼容读取。
- 现三角index含T≤200000，record offsets/总word数也必须checked为u32。固定T最大时words=3,600,001，不接近u32极限；仍不得省略一般溢出验证。

## 6. 最小回归更新（本次未运行）

1. CPU布局：16B header、48B hot、240B cold、整体长度及所有字段bit-pattern；9T fixture应为2608B。header不能混入原record_bytes。位置与任一冷属性改变都必须改变上传摘要。
2. 现有`prepare/source_identity_tests.rs`与CPU light emitter测试改用facade；保留288B逻辑类型断言，并新增wire长度/字段对应断言。
3. `prepare/bvh_gpu_tests.rs`与`prepare/light_gpu_tests.rs`都自己创建binding1，旧的bytemuck cast(scene.triangles)必须换生产geometry bytes。light harness内的直接triangles[]也改loader。
4. BVH Alpha permutation测试必须同时置换hot/cold，同步leaf/light prepared indices，source ordinal保持来源身份。不能仅重打包records，让GPU仍读取旧geometry而形成假通过。
5. 给很小的固定fixture做独立GPU loader读回：header、第一/最后triangle以及五组cold属性分别和人工/source期望比较。仅让production和brute-force都复用一个错误loader并相互相等不足以证明ABI。
6. `render/tests/pathtrace_vertex_color.rs`按struct Triangle到struct BvhNode截取逻辑类型；保留这段自包含定义，loader和新global binding放在截取范围之外，或明确更新harness，不破坏不涉及GPU场景的纯插值验证。
7. 原sample/hit light PDF、Mask/Blend/双面、来源ordinal、Job/pins/upload取消、核心shader和feature-off/wasm门禁保留。`arena/raytrace/src/cpu_prepare.rs`有按检查次数定位取消阶段的测试，新增packing检查后须确认其仍取消目标阶段。

## 7. 性能验收与停止线

对照应为已提交A0与冷热候选，冻结binary/source/profile及同一CLI参数；不能把此前312R→28R的CPU收益再记到冷热分离。旧strict snapshot按新profile拒绝是预期，用分别冻结的同参数请求作数值对照，不修改旧attestation绕过验证。

先复用现有Cornell、Rover、共享实例基线，原HDR/alpha/guides/counts与命中/索引保持，分开看source preparation、JobNew/上传、采样+readback及总体wall。相同backend先要求精确或原有严格容差；如编译器导致差异，保留原误差再定位，不能先放宽阈值。

可能收益仅是opaque遍历中position缓存局部性/带宽；不会减少整个geometry常驻或上传字节。风险包括：storage header/offset额外读取、loader寄存器压力、shader bounds检查、热/冷跳转、Alpha密集场景无益、CPU安全零初始化/散写变慢。288B AoS已有延迟属性加载，实际GPU缓存可能已足够好。无稳定收益或总体退化时保留A0，撤回该布局候选；不继续无界扫描header/向量宽度以制造结论。
