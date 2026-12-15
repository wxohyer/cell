# Cloth Lab

Cell 的独立布料和软体实验台。本目录有独立 Cargo 工作区；依赖仓库已锁定的 Rust 和 vendor wgpu，但不加入根工作区，不改 Cell 编辑器、渲染器、根清单或 CI。运行本实验的两个程序化样例不需要下载 Cell 的 Git LFS 资源。

## 运行

在 Cell 根目录执行：

```bash
cargo run --manifest-path arena/cloth_lab/Cargo.toml --locked
cargo run --manifest-path arena/cloth_lab/Cargo.toml --locked -- --preset jelly
```

| 操作 | 按键 |
| --- | --- |
| 选择覆球 / 果冻 | 1 / 2 |
| 暂停 / 暂停时前进一步 | Space / N |
| 重置物理 / 重置镜头 | R / C |
| 切换缎面 / 棉布物理预设并从同姿势重放 | M（覆球场景）|
| 旋转镜头 / 缩放 | 右键拖动 / 滚轮 |
| 抓取可见表面的顶点 | 左键拖动；暂停时用 N 推进 |
| 退出 | Esc |

## 入口与验收

```bash
# 纯 CPU，不创建窗口，不需要 GPU；1200 tick = 20 秒模拟时间。
cargo test --manifest-path arena/cloth_lab/Cargo.toml --locked --no-default-features
cargo run --manifest-path arena/cloth_lab/Cargo.toml --locked --no-default-features \
  -- --steps 1200 --preset drape
cargo run --manifest-path arena/cloth_lab/Cargo.toml --locked --no-default-features \
  -- --steps 1200 --preset jelly

# 使用与窗口同一套布料/软体材质与光照做离屏截图；需要可用的 wgpu 适配器。
cargo run --manifest-path arena/cloth_lab/Cargo.toml --locked \
  -- --preset drape --fabric cotton --steps 180 --capture drape.png

# 供图形环境的实际窗口冒烟使用；自动关闭，不需手动发键。
cargo run --manifest-path arena/cloth_lab/Cargo.toml --locked \
  -- --preset jelly --window-frames 120
```

`cpu_p95_ms` 为 CPU 单个 60 Hz 物理 tick（包含子步）的单次运行墙钟分位数，不是 FPS、物理 GPU 时间或渲染时间。比较时固定编译配置、机器、网格和步数。`--capture` 拒绝覆写同名文件。工作区内默认的 Cargo 生成物不应提交。

## 当前实现与限制

- **覆球**：三角布片，按 UV 方向的经纬拉伸、对角剪切、两跳距离近似弯曲，解析球与地面接触和摩擦。两档材料是演示参数，并非实际布料标定；切换时共享同一网格与初始形态。没有实现边边/点面自碰撞、CCD 或缝合。
- **果冻**：实际四面体内部离散，用边约束与局部有符号体积约束。不是壳压力，也不是完整超弹性 FEM。当前只和地面接触，两个样例不发生双向耦合。
- **调度**：60 Hz 固定 tick，四个物理子步；窗口落后时每帧最多追 4 tick，暴露丢弃 tick 而不无限补帧。CPU 是参考求解器；GPU 负责画面，不承担物理解算。
- **显示**：实时三维视口、可旋转光照对照；项目不依赖新贴图或第三方模型。当前入口为原生桌面及离屏 PNG，未承诺浏览器或真实性能指标。
- **独立边界**：进一步的 GPU 求解、自碰撞和渲染接入都在本目录开发；若公共 API 不能满足，先记录缺口，不直接改公共引擎。

接下来先对齐 CPU/GPU 约束结果与性能采样，再做自碰撞、分离的模拟/渲染网格、气囊和双向果冻落布。

### 离屏回归

有图形适配器时手动运行像素回读测试，测试开发路径与相机固定：

```bash
cargo test --manifest-path arena/cloth_lab/Cargo.toml --locked \
  --test offscreen -- --ignored --nocapture
```

Linux 无窗口软件对照可加 `EGL_PLATFORM=surfaceless LIBGL_ALWAYS_SOFTWARE=1 WGPU_BACKEND=gl`。
采用的是同一材质与阴影管线，不代表原生窗口交互、Mac GPU 帧时间或 Web 已验收。
