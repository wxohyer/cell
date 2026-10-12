# render wasm test-target 修复验收

基线 `f07c87bf1fab9a9b171e03c851812f5c757e79a2`。修改仅位于四个文件测试模块；`source-proof.json` 对照 Git 基线验证全部生产源码前缀字节一致，未改生产类型或 API，未增加 unsafe Send 或 Web pollster。

## 修复范围

- atlas：只限定同步 GPU 初始化、文件回读及其测试到 Native；两个纯 RectAllocator 测试保留共享目标。
- cpu_metadata：只限定两个 `std::thread::spawn` 的真实竞争/非阻塞测试到 Native。Native SharedRegistry 具有 Send + Sync 合同，Web 注册值刻意允许非 Send，不能用其跨线程测试推翻生产合同。其余十项纯布局、预算、保活和工厂状态测试保留 wasm 编译。
- pipelines：保留四项共享纯状态测试。wake 测试在 wasm 的单线程 JS host 上通过测试专属 thread_local 弱引用查找 PipelinePreparationState，闭包仅捕获 Send + Sync 的计数器；原 `Wake = Arc<dyn Fn() + Send + Sync>` 签名不变。Native 继续直接捕获弱 state。两端回调内仍断言 status/observers 锁可获得、state 已 settled，保持 unwanted drain 与 wake 次数断言。
- vector：三个原本注明 Native GPU、同步 poll/map 的测试和相关 GPU helpers 限定 Native；共享几何/布局校验保留。

## 本次验证

- 环境检查通过，LFS 资源实体化。
- `cargo check --locked --offline -p render --features pathtrace --target wasm32-unknown-unknown --tests`：通过，全部 tests targets 编译。03 日志为最终结果；02 保留为发现 vector pollster 未限定的原始失败证据。
- Native CPU：cpu_metadata 12、pipeline 4、atlas RectAllocator 2、vector geometry 1，共 19 tests 通过，无失败；cpu_metadata 中 intentional initializer failure 是被测试并捕获的既有预期 panic。
- 四文件 rustfmt --check 与 git diff --check 通过。

日志、源码对照与机器报告位于本目录。使用 Root 允许的既有 target 增量编译；全部 cargo/check 进程已结束，target 已交还。

## 未验范围

未运行 GPU、Native 窗口或浏览器，本次 wasm check 是编译结果；不能声明 Web 执行通过。原 Native GPU tests 内容和断言全部保留，由 Root 显式执行。原始无关 warnings 保留，未顺带改其它模块。未提交代码。
