# 桌面与 Web 开发

从 Git LFS 资源已经实体化的 checkout 开始。工具链和平台验证要求见[构建与验证](build-and-test.md)。

## 桌面

从仓库根目录启动作者应用或运行器：

```sh
python3 scripts/check_environment.py
cargo run --locked -p cell_editor
cargo run --locked -p cell
```

[编辑器](../../app/cell_editor/README.md)负责作者工程；[运行器](../../app/cell/README.md)播放发布包。
macOS 打包读取 [package_macos_app.py](../../scripts/package_macos_app.py) 的当前 `--help`，调试目标见
[VS Code launch](../../.vscode/launch.json)。Linux 原生构建的系统依赖见 [CI](../../.github/workflows/rust.yml)。

## Web 与静态导出

需要 Trunk、锁定 Rust 工具链的 wasm32 目标，以及支持当前应用要求的浏览器。
从仓库根目录执行：

```sh
cd app/cell_editor
NO_COLOR=true trunk serve --address 127.0.0.1 --port 8080
# 发布构建
trunk build --release --locked
```

开发 profile、共享源码监听和输出目录以 [Trunk 配置](../../app/cell_editor/Trunk.toml)为准。
[站点静态导出脚本](../../scripts/build_cell_editor_site.py)只生成、检查静态文件，不上传、不发布；
使用 `--help` 查看参数。Web 项目在站点自己的浏览器存储中，导出、发布和工程保存是不同操作。
