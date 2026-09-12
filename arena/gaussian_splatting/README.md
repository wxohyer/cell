# Gaussian Splatting Lab

只读的 3D Gaussian + Mesh 技术演示。用实际高斯模型验证同相机、同线性 HDR 颜色目标、
同深度缓冲与同显示变换；实验代码留在 arena，正式 renderer 只增加通用线性 overlay 接口。

## 运行

从 workspace 根目录执行：

```bash
python3 arena/gaussian_splatting/scripts/fetch_models.py
cargo run --locked -p gaussian_splatting
```

默认加载 Materials；右侧可切换 Ficus。下载脚本固定版本、大小和 SHA256，模型留在
被 Git 忽略的 `assets/downloaded/`，不随仓库分发。来源与许可状态见
[清单](assets/sources.json)。没有下载时仍能运行仓库自带的数学结校准模型。

加载其他本地文件：

```bash
cargo run --locked -p gaussian_splatting -- --model /absolute/path/model.ply
# 源数据为 Y-up 时显式指定；默认采用参考数据的 Z-up。
cargo run --locked -p gaussian_splatting -- --model /absolute/path/model.splat --y-up
```

也支持 `CELL_GAUSSIAN_MODEL`。桌面“加载模型”使用原生文件选择器；失败保留原模型。
这里只读取外部模型，不向 Cell Project 导入、不写源文件，也不创建作者文档或 Undo 历史。

Web 预置模型构建：

```bash
cd arena/gaussian_splatting
trunk serve --locked --features bundled-demo --address 127.0.0.1 --port 8121
```

先在 workspace 根目录运行下载脚本。需要支持 WebGPU 的浏览器；此 Web 原型提供两份
预置模型，任意本地文件选择入口目前仅在桌面版提供。`bundled-demo` 只用于本地测试构建，
发布带模型的站点前须自行取得相应模型的分发授权。未启用该 feature 的 Web 构建显示校准模型。

## 操作与画面

- 左键拖动旋转、右键平移、滚轮缩放；“适应视图”重新取景。
- 独立显示/隐藏 Gaussian 和 Mesh，切换屏幕抗锯齿、调整高斯不透明度和尺寸。
- 遮挡板在相机前方、模型中间和后方切换，便于直接比较前后遮挡。
- 模型仅在展示副本中转换至 Y-up、等比归一并放到展台上；源数据不被修改。
- 统计显示有效高斯数、当前高斯缓冲、最近一次 CPU 排序及当帧索引上传；
  不包含 HDR/depth/render target、驱动缓存与在途资源，排序时间也不是整帧 GPU 时间。

Materials KSplat 实测有效高斯 **223,716**，Ficus **176,624**；与同库 PLY 文件不保证是同一导出。
Gaussian 主缓冲 64 字节/点，排序索引 4 字节/点。dev profile 仅为本实验 crate 启用优化，
使交互中的 CPU 排序保持可用，不改变其他 workspace crate 的编译优化级别。

## 技术范围

| 层 | 当前实现 |
| --- | --- |
| 数据 | 有预算的 SPLAT、Gaussian PLY（ASCII / binary little endian）、旧 KSplat 0.0（压缩0/1）；校验长度、属性、有限数值与四元数 |
| 高斯 | 各向异性 3D covariance → 屏幕椭圆；3σ 截断；sRGB 源颜色转线性后预乘 alpha 混合 |
| 抗锯齿 | `C + 0.1I` 与行列式 opacity 补偿；关闭时采用传统膨胀对照，不复现训练流程 |
| 排序 | 稳定 65,536 桶中心深度排序；相机方向不变时复用；每视图参数和排序引用不会被后续 encode 覆写 |
| Mesh 融合 | 正式 `StaticSceneRenderer` 的 opaque / mask 深度，随后 Gaussian 只读深度 pass，再统一显示变换 |
| 宿主 | EUI / eui_winit / ImageViewport；窄 Input Adapter 输出设备无关导航意图 |

当前采用静态 RGB / SH DC，不执行高阶 SH、动态重光照、Gaussian 与 Mesh 互相投影或反射。
透明 Mesh 没有与高斯统一逐片元排序；Mesh 穿过大 Gaussian 时仍采用中心深度近似。
这是一条可验证的混合渲染路径，不是完整体积求交或正式 Scene 资源格式。

数学、参考实现、资产格式与后续提升步骤见[技术研究](docs/research.md)。
正式共享接口见[线性 overlay 合同](../../render/docs/static-scene-preview.md#宿主线性渲染扩展)。
本次运行、GPU 像素与 GUI 视觉证据须按下方命令重新生成并分别记录；仓库当前不附带
历史验收附件。

## 验证与生成物

```bash
cargo test --locked -p gaussian_splatting --lib
cargo test --locked -p gaussian_splatting --test splat_gpu -- --nocapture
cargo test --locked -p render --test linear_overlay_gpu -- --nocapture
cargo check --locked -p gaussian_splatting --target wasm32-unknown-unknown --features bundled-demo
cargo run --locked -p gaussian_splatting --example capture -- --out /tmp/gaussian-captures
```

GPU 回归需要真实设备；同一组高斯像素测试也可用匹配的 wasm-bindgen runner / Chrome
WebDriver 在 wasm32 执行。离屏 capture 使用与 GUI 相同的 `LabScene::encode`，生成模型、
前方遮挡、交叠、后方遮挡四张 PNG 与计量 JSON；这能复验渲染路径，但不替代 GUI 操作验收。
