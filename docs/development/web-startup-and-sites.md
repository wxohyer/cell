# Web 启动与 Sites 发布

## 本地运行

从仓库根目录确认环境（包括 LFS）后启动：

```bash
python3 scripts/check_environment.py
cd app/cell_editor
NO_COLOR=true trunk serve --address 127.0.0.1 --port 8080
```

访问 `http://127.0.0.1:8080/`。Trunk 配置锁定依赖并监听共享模块；修改 render 着色器或 eui_winit 会重新构建。
需要示例工程时增加 `--features scene-demo`，访问 `http://127.0.0.1:8080/?cell-scene-demo=create`；每次带此参数都会创建新示例工程。

## 2026-09-14 启动故障

服务和静态文件请求正常，失败发生在浏览器 WebGPU 着色器校验：UI fusion 分支内的 `fwidth` 不满足一致控制流约束，导致 UI 管线和后续命令缓冲无效。此前 CPU 提交成功就标记 ready，掩盖了异步 GPU 错误。

修复将距离导数移至分支和 discard 之前；场景 PBR 的 alpha discard 移至所有隐式纹理采样之后，保留 mip 采样。规则见 [WGSL uniformity analysis](https://www.w3.org/TR/WGSL/#uniformity-analysis)。Web Host 校验 UI 初始化和首帧，监听后续 GPU 错误；错误状态保留并撤销 ready，不能被迟到的成功帧覆盖。

验证入口：

```bash
cargo test --locked -p render --test shader_validation --test static_scene_gpu
cargo test --locked -p eui_winit --lib web_gpu_startup_tests
```

浏览器需另验：正常启动、场景像素、控制台无 WGSL 错误；注入无效 UI shader 时必须出现错误面板且 ready 不成立。原生编译通过不能替代浏览器验证。

## 为现有 ChatGPT Site 构建

在仓库根目录执行：

```bash
python3 scripts/build_cell_editor_site.py \
  --site-id appgprj_6aa19c7f9e7c8191bbbe29417163d7dc
```

目标为已有 **Cell Editor · Scene** 站点。输出 `target/cell-editor-site/`，包含 `.openai/hosting.json`、`dist/` 和校验记录。脚本构建 release，压缩并校验 WebAssembly、更新浏览器解压入口，检查 Sites 单文件大小限制；不会上传或部署。2026-09-14 实测原始 Wasm 31,802,246 字节，gzip 13,510,751 字节。

可先本地验证同一发布目录：

```bash
python3 -m http.server 8081 --bind 127.0.0.1 \
  --directory target/cell-editor-site/dist
```

访问 `http://127.0.0.1:8081/`。

## 发布指令

Sites 发布使用 Codex 的 Sites 原生连接器，没有本项目提供的 `sites deploy` 终端命令。构建完成后向 Codex 发出：

> 使用 sites-hosting，将 /Volumes/App/Cell/target/cell-editor-site 发布到现有 Cell Editor · Scene 站点，保留当前公开访问设置；沿该 Site 自身源码仓库提交、保存版本并部署，不新建站点，不上传 Cell 父仓库。

发布流程应使用 Site 自己的 Git 历史和准确推送提交，打包源码、保存版本后再部署；凭据不进入生成物。既有地址为 [Cell Editor · Scene](https://cell-scene-editor.wangxing2025.chatgpt.site)。本次调试仅验证本地发布包，未更新线上版本。
