# 光栅渲染：本机画质与性能验收

对应 [架构设计](raster-rendering-deployment-proposal.md)。本页定义如何采集和比较，不是跑分报告。

## 固定资产与画质配方

- Blender 原件：作者上传的《四冲程内燃机_R21(1).blend》，SHA-256 `3be880b2c02adc5f0912f231abb2bd74c9454e7145494aebfdf44ee16e849bd0`。
- 剖视基准：由该原件导出的 `FourStroke_R21_Cutaway_5Clips.glb`，SHA-256 `90504037581d8c8a16e0d2c5bd8e982040555adc3a57cd079c19e90a0cba9f56`。同一份导出给各组使用，不在 Git 仓库存放模型，不能用 Perf 或 R22 替换。
- 建立一个本机保存项目作为共同输入。比较前复制同一工程，保持实际物理像素、DPI、后端、曝光、相机、灯光方向、材质和动画姿态一致。把这些值写成同一份配方记录，使用其 SHA-256。输出应记录实际生效档位与降级情况。各档分别做旧版与新版的同档 A/B，不拿低档的耗时和高档的画质拼成一个结论。

| 用例 | 固定条件 | 判读重点 |
| --- | --- | --- |
| 模型静帧 | 同一相机、停在同一姿态；PathTrace 额外记录 SPP、色调映射、降噪状态 | 截取气缸切边、钢件高光、铸铁与凹槽阴影、细螺丝边缘。分辨抗锯齿、光源不一致与材质响应，不能以放大对比图掩盖闪烁。 |
| 模型运动 | 同一 720° 回环或同一相机绕转，先关体积特效，再用相同特效复测 | 在连续帧检查锯齿跳动、金属高光闪烁与剖面稳定性。分别记录有特效与无特效的数据。 |
| 编辑视口 | 分别测场景相机、UI 编辑视口、蓝图画布移动/缩放；保持外层 UI 视觉状态不变 | 画布/视口本身变化可以实时画，静态 UI 不应跟着重绘。把坐标提示、迷你地图或 UI 动画确实发生变化的区间单独记录。 |
| 空间 UI | 同一 UI 分别放在屏幕、平面和曲面世界面板，在相机移动后再修改内容 | 相机移动保持贴图复用，但深度和命中应随视角准确；修改内容必须重绘相应生产者。分开记录鼠标、手柄与 VR，未跑头显不算 VR 已通过。 |

## 用原件固定姿态输出三档截图

下面的 Native GPU 测试导入剖视基准，校验文件哈希与五段动画。在 `Cycle_720` 的 3 秒处，用同一正视相机和工作室环境输出三张 1024×1024 PNG。文件位置、图片哈希、实际过滤开关和不同像素数在测试输出的 `R21_RASTER` 目录下；差异像素数不是质量分数。此入口只跑模型预览光栅，不计帧耗时，也不生成 PathTrace 图。运行前使用正常 Git LFS 资源。

```sh
CELL_MODEL_TRACE_ENGINE_GLB=/path/to/FourStroke_R21_Cutaway_5Clips.glb \
  cargo test --locked -p cell_editor --lib model_raster_r21_tier_readbacks -- --ignored --nocapture
```

## 同配方高档光栅 / PathTrace 截图

```sh
CELL_MODEL_TRACE_ENGINE_GLB=/path/to/FourStroke_R21_Cutaway_5Clips.glb \
CELL_OIDN_LIBRARY=/absolute/path/to/trusted/OIDN-library \
  cargo test --locked -p cell_editor --features pathtrace-denoise-oidn --lib \
    model_r21_matched_raster_pathtrace -- --ignored --nocapture
```

这个用例用正视正交相机、同一个程序化 HDR 环境、0 EV 和同一个 sRGB 输出曲线，在 `Cycle_720` 的 3 秒处输出三张 512×512 PNG：`high-raster.png`、Cell 原生光追原图 `pathtrace.png`、同一张 HDR 快照经 Cell 原生 CPU OIDN 处理后的 `pathtrace-oidn.png`。OIDN 读取反照率和法线导引；缺库、采样未达 64 SPP 或降噪失败都不会标记完成。光栅使用正式姿态采样函数，不修改作品。

`R21_MATCHED_COMPLETE` 标明完成目录，`matched.json` 记录相机、光照摘要、实际逐像素 SPP 范围、光追适配器、降噪后端和三张图片的哈希。这是无定向灯、无展示台的画质诊断，不测帧耗时；OIDN CPU 也不等同于编辑器的 Metal 自动选择。

## Native 采集

Scene 的「显示设置 → 高档工作室 · PBR + IBL」是一个显式预设，仅切换「质量 → 高」不会替换作者灯光。可加 `cell_scene_quality=debug` 查看实际编码的抗锯齿、PBR 过滤、IBL、阴影与纹理尺寸；这是编码证据，不是窗口呈现回执。UI 缓存通过「系统设置 → 渲染 → UI 离屏渲染」启用。

对同一用例执行相同 Release 构建配置。只保留一个编辑器窗口，并避免在测量窗口内输入焦点切换、调整尺寸或打开弹窗。设 `RUST_LOG=cell_ui_surface=debug,cell_host_trace=debug`，为两次运行保存各自的日志；先预热，再截取动作持续的时间段。每组至少 120 个实际 present，建议在同一设备交替重复至少三轮。

每份 JSON 清单如下，尖括号内容替换为实际数据，日志和截图路径相对清单。区间是 Unix 秒，左闭右开：

```json
{
  "revision": "<完整 Git SHA>",
  "log": "baseline.log",
  "screenshot": "baseline.png",
  "start_unix": 0,
  "end_unix": 1,
  "case": {
    "asset_sha256": "90504037581d8c8a16e0d2c5bd8e982040555adc3a57cd079c19e90a0cba9f56",
    "project_sha256": "<同一保存输入的 SHA-256>",
    "recipe_sha256": "<画质配方记录的 SHA-256>",
    "device": "<机器、适配器、驱动>",
    "backend": "metal",
    "viewport_px": [1920, 1080],
    "dpi": 2,
    "present_mode": "fifo",
    "quality": "high",
    "viewport": "scene",
    "action": "orbit-01",
    "effects": false,
    "build_profile": "release"
  }
}
```

`viewport` 可填 `scene`、`ui_designer` 或 `blueprint`；`quality` 可填 `low`、`balanced` 或 `high`。`screenshot` 可省略。使用 [对照脚本](../../scripts/report_render_acceptance.py)：

```sh
python3 scripts/report_render_acceptance.py baseline.json candidate.json > result.json
```

报告将 CPU 帧耗时、Host present 间隔、布局/构网、上传字节及离屏计数分开。Host present 不代表屏幕完成扫描。候选没有逐帧 UI work 观测时返回 `null`，不能读成零。只有在稳定动作区间里确实有缓存合成，静态 UI 重绘和对应离屏生产者重绘才可判为零；live viewport 绘制不是 UI 重绘。若在基准窗口持续出现 UI 视觉状态变更，单列这些工作，不把它判为缓存失败或通过。

只验证无静态 UI 变化的预热后区间时，加 `--require-warm-ui-cache`。候选每帧必须报告合成，且静态 UI 重绘、离屏生产者重绘均为零；没有观测也会退出失败，仍保留 JSON 报告。当 UI 设计器网格、标尺或蓝图节点随画布改变时，正常 A/B 不使用这个开关。用 `static_surface_work` 单独对照左右侧栏、项目/输出、活动区、标题和状态区域：温热窗口内须实际观测到复用，并且没有这些静态区域的重新捕获、提交新表面或直绘回退；缺少逐区域日志不能判通过。采集两边都固定相同诊断配置，显式验证缓存打开组时使用 `CELL_UI_SURFACE_CACHE=1 CELL_UI_RETAINED_LAYER=1`。

这份日志没有 GPU timestamp。用目标设备的 GPU 抓帧另查 opaque、抗锯齿、UI bake/composite 与体积 pass，并记下对应场景、视口及实际配置。没有报告 GPU 时间时，不能根据 CPU 帧耗时推断 GPU 加速。PathTrace 静帧比较是画质参考，不是等成本性能对比；截图哈希只用于确认是哪张图，不自动给画质打分。

### 同一构建只比较缓存开关

用同一 Release 二进制分别录制 `CELL_UI_SURFACE_CACHE=0 CELL_UI_RETAINED_LAYER=0` 与 `CELL_UI_SURFACE_CACHE=1 CELL_UI_RETAINED_LAYER=1`。在两份清单的顶层分别加 `"cache_settings": {"surface_cache": false, "retained_layer": false}` 与 `"cache_settings": {"surface_cache": true, "retained_layer": true}`，同时在两份清单顶层填相同的 `binary_sha256`（对实际启动的 Release 二进制计算），再加 `--cache-only`。报告拒绝不同提交或二进制、相同设置和启动日志里表面缓存开关不匹配的对照。整层缓存设置来自清单和本次启动命令，不由现有日志反推。

对实际可见且在该区间没有变化的面板，加上对应的 `--require-static-role`，可以重复指定 `hierarchy`、`inspector`、`panel`、`activity`、`title`、`status`。每个指定面板都必须至少被观测到一次复用，且无重新捕获、表面重绘提交或直绘回退。隐藏的区域不要指定；缺少日志的区域是未观测，不是通过。热稳态测完后另改一个面板检查它确实刷新，不能把这个正向失效验证混进零重绘区间。

PathTrace 成片对照必须选名为 `Cycle_720` 的同一动画和 3.000 秒时刻，并对齐相机、灯光与输出曲线。旧的 `model_trace_paused_actual_engine_cpu_probe` 不是配对截图入口，它用首个枚举到的动画的 37.1% 时间来验证 CPU 输入，未输出图片。
