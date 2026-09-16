# 单主方向光阴影

`StaticSceneView::set_directional_shadows` 显式启用阴影。显示策略将 Edit Preview / Runtime
Quality 的 shadows 请求映射到 Low 512、Balanced 1024、High 2048 分辨率，Edit Fast
不启用。旧的直接调用入口默认关闭，保持此前显示行为。

## 光源与作品标记

Scene 使用亮度与强度乘积最大的非零方向光，相同强度按稳定身份排序；索引对应
CameraUniform 中的实际光源，不更换整个场景灯光。StudioLights 使用现有工作室首盏方向光。
Scene 中只有 Point 或没有有效方向光时返回 `NoDirectionalLight`，不会凭空增加作者灯光。
首版只支持一个方向光，不包含 cascade、点光源阴影或环境贴图阴影。

SceneProjection 已有的 cast_shadows / receive_shadows 原样传递到 RenderDraw。
Model 预览没有这两个作品字段，默认均为 true。接收开关放在 Instance 的现有空闲分量中，
不增加顶点属性或改变顶点布局。Blend 材质不作为投影者；透明接收仍沿用已有透明排序限制。

## 渲染图与材质一致性

真正的 `ShadowDepth` pass 写入单采样 Depth32Float，主 opaque/transparent pass 显式读取。
投影 pass 使用相同的顶点、关节矩阵、实例变换、镜像绕序、材质 UV 和 alpha Mask 裁剪。
接收 shader 使用 3×3 比较采样 PCF，仅衰减主方向光的直接光照，不压暗自发光、IBL 或环境项。
阴影采样越出地图返回亮，防止边界 clamp 制造永久暗带。

默认 raster bias 为 constant 2 / slope 2；公开 receiver_bias 与 normal_bias 使用地图归一化深度，
可调范围分别为 0–0.05、0–0.1。默认值为 0.0005、0.0015。它们是显示参数，不修改作品。
关闭请求后图中不再有 ShadowDepth，并退役地图；已提交帧仍由 FramePins 保活。

## 视锥与预算

在 f64 中计算全部相关物体的 light-space 包围盒，再按相机 origin 转为相对 f32 矩阵。
只在减去大坐标 origin 后相加局部坐标，避免大的世界坐标吞掉模型细节。
正交范围加入边界余量，XY 中心对齐以稳定世界区块为锚点的 shadow texel；相机 origin 重定位不移动阴影网格。骨骼对象采用关节变换包围盒的保守并集，
工作上限为 max_bounds_work（默认 262144 次角点变换）；超限返回 BoundsBudget。
这是一套有界课件/资源预览方案，不宣称覆盖超大开放世界。

深度地图、专用 camera/receiver uniform 和每帧上传都在创建前向同一 consumer / device 准入。
基础视图目标先获得额度；地图准入成功而上传失败时，地图 reservation 回滚，不创建半成品。
阴影受限返回 Budget 或 DeviceLimits，继续渲染完整基础画面。不会把旧地图套在新相机/光源上。
地图默认上限 16 MiB；shader/layout/sampler 通过设备辅助资源池共享，实际地图和动态参数按 view 独立。
公开 StaticViewStats 的 shadow_bytes 包含地图和专用 uniform，shadow_upload_bytes 单列本帧上传，
shadow_draw_calls 是实际投影几何提交数。opaque driver 对象字节仍未知，不把它们统计为已测量零成本。

`view.shadow_status()` 区分 Disabled、Active、NoDirectionalLight、NoCasters、NoReceivers、
BoundsBudget、DeviceLimits、Budget、InvalidBounds。`ResolvedRenderPlan.actual.shadows` 表示
显示策略允许已实现的阴影能力；实际场景是否有可用主光与额度，以这个视图状态为准。

## 验收

`render/tests/static_scene/shadow.rs` 挂在真实 static_scene_gpu 测试套件内：对照暗区像素、
cast/receive、Mask alpha、骨骼移动、独立视图、关闭重开、预算降级及无方向光状态。
GPU 验证必须分别记录 Native / 浏览器执行，不以 Web 编译替代实际画面。

相关：[可验证渲染图](render-graph.md)、[设备预算](device-resources.md)、[显示策略](view-policies.md)。
