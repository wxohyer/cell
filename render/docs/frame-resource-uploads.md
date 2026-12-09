# 分帧资源上传与宿主额度

`core::upload_scheduler`与`core::frame_resources`是渲染层服务，不读取项目、不解码来源文件、
不推进动画。作者身份和权限由提供不可变快照的宿主负责；源布局与设备限制仍须验证。

## 源、队列与完成

`UploadScheduler::shared`返回同设备唯一服务，只持有`Weak<DeviceResources>`。
服务初始化失败不被缓存为永久结果。`PreparedUpload`在enqueue前确定内容/表示身份；
规范mip链保留规范解码Arc，plain RGBA8输入保留自己的内容键，不伪造规范证明。
plain sRGB表示为`cell.upload.rgba8-dual.v2`，提供真正的sRGB和linear视图。
`verified_texture_mips` 同时支持显式线性 RGBA16F，保留 sealed mip 的原分配。
16F 使用8字节完整像素及独立 `cell.rgba16f.linear.v1` 表示；RGBA8 保持既有key与dual views。
纹理row/x/stride/payload按格式计算，包含256字节多行staging padding；额度小于一个像素
不能推进。浮点存储/上传不自动开放新material或FX角色；这些消费者目前带来源理由拒绝16F，
不reinterpret、降位或clamp到RGBA8。

buffer和texture复制都按字节上限切块；纹理行大于单次额度时继续按列拆分。
`pump`不执行IO、解码、GPU等待或poll，按优先级及aging选择工作，staging填充计入额度。
同key的消费者共享一次物理上传，但各自承担工作集；取消一个handle不取消其它消费者。
最后请求撤销后，未提交源可释放，已提交destination/staging继续保活至完成。
只有最后一个复制fence完成后`UploadHandle::ready`才可返回值。

`ReadyUpload`可交给内部typed pool的`adopt_existing`，克隆同一个物理分配而不重分配、重收费。
跨设备域及key/info冲突被拒绝。RGBA8 adoption要求sRGB格式、TEXTURE_BINDING用途和真正dual视图；
canonical/plain键保持各自来源，不能重写为另一命名空间。UNIFORM usage只表示允许用途，
实际binding range由renderer校验，不能把整个大buffer长度误当作uniform绑定长度。

`collect_completed`在宿主线程释放已完成GPU句柄，适用于Web的非Send GPU对象。
`completion_generation`单调记录退休批次，任何生产者的collector都无法消费掉其它视图的通知。
Host在生产者前后及idle poll比较该世代，暂停画面也可发布新就绪资源。

## CPU准备与帧速率预算

所有视图共用一个`UiGpuFrame.resources`。CPU打包器读取`cpu_prepare_remaining`，
有界推进后报告实际`cpu_prepared_bytes`。动态camera/instance/material/pose等上传必须先预留，
不能写完后再统计。Host在各视图准备结束后调用一次`begin_upload_pump`和设备scheduler。
`scheduled_upload_bytes`是实际staging量，`scheduled_payload_bytes`是有效数据量，
`dynamic_upload_reserved_bytes`是保守预留；它们不包含独立的UI mesh/atlas统计。

默认CPU准备和3D上传各16 MiB/帧。已存在队列时保护一半上传额度，
`upload_remaining()`是producer有效余额，整帧配置仍在`limits().upload_bytes`。
新队列在本帧额度耗尽后只获得一次重试，下一帧先保护份额。
单项超过整帧上限是明确失败；仅当前余额不足保留pending并报告`budget_deferred`。
Host要求至少两个在途槽，并为呈现保留一个槽。预算忙而没有进展时等待完成或外部变化，不忙循环。

`reserve_cpu_source`给声明的packed/sort/scratch内存提供设备共享许可，受共享
`UploadLimits.max_source_bytes`约束。最后一个许可Arc释放才退账，可作为packed upload的owner保活。
该计数不重复声称外部decoded cache也是新分配；allocator元数据及进程全部内存不在此计量中。
排队源引用工作集的限额与owned CPU许可分别检查，物理GPU驻留仍由DeviceBudget管理。

## 回读通知

`FrameDemand.gpu_readback_pending`只描述已编码/已提交的映射，不包含普通排队工作；
`gpu_readback_generation`使用跨cache/project重建仍唯一的非零ticket。
每个map向帧预算登记`GpuReadbackSignal`。Host只在提交成功后订阅弱窗口通知；
map已先完成也通知一次，未提交frame不安装Host回调。生产者的callback/abandon guard
先写结果再complete信号，回调不持GPU对象。Native对已提交映射继续非阻塞poll，
Web依赖实际map通知；queue-done只能作为辅助，不能假定它晚于map完成。

## 证据与范围

阶段记录见[R13上传与Host验证](https://github.com/wxohyer/cell/blob/92fdd4a8417a2a6cf4fa816f6df1a68f6a500772/docs/development/evidence/render-pipeline/r13-upload-host.md)。
FX正式接线见[课件特效](courseware-effects.md)。帧额度仅约束遵守该入口的producer；
UI、兼容同步入口及尚未迁移路径不能被宣称已全部限速。CPU字节额度也不等于CPU时间上限。
