# Cell Editor Web 本地静态发行启动

此目录中的 `web-dist/` 是已构建的 Web runtime：主 JS/WASM、App snippets、函数 runner/worker、图标和启动图均随目录携带。运行时启动闭包不需要 CDN 或远程 API。**本地 HTTP 静态服务必须持续运行；外部互联网可断开，loopback 必须可访问。** 本目录没有 Service Worker/PWA 安装流程，不支持仅凭“曾加载过/已缓存”就关闭 HTTP 服务后启动。

## 最新产品身份（constructor UI 合同修复后）

本次最终 runtime 仍位于同级 `web-dist/`，由现有启动器和本地服务使用。独立核验的源码 HEAD 为 `9dbdc9d584386bd74830e20d977b963b2058289a`；这里只核验实际构建产物，不代替 Root 的构建或 GUI 结果。当前共 **11 个文件，230,326,384 bytes**。

| 文件 | bytes | SHA-256 |
| --- | ---: | --- |
| `cell_editor-aa1dc87845f3f2b1_bg.wasm` | 227,890,742 | `sha256:3ddb61491c7643504792510b4d1265d0cc41e63872be65a18248b4663ef0b40b` |
| `cell_editor-aa1dc87845f3f2b1.js` | 216,385 | `sha256:82e320b7cacd3d20ba42bb554599cc3601c2bbf5fad36bc7be6fa088aa4259cf` |
| `index.html` | 13,000 | `sha256:81fa1b41aa7a7c566bee2c1e0edf501e9dcdd51aed7f7266dad66ef11bef6d4f` |

最新版库存与实际 HTTP smoke 分别为 `/Volumes/App/codex/cell/blueprint-function-library/m5/web-static-constructor-final-inventory.json`、`web-static-constructor-final-smoke.json`，各有同名 `.md`。原 `web-static-inventory.*` / `web-static-server-smoke.*` 完整保留，属于旧产品身份；原 runtime 已完整移至同级 `web-dist-query-fixed/`，其 11 个文件已逐项核对旧清单，字节与 SHA 全相同。旧清单总量 230,320,933 bytes 与旧主 WASM SHA 不用于最新产品。

runner、worker 与 App bridge 在新旧 bundle 中字节相同。以下启动、同源、HTTP 和强制 Offline 限制保持原语义；不要将旧证据与新构建身份混合。

## 启动

需要已安装 Python 3，以及支持本构建 WASM、WebGPU 和 module Worker 能力的浏览器。保留 `start-offline.py` 与 `web-dist/` 的同级位置；可一起复制到其它本地目录。

```sh
python3 /Volumes/App/codex/cell/blueprint-function-library/m4d/d4c/start-offline.py --port 18125
```

浏览器打开 `http://127.0.0.1:18125/`。启动脚本始终只绑定 `127.0.0.1`，不绑定局域网接口；`--port` 可以改为其它空闲端口。端口被占用时不要终止其它任务的服务，另选端口即可。`Ctrl+C` 停止服务。脚本按自身位置定位相邻的 `web-dist/`，不依赖启动命令的当前工作目录。

服务为每个响应设置：

- `Cross-Origin-Opener-Policy: same-origin`
- `Cross-Origin-Embedder-Policy: require-corp`
- `Cross-Origin-Resource-Policy: same-origin`
- 正确的 JS/WASM MIME，以及 `Cache-Control: no-store`

此构建的 HTML 使用 origin 根路径，应直接在 origin 根目录提供整个 `web-dist/`。App 会动态导入同源 `/cell-function-wasm/runner.js`，再启动同源 `/cell-function-wasm/worker.js`。不要只复制 HTML/主 WASM，也不要把本构建挂在额外的 URL 子目录。主 App WASM 已链接 Rust validator；通用 runner 独立探针 API 的默认 `pkg/` 路径不属于 App 的实际启动链。

## 离线的具体含义

可以断开外部互联网连接，然后在本地静态服务仍运行、浏览器仍可访问 `127.0.0.1` 的条件下冷重载和操作。不要使用 `file://` 直接打开 `index.html`；module import、同源检查和 Worker 都需要这里的 HTTP(S) origin。

不要用 CDP `Network.emulateNetworkConditions(offline: true)` 或会同时阻断 loopback 的浏览器“Offline”开关代替上述验证。Root 已进行一次真实 CDP 强制 offline 尝试：页面已有内容时触发任务，Worker script 请求仍需要 HTTP，随后出现 Worker failed。保留原始失败截图和事件：

- `web-network-offline-first.jpg`
- `web-network-offline-first-events.json`：记录 `http://127.0.0.1:18125/cell-function-wasm/worker.js` 请求及 `Network.loadingFailed / net::ERR_ABORTED`。

这个失败是已知边界，不是“全安装缓存后无 HTTP 启动”的成功证据。恢复 CDP `offline: false` 后再走本地 HTTP 冷重载/运行链；实际 GUI 成功链由 Root 的独立证据记录，本说明不会用静态清单替代 GUI 验收。

## 项目与函数包

`web-dist/` 是编辑器 runtime，不包含用户项目、执行授权或缓存运行输出。实际作品通过正式项目入口或 `.cellpack` 导入；本次 `NativeTypedRun.cellpack` / `WebTypedRun.cellpack` 已另行逐字节核验，携带 Blueprint、精确函数归档、模块和 license。函数包的运行授权仍走 App 的正式授权流程，资源包不授予执行权限。

浏览器本地项目存储与 origin 绑定。更换端口是更换 origin，不能假设旧端口的项目/授权/用户状态会自动出现。需要可移交作品时保留正式导出包，不把浏览器缓存视作作品发行物。

## 可重放核验

最新实际文件及 SHA 清单：`/Volumes/App/codex/cell/blueprint-function-library/m5/web-static-constructor-final-inventory.json`。当前清单为 11 个文件，共 230,326,384 bytes；主 WASM 227,890,742 bytes。清单也记录源文件到静态副本逐字节比较、HTML 的 SRI、实际静态引用、动态同源限制，以及所有未验项。

```sh
python3 /Volumes/App/codex/cell/blueprint-function-library/m5/build-web-static-constructor-final-inventory.py
curl --head http://127.0.0.1:18125/
curl --head http://127.0.0.1:18125/cell-function-wasm/worker.js
```

上述 Python 清单脚本属于本机证据工具，内部源码比对使用当前 checkout 路径；发行启动器本身不依赖 checkout。本轮只读静态库存与本地 HTTP smoke 验证不代表已验证任意浏览器/GPU、所有用户作品、脱离 HTTP 的安装缓存运行，或整份项目的可移植运行。
