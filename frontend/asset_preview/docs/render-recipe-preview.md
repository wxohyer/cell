# 渲染配方光栅预览

`RenderRecipePreview` 复用 `ModelPreview` / `StaticSceneRenderer` 的几何、材质与纹理准备，
在 Host 共享 GPU 帧中编码；不新建渲染内核、Project 读取或 GPU 预算。
源码：[渲染入口](../src/render_recipe_preview.rs)、[输入与身份](../src/render_recipe_data.rs)。

## 输入与核心类型

| 类型 | 职责 |
| --- | --- |
| `RecipePreviewData` | Host 冻结的 Model、环境和完整定义；Arc 共享，不复制 HDR 像素 |
| `RecipePreviewKey` | 配方版本/租约/选项/候选代际、Model 精确版本和环境指纹 |
| `RecipePreviewBaseline` | 独立授权作者基线：cursor、saved revision、dirty、正文 hash |
| `RecipePreviewBaselineState` | 区分 Ready、PendingBusy 和 Unavailable，比较缓存不能授权显示 |
| `RenderRecipePreview` | 固定相机与显示设置投影、实际编码键及能力反馈 |

构造函数检查结构与精确资源键，不证明当前权限或 HDR 辐射确实来自指定 Texture。
Host 的 sealed 桥与安装前复核承担这些责任；浮动根单独解析/复核，不能捏造 `current_versions`。
None 环境是真实 1×1 黑辐射，Builtin 为 1×1 RGB .04，不能替换成旧 ambient 回退。

## 来源生命周期

Document 从 `PreviewProjectPort` 独立取得当前 baseline，不能从 last-good 图反推资格或逐帧 hash 正文。
PendingBusy 清显示资格和图，保留有限比较信息；fresh Ready 同完整基线可恢复原候选。
Unavailable、读取错误、完整基线/来源 owner 变化退休旧候选及输出；同 key 不同 definition 明确拒绝。
隐藏或撤权后，下一次 encode 注销外部图片，Host 必须继续执行清理。

## 实际能力与边界

消费静态 Model、精确 f64 origin 的固定相机、PreparedEnvironment、环境强度/旋转/背景、
输出曝光/profile 和宽高比；不会 auto fit 或偷偷加入材质展示台灯组。
环境强度超过当前光栅范围 16、不支持的相机系数、near=0 等明确不可用，作者参数不改。
视口仍受原 viewport/device/2048 边长预算，按输出比例 letterbox；不代表最终 8192 输出。

当前 Stage 非 None、Studio/LightBox/Lights、非 Beauty 诊断、shadow catcher 和 grounded background
未在此消费，明确不可用并清图。SPP/batch/denoise/bounces/sampling/filter 保留为光追设置。
`rendered_key` 只证明该键已成功编码到目标，不单独证明队列提交、回读或用户看到的像素。

## 验证入口

```bash
cargo test --locked -p asset_preview render_recipe --lib
```

显式 GPU 用例 `recipe_raster_fixed_author_draft_cancel_environment_and_retirement_pixels`
需独占 GPU，输出目录用 `CELL_RECIPE_PREVIEW_OUTPUT` 指定。
重点检查 Draft/Cancel、固定相机、HDR/黑/Builtin、Alpha、来源退休及设备错误；
离屏 GPU 不能替代 Native/Web 窗口操作或保存重开。
