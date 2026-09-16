# Static Renderer 的惰性共享辅助资源

StaticSceneRenderer 在同一 DeviceResources 内共享不可变辅助资源。每个设备域使用独立的
类型化池；不把相机、实例、透明排序、HDR/depth/outline target 或动画状态放进池中。

## 创建与签名

构造 Renderer 只取得共享的五组绑定布局，以及白色默认贴图、identity skin uniform 和
96 字节的黑色工作室兜底图。构造阶段不创建 RenderPipeline，也不生成完整工作室图像。

绘制时按实际批次创建单个 mesh / selection / hover 变体。键覆盖当前固定 ABI 版本、
pass 类型、blend、double-sided 和 mirror。当前 ABI 固定使用 1x 采样、Depth32Float，
场景 Rgba16Float、mask Rgba8Unorm、显示输出 Rgba8UnormSrgb；未来可配置格式或布局时
必须扩展签名，不能让不同 ABI 复用此键。Sky、Grid、工作室背景、Gizmo 和 Tonemap
分别在使用时创建；outline 的水平滤波与合成两条管线只在绘制高亮时一起创建。
相同设备的后续视图复用管线和布局。

材质 sampler 按实际 wrap U/V、min/mag/mipmap filter、有效 max LOD 共享。
未启用 mip 的材质固定 max LOD 0，不会因共享而跨层采样。所有候选 sampler 和
geometry/texture/material 一起完成预算预留，再开始 GPU 创建或上传。

启用 StudioEnvironment 时才生成并上传 274,416 字节的完整工作室 cubemap；之后其他
Renderer 复用。每个 View 仍有独立的曝光、光照、旋转和相机 uniform/bind group。
默认图和工作室上传使用设备域的 tracked upload submission，不依赖随后一定有绘制。

## 预算与生命周期

辅助资源使用 PipelineAuxiliary 类别计费。白图、identity uniform、黑色 cube 和启用的
工作室 cube 计入实际可计算字节；wgpu 不提供 pipeline、sampler、layout 的驱动内存大小，
这些对象以 0 字节的逻辑资源记录准入，仍受设备和 consumer 的资源记录数限制。
布局组、默认资源组和 outline 双管线是有固定对象数的记录；记录数不是 GPU 对象数。
`shared_auxiliary_stats()` 单列累计创建的 pipeline/sampler/layout 对象数及已知驻留字节。
这些数值不是驱动显存总量，也不包括 R13 的动态 view/上传分配。

Renderer 持有已使用辅助资源的 consumer leases。每次成功或失败编码后、提交前，Host
应调用 `StaticSceneRenderer::pin_frame`，将本次首次创建的惰性资源也纳入提交生命周期。
可在编码前先 pin 原资源；编码后必须再次 pin。相同键不会重复计费。
材质 sampler 跟随当前完整资源集保活；显示所用管线作为该 Renderer 的可复用工作集保留。
所有 Renderer/提交释放后，池中无外部 lease 的条目才可被预算驱逐。

## 验证

`render/tests/static_scene_gpu.rs` 验证：两个 Renderer 构造时零管线；首次普通不透明绘制只
创建 mesh + tonemap 两条；第二视图和相机移动不增加创建；镜像只新增一条；工作室只上传
一份；相机输出独立；工作室预算不足不改原 View 和已有画面。已有材质 UV、alpha、mask、
镜像、轮廓、skin 与浮点 HDR 像素回归继续适用。

## Host 帧内的初始化准入

正式 producer 使用 `StaticSceneRenderer::with_consumer_and_frame_budget`；返回 None 表示本帧
剩余不足，尚未创建任何 GPU 布局或默认资源。冷初始化一次收取 16,484 字节（白图/黑 cube 100 字节，
identity uniform 16,384 字节），同设备共享命中为 0。设备 allocation gate 内检查命中并预留
FrameResourceBudget，不能依赖上层先估算后调用不受预算约束的构造器。

`set_studio_environment_with_budget` 及 `ResolvedRenderPlan::apply_to_view_with_budget` 在第一次
Studio miss 时收取 274,416 字节。false 表示暂时 Deferred，旧环境、曝光、着色、阴影和工作室灯光
强度保持不变。显示参数全部先校验，再进行资源准入与设置提交。环境强度/旋转及工作室灯光强度
是视图参数，不修改作者 Light。

单项初始化大于整个 frame cap 返回 `InitializationBudgetExceeded { required, limit }`，不永久
等待、不加隐藏的初始化额度。4 KiB 冷启动因此明确失败；已在先前正常额度帧完成初始化后，4 KiB
帧可复用共享资源并测试分段资产上传。暂不支持用小于整幅 Studio 的额度分层上传 RGBA16 cube。

兼容的 `with_consumer`、`set_studio_environment`、`apply_to_view` 保留给非 Host 调用方。
CPU Studio 卷积仍是进程内一次同步准备，但预算前置检查可避免在明确拒绝/Deferred 时执行它；
卷积位于设备/pool 锁外。本节只补帧数据初始化准入，不把 GPU 字节额度解释为 CPU 毫秒上限。
