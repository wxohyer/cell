# V05a 发光强度保真与正式 GPU 端点

日期：2026-10-12。源实现基线 `f07c87bf`；提交前总进度基线 `cba56f97`。
该版本补原 RT5／RT6 材质导入前置项，**不关闭 RT5／RT6、RT0 或整个计划**。

## 实现与来源边界

`KHR_materials_emissive_strength` 在唯一导入器中以 f64 将原 factor 与 strength 相乘一次，
复用已有线性 HDR emissive，缺省 strength=1、0 合法，不截到1。
来源快照保留两个原字段；无该扩展的原 HDR factor 路径保持。
校验有限／非负、对象形状／未知字段／位置、乘积溢出及正乘积下溢为零；Unlit 冲突明确拒绝。
只代理已经完整验证的新 required 扩展，其他 library 验证和 transmission／volume 的 loss／required 拒绝保留。
没有新增作者 schema、改变依赖版本、shader 或预算限额。

Node 转换器保留原 factor／strength 的精度、缺省／零值和 required 声明，
不将 SDK 派生值再次乘强度。原 Veach 两发光材料的523.258／12048.2已实际 CPU转换，
原 transmission 与空 volume 保留，见 [veach-node-cpu-proof](veach-node-cpu-proof-01.json)。
**原复杂 Veach 场景仍因透射／体积／通用运输能力不受支持；这些自有端点 quad 不替代它。**

原派生缓存键／PreparationReceipt 已含 converter、lockfile 和 package 三份 SHA。
新脚本自然换键，旧工具 receipt 不匹配；见[缓存键证明](cache-key-source-proof-01.json)。
此处是源码和独立键重算，不冒称实际 public prepare 的旧缓存拒绝／新冷／随后暖运行已完成。

## 实际测试和运行

| 范围 | 结果 |
| --- | --- |
| 受影响 tools 全套 | 96 passed／0 failed／1 ignored，新增5个材质来源回归 |
| Node | 9 passed／0 failed，新增3项；原 Veach CPU转换通过 |
| 既有完整 App | 901 passed／0 failed／30 ignored；两项新 caller 回归后分别实际执行 |
| 新 caller CPU | 1 test／内部6来源，正式 import、一次 apply、SaveAll、冻结与只读重开通过 |
| 新 caller Metal GPU | 1 test／5来源×2 ABI=10实际 Job，2,560个 RGBA像素端点零 ULP |
| 共享 tools wasm | 编译通过 |
| App feature off | 编译通过，作者 source/schema 不依赖 pathtrace feature |

GPU来源为本次自有 quad GLB：缺省1、零、523.258白色、12048.2非1颜色及白纹理。
全部通过正式 Lifecycle／ImportGraph／Recipe Command 保存，再由原共享 Job 出图。
黑环境、16²／1 SPP仅验证独立直接可见发光端点；
独立目标为 f64 factor×strength 后一次 f32窄化，全部 RGBA32F EXR逐位相等、两 ABI完整EXR字节相等。
完成／min／max／mean SPP=1，invalid0、pending0、三 GPU error scope及容器 SHA门保留。
单 SPP不替代原64镜面、8seed或完整质量门。

[独立复核](independent-review.md)实际读取源 GLB、已发布项目／作者、ImportRecord、报告和十份EXR，
重构来源块、重算全部像素与完整定义。Recipe显式固定 Model版本；Material槽／Texture引用本身浮动，
在同一 PR5冻结为报告中的具体版本，不能写成作者显式pin。
彩色纹理另一个case只授 CPU来源／纹理身份／实际payload，不授 GPU采样色度。
保存／重开证据是正式 Command和readonly Session，和 Native GUI操作分列。

## 封存与后续

[源码／测试收据](source-and-tests-proof-01.json)、[GPU产物索引](gpu-artifact-index.json)与[gates](gates.json)
记录本版范围。原始 source／项目／EXR／report／失败保留目录位于
`/Volumes/App/codex/Cell-raytrace-qa/rt0-rt9-completion-01/v05a`。

接下来继续累计精度版本的全运行／前后矩阵，以及原复杂室内所需的通用薄壁／体积／扩展贴图能力。
本版通过不将尚未实现的传输参数中性化，不清除原不支持原因。
[当前总清单](../../path-tracing-current-status.md)保留完整原门和128条编号。
