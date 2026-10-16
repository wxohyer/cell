# 有限解析气体体积

`ProceduralGasVolume` 是 Effect 资源内的有界作者层。它描述一般气室、曲管和遮挡几何，
不识别任何课件、模型名字或阶段。教学时间、颜色、几何尺寸、噪声尺度、照明参数与
随机种子属于项目文件。课件控制流程属于 Blueprint；renderer 只接收冻结 `VolumeDraw`。

## 数据与坐标

Effect 的可选 `volumes` 可省略或为 `[]`，显式 `null` 和未知字段拒绝。
现行字段定义见[正式 schema](effect-format-v1.schema.json)及
`src/effects/volume.rs`。所有字段验证有限数、合法范围和累计预算。

每层用一个真实 anchor 和局部 TRS 定义体积坐标系。Y 是局部气室/径向轮廓的轴，
不是固定世界轴。气室下界、遮挡中心、气路形变驱动和点火点均使用显式 anchor point；
offset 在转换到体积坐标后添加。它不会再次乘来源模型的导入缩放。
动态 frame 不可逆或锚点不完整时求值失败，不输出部分新样本。

气室支持圆柱形范围、可选盒形上腔和移动下界。径向遮挡是有序的高度/半径轮廓，
适合在孔口排除运动实体。气路复用 Effect Bezier path，并以有界节点计算半径、
弧长、剩余截面速度和旅行时间；形变权重及 driver 由作者数据指定。

填充、颜色、烟、点火热包络和灯光强度使用整个 Effect 周期的归一曲线。
可选体积 window 半开，不能把 window 自己当成另一套曲线周期。
compression 是作者提供的体积—下界表及参考值，不包含任何特定机构的压力阶段公式。
它是教学视觉模型，没有完整气体动力学、CFD 或化学燃烧求解器。

## 遮罩

遮罩使用已有 Texture 资源的线性 `Rgba8Unorm` 单级二维 atlas，不新增 Texture3D 作者格式。
`dimensions` 是三维体素数，columns/rows 定义左上逐行的 Z 切片，bounds 是体素外边界。
RGBA 的 R 保存自由空间权重；所引用资源、尺寸、mip、字节和块身份由既有 decoder 验证。

体素中心是 `bounds_min + (index + 0.5) * voxel_step`。
单片 XY 在半 texel 边界内过滤，Z 以 `clamp(uv * depth - 0.5, 0, depth - 1)` 显式插值。
不得用 `uv * (depth - 1)` 拉伸首末体素中心，也不得生成跨切片混色的 mip。

## 时钟和输出

Volume 与粒子/表面沿用同一 EffectProgram 和 TimeSample，机械 anchor 由同一个 Animator
样本提供。暂停、前后 Seek、重复求值和多视图绘制不积累独立模拟状态，不读取墙钟。

`VolumeDraw` 包含已冻结的几何、遮挡、气路、光学、噪声、点火、颜色与变换。
灯光位置和范围已转换到世界空间，其身份为真实 Effect component + layer；它不创建
第二份作者 PointLight。场景灯光与体积灯共同遵守总量预算，失败保留上一完整机械/FX样本。

Root runtime 不调用课件转换程序；Unity 或其他来源的单位/镜像校准、阶段映射、曲线生成
应在项目作者工具或项目数据中完成。来源工具不得成为 Project 正文的另一套持久权威。

## 预算

- 每个 Effect 最多 2 层，每层最多 2 条气路、4 个径向遮挡。
- 每条气路最多 33 个冻结节点，每个遮挡轮廓最多 48 点。
- ray steps 为 16–128；场景最多 8 层，总 ray steps 不超过 512。
- 单曲线最多 256 键；每个 Effect 累计曲线、表和形变条目不超过 8192。
- 作者累计 ray work 不超过 65,536。公开冻结数据也重新验证同类几何与工作上限。
- `direct_heap_bytes()` 统计实际 Vec capacity 和 LocalId 字符串容量，不能用清空数组隐藏驻留内存。

纹理、Uniform、支持管线、深度绑定和在途帧保活使用共享设备预算。
绘制、深度与透明排序范围见[GPU 绘制合同](../../render/docs/courseware-effects.md)。

## 作者与验证

Effect Inspector 编辑常用与高级数值、既有颜色关键帧，完整资源与引用结构保留。
Draft 不编码或提交正文，确认通过 `effect.replace_document` 一次 Command，显式 Save 发布。
原资源/锚点依赖集合改变时，不复用旧预览闭包。取消、旧版本和权限变化退休原 Draft。
输入及持久规则见[Effect 作者合同](../../frontend/asset_preview/docs/effect-authoring.md)。

领域回归：`cargo test --locked -p cell_3d --lib effects::volume_tests`。
GPU 回归：`cargo test --locked -p render --test effects_gpu volume_ -- --nocapture`。
真实 Native/Web 课件运行、参数修改、保存重开和视觉结果须单独记录。
