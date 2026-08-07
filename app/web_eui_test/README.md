# web_eui_test

`web_eui_test` 在浏览器中运行与桌面版 `eui_test` 相同的 EUI 测试界面。浏览器后端固定为 WebGPU，不提供 WebGL2 回退。

## 准备环境

```bash
rustup target add wasm32-unknown-unknown
cargo install trunk --locked
```

建议使用最新版 Chrome，并在 `chrome://gpu` 中确认 `WebGPU` 显示为 `Hardware accelerated`。

## 启动

在仓库根目录执行：

```bash
./scripts/serve_web_eui_test.sh
```

然后在 Chrome 打开 <http://127.0.0.1:8080/>。Trunk 会监听源码变化并自动重新构建、刷新页面；按 `Ctrl-C` 停止服务。

若 8080 端口已被占用，可指定其他端口：

```bash
TRUNK_SERVE_PORT=8081 ./scripts/serve_web_eui_test.sh
```

也可以直接从项目目录运行 `trunk serve`。默认只监听本机回环地址；`localhost`/`127.0.0.1` 满足 Chrome 使用 WebGPU 所需的安全上下文要求。

## 常见问题

- 页面提示无法初始化 WebGPU：先更新 Chrome 和显卡驱动，再检查 `chrome://gpu`。
- 使用远程机器或局域网地址打开：Chrome 通常要求 HTTPS 才允许 WebGPU，请配置 HTTPS 反向代理，不要切换到 WebGL2。
- 页面保留旧代码：执行硬刷新，或停止服务后删除 `app/web_eui_test/dist` 再重启。

