# 静态场景基础颜色预览

D2 正式入口为 `render::three_d::StaticSceneRenderer`；CPU 规范资源由 `cell_3d` 拥有，
应用经 `SceneRenderSource` 提供一次调用内不变的授权资源快照。接口没有文件路径、URL、
ProjectSession 或来源 SDK；`update` 不查询实时 Head。调用方必须保证同一 ResourceVersion
始终对应同一文档与字节。任意引用同时检查 AssetId 和可选 Revision pin。

## 绘制档案

本档案将线性基础色因子、顶点 RGBA 与 sRGB 基础纹理解码后的颜色相乘。
支持 UV0–3、offset + rotation × (scale × UV)、每绑定采样器、规范 mip 链，
无 mip 采样器将 LOD 限制为 0。材质要求但几何未提供的 UV set 会明确拒绝。

Unlit 使用自身颜色；PBR 仅预览 base color，并通过 `PbrBaseColorOnly` 返回诊断。
金属度、粗糙度、法线、AO、emissive、光照、HDR/IBL/阴影不在本档案中。
MatCap 明确拒绝，不能用普通 UV 基础贴图伪装。完整 PBR/MatCap 属于 D3。

Opaque 忽略最终 alpha；Mask 在基础色计算后按 cutoff 丢弃，存活片元 alpha 为 1；
Blend 输出线性预乘颜色、开启深度测试而不写深度，按每视图实例中心深度从远到近绘制。
透明实例不再次按材质重排；相交三角面与穿插透明体不保证正确，尚无 OIT。
完整世界矩阵的负行列式切换正面绕序；double-sided 禁用背面剔除。

离屏目标须为同一共享 Device Arc 所有权域的 `ExternalImageTarget`，格式固定
`Rgba8UnormSrgb`。色彩范围是线性 [0,1] 的基础预览；sRGB 目标只负责存储编码。
目标采样结果为线性预乘颜色，符合 EUI 外部图像合成合同。UI 不额外执行场景曝光。

## 共享与视图

几何按 Model AssetId/Revision + Primitive LocalId 缓存，所有实例和视图共享顶点/索引。
基础纹理按 Texture AssetId/Revision 缓存。材质版本不变时仍重新解析本次快照的浮动
纹理引用；解析后的贴图版本改变就重建材质绑定，不能继续显示旧贴图。
命中 GPU 缓存仍要求当前快照提供该模型/纹理描述；缓存驻留不能代替当前快照中的资源身份。

`update` 先完成 CPU 校验和准入，再创建 GPU 资源，最后整体替换内部快照。
输入、缺失引用、UV、pin 和预算错误保留旧资源集；设备丢失、GPU 分配或验证错误
沿用 wgpu 错误作用域，不宣称能从 GPU OOM 自动恢复。变换更新复用几何与纹理，
不会重新读取 Blob 或重传这些资源。

`StaticSceneView` 分别拥有相机 uniform、实例 buffer 与深度目标。每次 `encode` 使用
调用方 encoder，按编码顺序复制相机和实例，再编码场景 pass；两个视图以及同一视图
在一次提交中的多次编码不会通过晚到的 queue write 覆盖先前相机。
此版本每次编码都传输 64 字节相机和每实例 64 字节矩阵，并不宣称空闲实例零上传。

`StaticCamera` 使用列主序矩阵、右手坐标、WebGPU 深度 0–1。f64 世界平移先减 f64
camera origin 再转 f32，保留大世界下的局部精度；不可表示的结果在编码前拒绝。
`forward` 是用于透明中心排序的单位世界向量，由相机宿主与 view/projection 保持一致。
相机输入、尺寸与变换失败不会改变已有 view 资源或 encoder 内容。

`OrbitCamera` 提供无持久状态的编辑器观察相机：以 f64 观察中心重基，支持旋转、平移、
滚轮缩放和双轴视野取景。取景保留实际场景包围球中心，因此平移后再旋转不会将仍在
视野内的原场景错误地裁到远平面外。它不读取 Widget 或修改 Scene；逻辑像素输入由应用提供。
当前取景半径和距离受 1e9 米上限约束，越界/非有限输入明确失败。
`CameraProjection` 支持透视与正交，`StandardView` 提供六个精确 Y-up 基向量，顶/底视图不会
出现 look-at 的极点退化。投影切换在焦点平面保持相同可见高度；平移使用当前 right/up，
适应边界保留方向和模式，自由旋转返回透视，非法或零旋转输入不改变模式。
`basis()` 是导航展示和后续编辑投影的共同观察依据。

## 限制与统计

### 编辑环境

`encode_with_environment` 可选绘制程序化天空与参考网格；旧 `encode` 保持无环境行为。
`StaticEnvironment` 不读作者文档，网格支持 XZ/XY/YZ 参考平面；`editor` 按观察距离和逻辑视口
选择间距。天空不是 IBL，参考网格不是不透明地板。绘制顺序为天空、opaque/mask、深度测试但不写
深度的网格、原有排序 Blend；相交透明模型仍采用已有近似排序合同。

环境 uniform 独立于模型相机，使用 encoder 顺序上传；`StaticViewStats` 的
`environment_draw_calls` / `environment_upload_bytes` 单独计账，模型实例、三角形与资源上传计数
不包含 fullscreen 环境三角形。有限 far 内完成网格渐隐；无限远投影不直接逆投影 z=1。
相位在 CPU f64 中约减，shader 不把巨大世界原点加回局部坐标。实现与验证见
[Scene 视口实施记录](../../docs/development/scene-viewport-implementation.md)。

### 资源预算

默认 Scene 上限：20 万 draw、16,384 几何、16,384 材质、4096 纹理、256 MiB 几何、
128 MiB 纹理和一次更新累积 128 MiB 解码输出。设备实际 buffer/纹理上限同样检查。
固定内置白纹理 4 字节、材质每项 64 字节和管线开销不计入 geometry/texture byte 字段；
材质由数量上限约束。CPU 解码输出预算不等于全部临时内存预算。

每视图默认最多 16 MiB 实例 buffer、128 MiB 深度和最长边 8192；外部颜色目标另由
注册表计量。实例 buffer 保留曾需容量，隐藏视图可调用 `release_targets` 释放实例/深度。
计量是当前逻辑驻留量：不含事务替换时旧/新快照重叠、解码之外的 CPU 临时结构、
编码上传 buffer、驱动 staging 与在途释放。它不是峰值 GPU/CPU 工作集上限。

Scene stats 的上传字段属于最近一次成功 update；View stats 属于最近一次成功 encode。
提交 draw/实例/三角形计数不是可见数、GPU 完成耗时或帧率保证。
平台真实结果及当前编辑器接入状态见[实施记录](../../docs/development/three-d-implementation-progress.md)。
