# Fire 烟火引擎

`cell_fire` 提供场景对象、固定步模拟、稀疏体素流体求解、光照和体积合成。宿主提供 GPU 设备、队列、相机和渲染目标。工程可直接依赖此 crate。

[火焰试炼](../arena/fire_lab/README.md) 包含营火 Demo、内置预设的舞台和预览宿主。[火焰编辑器](../arena/fire_editor/README.md) 负责层级、属性、预设交换和原生视口交互。两者通过工作区的 `cell_fire` 依赖接入引擎。

应用从 `cell_fire::library::fire_simulation::FireSimulation` 创建场景，使用对象 ID 配置发射器、力场和碰撞体。自定义表面使用 `EmitterShape::Mesh`，通过 `configure_emitter_preview_with_mesh` 提供局部三角形和碰撞开关。字形、模型解码和播放时序归调用方所有。

解析碰撞体支持球、盒和椭球。`AnalyticCollider::Ellipsoid` 接受三条局部半径，每项为 0.01 至 32 米。
调用方先把对象缩放合入尺寸，再传入独立的刚性变换。CPU 按旋转后的椭球投影范围分箱，
GPU 将体素中心变换到局部空间并按三轴半径归一化，长度小于 1 的体素计为固体。

稀疏瓦片目录达到容量时，求解器优先保留发射区域，缩小新分配范围，并通过 `SimulationStats::grid_limited` 报告预算受限。目录和对象覆盖范围均未改变时复用分箱结果。
目录扩展时按 GPU 纹理容量直接构建哈希表，相邻新增槽位共用一批清零上传，保留已有槽位的数据。对象分箱的表头、全局索引和局部索引共用字数预算。
发射器和碰撞体的刚性变换统一校验世界坐标范围，超出范围的矩阵在进入求解器前返回错误。
场景点光源归约按实际 GPU 资源复用交替两帧的绑定，资源替换后重新匹配。
需要同帧照明时，在几何绘制前调用 `FireSimulation::encode_scene_lighting`。返回的 `SceneLighting` 含可选的发光归约缓冲与[平滑烟密度源](src/library/smoke_shadow.rs)。需要烟影时传入从零连续编号的槽位，按实际返回的烟域递增。关闭「照亮场景」的烟域也能遮挡其他系统的光。宿主调用 `SmokePacker::encode` 把各烟域写入同一张 R16Float 三维纹理，随后用相同模拟步及光向调用 `encode_volume`。放弃编码器时须使光照缓存失效。独立宿主仍可在提交后用 `update_lighting` 异步读回点光。

需要按场景灯光计算烟雾散射时，在合成前获取 `SceneVolumeRenderer::scattering_target`，用同一视图的相机、局部变换和灯光缓冲调用 `ScatteringTarget::encode`。该输入只供本次合成使用。实现和限制见[体积光与烟雾自阴影](../render/docs/courseware-effects.md#体积光与烟雾自阴影)。

多个烟域共用一套 [SmokeTransport](src/engine/scattering/transport.rs)。每帧先 `begin_frame`，为每个实际烟域调用 `pack`，将返回的编号写入 `ScatteringSpace.attenuation[3]`。通过 `SceneVolumeRenderer::transport_target` 将各受光域绑定到同一套纹理。用其中一个受光域的灯光目标调用 `finish_frame`，在同帧灯光复制之后、首个体积合成之前调用一次 `SmokeTransport::encode`。单次散射仍可独立使用。详见[跨烟域遮挡与多次散射](../render/docs/courseware-effects.md#跨烟域遮挡与多次散射)。

运行引擎测试使用 `cargo test --locked -p cell_fire`。

## Fire Pro 来源许可

```text
MIT License

Copyright (c) 2026 Daniel Greenheck

Permission is hereby granted, free of charge, to any person obtaining a copy
of this software and associated documentation files (the "Software"), to deal
in the Software without restriction, including without limitation the rights
to use, copy, modify, merge, publish, distribute, sublicense, and/or sell
copies of the Software, and to permit persons to whom the Software is
furnished to do so, subject to the following conditions:

The above copyright notice and this permission notice shall be included in all
copies or substantial portions of the Software.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE
AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM,
OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE
SOFTWARE.
```
