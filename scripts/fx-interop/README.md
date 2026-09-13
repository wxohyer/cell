# 外部引擎特效烘焙验收脚本

这些 Host 脚本只生成新的临时来源工程和图片，不改 Cell 作品，不代替正式资源导入。
输出目录必须为空；重跑请选择 `/private/tmp/cell-fx-interop/replay-<name>/` 下的新目录。
来源工程、渲染日志和逐帧 PNG 保留，最终 `.cell` 仅经正式导入引用图片资源。

## 图集合同与证据

- 引擎真实渲染 16 张 124×124 RGBA PNG；`pack_atlas.py` 只装箱和延展边缘，不合成烟雾内容。
- 图集 512×512、4×4、每格 128×128、padding 每边 2 像素，左上开始逐行；帧率以 manifest 为准。
- PNG 内容为 straight alpha / sRGB；Unity 和 UE 的线性预乘读回在来源脚本内显式转换。
- `manifest.json` 保留来源引擎版本、工程、视角、许可说明、图集和帧 SHA-256、透明/半透明像素统计。
- 打包前每帧必须非空、含全透明背景和分数 alpha，并至少有 12 张不同帧。脚本失败不生成成功 manifest。
- 这些是可追溯的最小交换样本，不是完成美术验收的最终教学特效；烘焙视角固定。

Python 仅使用标准库，无需 Pillow。源引擎必须已经安装；脚本不下载软件或素材。
下面命令在仓库根执行，路径对应 2026-09-13 检查的本机安装。

## Blender

```sh
/Applications/Blender.app/Contents/MacOS/Blender --background --factory-startup --python scripts/fx-interop/blender_sample.py -- /private/tmp/cell-fx-interop/blender
python3 scripts/fx-interop/pack_atlas.py /private/tmp/cell-fx-interop/blender
```

在空场景中创建 7 个体积烟团，Cycles CPU、4 线程、64 samples、透明背景、Standard/sRGB。
保存 `smoke.blend` 和全部图像。后台启动仍会探测 Metal；受限沙箱可能在探测设备时崩溃，
须按宿主权限规则请求执行，而不能把空图片算作渲染成功。

## Unity

```sh
python3 scripts/fx-interop/prepare_unity.py /private/tmp/cell-fx-interop/unity
CELL_FX_OUTPUT=/private/tmp/cell-fx-interop/unity /Volumes/App/Unity/6000.5.10f1/Unity.app/Contents/MacOS/Unity -batchmode -projectPath /private/tmp/cell-fx-interop/unity/project -executeMethod CellFxInteropSample.Render -logFile /private/tmp/cell-fx-interop/unity/unity.log -quit
python3 scripts/fx-interop/pack_atlas.py /private/tmp/cell-fx-interop/unity
```

新工程只引用已安装的内置 ParticleSystem/ImageConversion 模块，不要求 Recorder。
使用 Shuriken 的实际粒子模拟与 Billboard renderer，由 `Camera.Render` 渲染到线性浮点 RenderTexture。
颜色/透明度随粒子寿命变化，读回后去预乘、编码 sRGB、写 PNG；没有通过 CPU 画圆伪造渲染。

## Unreal Engine

```sh
python3 scripts/fx-interop/prepare_unreal.py /private/tmp/cell-fx-interop/unreal
CELL_FX_OUTPUT=/private/tmp/cell-fx-interop/unreal /Volumes/App/UE_5.8/Engine/Binaries/Mac/UnrealEditor-Cmd /private/tmp/cell-fx-interop/unreal/project/CellFxInterop.uproject -unattended -nullrhi -nosound -run=pythonscript -script=/Volumes/App/Cell/scripts/fx-interop/unreal_probe.py
CELL_FX_OUTPUT=/private/tmp/cell-fx-interop/unreal /Volumes/App/UE_5.8/Engine/Binaries/Mac/UnrealEditor.app/Contents/MacOS/UnrealEditor /private/tmp/cell-fx-interop/unreal/project/CellFxInterop.uproject -unattended -nosound -nosplash -Windowed -ResX=640 -ResY=480 -ExecutePythonScript=/Volumes/App/Cell/scripts/fx-interop/unreal_editor_sample.py -abslog=/private/tmp/cell-fx-interop/unreal/editor.log
python3 scripts/fx-interop/pack_atlas.py /private/tmp/cell-fx-interop/unreal
```

先执行 `unreal_probe.py`，输出 `capabilities.json`。本机 5.8.2 的纹理 Baker 执行函数
`FNiagaraBakerViewModel::RenderBaker` 为私有编辑器 C++ API；Python 的
`NiagaraBakerFunctionLibrary` 只暴露静态 Mesh 捕获。拥有导出设置不代表可从 Python 直接启动 Baker。

`unreal_editor_sample.py` 在独立正常 Editor 窗口中使用公开的 `EditorPythonScripting` keep-alive
与 Slate post-tick 回调，异步进入 Simulate，给实际 game-world Niagara 组件设 DesiredAge，
由 SceneCapture2D 读回真实帧，最终停止模拟并自动退出。没有通过 UI 自动化控制用户窗口。
`AgeUpdateMode`、`DesiredAge`、`SeekDelta` 不是 UPROPERTY，不能依赖 PIE 复制保留这些设置。

来源是已安装引擎的 `RadialBurst` Niagara 模板；它不是 Baker API 成功的证据。
模板渲染遵循来源引擎内容许可，不能标记成完全原创素材。
`unreal_sample.py` 留存之前失败的 commandlet 对照流程，不作为成功生成入口。
必须检查实际生成帧和成功 manifest 后才能加入 Cell 的通过样本清单；能力探测或空图片均不算通过。

### UE additive 图集的 Alpha 语义

RadialBurst 输出发光 RGB；HDR SceneCapture 的 A 为 inverse-opacity，模板中恒为 1。
因此不能把 `1-A` 当作烟雾覆盖率。对全序列线性 RGB 的最大值 P，取
`gain = 2^ceil(log2(max(1,P)))`，要求 gain≤16。对每个像素取 `m=max(R,G,B)`：

- `alpha=m/gain`；m=0 时整像素为 0。
- `straight_linear_rgb=rendered_linear_rgb/m`，随后将 RGB 编码成 sRGB PNG。
- Cell 使用 `blend=additive`、`intensity=gain`，恢复发光颜色，误差来自 RGBA8 量化。

manifest 明示 `alpha_source=derived_from_additive_radiance`、
`alpha_semantics=additive_intensity_weight_not_physical_opacity`、`recommended_blend`、
`recommended_intensity`、`radiance_peak` 和完整公式。生成器不得忽略推荐混合/补偿强度。
此转换来自真实渲染数据，没有画出额外粒子，不承诺体积遮挡或烟雾 opacity。
全部原始读回另存 `raw-frames/*.rgba32f`，为 124×124、RGBA32F little-endian，包含 inverse-opacity，
provenance/manifest 内列出每帧 SHA-256。每帧 `editor-readback-*.json` 记录采样年龄和模式。

## 2026-09-13 本机结果

| 工具 | 结果 | 证据 |
| --- | --- | --- |
| Blender 5.2.0 LTS | 16 帧实际 Cycles 渲染并打包通过 | `/private/tmp/cell-fx-interop/blender/manifest.json` |
| Unity 6000.5.10f1 | 16 帧实际 Shuriken + Camera.Render 并打包通过 | `/private/tmp/cell-fx-interop/unity/manifest.json` |
| UE 5.8.2 | 正常 Editor + Simulate 实际 Niagara 捕获、16 帧打包通过 | `/private/tmp/cell-fx-interop/unreal/manifest.json`、`raw-frames/`、`editor.log` |

有效图集 SHA-256：

- Blender：`21d966c59cd0ea6ecd99aaf2541dba9086c74f5c5ee3f08c12d20aa0bd1b85d4`。
- Unity：`85a85fe4e5779141b2923970f189b4fc78ab58bc57ada4cf9a942ffffd5bab23`。
- UE：`54611bb8928c950aae3f1436609987edbfe034d8e562d454e77d6007cf2e4346`。

三者均有 16 个不同帧、透明背景和分数 alpha。Blender/Unity 为 16fps；UE 为 32fps，
源年龄 0.25–0.71875 秒，radiance peak=1.91015625，gain=2，alpha 范围 0–244。
打包器还输出不用于导入的黑/白背景诊断预览（不含 UE intensity 补偿），
用于检查真实合成边缘，避免 PNG 查看器直接显示 straight RGB 时造成误解。

UE commandlet 原始失败为 `RuntimeError: Niagara SceneCapture frame 0 has zero visible alpha; rendering not verified`。
`FountainLightweight` 首次失败后，改用传统 `RadialBurst` 并开启 force-solo 再捕获一次，
实际 `component_active=false`，读回 RGB 全 0、inverse-opacity 全 1，程序退出码 255。
本机 Niagara 源码的激活门包括渲染可用、World GPU dispatch/world manager、编译和 PSO 就绪；
本次只定位到 commandlet 路径未激活组件，尚未区分具体就绪门。
随后正常 Editor 中可激活组件，Simulate 才取得实际发光读回；PIE 后须重设非持久的 DesiredAge 模式，
并按 additive 数据约定转换。先前失败日志仍保留，没有把失败结果改写为成功，也未安装工具或扩建插件。
