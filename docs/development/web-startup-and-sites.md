# Web 启动与 Sites 发布

## 本地运行

从工作区根目录检查工具链与 LFS 后启动正式 Cell Editor：

```bash
python3 scripts/check_environment.py
cd app/cell_editor
NO_COLOR=true trunk serve --address 127.0.0.1 --port 8080
```

打开 `http://127.0.0.1:8080/`。[Trunk 配置](../../app/cell_editor/Trunk.toml)默认使用 `web-dev`，锁定依赖并监听共享 crate。发布构建走 `release`：`trunk build --release --locked`。

需要新建隔离示例工程时增加 `--features scene-demo`，访问 `http://127.0.0.1:8080/?cell-scene-demo=create`；每次带此参数启动都会创建新工程。验证保存后用不带该参数的入口打开已有项目。

## 验证与排障

- **加载**：检查控制台、Wasm 资源和 WebGPU 管线错误。页面能够提供 HTML 或收到编译成功回执，都不等于首帧已就绪；无效着色器不能标记 ready。相关回归入口见[构建与测试](build-and-test.md)。
- **渲染**：[默认 Cargo feature](../../app/cell_editor/Cargo.toml) 包含 `pathtrace`，不代表目标设备和每种配方均可运行。用实际浏览器检查光栅首帧、配方管线、取消或调整大小后的画面；Web Trace 的准备与共享资源见[渲染设备资源](../../render/docs/ui-device-resources.md#web-trace-管线准备)。GPU 提交、退休与达到目标采样是不同状态。诊断层导出的图像不视作产品导出能力。
- **项目**：验证 IndexedDB 项目保存、关闭页面后重新打开及作品内容。下载资源包不等于项目保存；见[项目文件夹导入](../../project/docs/project-folder-import.md)和[当前作者工程](../../app/cell_editor/README.md#工程保存与历史)。
- **证据**：记录实际浏览器、适配器、源码提交和通过范围。以[历史浏览器验收](../history/README.md#渲染与-web-验收)对照，而不是沿用旧 Chrome 或旧候选结论。

## 生成现有 Sites 的发布包

从工作区根目录运行。示例参数是已有站点 ID，不是访问凭据：

```bash
python3 scripts/build_cell_editor_site.py --site-id appgprj_6aa19c7f9e7c8191bbbe29417163d7dc
python3 -m http.server 8081 --bind 127.0.0.1 --directory target/cell-editor-site/dist
```

[构建脚本](../../scripts/build_cell_editor_site.py)生成 `target/cell-editor-site/`，包括配置、`dist/` 和校验记录。它锁定 Release 构建、压缩并校验 Wasm 后检查产物大小，**不会上传或部署**。访问 `http://127.0.0.1:8081/` 检查同一份发布包，结束后停止测试服务器。

部署到 [Cell Editor · Scene](https://cell-scene-editor.wangxing2025.chatgpt.site) 时使用 Sites 自身已授权的发布入口，保留原站点访问设置和版本历史；本仓库没有 `sites deploy` 命令。不要把发布凭据、工作区或本地测试项目加入生成包。
