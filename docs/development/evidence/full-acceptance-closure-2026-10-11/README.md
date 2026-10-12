# 完整验收收尾记录

2026-10-11，`raytrace`／ca75，基线 `02e70ec2`。本轮接续
[上一轮材质质量关闭证据](../material-quality-closure-2026-10-11/README.md)，另建此批次记录，
不改写上一轮结果。完整构建、浏览器失败、原始像素、wasm、封存 checker 和应用日志保存在
`/Volumes/App/codex/Cell-raytrace-qa/rt6/full-acceptance-closure-01`；此目录只提交小证据。

## 本轮修复范围

1. **Chrome 的 WGSL constant NaN 拒绝。** 实际 Chrome 155 在创建正式 integrator 时报告
   NaN 不能表示为 `f32`。rough PBR coat 的私有 helper 改为有限 `value` 与显式 `failure`，
   错误返回有限零及原 `COAT_NUMERIC`，消费方先读故障。正常表达式和运算顺序不改，存储
   ABI 不改，不用另一个 runtime NaN 绕过校验。[原失败](web-original-nan-failure.json)保留。
2. **Host 满提交槽之后放弃已编码批次。** Host 在调用共享 encoder 的 producer 之前检查
   in-flight 提交准入；等待已有帧退休后再重排，后面的正式 `submit_tracked` 仍检查准入。
   不把 producer 的 completion guard 被丢弃当成功批次，不增加作者采样或修改公平预算。
3. **Web 缺少应用完成唤醒。** Web 与 Native 都安装窗口所属 `HostWaker`，通过
   `ApplicationWork` 事件在应用安全点消费 GPU／准备／公平准入通知。queue 已退休不代表
   应用已消费结果；回调不直接执行作品编辑，不用 continuous redraw 掩盖缺少完成事件。

当前行为合同见 [Web 启动](../../web-startup-and-sites.md)与
[EUI Host 后台控制](../../../../eui_winit/README.md#后台控制与退出)。

## 本轮实际证据与验证范围

| 验证层 | 本轮已确认事实 | 范围说明 |
| --- | --- | --- |
| Web 正式构建 | Trunk、`pathtrace`、锁定依赖构建通过，实际wasm SHA与最终浏览器receipt保存 | 当前Chrome／配置范围 |
| 真实 Chrome 155／WebGPU | 正式Host观察轮三材质128×128／64SPP，全16,384像素min=max=64、invalid／fault=0；移除observer后正式重开同项目的三配方再次64/64 | 逐像素证据来自只读观察轮；最终无observer以实际GUI状态确认 |
| Web 原质量门 | 新／原display ROI MSE=0.03413342895≤0.25，linear ROI最大均值差=0.00016594648≤0.015，通过 | 原checker／ROI／参考／64采样不变 |
| Web 三材质作品能力 | Raster／Trace64、正式GUI SaveProject既有值、销毁页面／WASM后重开、前后包与canonical全字节相同通过 | 没有新作者编辑／Apply声明 |
| Native 数值回归 | 234 行原 sealed joint checker × 两 ABI，各 0 error；原 GPU07 raw／table／parameters 全字节一致；typed finite fault 回归通过 | 不将 Native 数值门外推为浏览器作者验收 |
| 历史兼容门 | 4 场景 × 两 ABI 共 8 对完整 Pixel80，零 ULP 容差通过；原 194-case BSDF 回归通过 | 原参考／门不更新 |
| 应用完整套件 | 最终Host lib：901 passed、0 failed、30 ignored、0 filtered，678.65秒；启用的3个bin test harness均exit0 | 30ignored单列；3个bin harness含0测试，其它feature-gated bins未启用 |
| Host 测试 | wake单元42 passed、2 ignored；显式执行GPU满槽准入与既有incremental retry各1通过 | 初次test-only E0046保留，最终成功不覆盖失败记录 |
| 格式与文档 | 最后wake fmt exit0／空输出，docs553通过、依赖检查通过；既有Scene lib排版本轮修正 | 源码检查与运行验收分别记录 |

本次请求的验收范围均已通过，准确状态与限制见[摘要](summary.json)。不外推为所有浏览器、
其它feature或未执行的门通过。

## Web 原始像素与质量证据的边界

[只读观察摘要](web-sss-observation-summary.json)记录生产管线的真实 GPU readback，
[解码证明](web-sss-readback-proof.json)检查完整 Pixel80：16,384 像素、64 采样、epoch 一致、
invalid／fault 为零。它只观察正式 Host 的缓冲，不创建另一套渲染器或向作品写值。
[独立质量结果](web-sss-quality-observed.json)复用上一轮不可变 checker、固定 7,676 像素
ROI、原 null4096 参考与原门；没有修改相机、光源、作者材质、尺寸、64 SPP、深度32、
seed0、曝光0或关闭降噪。

**从 raw 导出的诊断 PNG 不是应用新增的正式浏览器图像导出入口。** 现有公开 Web 入口
没有完整 Trace 验收报告／PNG／linear 图下载；资源包下载是作者资源导出，不是渲染图。
本次像素证据、界面截图和作者资源包保存重开对照须分别报告，不能互相替代。
observer 捕获的 scope 列表不是 Native CLI 三类 scopes 正式报告；这里只声明观察到的
error／lost 数组为空，不授予未观测的三类 scope 报告通过。

![带只读 observer 的真实 Web SSS 完成画面](web-sss-trace-observed.png)

本截图属于观察轮；下节保存了不带observer的最后运行，观察raw与最终GUI证据不混用。

## Web 保存既有作品与真实重开

三材质均完成实际 Raster 与 Trace64 观察轮，完整计数见
[三材质观察摘要](web-three-material-observed.json)。正式 GUI 导出整个项目资源包后请求
SaveProject，销毁旧页面／WASM，重新载入并通过正式界面打开同一个注册的 IndexedDB
逻辑 Project，再次导出项目包；没有用重新导入 canonical 目录代替重开。

[保存重开证明](web-project-save-reopen-proof.json)、[基线校验](web-project-baseline-check.json)
与[重开校验](web-project-reopen-check.json)确认：10个asset的ID、saved revision、作者正文、
引用、saved images全等，两个object的ID／长度／hash／payload全等；两次27,003字节的整个
压缩资源包都与正式canonical只读导出全字节相同，SHA为
`7612d03c3436d6a7bb8f8543f53be27a43f57e1b638dbd0c0846f65ee288fe34`。
canonical原PR27文件未改，包比较不读取TraceImage，也不将像素图当作品。

**此次只请求保存既有作者值并重开，没有新增作者参数修改或Apply；不把新编辑／Apply加入
本轮待验事项，也不宣称本轮验证了它。** 上一轮Native作者编辑验收记录保持原批次。

![正式重开同一Web项目](web-project-reopen.png)

重开启动较慢，随后ready；启动诊断申请的临时device约10秒后已销毁，变量删除，未改应用。
无observer的最后三配方均在正式重开的原项目完成64/64，状态与截图见
[最终浏览器receipt](web-final-browser-receipt.json)、[最终页面状态](web-final-state.json)。
两只读观察器／startup probe均不存在，ready=true，默认DPR2恢复。

| 最终配方 | 无observer重开后的64采样画面 |
| --- | --- |
| 次表面散射 | [SSS最终图](web-sss-final-64spp.png) |
| 各向异性金属 | [Aniso最终图](web-aniso-final-64spp.png) |
| 布料光泽 | [Cloth最终图](web-cloth-final-64spp.png) |

一次resize／idle黑画面在正常菜单输入后恢复，没有GPU进程reset或runtime error。随后受控
1250×800采样、恢复默认DPR2、后续idle均保持Cloth64，见
[resize检查图](web-cloth-resize-64spp.png)。原因未证明，未宣称修复黑画面根因；原图／日志保留。
[最终控制台](web-final-console.json)保留6条warn：5条vector／UI提交槽backpressure和1条
ResizeObserver warning，无error。没有新增warning-free门，也不隐藏warning。

## Native 门限保持

[Native sealed checker 摘要](native-positive-sealed-checker.json)保留两 ABI 的 234 行、0 error，
原封存 joint oracle 数值窗口、原 GPU07 raw／table／parameters 与实际 SHA；未复制大 raw。
原 joint checker 的相对 radius=1/2048、完整宽度=1/1024，exact zero 仍为零，没有放宽为
旧 product-T 目标。[Native shader 检查](native-shader-checks.json)列出实际运行命令与 exit0。

[Shader 阶段完整应用汇总](app-shader-stage-summary.json)是一轮完整901／30结果，
与最终Host轮明确区分。[最终Host汇总](app-host-final-summary.json)确认完整lib901／0／30／0
以及3个启用bin harness exit0。[源码前](app-host-sourcehash-before.json)／
[源码后](app-host-sourcehash-after.json)摘要相同；初次遗漏的process_frame只补测试impl，
[精确test-only差异](app-host-test-only-delta.json)可复原原始pre-run SHA，生产代码未在该轮
运行间改变。较早材料质量轮曾中断全应用套件的历史状态保持原样，新完整结果只属此批次。

## 边界与保留的失败

最终通过范围为Chrome155.0.8059.39、macOS AppleM4、当前正式build及这三个原保存配方。
早期中间构建曾browser GPU process lost，原证据保留；随后同source异步编译诊断约59.07秒
通过，因果原因仍未确定。最终三观察轮与三无observer轮完成不是browser／driver恢复修复
或cold-cache覆盖证明。慢启动的临时device probe约10秒ready，之后销毁并删除变量，
没有修改应用或改变启动时间门。

6条warn、一次恢复的黑画面及未定因范围按原事实保留。没有把未执行的3个其它feature-gated
bins、30个app ignored、2个Host ignored或全部浏览器授予通过。当前本轮requested gates
完成，提交身份以包含本证据的Git记录为准。
