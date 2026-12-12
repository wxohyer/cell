# Fire 烟火引擎

`cell_fire` 提供场景对象、固定步模拟、稀疏体素流体求解、光照和体积合成。宿主提供 GPU 设备、队列、相机和渲染目标。工程可直接依赖此 crate。

[火焰试炼](../arena/fire_lab/README.md) 包含营火 Demo、内置预设的舞台和预览宿主。[火焰编辑器](../arena/fire_editor/README.md) 负责层级、属性、预设交换和原生视口交互。两者通过工作区的 `cell_fire` 依赖接入引擎。

应用从 `cell_fire::library::fire_simulation::FireSimulation` 创建场景，使用对象 ID 配置发射器、力场和碰撞体。自定义表面使用 `EmitterShape::Mesh`，通过 `configure_emitter_preview_with_mesh` 提供局部三角形和碰撞开关。字形、模型解码和播放时序归调用方所有。

稀疏瓦片目录达到容量时，求解器优先保留发射区域，缩小新分配范围，并通过 `SimulationStats::grid_limited` 报告预算受限。目录和对象覆盖范围均未改变时复用分箱结果。
目录扩展时按 GPU 纹理容量直接构建哈希表，相邻新增槽位共用一批清零上传，保留已有槽位的数据。对象分箱的表头、全局索引和局部索引共用字数预算。
发射器和碰撞体的刚性变换统一校验世界坐标范围，超出范围的矩阵在进入求解器前返回错误。
场景点光源归约按实际 GPU 资源复用交替两帧的绑定，资源替换后重新匹配。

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
