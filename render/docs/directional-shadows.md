# 单主方向光阴影

`StaticSceneView::set_directional_shadows` 显式启用阴影。显示策略将 Edit Preview / Runtime
Quality 的 shadows 请求映射到 Low 512、Balanced 1024、High 2048 分辨率，Edit Fast
不启用。旧的直接调用入口默认关闭，保持此前显示行为。

## 光源与作品标记

Scene 使用亮度与强度乘积最大的非零方向光，相同强度按稳定身份排序；索引对应
CameraUniform 中的实际光源，不更换整个场景灯光。StudioLights 使用现有工作室首盏方向光。
Scene 中只有 Point 或没有有效方向光时返回 `NoDirectionalLight`，不会凭空增加作者灯光。
主光只使用一张阴影图，未实现级联或完整环境阴影积分。[烟火点光阴影](courseware-effects.md#烟火点光阴影)可以独立启用，也能与主光共存。没有可用的主方向光时，
高档 PBR 启用了有方向性的 IBL 才复用这张图，估计环境主瓣的局部可见性。方向来自按立体角采样的
亮度一阶矩，并跟随 HDR 旋转；均匀或全黑环境不启用。低、中档不启用这条路径。

SceneProjection 已有的 cast_shadows / receive_shadows 原样传递到 RenderDraw。
Model 预览没有这两个作品字段，默认均为 true。接收开关放在 Instance 的现有空闲分量中，
不增加顶点属性或改变顶点布局。Blend 材质不作为投影者；透明接收仍沿用已有透明排序限制。

## 渲染图与材质一致性

真正的 `ShadowDepth` pass 写入单采样 Depth32Float，主 opaque/transparent pass 显式读取。
投影 pass 使用相同的顶点、关节矩阵、实例变换、镜像绕序、材质 UV 和 alpha Mask 裁剪。
主方向光在固定 3×3 网格上用线性比较采样器执行 PCF，仅衰减该方向光的直接光照。
采样网格不随相机原点变化而旋转。环境模式按相同 3×3 范围通过 `textureLoad` 读深度，
对远离接收点的首个遮挡者保留环境贡献；作用距离按视图拟合的深度范围归一化。
环境模式只衰减 IBL，不修改直接光、自发光、背景、透射或已保存的材质系数。
几何可见性与材质 AO 取较小值，不对同一处阴影重复相乘。它仍是单方向近似，不替代路径追踪。
阴影采样越出地图返回亮，防止边界 clamp 制造永久暗带。

模型浏览器的[刚体合批](static-scene-preview.md#模型预览中的刚体合批)按页复用主绘制几何和每个零件的当前变换。
投影开关与管线一致的完全不透明零件可跨材质一次写深度。Mask 仍按原材质采样裁剪，
镜像绕序与双面设置仍由管线区分。合批不改变阴影图分辨率、偏移、滤波或视锥拟合。

默认 raster bias 为 constant 2 / slope 2；公开 receiver_bias 与 normal_bias 使用地图归一化深度，
可调范围分别为 0–0.05、0–0.1。默认值为 0.0005、0.0015。它们是显示参数，不修改作品。
直接阴影请求关闭后，高档环境模式或工作室参考平面仍可请求 ShadowDepth，否则退役地图。已提交帧仍由
FramePins 保活。场景中已有方向光阴影时优先沿用它，环境模式不会另建一张图。

## 特效编辑器的工作室投影

特效预览通过 `StaticEnvironment.studio_shadows` 让 XZ 参考平面接收模型投影。
默认关闭。它可以独立于地面填色、网格和工作室光斑开启。平面按当前相机做深度测试，
不写深度，粒子和体积沿用原来的场景深度。投影者来自现有 Opaque 和 Mask 绘制批次，
遵守投影标记、蒙皮、剖切与遮罩裁剪。粒子、烟火体积和 Blend 网格不生成这种投影。

已有主光或环境阴影时复用同一张图，光线水平或来自下方时不向地面投影。
没有主光图且存在有效投影者时，即使是基础色预览，也可沿工作室第一盏灯的方向
生成仅供参考平面使用的深度图。它不添加灯光，不改变模型着色和体积照明。
地图默认 512×512，显式设置时沿用方向光的分辨率与预算。
主光状态仍描述作品和环境照明，参考投影的消耗计入已有阴影统计与帧上传预估。

参考平面在网格通道中按 5×5 加权 PCF 采样，逐点修正倾斜平面上的比较深度。
悬空物体的投影允许落到拟合深度范围之外，同时保持清空的纹素不产生阴影。
结果以预乘透明度叠加在地面填色或背景上，再绘制参考线。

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

`view.shadow_status()` 区分 Disabled、Active、EnvironmentVisibility、NoDirectionalLight、NoCasters、NoReceivers、
BoundsBudget、DeviceLimits、Budget、InvalidBounds。`ResolvedRenderPlan.actual.shadows` 表示
显示策略允许阴影。该状态只描述主光。烟火点光另见 `StaticViewStats.point_shadow_lights`，在 `NoDirectionalLight` 下仍可生效。

## 验收

`render/tests/static_scene/shadow.rs` 挂在真实 static_scene_gpu 测试套件内：对照暗区像素、
cast/receive、Mask alpha、骨骼移动、独立视图、关闭重开、预算降级及无方向光状态。
GPU 验证必须分别记录 Native / 浏览器执行，不以 Web 编译替代实际画面。

相关：[可验证渲染图](render-graph.md)、[设备预算](device-resources.md)、[显示策略](view-policies.md)。
