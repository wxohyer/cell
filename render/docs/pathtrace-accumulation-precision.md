# 光追通用补偿累计与内部像素布局

本版按 RT0 数学质量缺口改进累计精度。作者模型、配方、相机、种子、64 SPP、镜面
解析门 `3e-7`、资源上限及历史零 ULP 门保持。编译和实际 GPU 验收完成前不标通过。

## 数据与算法边界

内部 GPU 像素记录从 80 增至 96 字节，原 sum/count/catcher/albedo/normal 的字段、类型、
顺序和偏移保持，尾部增加一个 `vec4<f32>` 的补偿量。它仍是同一个累计 storage buffer，
Compact4／Extended8 的 storage 槽数保持 4／8。没有持久 Project／Material／Recipe 格式迁移。

所有合法样本统一走经典 Kahan：`y = value - compensation`、`next = sum + y`、
`compensation = (next - sum) - y`、`sum = next`。不按采样数截断，不检测验收场景，不覆盖
参数或写入已知镜面颜色。原采样／BSDF／PDF／MIS／guide 与随机前缀保持；补偿只改合法
radiance RGBA 的累计。失败样本沿原计数／诊断路径，不吞掉无效结果。

普通 WGSL Kahan 的首轮实际 Metal 镜面64SPP仍得到原顺序加法误差
`5.12599945046e-7`，未通过 `3e-7`；此失败保留。当前候选复用已有
`solid_precision.wgsl::solid_round_observed`，每个 RGBA 分量依次将 adjusted、next、
next−previous 和 compensation 通过整数 atomic Store/Load 作 f32 舍入观测，阻止后端
重关联把补偿消成零。trace_main 与 Controlled R1 都先设本 invocation 的
`solid_lane_index=id.x%64`；两个入口均 workgroup_size64，每lane独占原workgroup slot。
没有跨lane依赖、浮点atomic、额外GPU storage槽或新workgroup数组。

原64个atomic<u32>数组是固定256字节的workgroup scratch；现在普通场景也实际使用它。
它不是GPU storage buffer租约，后端物理分配仍是未知，不能把既有账本0推成physical0。
这一舍入策略增加每合法样本16次标量round trip（32次整数atomic操作）；实际性能和
历史前80字段门须重新验证，CPU数学模型仍不能代替真实Metal结果。

补偿随原 epoch 初始化和 resize／reset 清零；来自派生降噪图的 Pixel 上传补偿为零。
CPU 读回按实际 96 字节解码，平均值仍是 `sum / count`，不在出口再次修正或重造颜色。
展示缓冲、GPU 复制、派生上传、读回及其在途租约均使用实际 stride。独立 resolve shader
也使用相同96字节 Pixel 声明；它只读取原字段，新增补偿不参加显示平均或色调映射。
首版交接遗漏 resolve 的声明，已保留首版源封存并补齐当前声明；Naga回归逐一核对正式
两个ABI／两个Controlled R1／resolve的所有Pixel字段偏移与span96。

## 预算与身份

累计、展示、读回和派生上传记录每像素增加 16 字节，所有估算／动态预留／租约按真实
大小准入。旧新 resize 共存保持原权威账本，不提高 device/view/caller 上限。若原边界尺寸
不能容纳新布局，明确返回预算／storage binding 限制，不虚报 80 字节或降低质量通过。

shader 与算法内容摘要区分新构建，管线 cache 仍归同 DeviceResources。准备输入、Model
材质布局和 Light 的 80 字节记录不变，不能把所有常量 80 一律替换成 96。

## 历史记录与回退门

Material30 v7／Material32 原完整 Pixel80 门为四场景 × 两 ABI、16×16、2 SPP、seed137、
零 ULP，原 shader／raw 不改。Material32 v8 producer 从实际原归档提取为只读 fixture，
继续执行原 `2588986c…`／`01b9da54…` SHA pin；当前 candidate96 的源和 SHA 独立封存。
源 pin 认证历史 producer 身份，不宣称数学已变的 candidate 仍是旧源。新的 96 字节记录以原前 80 字节逐字段或逐记录投影比较，
额外补偿另存，不能称 96 字节就是旧完整 80 字节。历史参考中不存在的补偿不补写。

经典 Kahan 在正常有穷 IEEE 条件下前两次 sum 与原加法相同；这只是设计性质，仍必须在
实际编译和 GPU 下验证原所有字段。高采样旧／新可能存在有意数值变化，不能用两个 ABI
相同替代明确要求的旧／新零 ULP。此前诊断插桩“不改数学”的等价证据保持为其原版本范围。

## 本版验收

- CPU：96 字节布局／80 字节前缀偏移、epoch／派生补偿零初始化、checked 字节上界；
  独立 f32 模型与原两样本字段性质。
- GPU：原镜面 64 SPP／`3e-7`，历史八对 Pixel80／2 SPP／零 ULP，同时通过；参考不改。
- 真实 Job：两 ABI、采样前缀／继续／暂停／取消／resize／迟到读回、原 radiometry、
  Mask／Blend、黑 HDR／最后反弹、原 SSS 质量与数值门、错误 scope。
- 生命周期：新大小的每个 owner、上传／读回与旧新重叠预算，正式 NoWake／静态资格。
- 共享代码：feature off／wasm；实际 Native／Web 独立记录，编译不代替运行。

本版可通过回退内部累计布局／算法一起回退；不回滚作者资源或改写历史参照。如果必须
改变公开历史像素含义、原验收门或资源上限，应先停止该依赖并单独记录设计冲突。

## 后续可见性更正的版本边界

2026-10-18的[有限光源端点修复](https://github.com/wxohyer/cell/blob/92fdd4a8417a2a6cf4fa816f6df1a68f6a500772/docs/development/path-tracing-shadow-endpoint-2026-10-18.md#e3-可见性更正与历史零ulp合同的设计冲突)
改变了历史fixture中被采样emitter自身误挡的RGB贡献。原零ULP门、fixture和参考仍保留，
在E3生产`536a59eb`下实际失败；上述本版零ULP验收是累计精度版本的历史结论，不能外推到后续有意
修正可见性的版本。独立实际GPU诊断通过完整Pixel96重放、旧可见性恢复、全部20个分歧
事件的精确身份及f64无遮挡线段证据确认该版本的原因；E4的`7e7d795c`复验另记。
本次没有修改累计算法、Pixel布局或原门限。

E5最终生产`5e417e81`已再次运行未修改的原历史门，case0–2双ABI共6/8对失败、
case3双ABI通过；最终事件诊断仍为20处旧自遮挡变化，完整Pixel96桥接、旧可见性恢复
及独立f64几何证明全部通过，没有新增差异。最终尺度发光target也通过原镜面64SPP／
`3e-7`门。新结果追加于[最终源码记录](https://github.com/wxohyer/cell/blob/92fdd4a8417a2a6cf4fa816f6df1a68f6a500772/docs/development/path-tracing-shadow-endpoint-2026-10-18.md#e5-最终源码复验与第1项收尾)，
不将历史门失败改名为通过，也不更换冻结参考。
