# 静态 GPU 资源共享

同一DeviceResources内，Scene/Model/Material预览使用同一类型化 GeometryPool、TexturePool
和 MaterialPool。
兼容键包含规范内容/布局指纹与GPU表示版本；作者版本或材质槽顺序变化但几何未变时，不重复解码/上传。
GPU候选命中之前仍核对当前已授权descriptor。不得仅以文件名、AssetId、Arc地址代替内容身份。
已有已提交资源可通过[材质局部更新](material-only-updates.md)显式继承封闭绑定；
不透明token只证明renderer资源身份，调用方仍须提供当前授权闭包，不将缓存当权限。
CPU与GPU命中计数分开；`shared_pool_stats`显示设备池累计创建/命中，StaticSceneStats表示本次成功更新。

Scene视图通过scope弱注册表复用ConsumerLease，关闭后尚在途的同Scene重开仍使用原工作集。
独立资源预览有自己的Asset consumer。每个消费者对兼容资源计完整成本，设备物理账仅一份；
同消费者内部对相同表示去重。不可变 Material uniform/bind group 的物理键包含
uniform 全部字节、五个有序贴图表示、五个采样器表示、显示需求与混合/双面状态；
内容相同的视图复用一个设备对象，材质版本或资源路径本身不成为共享键。
每个视图仍单独持有其作者版本到材质槽的映射与预算租约，动画/相机状态不进入材质池。
池中的绑定保活所引用的贴图、采样器和内置白图，最后使用者与在途帧退租后才允许清理。

更新在CPU验证后取得设备allocation transaction，先预留整个Geometry/Texture/Material候选，
全部准入才创建GPU对象。预算不足且无法满足时不驱逐旧缓存；可满足时允许释放无人引用LRU。
已释放的LRU不能在后续factory失败时复活，但在用资源与已接受的renderer/画面不被替换。
GPU对象创建后若commit失败，try_commit保留reservation，先销毁GPU对象，再回滚账本。

新纹理排队写入在update返回前绑定到本批tracked upload fence；绘制使用UiGpuFrame.pins保留全部已迁移资源。
FramePins只持lease也会阻止pool驱逐，避免同key在旧GPU工作仍在途时被重复创建却只计一次。
Host以poll-only唤醒完成回执，不能为了退休不断制造新绘制。实际合同见[EUI Host](../../eui_winit/README.md)。

当前纳管 Geometry、Texture 与 Material uniform/bind group。默认白图/identity、pipeline辅助、动态skin/instance、
FX/Gaussian、UI和view targets继续按实施计划逐类迁移；本步骤不表示整应用GPU预算已覆盖。
Stage/Queue隐藏分配不是设备物理内存读数。详见[设备域](device-resources.md)和[实施记录](https://github.com/wxohyer/cell/blob/92fdd4a8417a2a6cf4fa816f6df1a68f6a500772/docs/development/render-pipeline-integration-progress.md)。
