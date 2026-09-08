# D2a 验证证据

基线 `931c18f`，本批增加静态来源转换、ImportRecord baseline 和授权资源读取。
测试使用生成的内存 glTF/GLB/PNG fixture 及独立临时项目；未修改用户项目。

| 检查 | 结果与日志 |
| --- | --- |
| 四包原生回归 | [native](native.txt)：253 项通过；cell_3d、cell_3d_tools、cell_project、scene_editor |
| 最后变更目标复验 | [final-import](final-import.txt)：42 项通过，与完整回归重叠；新增 Image one-of 与半途 drop 两条回归后，共 255 个唯一用例 |
| Chrome 转换/记录 | [browser](browser.txt)：47 项通过，含静态 glTF/GLB、PNG/PBR/Unlit、来源/报告 |
| Chrome Session 读取 | [web-read](web-read.txt)：3 项通过，含精确角色/版本、只读重开、取消/预算/Busy drop |
| 原生调用方编译 | [callers](callers.txt)：cell_editor、cell_scene_workbench |
| Web 调用方编译 | [wasm](wasm.txt)：cell_3d_tools、scene_editor、cell_editor |
| 文档与边界 | [docs](docs.txt)：文档、依赖政策及其 3 项测试、fmt、diff |

命令使用 Rust 1.90.0 和 `--locked`，没有升级第三方版本。新 tools 包复用已锁定的 gltf
1.4.1、image 0.25.10、data-url 0.3.2；glTF 默认文件 IO 被关闭，已有 Console 测试显式恢复所需 feature。
环境检查确认 LFS 字体/图像均已实体化。

原生完整命令为 `cargo test --locked -p cell_3d -p cell_3d_tools -p scene_editor -p cell_project`。
最终受影响目标增加 `--lib --test static_import --test material_import --test static_gltf_import`，
使用临时 runner 复制已构建测试二进制、逐字节比较后执行，避免外置卷启动延迟；
未修改源码、构建选项或系统设置。完整命令直接执行 Cargo 生成的二进制。

Chrome 使用 wasm-bindgen-test-runner 0.2.128 与本机匹配的 ChromeDriver，
通过 `CARGO_TARGET_WASM32_UNKNOWN_UNKNOWN_RUNNER` 指定；浏览器测试服务仅监听本机回环地址。

项目闭环验证原始来源、真实 pinned baseline、所有具名块、单次发布、整组 Undo/Redo 和只读重开。
失败/取消不发布资产；Host 丢弃 prepare future 后仍持有 job 并显式 cancel，连续 10 次不耗尽 Run。
未实现 job 的 Drop 自动取消；磁盘 manifest/CAS 仍保守留存，不将句柄失效写作磁盘垃圾回收。

本批没有新三维 GUI/渲染画面，Chrome 功能测试不能代替视口视觉验收。Prefab 生成/展开、
场景放置交互、几何与纹理 GPU 共享、正确 PBR/MatCap、Windows 实际运行留在后续阶段。
