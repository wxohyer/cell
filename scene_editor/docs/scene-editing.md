# 场景编辑与自包含 GLB 接入

调用方持有唯一 `ProjectSessionHandle` 和任务宿主；本模块不打开工程、不维护选择或第二份 Undo。
授权场景读取见[静态场景快照](static-scene-snapshot.md)，来源转换见
[静态 glTF](../../three_d_tools/docs/static-gltf.md)。

## 编辑准备

`SceneEditTarget` 固定完整 Project/Scene 身份及预期项目 Revision。
`prepare_scene_edit` 读取授权作者文档并检查领域、身份、摘要和版本，再准备正式项目命令。
返回的 `ProjectPreparedCommand` 只能通过原会话 `apply_prepared` 应用；旧计划不能覆盖后续修改。
这也适用于 Save：准备后出现新编辑时，旧 Save 不会顺带保存用户尚未审阅的新内容。

支持显式 parent 的创建、显式实体删除、单轴或完整 XYZ 平移、显式 Prefab 实例化与保存。
平移保留完整旋转和缩放；未变化的坐标与干净 Scene 保存返回 `None`，不产生历史。
作者文档各自最多 16 MiB；传入的 OperationContext 还约束累计读取字节与取消。
Prefab 在同一项目 Revision 下经独立授权读取，不能以 UI 缓存代替。

应用必须把输入草稿绑定到用户所见的 Project/Scene/实体/Revision。完整 XYZ 在手势结束时
一次提交；切换目标、失焦与取消不能把旧输入重定向到新实体。异步读取完成时再次校验目标代次。
已发布结果即使随后切换 Scene，也必须消费其项目 Diff/历史；只限制自动选择不能跳到新 Scene。

## 自包含 GLB

`import_self_contained_glb` 接受最多 64 MiB 的 GLB 2.0，无外部 URI；文件选择宿主必须在
整块读取/复制之前限制文件大小。转换的 decoded、working、output 分别限制为 128 MiB，
不把这些独立预算相加后声称为进程峰值内存上限。

每次导入使用新 request ID 组成来源命名空间和候选目录前缀，因此重复同名文件不会碰撞旧资源。
校验身份、版本、输入与取消后才创建暂存；正式转换器输出 Model/Material/Texture、来源记录和
唯一 Prefab，并在一次发布中应用。前缀仅改变候选路径，不改变身份、内容、权限或 Revision。

准备失败由转换器清理暂存；准备后取消或发布失败由共享入口清理，清理失败保留原始和清理错误。
调用方请求取消后仍须等待 Future 完成，不能直接丢弃正在运行的任务。
一旦发布成功，即使随后收到取消也返回 Applied；调用方必须刷新 Catalog/History 并消费该结果。
返回的 Prefab 是本次计划中唯一新建身份，导入不自动实例化到场景。

Native 与 Web 使用相同领域操作。原生文件对话框、Web File/ArrayBuffer、相机与 GPU 编码均留在
应用组合根；该 crate 不依赖 UI、窗口或 renderer。
