# Cell Web P6 实施与验收

日期：2026-10-21。起点：`cell_app`／`a2a39b07`，初始工作区干净。
设计与退出条件见[原计划](cell-player-refactor-plan.md#p6web-wasm-嵌入与项目切换)，
产品用法见[Cell README](../../app/cell/README.md#web-运行入口)。

## 本轮边界

`app/cell/src/shell.rs` 和 `shell/` 拥有唯一 Native／Web 应用壳；原 Native 模块仅保留兼容入口。
运行安装、输入与绘制继续使用已有 Player、RuntimeUiHost、ApplicationRuntimeHost 和 Driver。
浏览器端 `web.rs`／`web/bridge.js` 适配 URL／File 字节、取消、页面状态与同步手势激活。
`eui_winit::run_web_app` 绑定调用方 Canvas，关闭时释放 Host，等待在途初始化退休后才允许重建。

加载仅核验并准备候选，不执行 BeginPlay；`start` 后由共享壳实际安装运行。Stop、换包和 Dispose
取消旧代次，迟到候选没有安装资格。运行数据没有写回作者工程。

项目发布沿正式 Editor CLI 的 Saved 通道，从隔离 QA 工程生成 Web 目标包，不修改 Native 包
的清单。原工程 `/Volumes/App/Cell Projects/EngineLesson.cell` 不作写入验收目标。
本机日志、构建、发布文件、截图和 QA 工程统一位于 `/Volumes/App/codex/cell-player/p6/`。

## 发布样例

正式 `web.raster` 内燃机发布包为 `published/EngineLesson.cellapp`，8,792,272 字节，
57 个资源、905 个块。文件 SHA256 为
`931b22c86ac0e036623777a2c1af9fe0aa40697ed3f9328bc0c18a362ece14fd`，
内容身份为 `blob:6a89576b18adb68e046813069f296e433066c8b1aaa9f2108067f5ca03fc4594`。
正式发布回执为 `logs/publish-web.json`；发布成功不等于浏览器执行通过。

## 验证结果

独立测试 agent 使用 GPT-6.1 Sol／轻度，统一执行构建、自动测试和真实应用操作；开发与审查
agent 不争用构建、桌面或测试缓存。锁定工具链为 Rust 1.99.0，Cargo 使用 `--locked --offline`；
首次为新增的 Cell 直接依赖刷新 lock 元数据，只增加已有 workspace 版本的五个依赖名，未升级版本。

| 检查 | 当前实测 |
| --- | --- |
| Cell／共享 Host 的 Native lib 回归 | Cell 60 通过；eui_winit 74 通过，7 个既有真实 GPU 测试按原声明忽略 |
| Player hosts 完整 lib 回归 | 编译期固定正式 helper 摘要、串行执行，95 通过、26 个既有专项用例忽略 |
| 桥接传输公开入口 | 14 个 Node 原生 Response／ReadableStream 回归通过，不另写校验实现 |
| cell_audio lib 回归 | 8 通过；Web 析构路径另用实际浏览器反复销毁验证 |
| Editor 调用方 | Native 与 wasm32 lib 检查通过 |
| 首次 Trunk web-dev 构建 | 通过，Rust 编译 4 分 25 秒；后续缓存重构建另保留日志 |
| 浏览器载入与启动 | Chrome／BrowserWebGpu，正式 `web.raster` 包经强 ETag 的 206 路径载入；Ready 后真实点击启动至 Running |
| 课件首个交互与播放 | 首次点击“做功 360°”即显示对应说明和曲轴角度；播放后角度、模型和效果持续变化 |
| 宿主暂停与恢复 | 暂停后连续截图保持 268°，继续后画面与角度恢复变化 |
| URL 200／浏览器 File | 均实际载入 Ready；200 路径也重新启动至 Running |
| 错包与恢复 | 三字节坏包被拒绝为 truncated header，之后正确 URL 可恢复 Ready |
| Stop／替换／Dispose | 真实 Stop 回执后内容清空；取消旧加载并拒绝旧结果，同页销毁重建及旧句柄拒绝有独立回执 |
| 自定义 Canvas | 无默认 Canvas 时只安装工厂；自定义 Canvas 实际运行并显示中文和模型；同页第二 Host 明确拒绝 |
| resize／DPR | 宽 1710／DPR 2 与窄 1000／DPR 1 下 Canvas CSS／backing 匹配，窄窗口中 360° 控件可操作 |
| 最终音频销毁 | 修复后真实启动／销毁／重建三轮通过，无新增控制台 warning／error；控制台保留旧候选异常，按时间与产物区分 |
| 相机输入 | 最终音频修复候选中，真实拖拽已转为立体侧视 |
| 人工听声 | 用户分别确认首个浏览器片段与音频析构修复后的最终 1× 片段：声音正常，并能与四个冲程对应 |

Native 冒烟沿参数直达原 Native 发布包，中文／模型可见，实际观察到做功 360°并正常退出。
CUA 读取反馈多次超时，因此没有把该次 Native 首击时延或播放／暂停／恢复标为完成；
短采样显示主线程仍在正常更新／渲染，归一化迁移审查没有发现 Native 运行路径改变，
这些证据不等于已经证明所有延迟均由工具造成。

## 验收中修复的问题

1. 示例 Canvas 被 winit 写入的初始内联宽度固定为 1280 像素。改为父容器明确可用空间、
   Canvas 绝对填充且以 CSS 优先级保留浏览器布局权，实测窗口 resize 和 DPR 后重新交互。
2. 旧 Dispose 等待全局 Host 或向外部发布旧代次状态，会误等新实例／覆盖新页面。
   改为捕获所属 Host 等实际关闭，并在状态发布入口整体拒绝过时代次；八轮重建和加载竞争复测。
3. 旧构建控制台出现 `Cannot close a closed AudioContext`。源码核实锁定的 CPAL 0.18.2
   已在 Stream 析构中关闭 Context；移除 Cell 适配器的第二次 close，先禁用并清索引、再释放
   唯一 Stream。旧异常与最终候选的控制台记录分别保存，不删除旧失败证据。

Player hosts 的首次运行缺少测试专用的编译期 helper 摘要，13 项明确失败；固定正式签名 helper
后并行运行另有 5 项碰到进程级 scalar retention 配额。保留两次原始失败，完整套件按同一生产
限额串行执行后 95 项通过，没有增加授权回退或放宽限额。Cell 基础 lib、Player hosts 与
浏览器实际执行是不同验证层，不相互冒充。

原始构建／测试输出位于任务目录 `logs/`；浏览器截图位于 `screenshots/`，Native 冒烟为
`native-smoke-result.json`。最终源码与网页资产分别封印在 `sealed-source-final.json`、
`web-dist-manifest-final.json`，三轮音频重建为 `logs/browser-audio-three-rounds.json`。
首个听声确认与最终候选的听声项分开记录，不用较早的确认替代最终片段。

最终运行 WASM 为 `cell-8bd7423b88f0074b_bg.wasm`，50,955,910 字节，SHA256 为
`9ab1bec0da5907bac7cc600fbd559d45b675591874f8c19fe88c00ae6721b5d5`。
这是 `web-dev`／opt2／debug0 的功能验收构建，不能当作正式 Release 体积或启动性能结论。
相关 Rust／JS 测试共 251 项通过，33 项既有专项测试按原声明忽略；依赖边界、环境、
fmt、文档和差异检查均由独立测试 agent 收尾。本轮保留 localhost 验收服务器和唯一播放页供体验，
Native 及其它临时实例已退出。完整矩阵和清理回执为 `final-matrix.json`、`final-cleanup.json`。

原作者目录与本轮 QA 的只读逐文件对照显示，只有两项会话锁／心跳不同，作品与保存数据均一致；
E 阶段 QA 与本轮 QA 字节完全一致。对照为 `author-source-comparison.json`，原目录没有写入。

## 平台范围和限制

- 本轮仅光栅渲染，不包含 pathtrace／OIDN，Web 不启动 Native helper。
- URL／File 单包最多 64 MiB；读取过程中检查真实累计字节并支持取消。
- HTTP 206 校验 Content-Range、总长和可用强 ETag，200 仅作预算内整包回退。
  本版不是按资源启动集合进行懒网络读取。
- 每页同时一个 EUI Host，多个独立播放器需 iframe 隔离；不宣称同页多活跃实例。
- Web 音频使用既有共享 AudioDevice 和真实用户手势；设备运行状态和人工听声分别记录。
- 构建时间、包体、CPU 提交与视觉／听觉结果分别报告，不由开发构建推断正式性能指标。
- 验收平台为本机 Chrome／WebGPU，不扩大为 Safari／Firefox、真实跨域服务器、外部函数课件
  或专门 IME／剪贴板验收。示例没有相应控件的能力不能由内燃机截图证明。
- 隐藏标签页尝试时两次实际读取仍为 visible，未取得 hidden 状态证据，不计隐藏恢复通过。
- Dispose 完成表示 VM／音频 owner 与 Host 已退休，不保证 GPU 显存当刻归零；在途提交继续
  按原真实队列完成回执退休。
