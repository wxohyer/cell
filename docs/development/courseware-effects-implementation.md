# 课件特效系统施工与验证记录

2026-09-13 用户批准[产品及架构](../product/courseware-effects-review.md)后实施。
状态：**首版实现与本轮验证完成，交付 `.cell` 工程供用户最终播放验收。**

基线：`main / 4ab7a3d`。原 `Petrol_Engine.cell`、源 GLB/Blend 未修改。
生成器使用正式 Project Lifecycle Create 创建新身份，候选图原子导入，显式迁移 Scene/Prefab v4 与项目 epoch 7。

## 交付

本机验收目录：

```text
/Volumes/App/Cell Projects/Effects_Acceptance_2026-09-13/
  Cell Effects Preview.app
  打开与验收.md
  projects/Petrol_Engine_Effects.cell
  evidence/
  sources/
```

工程有 9 个独立 Effect、10 个 Scene。Main 为完整四冲程，DualEngine 为同资源 1x/0.5x 实例，
01–05 隔离进气、排气、点火、UV 和 flipbook，三个 Interop Scene/Effect 对应真实源工具烘焙。
工程根目录放 Scene，Effects 文件夹放 `.celleffect`。重建命令与来源说明见[验收生成器](courseware-effects-acceptance.md)。

## 实施范围

- `cell_3d::effects` 严格资源与稳定 RNG、路径/弹道和年龄曲线、UV/flipbook 表面、有限预算、直接目标时间求值。
- `PlaybackGroup` 为机械与效果提供同一时刻；前后逐帧、Seek、非循环末帧、周期预热、暂停/倍速与正常卡顿时间处理。
- Effect Adapter、AssetRef/Revision 关系、正式导入/替换、Scene/Prefab 类型化绑定、复制与显式迁移。
- `render::effects` CPU 帧上传、实例绘制、稳定透明排序、HDR alpha/additive，与既有 Scene 高亮/Gizmo 合成。
- Workbench 独立效果页、Scene 播放工具、文件导入、应用 GlobalOverlays 中的绑定 Draft 表单。
- Project Browser 特效拖放与 Prefab 共用 Scene 投放边界；单次事务创建实体、Transform 和完整锚点绑定，
  Scene Run 使用既有 `SceneEffects` 运行时钟自动播放。打开 Scene 文档以 Arc 强引用保留资源快照，
  活动页签切换不改变引用计数；关闭文档才减引用，共享 CPU/GPU 池仅回收无消费者的资源版本。
- 真实内燃机载体去除精确白名单中的 65 个旧效果节点的 mesh/动画通道，保留机械、原索引/BIN 和真实火花塞。
  原始文件不改；读取真实 AnimationAsset 名称/时长与版本建映射，不使用 Catalog 的“Animation 0”等显示名。

首次实际 GUI 暴露的 Modal 精确布局插槽错误已修为全局覆盖层，真实 Scene 创建/Modal 布局回归防止重现。
时间条操作同时更新绘制与显示时间；未映射当前 Clip 的效果单独跳过并提示，不冻结机械或回退到其他映射。

## 自动验证

| 类别 | 结果 | 实际覆盖 |
| --- | --- | --- |
| cell_3d | 151 通过 | 13 个测试产物，包含新效果/时钟、已有资产/场景及独立实例/锚点投影 |
| 项目迁移/发布/恢复与 db | 43 通过 | Project 33、资源仓库 10；旧故障注入加新 epoch 7 成功保存重开 |
| Effect 项目集成 | 3 通过 | 正式候选导入、Action/Diff、权限/依赖/预算拒绝、保存重开/复制 |
| app 特效与绑定 | 18 通过 | 17 项效果/真实 UI/生成器回归，加未映射 Clip 回归；全部 7 项 Scene 组装回归重跑 |
| app 时钟 / 原材质 UI | 3 / 6 通过 | 非活动/暂停、重播/切 Clip、原材质迁移/真实键鼠/历史兼容 |
| GPU 正确性 | 2 CPU + 1 Metal GPU 回读通过 | HDR/深度、排序、atlas、proxy、冻结帧/失败替换和缓存释放 |
| Native / Web 编译 | 通过 | cell_editor 正式 Desktop 构建；cell_editor 与 render 的 wasm32 检查 |
| 文档与依赖 | 通过 | check_docs、workspace_dependencies、fmt、diff --check |

外置卷新测试二进制曾停在 `_dyld_start`，因此部分 Cargo 仅负责 `--no-run` 编译，再对相同 SHA256 二进制
复制至 `/private/tmp` 执行。计数来自实际测试 harness，不把编译完成当成测试通过。
原始/副本摘要、测试结果、性能 JSON 在交付目录 `evidence/validation`；未保存独立文件的早期 GPU 回读结果
仅保留任务中的工具输出，未伪造原始日志。

## 实际 Native 播放

- EngineCycle 独立预览：0 帧周期尾迹、蓝色进气、UV 压缩、4 秒点火，前后单步、继续播放、白底/地面/路径辅助线。
- Main.scene：机械、气流及 UV 同步，前视图核对进气、压缩、排气。
- DualEngine.scene：共享时间约 5.088 秒时，一台红色做功、一台蓝色压缩，活塞/曲柄姿态不同。
- 无机械模型的 05-Flipbook.scene：可加载、适应、播放及暂停。
- Blender/Unity 的有限序列停在 0.983 秒，UE 序列停在 0.483 秒；均可见真实烘焙内容。
- 全局绑定弹窗显示完整锚点和五个 Clip 区间；关闭 enabled 后取消、重新打开仍为 enabled。
  确认一次事务和保存重开由真实控件/Project 测试补足，手动检查没有故意改变最终工程作者配置。

这些是本轮实际观察，不代表用户已验收。未逐个观看全部 10 个 Scene 的所有帧。

## 性能（Apple M4，Debug 构建）

真实保存的 Main.scene：199 draws、267 Model nodes，EngineCycle 为 4 emitter/1 surface、预算 230 粒子。
120 个整周期采样，已加载数据：

| CPU 指标 | P95 |
| --- | --- |
| 单独 EffectProgram 求值 | 约 0.63ms |
| Scene 完整姿态/效果组装 | 约 3.67ms |
| 单机械 API | 约 3.00ms |
| 配对 Scene−机械增量 | 约 0.78ms |

首次授权 Scene 快照读取约 1.6 秒（约 486MB 资源，未清 OS 缓存）；效果编译约 1.8ms。
加载、编译、纯采样与 GPU 不混为一个数字，详见交付 JSON 的具体样本与源码摘要。

另外使用真实 EngineCycle 四个相位组成 240–241 粒子/1 surface，1080p、120 帧预热和 240 帧测量：
CPU 求值 P95 1.699ms、prepare P95 0.900ms，3 draws，帧上传 P95 31,040B，稳态纹理/几何上传 0。
当前 Metal 后端虽暴露 TIMESTAMP_QUERY，但返回无效时间区间；已拒绝这些计数并禁用仪表后测量。
**没有可靠的独立 GPU 百分位数。** 队列完成墙钟上界 P95 为 2.660ms，包含 clear、提交和 CPU 等待，
不能据此宣称 GPU ≤2ms 目标已验证。

## 实现细节与批准提案的收敛

- 新增字段/运行语义进入 `cell_3d`，正式候选别名映射进入 Scene 的 Effect Adapter；源码工具继续复用已有
  PNG/glTF 能力与独立 Host 烘焙脚本，没有为形式统一建立空的 `cell_3d_tools::effects` 框架。
- GPU 实例记录实际为 128B，包含矩阵/颜色/UV/atlas；按实现限制每个 prepared frame 的实例+相机缓冲为 4MiB，
  不是提案中的 96B 估计。GPU 驻留、外部工具的 staging 和在途缓冲分别报告。
- GUI 文件导入针对同项目已解析 AssetRef；alias 可通过公开候选图 API 显式绑定，GUI 不猜外部文件路径。
  没有新增粒子图编辑器、源工具工程解析器或自动材质图转换器。

## 兼容与限制

[三个源工具脚本](../../scripts/fx-interop/README.md)和真实图集均已生成并在 Cell Native 中播放。
UE 使用正常 Editor + Simulate 中的 Niagara/SceneCapture，而非不存在的 Baker Python 纹理 API。
其 PNG alpha 是按 radiance 导出的发光权重，需 additive×2；不是体积烟雾的覆盖率。

本版保证不透明/遮罩模型遮挡；透明模型、Gaussian 和交叉烟片的全局排序、世界空间尾烟、碰撞、
体积/流体求解、任意 shader/VFX 图及粒子编辑器后置。已检查 wasm32 编译，未完成浏览器实际视觉验收。
