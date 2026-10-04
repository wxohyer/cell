# 课件特效独立验收项目

生成器入口为 `cell_editor::effect_acceptance::generate_effects_acceptance(output, source_glb, interop_dir)`，
由原生验收 CLI 组合；源码位于 [effect_acceptance.rs](../../app/cell_editor/src/effect_acceptance.rs)。
运行与逐阶段结果以输出的 `evidence/effects-manifest.json` 和本次验证日志为准。
生成成功不代表 Native/GPU/Web 画面已经验收。

## 输出与正式项目写入

必须选择新的输出位置，不能位于 `.cell` 工程中。生成器不会覆盖已存在的验收工程或来源文件，
也不修改输入 GLB 或用户原有项目。失败保留现有输出，使用新目录重跑。

- `projects/Petrol_Engine_Effects.cell`：用户可直接打开的新工程。
- `sources/Petrol_Engine_Mechanical.glb`：仅用于验收的机械来源副本。
- `sources/effects/*.celleffect`：带资源别名的严格来源候选，便于独立检查与再次生成。
- `sources/textures/*.png`：程序素材或已验证的外部 atlas 来源副本。
- `evidence/effects-manifest.json`：来源摘要、过滤记录、资源/Scene 身份、重开检查及未验收项目。

工程始终使用 `ProjectLifecycleCommands::Create` 创建，直接采用 `cell-baseline-1` 的完整 v1，
Scene/Prefab 不再经旧格式迁移或 epoch 升级。Texture 描述符、像素 Blob 和 Effect 候选在同一
`ImportCandidateGraph` 中经 `effect_import_candidate`、正式暂存/准备/发布协议原子导入。
场景放置、Animator、速度和 Effect 绑定均经过 Project Command；不直接写 `Content`、Catalog 或 Head。

结束后关闭原 Session，以只读重新打开，核对 Catalog/Revision，再逐 Effect 读取、编译和随机定位，
逐 Scene 加载并核对完整效果绑定。只读检查不得改变作者状态。manifest 在工程之外发布。

## 基础验收内容

| 文件 | 内容与观察位置 |
| --- | --- |
| `Main.scene` | 一台机械内燃机，完整蓝色进气、红灰排气、火花 burst、燃烧 flipbook 粒子和缸内 UV 壳 |
| `01-Intake.scene` | 只观察沿入口曲线路径的蓝色粒子，时间 0–2 秒 |
| `02-Exhaust.scene` | 只观察红色至灰色烟粒子、出口方向和循环尾迹，时间 6–8 秒 |
| `03-Ignition.scene` | 只观察火花塞位置，定位 4 秒前后、逐帧与重新定位 |
| `04-CylinderUV.scene` | 观察压缩/做功阶段的流纹、颜色与围绕缸盖顶部的缩放 |
| `05-Flipbook.scene` | 独立四行四列原生程序火焰 atlas，核对时间采样、透明边缘和相机操作 |
| `DualEngine.scene` | 两个独立 Animator 身份，左侧 1x、右侧 0.5x，同一 Effect 资源不得互相污染 |
| `Effects/*.celleffect` | 完整效果及各单项资源，可以在工作区独立预览 |

片段映射明确绑定导入的五个 Animation AssetId：`Cycle_720 → [0,960]`，
Intake/Compression/Power/Exhaust 分别映射四个 240-tick 区间。生成器通过授权端口读取固定版本的
AnimationAsset content，核对身份、类型、长度与摘要，从 `clip.name` 和 `clip.duration` 建立候选；
Catalog 的 `Animation 0` 等显示名不参与映射。实际运行绑定精确 Animation Revision 与组件身份，
不按模型名称猜测目标；manifest 保留此次核对的片段名称、时长和版本。

## 真实机械载体与坐标

输入为已审阅的 `Petrol_Engine_Reference_V3_PBR_Clips.glb`，根节点 266 缩放约 0.03。
生成器先验证根缩放和旧 FX 白名单名称，才在内存来源副本删除下列节点的 `mesh` 字段，
并删除所有动画中指向它们的通道：2–37（CHARGE）、44–71（FLOW）、73（IGNITION spark）。
不重编号节点、不删除机械对象，不改变其余通道，GLB 后续数据块保持原字节。
过滤明细及每片段的通道数写入 manifest；输入文件摘要在生成前后再次核对。

路径点来自原始气流轨迹的米制位置，采用相邻样点三次曲线拟合。Scene 锚点绑定发动机实例的
identity 根，避免重复应用来源 0.03 缩放。进气入口约 `[-0.08,0.186,0.0009]`，
火花约 `[0.0003,0.221,0.0003]`，气缸代理壳顶部 Y=0.220m、半径 0.0195m、高度 0.05m。
壳体 `pivot=top`，保持缸盖端固定；活塞冠面范围约 0.170–0.218m。
这是教学可视化标定，不包含气体守恒、碰撞求解或真实燃烧。实际遮挡与美术质量仍需原生窗口走查。

## 原生素材与外部烘焙必须分开报告

smoke、spark、flow 与 flame-atlas 由确定的程序像素函数生成，使用 straight alpha，
颜色按 sRGB 纹理输入。atlas 是 512²、4×4、每格每边实际延展 2px；不是 Unity、UE 或 Blender 导出的素材。

可选 `interop_dir` 支持：

```text
interop_dir/
  blender/atlas.png + manifest.json
  unity/atlas.png + manifest.json
  unreal/atlas.png + manifest.json
```

只接受状态为 `rendered_and_pixel_checked` 的真实来源 manifest；核对摘要、512² 尺寸、4×4/16 帧、
padding=2、straight alpha、sRGB、帧序和采样率，并重新检查图像透明像素。
每份可用素材生成独立 `Interop-<tool>.scene` / Effect / Texture。缺少的工具明确列为
`not_provided` 或 `not_available`，不会用程序图冒充。已有 manifest 但内容不匹配则拒绝生成。
后续素材到位后传入该目录并选择新输出位置再生成，原工程不被覆盖。

外部 manifest 的 `sha256` 是纯 64 位十六进制 SHA256，不能与 Cell 带 `blob:` 前缀的显示身份比较。
`recommended_blend` / `recommended_intensity` 经过范围校验后写入输出层，采样率和播放总长由实际帧数决定。
当前 UE RadialBurst 样本使用 32fps、16 帧、additive×2；其 alpha 是从辐亮度派生的加法强度权重，
不是物理不透明度。Unity/Blender 样本使用 16fps、alpha×1，不统一改成同一种混合方式。

## 验证顺序

1. 运行生成器的来源候选/透明边缘回归，以及正式 Project/Effect 回归。
2. 执行 CLI，检查 manifest 的 Command、重开、逐资源读取及实例绑定结果。
3. 启动新工程，分别检查完整循环、进气→压缩、点火前后、排气折返、单项 Scene。
4. DualEngine 同时播放：机械和效果各随本实例的 Animator 时间，不随视口数量加速。
5. 独立 Effect 前后单步、暂停相机、随机 Seek、切页重开、只读预览；不得新增作品历史。
6. 每个真实外部 atlas 在黑/白背景、斜视与远近距离检查透明边缘、帧序、尺寸、方向和烘焙视角限制。
7. 首次加载与稳态分别测量 CPU、上传和 GPU，Native 与 Web 的运行/视觉证据分开记录。

生成器只把已经执行的查询/保存重开标为 passed，默认 Native 视觉、GPU 和 Web 为 pending。
后续运行记录应附当前提交、后端、实际工程位置与样本来源版本，不把 CPU 测试代替画面验收。
