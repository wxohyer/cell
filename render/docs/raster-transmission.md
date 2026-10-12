# 光栅玻璃预览

正式入口 `StaticSceneRenderer` 的 Scene / MaterialPreview 模式在不透明场景完成后冻结线性 HDR 颜色和深度，再绘制透射材质。基础色模式仍显示作者基础色，不申请折射目标。材质透射因子、IOR、粗糙度、Specular 及贴图、清漆出射衰减与光追共用作者参数。

屏幕折射采用 32 步有界射线搜索；命中冻结不透明层后采样颜色。透射过滤采用 `roughness × clamp(2 × (IOR − 1), 0, 1)` 这一连续预览近似，选择完整颜色 mip 链，按方框过滤近似模糊；屏幕颜色与环境使用同一有效宽度。IOR=1 时界面消失，透射直行且不因表面粗糙度模糊，作者粗糙度值保留；实际介质光程仍参与体吸收。屏幕外或搜索未命中时采用当前 HDR 环境的折射方向和粗糙 mip。没有 HDR 时离屏环境为黑色。该方法属于交互预览近似，不等同 Cycles 的 GGX BTDF 卷积。

Solid 材质每个 draw 单独绘制背面深度并清空上一对象的数据。只将当前像素的前后深度配对，以相机方向弦长投影到局部切面，再除折射方向余弦估计光程，应用 `attenuation_color ^ (distance / attenuation_distance)`。没有可见配对背面（包括闭合物体被拆成不同 draw 后无法配对）、开放面或裁剪面时光程为零；重叠复杂拓扑的首次前后深度只给出近似；不以固定厚度冒充真实几何。ThinSheet 不应用体吸收。

透射结果直接输出玻璃表面的覆盖颜色，默认 Opaque 保持 alpha=1；材质 alpha 不替代折射。Opaque / Mask 玻璃前表面写深度，显式 Blend 仍保留独立的覆盖 alpha、预乘混合和只读深度；背面仅进入自己的厚度目标。透射对象按中心由远到近绘制；每件只看到冻结不透明层，无法透过另一件玻璃或后绘制的 Blend 物体。相交、嵌套介质、厚杯复杂前后面、透明阴影、焦散和内部多次反射不作物理准确保证。透射 pass 未连接主方向光阴影采样，玻璃也不作为不透明阴影遮挡体。

颜色 mip 链加两张深度目标统一进入 view graph 字节估算、view 预算及设备资源账。资源在 resize / 关闭特性时依照旧目标租约保活，通过 `FramePins` 等待原提交完成。每帧颜色复制和 mip pass、每件背面深度 pass 的成本随视口和 draw 数增长；没有 GPU 性能验收前不宣称免费或等价于普通不透明绘制。

`StaticViewLimits::for_preview` 按有限最大边长计算包含选择后处理、透射 mip 与深度的完整上限，
算术溢出和零边长拒绝。Material/Model 预览仍限2048，缩略图仍限192；实例额度不变。
该预估不会分配 GPU 资源或绕过设备总账，实际尺寸与在途旧资源仍须通过原资源预留。
正常192/512/2048视图、超边与过小字节上限的真实 GPU 回归位于
`glass_preview_host_sizes_fit_complete_targets_native`。Native15 曾暴露旧宿主单目标额度不足，
本 helper 与三个宿主接线共同修复该集成缺口。

回归入口：`view_graph::tests::transmission_captures_opaque_layer_and_accounts_every_mip` 覆盖非2次幂尺寸下目标字节和实际阶段顺序；`static_scene_gpu::transmission::glass_screen_snapshot_absorption_and_restore_native` 在真实 GPU 正式管线上核对薄片白底、透明厚玻璃白底、0.4 米染色 Beer、覆盖 alpha、IOR=1 高低粗糙度整图相等、IOR=1.5 粗糙 mip 真正模糊背景、图阶段、预算失败原子性及恢复。具体通过情况由执行记录报告，测试定义不等于已通过。
