# Project Browser 可见区域绘制与滚动修复（2026-10-17）

基线是包含上一阶段面板修复的 `8cde8622`。组件阶段提交 `5028e831`。
所有项目与运行生成物位于 `/Volumes/App/codex/cell-project-browser-scroll`。

## 原因与修复边界

原 Asset View 已按行范围筛选，并非每帧绘制全目录；但绘制范围含一行预取，而且缩略图
接口进入 `ScrollView.content_mut()` 后才比较相同 Arc，提前制造了 Layout。
Host 在可见兴趣变化时又进入完整 `refresh_scene_ui()`，同步无关 Inspector 和文档，
可能在同一帧再次生成网格。磁盘派生缩略图探测的完整 metadata qualification 也曾在交互时触发。
List 的叠加滚动条还可能被 Browser 当作下面的资源行，错误建立资源拖拽候选。

- Tiles/List 使用严格可见范围及条目实际矩形相交；名称、图标和图片再分别判断相交。
  屏外名称不进入字体测量，屏外 raster 不准备图片或棋盘背景，部分边缘仍正确显示。
- 额外一行只存在于资源兴趣预取，不扩大绘制范围。
- 相同像素 Arc／尺寸和有效保留集合不触发失效；换图与移除只 Paint，不 Layout。
- 滚动条只由 ScrollView 捕获；真实资源行、文件树的拖拽和正式 Drop 路径保留。
- Host 仅在有界 resident 像素投影变化时写 Browser，不因兴趣变化刷新完整 Workbench。
- 原有授权 metadata 索引用于新视口匹配，窄 `authorize_asset_views` 校验当前 PR 与读权限；
  0 Catalog／Explorer clone 不等于 0 授权调用。Busy、撤权、外部 PR 变化先退休像素，
  Unsupported Provider 回到完整 metadata 查询；来源读取与迟到回执仍执行原资格校验。
- 持续交互期间延后磁盘派生缩略图探测／生成，已有内存像素即时复用，空闲后恢复。

本轮不修改作品格式、Project Command、Draft、Undo、保存与重开权威。
可见绘制不会删除辅助技术的屏外语义身份，仍支持定位与 ScrollIntoView。

## 绘制规模验证

固定 840×400 视口，同前 N 标签和图片，真实执行 AssetView render→Renderer::into_mesh。
每组预热 3 次后观察 16 次，逐帧比较输出；模型构造、排序、图片安装、布局和字体初始化不计入。

| 模式 | 总条目数 | glyph | raster | vertices | indices |
| --- | --- | --- | --- | --- | --- |
| Tiles | 100／1000／10000 | 317 | 28 | 14792 | 22188 |
| List | 100／1000／10000 | 375 | 15 | 1160 | 1740 |

各组输出完全恒定；预热后没有新增字体布局 cache miss。
[原始结构化数据](widget-paint-scale.json) 包含各组 16 次耗时。其耗时是 Debug 中 CPU 绘制路径
墙钟时间，受并行构建调度影响，不是 Native 整帧、GPU 时间或万条目录端到端 FPS。

## 基线 Native 记录

独立 Release 基线打开 RecentMenuQA 的只读项目副本、同一导入目录、2880×1800 窗口，
Scene 在上、Browser 在下；只记录我们发出的滚动窗口。
6 次连续上下滚动记录 12 个 UI 更新帧，其中 7 个网格变化帧发生 7 次 Layout，
这些变化帧 UI 总耗时中位数 14.791 ms、最大 29.593 ms。
一次右侧滚动条拖动记录 3 个变化帧，Layout 共 3 次，UI 耗时中位数 17.340 ms。
计数、摘要及原始日志 SHA-256 见 [基线摘要](native-before-summary.json)。
系统同时有编译负载，短样本用于定位重复布局，不作为固定 FPS 保证。
用户早先 02:02 的日志可证实整窗布局延迟，但缺少目标和坐标，未用它计算严格 A/B 百分比。

## 自动验证

- 组合定向测试：App 33 项、组件 Project Browser 74 项全部通过，0 忽略。
- 新增回归先复现同缩略图触发 Layout、滚动条误建立资源拖拽，再检查同值 0 Layout／网格复用，
  换图仅 Paint，List/Tiles 拖动每个 Move 推进 offset、0 Layout、无资源拖拽。
- 实际 mesh raster Arc、glyph 和字体 cache miss 覆盖不同宽度、非零 source→screen 平移、
  图片部分边缘、只露名称区域；既有 12 项行／树拖拽回归通过。
- Host 覆盖 80 次兴趣切换的 metadata clone 为 0、有窄授权调用、相同 resident 像素 Arc，
  以及不改变作者 Catalog／历史／active document，不再次渲染同一帧。
- Image／Material 各覆盖 warm cache 的外部 PR 和撤权：旧像素先退休，新授权 source 结果恢复。
  Material 注入有界测试 raster，验证缓存资格，不冒充真实 GPU 出图。
- 初轮失败保留原始日志：write-behind fixture 原依赖 setter 隐式同步 metadata，改显式 refresh；
  App fixture 先消费打开文档产生的合法完整帧；新增 Material fixture 没有磁盘 store，
  改通过正式 idle/source 恢复并要求新像素出现。没有放宽权限或 Mesh Arc 断言。
- `cargo check --locked -p cell_editor --target wasm32-unknown-unknown` 通过。
- `cargo check --locked -p cell_editor --features pathtrace` 通过。
- 环境／LFS、文档、依赖边界、格式和 `diff --check` 通过；旧 dead_code／未使用导入警告不作为零警告宣称。

## 真实整窗输入的追加诊断（工作树修复，待 Native 验收）

以下追加修复目前仅在工作树，等待最终 Native 验收后提交。

第一轮优化 Release 的同输入滚动为 12 个更新帧、7 个变化帧，UI CPU 中位数 5.375 ms、
最大 7.066 ms；但变化帧仍各有一次 Layout。
[中间阶段记录](native-intermediate-summary.json) 保留这些未闭环数据。没有把提速等同于“无无效刷新”，继续隔离。

真实 Scene + InputCollector 回归在没有图片／缩略图 source 任务时也复现首个滚轮 Layout 1。
根因为 Scene/Prefab 和 UI 的 Layout/Logic 组合包装层把隐藏 Blueprint 的 Paint 债聚合成自身
Layout。修复后活动树只汇总自身和可见子失效，完整树继续保留隐藏身份、捕获退出与重显更新。
同输入连续 6 帧 Layout 全为 0。两个包装层回归还验证隐藏 Paint/Layout 债保留、重显正确、
活动子 Paint、不变身份、旧捕获 Cancel 和 FocusOut。

后台状态文字原经普通 Workbench 可变访问和 chrome_mut 请求整窗 Layout；现有窄状态接口
只更新固定 footer 的文本并 Paint，同文字跳过可变访问。回归同时验证实际 glyph 更新、
0 Layout 和同文字基础网格复用。GPU 缩略图完成只投影 Browser 像素。
ViewNavigation 外层也补充自身失效分级，固定端点 slot 内的 hover 标签变化局部排列。

另外验证 TitleBar surface-switch 3 项、Document tabs 相关 8 项；覆盖草稿取消／已发送写保留、
分栏身份、reflow、导航历史、主题和单次回执安装。原始诊断日志保留在本机生成物目录。
Native 的 layout_passes 来自主 EUI frame，ui_ms 则包括 App update 和 process_frame，
不包含其后的 AX 发布、Renderer 准备及 GPU 执行；同帧二次渲染另由 App Mesh Arc 回归验证。

最终合并后补充回归：App 6 项、组件 5 项全部通过（final-layout-integration.log），
最新源码 wasm 检查 17.54 秒、pathtrace 检查 1 分 06 秒通过。
最终版 Native 验收因 Mac 锁屏暂未完成：电脑控制工具返回
“The Mac is locked and automatic unlock could not unlock it”。已请求用户手动解锁。
最终包输出到本机 `accepted-apps/Cell Editor.app`；追加修复按用户要求等待图形交互验收后再提交，
不把回归测试的 Layout 0 等同于该版本已完成 Native 整窗运行验收。
