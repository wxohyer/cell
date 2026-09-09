# Scene 视口与 Gizmo 实施记录

批准设计见 [Scene 视口环境与 Gizmo v2](../../design/products/cell-editor-family/screens/scene-viewport-tools-v2.md)。
基线 `1cceb16`；分支 `codex/scene-viewport-gizmos`。用户要求一个阶段一个提交，最终将实际 Web 应用发布到 Sites。

| 阶段 | 内容 | 状态 |
| --- | --- | --- |
| 1 | GPU 天空、地面网格、多工具区域及图标 | 已完成 |
| 2 | 六方向导航与正交/透视 | 待实现 |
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
