# 粒子系统教学与测试示例 (`examples/particles`)

本目录包含 9 个可编辑的 `.fx` 示例。需要粒子纹理的示例使用内置程序化纹理（64×64 RGBA8：`soft_circle`、`hard_circle`、`spark_streak`、`star_glow`、`ring_wave`、`smoke_puff`），**无需导入外部贴图**。粒子发射器位于 `systems[].kind.definition.emitters`，可以在特效层级中继续添加粒子系统、烟火模拟和浅水槽。

| 文件 | 效果名称 | 使用的内置贴图 | 核心学习要点 |
| --- | --- | --- | --- |
| `01_fountain.fx` | 喷泉水流 | `hard_circle` + `soft_circle` | `Ballistic` 窄锥角高速喷射 + 强重力抛物线；双发射器组合（`Additive` 硬边水滴 + `Alpha` 柔光水雾） |
| `02_sparks_burst.fx` | 电焊火花爆发 | `spark_streak` + `star_glow` | 多时间点 `bursts` 脉冲爆发 + 大锥角弹道 + 高 `intensity` 发光 + 白热→橙→暗红冷却色温曲线 |
| `03_magic_orbit.fx` | 能量环绕轨迹 | `star_glow` + `soft_circle` | `Motion::Path` 沿多段 C⁰ 连续三次贝塞尔曲线运动 + `radius` 管状散布 + 双螺旋路径对称设计 |
| `04_rising_smoke.fx` | 袅袅上升烟雾 | `smoke_puff` | `Alpha` 混合 + 向上浮力与侧风加速度 + `size_over_life` 随寿命平滑扩散 + 柔和淡入淡出 |
| `05_snowfall.fx` | 飘落雪花 | `soft_circle` + `hard_circle` | 高空 `Anchor` 定位 + 四元数 `[1,0,0,0]` 翻转 180° 向下发射 + 轻柔侧风 + 双层雪花层次 |
| `06_fireworks.fx` | 烟花升空绽放 | `spark_streak` + `star_glow` + `ring_wave` | 多锚点（发射台 + 爆点）与多阶段时间窗口编排（`0..96` 路径升空 → `96` 球形主爆 → `112` 光环余晖） |
| [07_campfire_sparks.fx](07_campfire_sparks.fx) | 营火与飞火 | `soft_circle` | 一个烟火模拟和一组上升火星。调节全局风 X 可同时观察火焰和火星偏移。可绑定至 Scene 和 Prefab。将 `root` 绑定到目标 Transform，再播放场景查看混合效果。 |
| [08_baffle_tracers.fx](08_baffle_tracers.fx) | 挡板绕流与示踪 | 无 | 观察 384 个示踪粒子沿流线运动。移动挡板、改变流量，开启反馈后回退对比。 |
| [09_water_campfire.fx](09_water_campfire.fx) | 水中浮台与营火 | `soft_circle` | 挡板充当固定平台。水面、火焰和飞火共享 `root` 锚点，在 Scene 观察火光和遮挡。 |

## 建议测试与学习方式

1. **在编辑器中快速新建**：在项目浏览器（ProjectBrowser）右键菜单选择 `创建 -> 创建特效`，即可生成默认可预览的 `.fx` 资产并在特效工作台中打开。
2. **对比 JSON 与 Inspector 参数**：对照前 7 个文件，观察 `tick_rate: 120` 下的 `duration_ticks`、`window`、`lifetime_ticks`、`motion`（`ballistic` vs `path`）、`size_over_life` 与 `color_over_life` 曲线如何共同决定视觉形态。
3. **验证示例完整性**：运行 `cargo test --locked -p cell_3d --lib sample_particle_effects_validate_and_evaluate`，校验前 7 个示例的粒子采样。运行 `cargo test --locked -p scene_editor --test effects_project fluid_` 校验浅水示例的项目命令、保存重开与实例绑定。

## 生成可编辑的浅水工程

在仓库根目录运行下面的命令。两个新工程共用同一套 Scene 和 Prefab 结构，左槽比右槽提前 90 tick（0.75 秒），颜色也不同。每次选择新的输出目录，保留之前的编辑。

```bash
out="/Volumes/App/codex/cell/fluid-examples-$(date +%Y%m%d-%H%M%S)"
mkdir -p "$out"
CELL_SCENE_FLUID_PROJECT_FIXTURE="$out" CELL_SCENE_WATER_CAMPFIRE_FIXTURE="$out" \
  cargo test --locked -p scene_editor --test effects_project fluid_ -- --nocapture
```

打开 `Scene Fluid.cell` 或 `Water Campfire.cell`，双击项目中的特效资源。展开「水面材质」调节颜色、吸收、粗糙度、不透明度和折射。在「示踪粒子」中设置数量及反馈。分档上限和现场验证见[浅水面](../../render/docs/courseware-effects.md#浅水面)。
