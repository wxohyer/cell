# 浅水流程验收

2026-12-15 在 Apple M4、16 GB、macOS 27.2.1 上检查 Fluid-07 至 Fluid-09。目标是从创作、回放到发布的可用性。当前水体使用单层高度场，以下结果不涵盖自由液面翻卷、多层透明体递归折射、灭火或汽化。

## 复现路径

1. 按[示例说明](../../examples/particles/README.md#生成可编辑的浅水工程)生成两个工程。打开 `Scene Fluid.cell`，双击 `Water.fx`，在「浅水槽」中编辑水面材质、示踪数量和反馈。拖动时只应更新草稿，确认后产生一次修改。回退和前进时观察示踪位置，保存重开后参数应保持。
2. 打开 `Water Campfire.cell`，检查同一资源的场景实例和预制体实例。两者颜色不同，开始时间相差 90 tick。桌面特效工作台和运行器均可见水面、示踪点、营火及飞火。两个样例均经项目命令、保存重开、Native 和 Web 发布，桌面包通过校验并无窗口运行 120 tick。
3. 使用 [Cell Web 运行器](../../app/cell/README.md) 加载 Web 发布包。本次 Chrome 实测能启动挡板绕流、暂停、继续、停止、切换营火样例和销毁。混合样例中水面、示踪和解析火星继续运行。当前浏览器设备缺少实时烟火所需能力，控制台给出降级提示，未显示体积烟火。该结果仅覆盖本机浏览器。
4. 通过[渲染回归](../tests/linear_overlay_gpu.rs)检查俯视与斜视、水深、干格、遮挡和示踪点。通过[玻璃同框回归](../tests/static_scene_gpu/transmission.rs)检查复用同一组目标时，高档生成两次背景 mip 链，平衡和低档只有玻璃生成一次。场查询、重放、反馈和弃帧由[运行时测试](../src/fluid_scene/tests.rs)覆盖。

## 水面白沫

水面快照存储有符号水深及预滤波白沫覆盖两通道（RG32Float，8 字节/格）。白沫来自已完成步的
流速收敛或快速浅水冲向干格，不反馈到求解器，也不改变透明边缘及水深。静水、匀速流和障碍内
没有人为的白沫。碎沫使用水槽局部坐标，按网格间距滤除不可解析的高频；不模拟卷浪和飞溅。
历史单实例表对应旧纹理，每层每帧逻辑上传新增 16/64/256 KiB（64²/128²/256²）。

## 单实例性能

Metal 离屏绘制 640 × 360，固定俯视单个挡板水槽，无烟火和玻璃。每档预热 60 帧，再连续采样 600 帧，每帧推进一个 60 Hz 步。准备时间包括求解、示踪、资源创建和上传准备。总时间包括准备、编码、提交和等待 GPU 完成。工作集指渲染器按消费者跟踪的资源，进程内存单独统计。此表不推算编辑器或浏览器帧率。

| 档位 | 实际网格和示踪数 | 准备 P50 / P95（ms） | 总时间 P50 / P95（ms） | 每帧上传预算（B） | 工作集峰值（B） |
| --- | --- | --- | --- | --- | --- |
| 低 | 64² / 128 | 0.215 / 0.238 | 0.784 / 0.913 | 18,080 | 3,734,516 |
| 平衡 | 128² / 512 | 0.626 / 0.729 | 1.637 / 2.006 | 71,840 | 6,553,076 |
| 高 | 256² / 1024 | 2.950 / 3.366 | 5.435 / 6.940 | 274,592 | 9,213,132 |

渲染使用 test 配置，`cell_fluid` 优化等级 2。用 macOS `/usr/bin/time -l` 直接运行测试二进制，最大 RSS 为 49,577,984 B，峰值内存占用为 191,382,272 B。每档结束后特效资源计费恢复到测试前值，无未完成帧，最后一个已呈现的水场步号为 660。

单独运行 dev 配置的 `fluid_bench`，`cell_fluid` 优化等级 3。128² 挡板单步 P50 / P95 为 0.246 / 0.359 ms，波纹为 0.247 / 0.273 ms，均低于本机首测的 4 ms 目标。该项只计求解器。并行编译和其他 GPU 任务会影响尾部耗时，应单独复测。

## 验证命令

在仓库根目录依次运行，GPU 测试需要可用的图形设备。

```bash
cargo test --locked -p cell_fluid
cargo test --locked -p scene_editor --test effects_project
cargo test --locked -p render --lib -- fluid_scene view_graph
cargo test --locked -p render --test linear_overlay_gpu -- --test-threads=1
cargo test --locked -p render --test static_scene_gpu transmission:: -- --ignored --test-threads=1
cargo run --locked -p cell_fluid --bin fluid_bench
cargo test --locked -p render --test fluid_performance -- --ignored --nocapture --test-threads=1
```
