# 火焰试炼

独立的 Cell Arena 营火实验。界面由 `eui` 声明式布局与基础控件构成，三维画面通过
`eui_components::ImageViewport` 放进同一窗口。桌面和浏览器共用 `eui_winit` 宿主和 WGSL。

## 运行

从 Cell 工作区根目录运行：

```bash
cargo run --locked -p cell_fire_lab
```

浏览器需要 WebGPU。开发服务器默认使用独立端口，便于与 Fire Pro 对照：

```bash
cd arena/fire
trunk serve --locked --address 127.0.0.1 --port 5174 \
  --dist /Volumes/App/codex/cell-fire/web
```

## 操作

- **暂停／播放**冻结或继续体积演化。**单步**暂停并推进一次 1/60 秒。**重启**清空场并归零，
  保持当前播放状态与参数。
- **熄火／点火**关闭或恢复圆盘发射，熄火后余焰按寿命衰退，烟雾继续扩散。
- **显示**可在最终合成、火焰寿命、烟雾密度和热量之间切换。**横风**控制烟火偏移方向和力度。
- 视口左键拖动旋转，滚轮缩放。**重置视角**恢复初始取景。

## 实现范围

两张 `64 × 96 × 64` 的半浮点 3D 纹理轮转存储烟量、热量和火焰寿命。半分辨率 MAC 网格先对流速度，
叠加浮力、横风和扰动，再经 12 次 Jacobi 迭代投影速度，为标量对流提供流场。每帧最多推进一个固定步。
前台播放时，底栏每 5 秒显示呈现频率、模拟步频和 P95 帧间隔。
桌面运行时设置 `CELL_FIRE_LAB_METRICS=1` 可将采样写到标准错误，设置为绝对文件路径可追加到日志。
单步通过宿主确认提交后才更新模拟时钟和纹理索引。画面沿相机射线积分火焰发射与烟雾消光，
并用程序地面、石环和木柴的命中距离截断积分。调试视图从同一体积字段采样。窗口大小只改变
预览采样，实验状态随窗口关闭释放。

参考 Fire Pro `c284f0b` 的 Campfire 圆盘、火焰寿命响应和体积积分。本实验采用固定范围的
稠密网格、半拉格朗日对流和手配热量色带。原版的稀疏砖、分级压力求解与 Planck/CIE 查表
保留为对照。营火几何由试炼生成。来源许可见下文。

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
