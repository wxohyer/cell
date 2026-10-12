# 布料微纤维光泽

本首版通过 `PbrExtensions::sheen` 为 PBR 基底添加标量微纤维层。路径追踪与光栅直接光
消费相同的 LTC 函数和系数；光栅 HDR 环境使用 16 个确定性 LTC 样本，属于实时近似。
作者保存、CPU 数学检查、实际 GPU 数值、Cycles 对照和 Native/Web 操作是分别验收的项目。
源码存在或 CPU 着色器校验通过不表示后几项已完成。三材质共享作者 schema、固定 ABI、
同材质互斥与不同物体组合档案见[材质组合合同](material-composition.md)。

## 模型、参考与许可

采用 Zeltner、Burley、Chiang 2022 的
[Practical Multiple-Scattering Sheen Using Linearly Transformed Cosines](https://tizianzeltner.com/projects/Zeltner2022Practical/)。
LTC 拟合一个含多次散射的 SGGX 微纤维薄体积反射层，不借用 GGX 微表面多散射补偿表。
模型只近似满足互易性；不能对这个拟合模型宣称严格互易。它覆盖绒布／柔和纤维光泽，
没有真实织物纱线几何、经纬方向、布料透光、偏振、纤维各向异性或微纤维纹理。

数据来自 [作者源码](https://github.com/tizian/ltc-sheen/tree/92624114a8ffc433389256f79a10332e54ba17f6)，
`fitting/python/data/ltc_table_sheen_volume.cpp` 的 SHA-256 是
`4f441ead09b7003a27c61591f67808fd78acf3adbc8a0c2896045cc167ce37d8`。
32 × 32 个 `(A, B, R)` 系数的索引是 `[roughness][cosine]`；本次核对与
[Cycles 的 Sheen 实现](https://github.com/blender/blender/blob/754ebe3c4b4e1402a159df6e1e58823cc93ef887/intern/cycles/kernel/closure/bsdf_sheen.h)
使用的 `table_sheen_ltc` 3,072 个系数一致。查表、粗糙度下限 0.001、
`A < 1e-5` 或 `R < 1e-5` 跳过无效闭包的约定也与该参考一致。

系数按原作者 Apache-2.0 许可保留，见[完整许可](../src/sheen/LICENSE-APACHE-2.0.txt)。
[导入脚本](../scripts/import-sheen-ltc.py)强制输入 SHA，不重新拟合或修改系数；
生成的 WGSL 声明了作者、来源与许可。参考下载及比较产物在任务生成目录，
不把外部完整 Blender 源码加入项目。

## 评估、采样与能量

出射方向在着色法线切平面的投影确定局部 x 轴。LTC 逆矩阵为
`[[A,0,B],[0,A,0],[0,0,1]]`，对入射方向做归一化映射，密度包含其雅可比和余弦。
变换余弦分布可以直接采样，返回的 solid-angle PDF 与评估使用同一模型。

微纤维的 RGB 权重是 `weight * tint * R(N·V, roughness)`。基底乘
`1 - max(weight * tint) * R`，与 Cycles 的无染色方向反照率衰减约定一致；
白基底与白纤维闭合白炉，有色纤维不增加通道能量。此方向衰减本身也不是严格互易层。
生产基底原有的 GGX／漫反射能量规则保持在基底内部，微纤维拥有独立概率。
底层发光也按出射方向乘同一层衰减，NEE 的三角形光采样复用 surface 法线／纹理评估。
Sheen 计入 diffuse bounce 预算；禁用该预算时基底仍经历纤维遮挡。

路径追踪把原基底三类提议与 Sheen 一起量化到 24 位选择区间，每个正提议至少一个 bin，
避免嵌套重映射使细小正概率失去采样支持。NEE 的 PDF 使用这同一组四类概率。镜面离散事件
保持离散概率，仅乘层衰减；连续事件统一重算混合值和 PDF。几何法线背面样本仍拒绝。
非活动 Sheen 在评估与采样入口直接走原基底函数；不触发查表、变更旧材质 PMF 或改变
旧着色器 fixture。

光栅直接光使用同一 LTC 密度。HDR 环境使用 16 个 LTC 样本累加辐射；不套用 GGX
split-sum 表表示 Sheen。有限采样可能产生方向性误差／带状变化，基底光栅仍沿用已有
近似能量计算；屏幕效果不等于路径追踪积分，也不等于完整 Cycles Principled 材质。
基础无 HDR 的环境补光只保留现有近似并乘纤维衰减。

## 能力与布局

活动判据是 weight 非零且 tint 至少一通道非零。首版同一材质不支持活动
Sheen 与 clearcoat／transmission 同时启用，也不支持与活动 Aniso 或 SSS 共用同一材质。
这些组合由共享 renderer 准入统一返回 Unsupported，作者 DTO 保留全部合法值。
不同物体可分别使用各自 closure，场景通路与闭介质限制见[组合矩阵](material-composition.md#不同物体与场景档案)。
加权 RGB 的非零通道须至少为 `2^-32`，超过当前数值能力的作者值明确 Unsupported。

派生记录沿用路径追踪 512 字节／32 vec4、光栅 432 字节，不改变作者格式版本。

| 消费者 | 判据 | 活动 Sheen 数据 |
| --- | --- | --- |
| Pathtrace | `specular_color.w == -1` | `coat_tint.xyz = weight*tint`，`.w = max(roughness,0.001)` |
| Raster | `specular_map_flags.z == 1` | `volume_log.xyz = weight*tint`，`.w = max(roughness,0.001)` |

负数判据不与薄片／实体透射的非负 IOR 混淆。共享尾部仅在对应判据下消费；活动透射、
清漆与 Sheen 不共用一个材质记录。权重为零的非默认作者字段保留在 Domain，并且不打包
为活动渲染层。单一活动 Sheen 输入使用 `SHEEN_PREPARED_INPUT_PROFILE`，不同物体组合
按共享规则使用 surface／closed 档案，中性输入保留原 profile。

## 回归与验收入口

- `render/tests/cloth_sheen.rs`：生产两种 RT ABI 与光栅源的 Naga 校验；独立 f64
  变换／雅可比密度积分、采样一阶矩和白炉通道能量。
- 同文件 ignored GPU probe：两 ABI 的 production WGSL 系数、密度、采样方向、
  Lambert 基底层叠值、混合 PDF 和 sample/eval 一致性；固定数值门槛。
- `render/src/pathtrace/prepare/abi_bytes_tests.rs`：512 字节与两 ABI 的相同字节、
  marker、关闭恢复、无玻璃／清漆误判及 digest profile。
- `render/src/three_d/scene.rs`：432 字节、marker、加权色和休眠作者保留。
- `render/tests/pathtrace_sheen_jobs.rs`：实际 RenderJob 线性图与独立方向反照率，
  两 ABI、无去噪；[Cycles 同参输入](../tests/fixtures/cloth-sheen-v1/README.md)单独运行。
- 作者、Command、导入、Inspector 验证见[作者合同](../../editor/scene/docs/material-sheen-authoring.md)。

GPU probe 需独占设备时段，并将 `CELL_SHEEN_OUTPUT` 指向 `/Volumes/App/codex` 下尚不存在的目录。
这是正式核心数值验证入口，不是 Cycles 图像相似度、真实 CellEditor 操作或浏览器验收的替代。

## 2026-10-11 此前独立工作树验收记录

以下结果来自 `codex/cloth-sheen` 独立工作树。当前集成的 GPU、混合场景与 Native/Web
仍待单独验证；最新状态见[当前集成验证](material-composition.md#当前集成验证状态)。

Apple M4 / Metal 上实际运行两种 ABI 的 production WGSL probe，每种 100 组输入，
系数、密度、采样方向、层叠 BRDF、混合 PDF、sample/eval 与四类提议首末 bin 均通过
已有固定门。全部输出有限，采样方向最大绝对误差为 `1.27e-7`，sample/eval 为 `7.83e-8`。
独立 512 × 1024 PDF 积分、65,536 样本一阶矩与白炉仍满足原 `5e-4` 门。

完整 RenderJob 实际运行六场景 × 两 ABI，32 × 32、64 SPP、无去噪，每一项 RGB
方向反照率满足既定 `0.0005 + 0.008 * reference` 门，invalid 为 0。
两 ABI 的原始像素完全一致。光栅直接光的 8 组实际数值检查通过；实际三角形的直接光与
HDR 工作室绘制均显示活动纤维，关闭后像素完全恢复，材质切换的 geometry upload 为 0。

Blender 5.2.0 LTS Cycles 使用两个 CPU 线程实际完成同参六场景，512 SPP、无去噪，
保存线性 32 位 EXR 与 `.rgba32f`。Cell 与 Cycles 六组 RGB 均值最大绝对差为
`0.000256684`；这个白环境对照验证方向反照率和层叠能量，不能证明所有照明角分布、
复杂场景或完整 Principled 材质相等。GPU 数值检查与实际图像对照分别记录。

独立 375 对方向互易诊断使用固定 Lambert 基底 0.7、纤维 tint `[0.2,0.4,0.8]`，
最大 RGB BRDF 绝对差为 `0.519027`。LTC 拟合及其出射方向基底衰减仅近似互易，
没有宣称严格互易通过。光栅 HDR 的 16 样本近似、真实织物几何及 Native/Web 操作仍是
前述独立范围；本次离屏 GPU 结果不替代编辑器保存关闭重开或浏览器验收。
