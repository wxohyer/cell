# D2e：静态三维基础颜色预览验收

基线 `10d855e`，分支 `codex/three-d-foundation`，日期 2026-09-08。
Rust 1.90.0 / wgpu 29.0.4；Cargo.lock 只增加 render 对既有本地 crate 的三条依赖，
没有升级第三方版本。正式边界见[模块合同](../../../../render/docs/static-scene-preview.md)。

## 原生

| 验证 | 结果 |
| --- | --- |
| [cell_3d 全部测试](core.txt) | 66 passed，其中新增解码 7 项 |
| [render 最终全部测试](render.txt) | 46 passed，既有 2 ignored 未执行；含新增三维 GPU 5 项 |
| [Metal 单独回读与 Adapter 信息](metal.txt) | Apple M4 / Metal，5 passed；补充缓存缺失检查后的最终结果见 render.txt |
| [应用编译](native-apps.txt) | cell_editor、cell_scene_workbench 通过 |

```bash
CARGO_TARGET_AARCH64_APPLE_DARWIN_RUNNER=/private/tmp/cell-native-test-runner.sh cargo test --locked -p cell_3d
CARGO_TARGET_AARCH64_APPLE_DARWIN_RUNNER=/private/tmp/cell-native-test-runner.sh cargo test --locked -p render
CARGO_TARGET_AARCH64_APPLE_DARWIN_RUNNER=/private/tmp/cell-native-test-runner.sh cargo test --locked -p render --test static_scene_gpu -- --nocapture
cargo check --locked -p cell_editor -p cell_scene_workbench
```

本机临时 runner 将本次测试二进制复制到可执行临时目录，字节比较一致后运行；
不替换测试、不使用旧产物。GPU 测试在正常本机 GPU 权限下运行。

## Chrome

| 验证 | 结果 |
| --- | --- |
| [三维 GPU 最终回读](chrome-gpu.txt) | 强制 BrowserWebGPU、5 passed；缺少 adapter 会失败，不以跳过当作通过 |
| [安全解码](chrome-decode.txt) | 7 passed，复用原生 CPU 测试体 |
| [应用 wasm 编译](wasm-apps.txt) | cell_editor、cell_scene_workbench 通过 |

使用临时锁定版本 `wasm-bindgen-test-runner` 0.2.128 和本机 ChromeDriver，
设置 `WASM_BINDGEN_TEST_TIMEOUT=120`；浏览器测试结果未提供硬件型号。

```bash
CARGO_TARGET_WASM32_UNKNOWN_UNKNOWN_RUNNER=/private/tmp/wasm-bindgen-0.2.128-aarch64-apple-darwin/wasm-bindgen-test-runner CHROMEDRIVER=/Users/wcr/Library/Caches/.wasm-pack/chromedriver-8e1064ad11c4c3b8/chromedriver WASM_BINDGEN_TEST_TIMEOUT=120 cargo test --locked -p render --target wasm32-unknown-unknown --test static_scene_gpu -- --nocapture
CARGO_TARGET_WASM32_UNKNOWN_UNKNOWN_RUNNER=/private/tmp/wasm-bindgen-0.2.128-aarch64-apple-darwin/wasm-bindgen-test-runner CHROMEDRIVER=/Users/wcr/Library/Caches/.wasm-pack/chromedriver-8e1064ad11c4c3b8/chromedriver WASM_BINDGEN_TEST_TIMEOUT=120 cargo test --locked -p cell_3d --target wasm32-unknown-unknown --test decode
cargo check --locked -p cell_editor -p cell_scene_workbench --target wasm32-unknown-unknown
```

## 实际覆盖与口径

- 1000 个同 mesh 实例：1 份几何/纹理、1 个 opaque draw、1000 个三角形提交；
  初次各读取一个 geometry/texture Blob。变换更新后 Blob 读取和几何/纹理上传均为 0。
  view 每次传 64,000 字节实例矩阵和 64 字节相机；未进行 FPS、GPU 时间或完整峰值测量。
- 材质版本不变、浮动纹理版本更新，真实像素从红变绿；只重传新纹理并重建材质绑定。
  缓存命中却在当前快照中缺失的模型/纹理不能继续通过 update。
- 输入错误、缺资源、pin/UV 错误、draw/geometry/texture/decode 限额失败保留旧资源和像素。
  view 的格式、设备、相机、f32 转换、实例/深度限额错误不改变旧 view 或目标像素。
- 双视图、同一 view 两次编码、释放后重建；`1e12` 相机相对位置及 `1e20` 原点下
  局部 `.2/.4` 透明深度均由实际 GPU 像素验证。
- sRGB 128 解码、线性乘 .5 后编码得到约 92；UV1、scale/rotation/offset、镜像、
  Opaque/Mask/Blend、深度测试、透明顺序以及 PBR 预览诊断/MatCap 拒绝均有回归。
  `mip=None` 限制 LOD 0 的代码已审查，尚无专项 mip 视觉夹具。

GPU 逻辑驻留预算不包含事务替换重叠、部分 CPU scratch、上传 staging 或驱动在途资源。
渲染入口仅基础颜色预览，不能据此声称完整 PBR、MatCap、阴影、HDR 或设备恢复完成。
未运行新的编辑器三维 GUI、Windows 硬件或 WebGL2；应用编译与离屏回读分别记录。

[环境检查](environment.json)验证工具链、locked metadata 与 LFS 实体。
[初次编译错误](initial-check.txt)记录 wgpu 29 depth 字段要求 Option，修复后编译/测试通过。
文档、fmt、依赖政策/生成图和 diff 检查在最终候选工作区通过。
