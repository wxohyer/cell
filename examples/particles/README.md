# 粒子系统教学与测试示例 (`examples/particles`)

本目录包含 6 个开箱即用的 `.celleffect` 粒子系统示例，全部使用内置程序化纹理（64×64 RGBA8：`soft_circle`、`hard_circle`、`spark_streak`、`star_glow`、`ring_wave`、`smoke_puff`），**无需导入外部贴图**，且 `fire` 字段为空，可直接在独立粒子编辑器中预览与编辑。

| 文件 | 效果名称 | 使用的内置贴图 | 核心学习要点 |
| --- | --- | --- | --- |
| `01_fountain.celleffect` | 喷泉水流 | `hard_circle` + `soft_circle` | `Ballistic` 窄锥角高速喷射 + 强重力抛物线；双发射器组合（`Additive` 硬边水滴 + `Alpha` 柔光水雾） |
| `02_sparks_burst.celleffect` | 电焊火花爆发 | `spark_streak` + `star_glow` | 多时间点 `bursts` 脉冲爆发 + 大锥角弹道 + 高 `intensity` 发光 + 白热→橙→暗红冷却色温曲线 |
| `03_magic_orbit.celleffect` | 能量环绕轨迹 | `star_glow` + `soft_circle` | `Motion::Path` 沿多段 C⁰ 连续三次贝塞尔曲线运动 + `radius` 管状散布 + 双螺旋路径对称设计 |
| `04_rising_smoke.celleffect` | 袅袅上升烟雾 | `smoke_puff` | `Alpha` 混合 + 向上浮力与侧风加速度 + `size_over_life` 随寿命平滑扩散 + 柔和淡入淡出 |
| `05_snowfall.celleffect` | 飘落雪花 | `soft_circle` + `hard_circle` | 高空 `Anchor` 定位 + 四元数 `[1,0,0,0]` 翻转 180° 向下发射 + 轻柔侧风 + 双层雪花层次 |
| `06_fireworks.celleffect` | 烟花升空绽放 | `spark_streak` + `star_glow` + `ring_wave` | 多锚点（发射台 + 爆点）与多阶段时间窗口编排（`0..96` 路径升空 → `96` 球形主爆 → `112` 光环余晖） |

## 建议测试与学习方式

1. **在编辑器中快速新建**：在项目浏览器（ProjectBrowser）右键菜单选择 `创建 -> 创建粒子系统`，即可生成默认可预览的 `.celleffect` 资产并在独立粒子编辑器中打开。
2. **对比 JSON 与 Inspector 参数**：对照上面 6 个文件，观察 `tick_rate: 120` 下的 `duration_ticks`、`window`、`lifetime_ticks`、`motion`（`ballistic` vs `path`）、`size_over_life` 与 `color_over_life` 曲线如何共同决定视觉形态。
3. **验证示例完整性**：运行 `cargo test -p cell_3d --lib sample_particle_effects_validate_and_evaluate`，可校验所有示例均通过 `validate_committed()` 且在采样时刻产生有效粒子。
