# Web 启动与 Sites 发布

## 本地运行

从仓库根目录确认环境（包括 LFS）后启动：

```bash
python3 scripts/check_environment.py
cd app/cell_editor
NO_COLOR=true trunk serve --address 127.0.0.1 --port 8080
```

访问 `http://127.0.0.1:8080/`。Trunk 配置锁定依赖并显式监听共享模块及 `vendor/wgpu`；
修改 render 着色器、eui_winit 或本地wgpu源码会重新构建，build选项保持。
需要示例工程时增加 `--features scene-demo`，访问 `http://127.0.0.1:8080/?cell-scene-demo=create`；每次带此参数都会创建新示例工程。

## 光追与真实浏览器验收

正式光追是可选 `pathtrace` feature；普通 Web 启动不自动包含它。验收构建应沿正式
`app/cell_editor`／Trunk 入口，保持锁定 Cargo 依赖；本机受控 dist、Cargo cache、日志、
截图和 QA 下载统一放在 `/Volumes/App/codex` 的本任务子目录，避免把运行生成物加入源码。

Web 与 Native 都在初始化后安装窗口所属 `HostWaker`，完成通知通过 `ApplicationWork`
在应用安全点消费。GPU queue 退休、已编码、已提交与完整配方采样完成是不同状态；Host
满 in-flight 槽时先延迟 producer 编码，等待完成通知重排，最终提交仍执行资源准入校验。
详见 [EUI Host 合同](../../eui_winit/README.md#后台控制与退出)。

浏览器验收按本次授权范围实际确认正式配方、光栅画面、采样到达目标、保存既有作品和
IndexedDB 项目关闭重开；Native 或 wasm 编译不能授予这些结果。Web 的正式保存走共享 ProjectSession，
资源包下载提供作者资源对照，不能将下载按钮点击或渲染截图当作作者持久化证明。

当前公开 Web 接口尚没有完整 Trace 验收报告和 PNG／linear 图下载出口。只读诊断观察
生产 GPU readback 可以独立检查逐像素计数／invalid／fault 和原质量门，但从 raw 导出的
PNG 必须注明诊断来源，不能冒充应用新增正式导出功能。移除观察器后的界面运行也应单列。

2026-10-11 的真实 Chrome 155 验收发现 constant NaN 的 WGSL 创建失败、Host 已编码批次
在提交槽满时被放弃，以及 Web 缺应用完成唤醒；本轮修复和各层准确状态见
[完整验收收尾证据](evidence/full-acceptance-closure-2026-10-11/README.md)。该批次当前的
观察轮三材质 Raster／Trace64 与 SSS 原质量门通过，保存既有作品、销毁页面后同项目
重开及正式导出包完整比较通过，删除观察器后同一项目的三配方再次完成64/64。
本轮没有新参数编辑／Apply，也没有新增正式导出能力。范围限定Chrome155.0.8059.39／
macOS AppleM4及这三个保存配方；6条warn、一次输入后恢复的resize黑画面和早期中间构建
GPU process lost原证据保留，原因未确定，不宣称driver恢复修复或cold-cache／全部浏览器
覆盖。旧启动故障与旧线上发布记录保留其原日期和范围。

## Resize与首次管线准备后续（2026-10-12）

当前Web Trace采用同版本wgpu30.0.1的正式异步管线构造，结果进入原PipelineCache／Pool，
未解析时保留真实Preparing，不用预热后sync或第二renderer替代；Native路径保持。
配方、WGSL、layout、原采样／质量门保持，缓存key／domain／source及取消、预算合同见
[共享设备资源](../../render/docs/ui-device-resources.md#web-trace-管线准备)。

新的浏览器profile首次正式SSS64与原质量门观察轮已通过，但OS／driver缓存没有清空，
不称绝对hardware-cold。无observer新profile首次SSS64及指定Host整合回归已通过。Resize方面，默认截图路径标称第0ms黑图随后17ms恢复，但工具会二次重置尺寸；不重置viewport的
CDP pre-defer矩阵24帧都nonuniform，不能把工具capture黑认定为普通生产resize根因。
最终defer的CDP与默认工具两个24帧矩阵都nonuniform、无RO／GPUerror／loss；CDP每case
仅1次configure并在RAF内。再加无observer CDP24帧，总72抽样帧未见纯黑；同key第二Job实际新增64readback而pipeline
仍1。有限抽样不授予每个硬件帧或历史根因证明，错误epoch等待和60秒自动化超时保留，
后续成功不宣称通过未定义性能门。

分层证据和明确范围见[2026-10-12验收记录](evidence/web-resize-cold-closure-2026-10-12/README.md)。
历史2026-10-11结果保持其原范围；旧名为black的PNG实际捕获时已经恢复，不作为黑帧
同步快照，新批次明确补充这个用途澄清。

## 三材质首用与Preparing生命周期（2026-10-12）

`d93a9f02`后的纯验收批次在三个独立新profile分别完成Aniso／Cloth／SSS first64，正确
source／key、完整Pixel80／invalidfault0与SSS原quality门通过。Aniso和Cloth在同域同
Compact4编译key，SSS为不同Solid key；canonical Aniso／Cloth没有独立图片误差阈值，
不套SSS门或把旧受控plane数值目标搬给cube。

真实GUI Preparing取消输入早于Native Promise resolve，旧结果排空后与返回仍无采样；
明确再次点击才重新开始。两类准备切换的目的新构造实际在旧settle之后，所以不宣称
实测same-Promise join或liveFIFO入队；源规则、UIclick、新请求和native编译时刻分开。
未手动取消文档返回后合法重请求，与已取消返回保持取消区分。普通无observerGUI也复演
取消／返回／两材质切换及最后64，partial60/64文件保留不授passed。

准确证据见[本轮生命周期验收](evidence/web-material-lifecycle-2026-10-12/README.md)。
0Trace buffer／dispatch／readback不能证明physical pipeline内存退款，后端Drop no-op；
Cell对象／预算顺序与driver物理内存分开。没有生产源码或lock变更，不为验收重复跑full901，
旧Native／数学／质量结果保持其原stage，不伪装本轮重跑。范围仍限当前Chrome／M4／
原Compact4配方；新profile不证明OSdriver缓存全清，没有新增作者参数写入或图片门。

## 同Promise与单项FIFO的Browser集成（2026-10-12）

当前App仍global single-active qualified Recipe，两个文档可见不等于两个wanted；不为
制造GUI并发修改来源／作者架构。本轮真实Browser集成沿readonly Project Core／原factory、
同正式DeviceResources／Pool／RenderJob，以一个正常resolved Promise微任务让worker
开始后同步请求B／C，不延迟native Promise、不用callback制造请求，也不另建renderer。

samekey实际Creation／WaitingJoin同state、不同interest、1个Native call、同Ready resource；
distinctkey实际oneactive＋onequeued，len0→1，Take精确同C state、len1→0后才Native C。
这是renderer Browser depth1范围，不授GUI并发或>2竞争FIFO。五份linearRGBA32le与前轮
firstdecode exact，SSS原.25／.015门保持，不称本轮完整Pixel80历史门重跑。

测试两freshprofile分别1passed／0failed／1filtered；正常production Trunk与single-active
GUI原SSS128²64另验通过，无testReport／observer、默认DEBUGoff。正常console0error2条原
warning，测试runnerfavicon404／deprecated init／unreachable保留，不宣称0console。
细节见[真实共享／排队验收](../evidence/web-shared-promise-queue-2026-10-12/README.md)。
旧三材质GUI切换没有直接same-Promise join的批次结论不回写成本轮renderer集成结果。

## 三个等待项的真实FIFO集成（2026-10-12）

接续同Promise／depth1验收，本轮仅扩wasm测试：三个原saved Core项目171／110／53文件、
PR27／19／7，经原freeze／factory形成Compact4 keys10／1／2／8；配方和production源码／
Cargo／lock保持。真实同domain一个active与三个waiting，两轮push10→1→2→8及10→8→2→1，
精确Take／Native调用都按对应顺序，两个same-key join不增producer项。独立serial与两FIFO、
原shared／queued回归五个fresh-profile case均1passed／0failed／4filtered。

三新轮共15份linearRGBA32le，独立FIFO对serial共10对全部字节相同；9份Advanced输出与
旧accepted raw相同，老两用例另5份也相同。三SSS原7676ROI门仍ratio≤.25／mean≤.015，
实测.03413342895／.00016594648全部通过；不是fullPixel80或Native／901本轮重跑。
测试helper将跨Reader已持有上界送原budget预准入，最终保守297,548,377字节＜512MiB，
不代表driver／browser总RSS。真实GUI仍single-active；四key／depth3两顺序不授更多竞争规模。

来源、原尺寸／SPP、console的favicon404＋两条既有warning、时序与复现入口见
[多等待项FIFO验收](../evidence/web-multi-fifo-2026-10-12/README.md)。旧GUI／Native历史保持，
不将ReadyLease poll顺序当Native执行顺序，也不插compiler延迟或替换原Promise。

## 多等待FIFO取消与重启（2026-10-12）

仅扩wasm测试，原334文件／配方／production Render／App启动／Cargo／锁保持。真实Browser
四新场景通过：中间Coat原票Take后skip、Idle显式fresh重启；全取消原active自然settle与
queued排空；drain前四WaitingJoin旧state救活原producer；drain后换序四freshCreation新票、
head3继续至6。四new＋五old回归九个fresh-profile均1passed／0failed／8filtered。

三恢复case共15份linearRGBA32le对本轮与前轮serial全字节相同，三SSS原7676ROI／.25／.015
门保持且通过；全取消raw0不授图片门。all drain Cell ledger res0／physical0但old consumer6
仍held，不能写成driver free。保留60秒host观察未取得report的attempt，后续新profile实际
通过；source prepare／Job原240秒预算不变。public cancel结果不扩Drop／device-loss／GUI并发，
历史Native／App901／Pixel80与作者验收不假称重跑。
详见[取消／重启证据](../evidence/web-fifo-cancel-2026-10-12/README.md)。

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
