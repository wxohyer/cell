# D2d 外部 GPU 图像合成验证

日期：2026-09-08。起点 `7d94c62`，候选工作区为本证据所在提交。
本批是正式三维视口需要的 GPU→EUI 合成基础，还没有三维 GUI 或模型绘制验收。

## 结果

- 原生 556 项唯一用例通过：graphics 56、EUI 444、eui_winit 15、render 41。
  [首轮完整记录](native-graphics-eui-and-device-failure.txt) 中 graphics/EUI 的 500 项通过，
  随后的跨设备测试失败；修复设备归属后，[render/host 56 项复验](native-render-host.txt)
  全部通过。不能把首轮完整命令描述为成功。两项 EUI 既有 ignored 性能测试和两项
  render ignored GPU 内部测试没有执行；新的 4 项外部图像、1 项共享图集和 2 项矢量
  GPU 集成测试均实际运行。
- [Chrome WebGPU](chrome-webgpu.txt)：与原生共享的 4 项外部图像测试全部通过。
  测试明确请求 BrowserWebGPU，不允许无 Adapter 跳过；本批未测 WebGL2 或 Windows。
- 原生 GPU 日志标识 Apple M4 / Metal。真实像素验证预乘透明度、tint、裁剪、图文顺序、
  首次延迟注册、仅未注册图像的合法零 draw 帧、相同 ID resize、注销和旧目标重新绑定。
  resize/rebind 后 mesh/atlas 上传计数为 0；计数不代表 GPU 时间或驱动实际内存。
- [原生调用方](native-apps.txt) 与 [wasm 调用方](wasm-apps.txt)：Cell Editor、Scene Workbench
  编译通过；未启动这两个 GUI 作为本批视觉验收。
- [环境与 LFS](environment.txt)、[格式](fmt.txt)、[文档](docs.txt)、[依赖政策](policy.txt)
  通过。Cargo.lock 只登记 render 使用既有 getrandom/wasm-bindgen-test，无第三方版本升级。

## 缺陷与修复证据

首次真实 Metal 回归发现：两个独立 wgpu Instance 的 Device 可以比较为相等。
固定版本源码中 CoreDevice 的 Eq 只比较实例内 id，独立 Registry 可从相同 index/epoch
开始分配；因此不能把该 Eq 用作跨 Instance 身份证明。
`RenderContext::shared_device()` 现在提供共享所有权，Registry/Target 保留同一个
`Arc<Device>`，在构造 bind group 前按 Arc 身份拒绝跨所有权域目标。
接收方重新包装相同 handle 也会被保守拒绝，必须 clone 宿主共享 Arc。
同一输入的修复后回归确认返回 WrongDevice，旧注册和旧像素都保留。

只读审计另发现 Web 把成功呈现的零 draw 帧当启动错误。宿主现按 surface 提交成功清除
启动状态；等待外部图像的合法空帧不再触发错误面板。GPU 测试覆盖零 draw/保留 6 个
CPU indices/实际清屏，Web 分支另经源码复核与 wasm 编译，未单独运行 DOM 交互测试。

开发期编译错误已留存：[Host 生命周期](initial-host-lifetime.txt)、
[async 测试生命周期](initial-test-lifetimes.txt)、[wgpu 29 错误作用域 API](initial-test-error-scope.txt)。
均修正后复验通过。首次独立浏览器构建还发现[随机数 feature 缺失](initial-wasm-randomness.txt)
与[桌面 benchmark 引入 Rayon](initial-wasm-benchmark.txt)，分别在 render 的 wasm 依赖和
非 wasm dev-dependency 条件内修复，不依赖应用 feature 偶然合并。

## 契约与限制

CPU 只持临时 ExternalImageId，不序列化或持有 GPU 资源。每次绘制查当前注册目标，
缺失 ID 跳过对应 draw 且不误采样 atlas。生产者和 UI 使用同一 encoder；Host 获取 surface
成功后才调用生产回调，随后统一提交。已有 SVG 准备仍可能独立提交。

目标为单层、单 mip、单采样、filterable D2。默认 64 图像、256 MiB、最长边 8192，
受设备启用上限约束；同 ID 替换先扣旧再计新，错误保留旧值。
逻辑预算按注册 ID 保守计费，不涵盖调用方留存的旧 Arc、resize 临时重叠和驱动在途资源。
纹理生产者不得在仍被注册/编码引用期间显式 destroy 目标。

像素结论限于 sRGB UI 输出；非 sRGB 输出的既有显式编码后混色策略未在本批改写或外推。
设备丢失后重建整个窗口资源的恢复流程、实际三维视口交互和完整 GPU 工作集预算继续后续批次。

## 主要命令

```bash
cargo test --locked -p render -p eui_winit -p eui -p cell_graphics
cargo test --locked -p render -p eui_winit -- --nocapture
cargo test --locked -p render --target wasm32-unknown-unknown --test external_image_composition
cargo check --locked -p cell_editor -p cell_scene_workbench
cargo check --locked -p cell_editor -p cell_scene_workbench --target wasm32-unknown-unknown
python3 scripts/check_environment.py
python3 scripts/check_docs.py
python3 scripts/workspace_dependencies.py --check
cargo fmt --all -- --check
git diff --check
```

原生运行器将精确测试二进制复制到可执行临时目录并比对后执行；GPU 在本机权限下运行。
浏览器使用匹配锁定 wasm-bindgen 的 runner、ChromeDriver 与 120 秒测试超时。
