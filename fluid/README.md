# Cell 浅水内核

`cell_fluid` 是独立的无窗口 CPU 求解器。启动窗口与水面绘制见 [Fluid Lab](../arena/fluid_lab/README.md)。内核不依赖 GPU、编辑器、项目或烟火引擎。[FluidSystem 定义](../three_d/docs/effect-fields.md#fluidsystem-浅水槽)提供 Effect 资产入口，工作台、Scene、Prefab 和运行器通过[同一条绘制路径](../render/docs/courseware-effects.md#浅水面)调用内核。

## 使用

```rust
use cell_fluid::{Scene, Simulation};

let mut sim = Simulation::new(128, Scene::Ripples)?;
sim.disturb(4.0, 4.0, 0.9, 1.8)?;
sim.step()?;
assert_eq!(sim.stats().step, 1);
assert_eq!(sim.cells().len(), 128 * 128);
# Ok::<(), cell_fluid::Error>(())
```

模拟域为 XZ 平面的 8 m × 8 m 平底方槽，网格每边允许 16 至 256 格。格中心坐标为 `(i + 0.5) × 8 / n`，X 方向连续。每格记录水深 h（m）、水平速度 u 和 v（m/s）及静态固体标记。每个水平位置只有一个水面高度，可用于浅水演示。液滴分离、垂直射流、翻卷和三维容器倾倒超出模型范围。

| 预设 | 初始状态 |
| --- | --- |
| Still | 全域 1 m 静水 |
| Ripples | 基础水深 0.6 m，中心有高斯形水丘 |
| Dam | 以 X = 3 m 分隔 1.1 m 与 0.08 m 水深，从第一步起连通 |
| Baffle | 水位差、中央矩形挡板和 1.2 m³/s 的等额进排水请求 |
| Inlet | 干槽，进水 1.4 m³/s，最大排水 0.55 m³/s |

## 输入和边界

- `Simulation::with_baffles` 可替换默认挡板，最多 32 个矩形。按格中心对半开区间分类，`baffles()` 返回实际网格边界。域外、无法覆盖格中心的挡板及无可用水域的配置会被拒绝。
- `controls.inflow` 和 `outflow` 分别规定进水和排水上限，范围均为 0 至 4 m³/s。进水以 +X 方向 1.5 m/s 混入，按端口有效格均分水量。排水只移除本格可用的水，固体完全覆盖的端口不会产生流量。区域见 `INLET` 与 `OUTLET`。
- `controls.force` 是均匀水平加速度，每轴范围为 ±8 m/s²。`damping` 是速度衰减率，范围为 0 至 10 s⁻¹。外力与衰减每固定步应用一次。
- `disturb` 接受中心坐标、半径（至少一个格宽，至多 8 m）和径向速度增量（±8 m/s）。半径中点处强度最大，中心及外缘为零。最多排队 32 个扰动，成功推进后消耗。重复触发由宿主负责。

## 步进与诊断

`step()` 推进 1/60 s。对水深及水平动量使用一阶有限体积 Rusanov 通量，相邻格共享通量。外墙与挡板采用无穿透、切向滑移边界。低于干湿阈值的薄层保留体积并清零速度。数值耗散会让细小波纹随时间衰减。

每个子步根据最大方向信号速度（水平分量绝对值加重力波速）限制步长，采用 0.47 的 CFL 系数。超过 8 个子步或产生异常值时返回错误。调用方可以读取上一个完整状态，未完成的注排水量、时间和内部子步不会写入已发布结果。调整参数后重试时不必再次向队列添加同一个扰动。如扰动本身超过稳定预算，可重新创建模拟。

`stats()` 返回完成步、子步数、深度范围、最大流速与最大信号速度。体积单位为 m³，`error` 为实际体积减去初始体积和累计净进水量，`correction` 单独记录负水深舍入修正增加的体积。长时间持续注水可能超过稳定预算，方槽没有自动溢流。

## 采样和反馈

[采样入口](src/sampling.rs)使用水槽局部坐标，水平位置从左上角的零点量起，范围为每轴 `[0, 8)` 米。`sample_column([x,z])` 对相邻湿格的速度和水深插值，返回水面法线。域外、干格和固体返回 `None`。`is_wet` 供示踪粒子的移动约束使用。

`step_with_feedback` 接受至多 1024 条本步水平冲量，单位为 N·s。只有湿格获得动量，失败时保留上一个完整状态。普通 `step()` 等价于传入空切片。世界坐标、场身份和呈现回执由[场景适配器](../render/docs/courseware-effects.md#浅水面)管理。

## 验证与性能

```bash
cargo test --locked -p cell_fluid
cargo check --locked -p cell_fluid --target wasm32-unknown-unknown
cargo run --locked -p cell_fluid --bin fluid_bench
```

基准在本机依次运行挡板和周期扰动水波，分别测量 64²、128²、256² 网格。每项预热 60 步后采样 600 步，输出平均子步数、P50、P95 和最大绝对体积误差。耗时只统计 CPU 的 `step()`，不含主机绘制、上传或帧等待。工作区开发配置已为该包启用三级优化。
