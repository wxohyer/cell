# 参数化建模实施期间的 Web 启动基线调查

本调查只读生产源码，复用了上一轮灯光相机验收留下的 `app/cell_editor/dist/` 调试生成物；当前源码 HEAD 为 `778e68cb`，前一功能提交为 `82169efb`。该生成物时间为 2026-10-03 19:47，尚未包含本轮参数化建模。完整身份见 [冻结产物与栈解码](frozen-debug-stack.json)。

## 实际复现与原因

用 `python3 -m http.server 18103 --bind 127.0.0.1 --directory app/cell_editor/dist` 提供现有目录，Chrome 打开 `http://127.0.0.1:18103/`。页面停在图形初始化并报越界，原始第一条错误栈见 [浏览器日志](browser-first-trap.txt)。

第一条 trap 位于 `HostState::new_with_app` 的第一条 `i32.store`，随后其他回调才出现 `RefCell::try_borrow_mut` / `__externref_table_alloc` 错误。直接解码 Wasm 的 stack pointer global 和三层异步 poll 函数 prologue：

| 项目 | 字节 |
| --- | ---: |
| 初始 stack pointer | 1,048,576 |
| WebHost resumed async poll frame | 333,600 |
| HostState new async poll frame | 292,928 |
| HostState new_with_app async poll frame | 718,880 |
| 三层合计 | 1,345,408 |
| 至少超出 | 296,832 |

三层函数确实在浏览器同一错误调用栈内。每层 prologue 都从 global 0 减去上面的帧长度，第三层已使栈指针下溢；这解释首次 trap，无须假定图形着色器校验失败或 RefCell 业务借用冲突。`RefCell` 错误是下溢后异步回调的次生现象。较大的文件尺寸本身不构成原因；这里的证据是同时存活的线性内存栈帧超出链接时栈预算。

`Cargo.lock` 的 wasm-bindgen 为 `0.2.128`，临时工具 `/private/tmp/cell-scene-lights-wasm-tools/bin/wasm-bindgen --version` 同为 `0.2.128`；Trunk 为 `0.21.14`。本次没有发现 CLI 与 crate 版本不一致。`HostState::new_with_app` 在 `eui_winit/src/lib.rs` 中按值持有大型应用并构建 Host，debug 未优化 poll 帧很大。

## 建议的窄修复与验证

应用的 Trunk `data-target-name="cell_editor"` 指向 `[lib]` 的 cdylib，而非同名 bin。可先用 `cargo rustc --locked --offline -p cell_editor --lib --target wasm32-unknown-unknown -- -C link-arg=-zstack-size=8388608` 做一次独立对比，再用匹配版本的 wasm-bindgen 生成新目录。正式配置建议在应用 build script 中按 `CARGO_CFG_TARGET_ARCH == "wasm32"` 发出 `cargo:rustc-link-arg-cdylib=-zstack-size=8388608`，限定当前应用的 Web 链接，不更改 Native Host 的泛型存储结构。

验收必须确认新产物 global 0 对应 8 MiB、Chrome 首个 Workspace Frame 与无启动错误，以及真实项目交互。后续参数化功能可能使帧更大，应检查新产物并保留余量。编译通过不能替代浏览器验收。

本次尚未验证增加栈预算后的生成物，未修改生产配置；集成构建和实际功能验收由主任务进行。可运行 [只读二进制解码脚本](audit-frozen-wasm-stack.py) 重现本表，但它固定指向上述冻结文件与函数索引，不是任意 Wasm 的通用审计器。一次 Chrome 异常暂停调查被浏览器调试通道超时中断，未获得额外调试器内存值；原因判断基于首次错误栈和生成物解码。
