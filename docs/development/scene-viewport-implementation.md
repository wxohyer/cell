# Scene 视口与 Gizmo 实施记录

批准设计见 [Scene 视口环境与 Gizmo v2](../../design/products/cell-editor-family/screens/scene-viewport-tools-v2.md)。
基线 `1cceb16`；分支 `codex/scene-viewport-gizmos`。用户要求一个阶段一个提交，最终将实际 Web 应用发布到 Sites。

| 阶段 | 内容 | 状态 |
| --- | --- | --- |
| 1 | GPU 天空、地面网格、多工具区域及图标 | 已完成 |
| 2 | 六方向导航与正交/透视 | 已完成；原生交互待解锁补验 |
| 3 | 完整 TRS prepared 编辑与 Inspector | 待实现 |
| 4 | 平移 Gizmo 与事务手势 | 待实现 |
| 5 | 旋转、缩放和通用工具 | 待实现 |
| 6 | 跨平台与状态验收、Web 构建与 Sites 发布 | 待实现 |

## 阶段 1

`StaticSceneRenderer::encode_with_environment` 增加可选的编辑环境；原 `encode` 保持清屏与静态模型路径。
天空与网格不创建 Scene 实体。网格是辅助参考线：不写深度，因此地下物体仍可见；顺序为天空、
opaque/mask、深度测试后的网格、原有 sorted Blend。相交透明模型仍受静态预览近似排序限制。

环境使用单独的每视图 uniform，按 encoder 顺序复制。网格相位先以 f64 对周期求余再上传，真实轴
不随网格周期重复。GPU 以有限的内部深度点求射线，兼容无限远投影；渐隐终点不超过有限 far，
应用观察相机为辅助网格扩展 far。线宽使用实际目标纹理/逻辑视口比值，包含 4096 clamp 后的比例。

`ViewportTools` 增加 AnchorSlot 工具区，保留原浮动主工具条的身份与偏好。Scene 左侧四种变换、
右侧四种视图工具先呈现禁用按钮与原因 Tooltip；功能按后续阶段接入。原命令仍保留，主条为右上
导航预留空间；换行后左侧工具下移，避免重叠。变换图标同步正式包的 16/20/24 版本。

### 验证记录

2026-09-10，macOS，Apple M4 / Metal：

- `check_environment.py`：通过；从已有本地 LFS 缓存实体化 7 个缺失资源；字体与锁定 metadata 正常。
- 库测试：cell_editor 188、eui_components 201、render 39 通过；5 项显式忽略另行执行所需项。
- 图标包 41 项通过；静态场景 8 项真实 GPU 回读通过；新增完整应用离屏捕获 1 项通过。
- Desktop（scene-demo）构建、wasm32 检查、fmt、242 份 Markdown 校验、图标生成检查、workspace 依赖检查与 diff --check 通过。
- 新 GPU 像素回归覆盖空场景、天空/网格差异、opaque 遮挡、无限远矩阵、拒绝输入和同 view 编码顺序。
- 完整 CellEditor 离屏捕获通过真实 ProjectSession 创建 Scene、导入 GLB 并实例化；生成物为
  `target/scene-viewport-validation/2026-09-10/p1/` 的空场景与模型图。
- 原生独立 `.app` 已启动新建的两立方体 Demo：点击层级选择、滚轮缩放、空白拖动旋转、适应场景、禁用工具拖动已实际操作；选择坐标和保存状态保持原值。
- 工具区禁止 Prefab 放置的回归覆盖原浮动命令条、左变换条与右视图条；新增释放时区域校验，避免工具上方发生作者修改。Scene 拖放相关 10 项回归通过，其中新增工具区排除与主工具栏移到底部后固定工具仍可见两个用例。
- Web 本阶段仅编译；浏览器交互与 Sites 公网发布在最终阶段执行。离屏图像与原生交互分别记录，均不冒充 Web 验收。

### 复现入口

```bash
cargo test --locked -p render --test static_scene_gpu
cargo test --locked -p eui_components viewport_tools::tests
cargo test --locked -p cell_editor capture_scene_viewport_environment_gpu -- --ignored --nocapture
```

## 阶段 2

每个 Scene 的 `OrbitCamera` 独立拥有投影模式、标准方向和观察尺度。六视图采用精确基向量，
顶/底视图分别使用 -Z/+Z 为上方。透视与正交切换保持焦点平面尺寸；平移、缩放、适应场景保留
方向和模式，有效自由旋转返回透视，零/非法输入不会切换。参考网格跟随标准方向选择 XZ/XY/YZ。

新增 `ViewNavigation` 是不依赖 render 的展示控件；六轴原生按钮具备标签、键盘操作、Tooltip，
远端先画、近端先命中，正轴实心、负轴空心。重叠端点通过再次点击当前方向反向，键盘仍可逐个
访问六方向。导航动作按所属可见文档路由。模型改变深度次序时，宿主使用会失效索引的 Widget 更新。

`Mat4` 补齐 RH 0–1 正交投影；逆矩阵采用 f64 消元、按相对行尺度选择主元并检查 f32 输出，
避免旧绝对阈值误拒绝大尺度正交矩阵。没有新增依赖、作者数据字段或迁移。

### 验证记录

2026-09-10，macOS，Apple M4 / Metal：

- 库测试 516 项通过：cell_editor 191、eui_components 204、math 80、render 41；5 项显式忽略。
- 9 项真实 GPU 回读通过，新增用例逐一验证六个正交方向都有可见参考网格、天空射线一致与有效 alpha。
- 相机测试覆盖六视图无镜像、透视/正交焦点尺度连续、顶底平移、缩放/适应、空场景、非法输入、
  大原点/大视域、网格矩阵可逆和正交射线平行。数学测试覆盖 0–1 深度、clip 往返、奇异和逆值溢出。
- 原生 UI 路由测试覆盖默认前后轴遮挡优先级、六按钮键盘操作、Tooltip、动画续帧、缩窗定位和相机输入隔离。
- 真实项目分屏测试覆盖非活动 Scene 导航、反向切换、独立投影、自由旋转和两个场景 author_revision 不变。
- Desktop scene-demo 构建、wasm32 检查通过；完整 CellEditor 离屏捕获 1 项通过，并人工查看生成的 Workbench 图。
- 生成物/日志位于 `target/scene-viewport-validation/2026-09-10/p2/`。第二阶段独立原生应用已启动，
  但 CUA 返回原始错误 “The Mac is locked and automatic unlock could not unlock it.”；已请求用户解锁，
  尚未完成本阶段真实窗口导航操作，不以离屏或测试结果替代。后续解锁后补验。
