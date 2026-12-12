# 火焰试炼

独立的 Cell Arena 营火实验。界面由 `eui` 声明式布局与基础控件构成，三维画面通过
`eui_components::ImageViewport` 放进同一窗口。桌面和浏览器共用 `eui_winit` 宿主和 WGSL。
通用烟火求解与体积渲染由 [Fire 引擎](../../fire/README.md) 提供。

## 运行

从 Cell 工作区根目录运行：

```bash
cargo run --locked -p cell_fire_lab
```

浏览器需要 WebGPU。开发服务器默认使用独立端口，便于与 Fire Pro 对照：

```bash
cd arena/fire_lab
trunk serve --locked --address 127.0.0.1 --port 5174
```

## 操作

- **暂停／播放**冻结或继续体积演化。**单步**暂停并推进一次 1/60 秒。**重启**清空场并归零，
  保持当前播放状态与参数。
- **熄火／点火**关闭或恢复营火发射器，熄火后余焰按寿命衰退，烟雾继续扩散。
- **显示**可在最终合成、火焰寿命、烟雾密度和热量之间切换。稀疏模式还可查看 GPU 砖块边线。
  **横风**控制烟火偏移方向和力度。
- 视口左键拖动旋转，滚轮缩放。**重置视角**恢复初始取景。

## 实现范围

支持半精度着色器和所需储存纹理的设备运行稀疏体积路径。营地的地面、围石与木柴先绘制
不透明颜色和深度，GPU 分配活跃砖块，再进行标量和速度对流、多重网格压力 V 循环、
体积光照及深度截断合成。场景点光源由活跃火焰的 GPU 归约结果驱动。Demo 使用边长为
8 个体素的砖块，池最多容纳 512 个砖块，瓦片目录固定为 128 项。超出预算的砖块保持空白。
求解器只派发到已使用的目录槽位，并复用两组交替纹理的 GPU 绑定。独立 Demo 的预览上限
为 `720 × 512`，保留视口宽高比。最终图像复用半分辨率体积切片，木柴和围石仍按不透明
深度精确截断烟火。界面显示当前选用的 GPU 路径。

Rust 场景打包按瓦片筛选发射器、力场和碰撞体。网格发射和定向力场共享表面覆盖缓存，
新的一次性爆发在注入前按预算预留砖块。正常预览根据 GPU 回读的内容裁剪体积页表，
显式查看砖块边线时会显示完整求解域。交错速度的三个采样在同一砖块时共用页表查询，
压力 V 循环直接寻址槽内相邻体素。跨砖块采样仍使用原有的邻居查询和边界处理。

缺少稀疏求解能力的设备使用 `64 × 96 × 64` 稠密体积。半分辨率速度网格使用 12 次 Jacobi
压力投影。两条路径都以每帧最多一固定步推进，支持同一组暂停、单步、重启与字段切换控件。
已初始化的稀疏后端按宿主呈现回执推进，视口暂时没有有效尺寸时仍可继续模拟。切换场景的复位帧先呈现新舞台。
状态栏分别跟踪视口编码和求解推进错误。编码继续成功时，尚未恢复的推进错误仍会显示，重复错误只记录一次。
前台播放时，底栏每 5 秒显示呈现频率、模拟步频和 P95 帧间隔。桌面运行时可设置
`CELL_FIRE_LAB_METRICS` 记录这些指标及最大帧间隔，设置 `CELL_FIRE_LAB_PROFILE` 则每
60 帧采样一次支持时间戳的 GPU 阶段。两者都在后台写入，值为 `1` 时写到标准错误，
值为绝对文件路径时追加到该文件。日志中的「对流」涵盖速度与标量输运、演化、外力和
散度，这一项统计的是整个计算阶段。

营火几何由试炼生成。火焰寿命、Planck/CIE 黑体光谱查表、体积积分和稀疏 WGSL 求解参考
Fire Pro `c284f0b`，来源许可见下文。

## 验证

```bash
cargo test --locked -p cell_fire_lab
cargo check --locked -p cell_fire_lab --target wasm32-unknown-unknown
```

实际窗口的点火、暂停、单步、重启、切换显示和视角操作需单独验证。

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
