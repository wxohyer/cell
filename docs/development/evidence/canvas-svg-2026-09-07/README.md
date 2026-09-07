# Canvas SVG 实施证据

后续已补齐[SVG 矢量渐变](../../svg-gradient-acceptance.md)；本文保留 G0–G4 当时的能力与验收结果。

基线 `f6c3c42`，macOS arm64，Rust 1.90.0。实施与复核日期2026-09-07。
代码、自动验证和原生/Web产物已交付；已补齐本机实际窗口与浏览器的主要视觉和交互复核。
续验基线 `50d0cb3`；发现并修复 Web 蓝图执行时间戳崩溃，详见[交互记录](interactive-qa.md)。

## 性能取舍

[CPU spike](cpu-spike.csv) 测量 release 冷填充三角化，输入 Path 已构建，不包含 XML 解析、GPU
或显示。内存为 Rust 分配器请求的活动分配增量峰值，不是进程 RSS。简单曲线约1.54μs，
127段密集自交约5ms，255段约30ms，即使输出不足0.6MB仍可能阻塞 UI。
正式后端因此增加展平段数、段对检查与候选交叉限制；不承诺硬墙钟超时。

[GPU 后端回读](gpu-backend.txt) 使用真实离屏适配器。验证线性预乘 resolve、sRGB往返、
4x斜边覆盖、半透明内部三角形接缝、尺寸变化复用顶点、限额和占用失败恢复。
简单三角首次 prepare+submit 3.578ms，1000次热请求120.417μs，首次几何上传48字节。
这些是 CPU 计时，不能当作GPU完成耗时或复杂SVG性能保证。

每份几何顶点12字节，相较直接扩成包含 UI shader 参数的顶点减少重复数据；UI帧只存共享
来源与四顶点绘制占位。CPU旧文档采用Weak身份，GPU纹理与几何独立预算，旧帧仍正常计账。
普通UI不初始化矢量管线、无图片表的capture不扫描顶点、不增加持续重绘。

## 已取得的针对性证据

- [SVG语义测试](svg-semantics.txt)：11项通过。
- [Vector Lab测试](vector-lab-tests.txt)：7项通过，包含1000次复用、DPR2/800%、DPR3超限恢复、稳定GPU诊断不持续刷新。
- GPU独立后端：CPU1项、真实GPU回读1项通过，见上方日志。

实际窗口与浏览器的视觉和交互验收单列；上述离屏像素证据不能代替它们。

## 复现与当前里程碑

CPU基准的[源代码](cpu-spike.rs.txt)、[manifest](cpu-spike-cargo.toml.txt)与[锁文件](cpu-spike-cargo.lock.txt)
一并归档；复制为独立Cargo项目后使用 Rust 1.90.0，`cargo run --locked --offline --release`。
基准未添加到正式工作区，避免发布额外生成器或扩大运行时依赖。

- G1 `53c3336`：机械迁移。workspace/all-targets 与 wasm检查通过；765项通过、2项原有忽略。
  默认受限环境的共享图集GPU测试未取得Metal适配器，复用同一产物在受限环境外重跑通过，
  见[独立结果](g1-atlas-gpu.txt)。该次宽命令因此退出失败，不能记作整条命令通过。
- G2 `d2c2a35`：[graphics与icons完整回归](graphics-icons-tests.txt)88项通过。
- G3：[UI组合真实GPU回读](gpu-composition.txt)2项通过，验证正反覆盖、透明边与资源释放。

最终workspace与应用构建已通过；原生/Web实际交互结果见下表。Windows、跨显示器切换
与原生关闭重开时的资源清理未完成现场验收，不冒充通过。

后续性能扩展：当前真实消费者每次只准备一个来源。多图形大场景需要独立的准备调度与
可取消预算；含矢量的多Retainer捕获仍会扫描父mesh，需在扩大场景前增加压力基准与游标优化。

## 最终验证与可打开产物

| 层次 | 结果 | 证据 |
| --- | --- | --- |
| Workspace | `cargo check --locked --workspace --all-targets` 通过 | [日志](workspace-final.txt) |
| CPU资源 | graphics/icons 88项通过 | [日志](graphics-icons-tests.txt) |
| 实验页 | 7项通过，含DPR3超限恢复与稳定诊断 | [日志](vector-lab-tests.txt) |
| 蓝图 | 14项通过，含可见性、平移复用、选中/连线/运行语义 | [日志](blueprint-tests.txt) |
| 离屏GPU | 后端1项、UI混合2项通过 | [后端](gpu-backend.txt)、[组合](gpu-composition.txt) |
| Native构建 | Showcase、cell_blueprint成功 | [构建](native-build.txt)、[产物哈希](native-artifacts.json) |
| Web构建 | 两个应用的WASM/JS/HTML成功生成 | [Showcase](web-showcase-build.txt)、[Blueprint](web-blueprint-build.txt) |
| HTTP资源 | 9个资源均200，完整字节哈希与文件一致，WASM类型正确 | [记录](http-verification.json) |
| 实际运行与视觉 | 原生/Web首帧、图形对照、缩放、主题、图标控件与蓝图执行已复核 | [交互记录](interactive-qa.md) |
| Web运行修复 | 38项原生回归通过，WASM回归目标编译通过；Web实际执行结果3 | [测试](time-fix-tests.txt)、[WASM编译](time-fix-wasm-test.txt)、[重新打包](time-fix-web-build.txt) |
| 修复后产物 | 原生构建成功；Web三个资源HTTP200且完整字节与构建文件一致 | [原生构建](time-fix-native-build.txt)、[HTTP与哈希](time-fix-http.json) |

G3提交 `6fd8ed3`。Web打包修正Blueprint的HTML目标/库产物选择；本机CLI优先使用已有
wasm-bindgen 0.2.128缓存，与锁文件一致，未更新项目依赖。环境含 `NO_COLOR=1` 时此版Trunk
需先移除该变量。构建采用 `--locked true --offline true --skip-version-check`。

去除验收HTML中的 `data-keep-debug` 后，Showcase的开发WASM约185 MiB降到52.55 MiB；
Blueprint为41.52 MiB。这是去除调试信息后的开发产物，仍包含字体与开发代码，不能当作
release体积或生产首屏性能。未把大型二进制或调试导出OBJ提交到仓库。

本机验收地址：Showcase `http://127.0.0.1:8097/`，进入「二维图形」；Blueprint
`http://127.0.0.1:8099/`。原生.app位于 `/tmp/cell-vector-validation/Cell Vector Lab.app`
和 `/tmp/cell-vector-validation/Cell Blueprint Vector.app`。这些临时产物不属于源码，也不保证重启后保留。

现场验收清单（细节与限制见交互记录）：

- [x] 原生与Web看到首帧，在「二维图形」切换孔洞、曲线、变换、描边；比较矢量与光栅。
- [x] 25%/100%/800%、平移/旋转/裁剪/深浅主题；1000次复用后三角化次数保持稳定。
- [x] 渐变只显示明确标注的光栅；非法输入不显示旧图，重新选择正常样本恢复。
- [x] Blueprint在25%–250%缩放、拖动、选中和运行时，BeginPlay标题图标和文字不挤占；Web另验证新增连线。
- [x] 返回图标资源页，检查原有SVG/PNG小图标及树/页签显示。
- [ ] 原生关闭后重开不保留GPU占用；当前保留用户正在操作的窗口。

完整SVG整体透明度/渐变矢量输出、复杂场景调度、自动降级、三维资产与模型迁移不属于本批已交付能力。
