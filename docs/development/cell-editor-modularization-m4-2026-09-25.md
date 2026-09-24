# Cell Editor 模块化 M4：资源预览与持久缩略图

2026-09-25。视觉验收继续以 [M0 当前程序截图](cell-editor-modularization-m0-baseline-2026-09-25.md#运行界面与交互基线)
为准，历史概念稿不覆盖已实现的 Project Browser 与预览工作区。

## 只读资源预览的所有权

`frontend/asset_preview` 持有图片解码/画布、Model/Gaussian、Material、Effect、Prefab
的预览视图和文档工具，以及缩略图 GPU 生成器。模型/材质/特效文档通过
`PreviewProjectPort` 只请求已授权的只读快照；`cell_editor` 的 ProjectController 实现
该窄端口并保留单一 ProjectSession、授权、取消和命令回执。Prefab 使用已保存的
`cell.prefab` 作者文档生成只读 `SceneResourceSnapshot`，不创建场景副本、不提交作品命令。
通用 Scene 静态视图位于 `frontend/scene_view`，供 Scene 编辑与 Prefab 预览共同使用；
两个高层前端互不依赖。切换隐藏的 Model/Material/Effect/Prefab 页暂停播放并保留静态
资源与 GPU 池租约，关闭页时销毁文档对象并退租。

## 缩略图磁盘协议

Browser 仍只上报可见资源兴趣。ProjectController 保留每次读取的会话、ProjectRevision
和任务 generation 权威；新 `asset_preview::thumbnail_cache` 仅管理可删的派生像素。

- 缓存与 `.cell`、Catalog、Undo、自动恢复、`.cellpack` 分离。Native 使用
  `cache://thumbnails/v1/**`，Host 挂载到系统缓存目录；Web 使用独立
  `cell-editor-derived-thumbnails-v1` IndexedDB，不写项目数据库。
- 根索引键包含 ProjectId、AssetId、准确的根 AssetRevision 和输出 profile；索引记录
  生成器/格式版本、排序的浮动依赖版本及内容键。对象文件包含宽高、内容键、像素摘要
  和完整 RGBA。对象先原子写、索引后发布；崩溃或半写只会留下可清理的派生对象。
- 后台先通过当前授权 Catalog 校验根与所有浮动依赖的版本身份。热命中只读小索引与
  192px 派生像素，直接返回 Browser，**不会调用** Model/Material 大 payload 快照或
  GPU 生成；缺失、版本升级、依赖变化、损坏和配额错误均回退后台重建。迟到的旧
  ProjectRevision/generation 结果不能安装。成功的 GPU 结果仍需当前授权后才异步写缓存；
  写完成不触发作品或 UI 全量刷新。
- 内存缓存按相同根版本和浮动依赖 Head 重授权；同项目无关属性改动只重基请求 token，
  保留有效像素。项目切换清内存像素。默认磁盘上限 Native 512 MiB/20,000 项，Web
  128 MiB/5,000 项，每 32 次写入在后台修剪一次对象/索引。现阶段磁盘逐出采用
  确定性路径顺序而非精确最近使用顺序；内容始终可重建，M7 压力验收据命中率再校准。

## 验证

- `asset_preview` 解码/渲染/缩略图测试通过；持久缓存测试覆盖 Native 关闭重开、
  无关 Catalog 修改热命中、浮动依赖变动、格式升级、对象损坏和容量修剪。
- Scene 资源测试验证 Prefab 根可只读加载、无作者历史变化；Cell Editor 控制器测试
  验证已保存 Prefab 预览不会改 Revision/History。Prefab UI 是独立 ViewportTools
  与只读工具条。
- 同项目无关 Revision 内存命中、依赖 Head 失效的回归通过。
- `cell_editor` 279 通过、19 ignored；`asset_preview` 69 通过、5 ignored；
  `scene_view`/`scene_editor_frontend` 合计 52 通过、2 ignored。现有文档页 13 项
  覆盖图片、模型动画、高斯、材质与分屏；Prefab 新增一项控制器只读加载回归。
- Web `?cell-scene-demo=create` 首帧及模型预览可见，导入目录中 Amber、Azure、Cube
  缩略图由占位图渐进替换为材质球/模型图；重新打开同一 Web 项目后再次显示。
  双击 Cube Prefab 会打开独立只读页，渲染两材质立方体，拖动轨道相机改变视角。
  这些 UI 观察支持持久缓存流程正常，但没有浏览器内部命中/源读取计数，不能仅凭
  回显时间断言完全零 payload IO。启动时仍有 M1 版也存在的帧背压日志。
- M0/M4 同一 Apple M4 Metal、1600×1000 夹具的 Blueprint 与 UI PNG 字节一致。
  Scene 只有 Project Browser 临时导入资源名两处文字区域共 573 个像素不同；排除
  x=450–529/y=875–893 与 x=900–979/y=865–889 后其余 RGB 完全一致。
  三域 GPU validation 通过。单元/编译/离屏图不能代替原生窗口或 Web 长尾验收。
