# RT4k：可选Native导航三阶段诊断

日期2026-10-07，基线`53228bf0`。计量入口为有效ViewportIntent的Orbit／Pan／Zoom，
不读取平台事件；仅临时相机预览，不改变Project作者状态。默认关闭，显式环境变量
`RAYTRACE_NAVIGATION_REPORT`指定新的绝对JSON路径；关闭应用时冻结并原子发布，不覆盖既有文件。

## 实现与边界

[入口审计](native-latency-audit.md)与[独立复核](navigation-review.md)说明现有语义／发布／注册入口。
Host冻结会话seq、已应用Prepared／job／device诊断seq、material tag、epoch fence、完整camera／
实际preview/full配置、ABI、模式、SPP与请求tile；Weak区分owner，只导出seq，不导出内存地址。
只有请求后新epoch且全配置匹配的完整front才能认领，相机A→B→A拒绝旧A帧。
实际低清和正式配置相同时标equivalent，不虚构两次发布。来源、job、材质、配置或模式改变会
取消旧pending，连续请求保留已达阶段并标superseded。无变化另计no_op。

三端点分别是Host观察GPU完整front、真实ExternalImageRegistry更换、同一个UI encoder完成
回调。注册前冻结PresentedView并检查真实Arc变化；Split须实际register_pair。回调只持CPU
owner与token，encoder未提交便丢弃时guard记abandoned。三者均不是显示器／合成器时间。
默认None不取新增Instant／预算／collector锁，不挂回调；原250ms起点与恢复策略、质量、tile、
队列准入、采样／发布和shader／配方均保持。诊断开销仍会影响启用时的Host墙钟。

最多256条固定记录，容量满跳过新诊断并计dropped，不阻塞输入。session／slot generation
防迟到误写；记录NoOp、superseded、cancelled、abandoned、pending、阶段缺失率和完整分母。
pXX仅为本会话留存且达到对应端点的条件成功样本，精确nearest-rank；不能代表所有输入p95。
CPU owner先按实际布局准入，回调clone最后释放后退还，另计固定controller；报告最多4MiB。
本机记录槽1312B×256=335872B，collector含owner/header/path共336158B，不是RSS／driver内存。
导出快照不随后来的回调改写，pending报告complete=false；complete只表示诊断已关闭且无待处理／
截断／矛盾事件，不是渲染／屏幕成功。显式逆序时钟输出clock_qualified=false且不能fake complete。

## 自动验证

- [最终CPU](arena-cpu-03.log)：133通过、10项硬件用例默认忽略。其中新collector10项，
  controller2项覆盖完整配置、旧epoch、弱owner；collector另覆盖256cap、回调保活预算、
  关闭与原子新文件、不同时钟、重复／迟到及Full完成后正常Preview回调。
- [最终实际GPU3](navigation-controller-gpu-03.log)：Apple M4／Metal exact8，使用实际App pump、
  encode_gpu_frame和Registry；完整发布、注册、同encoder完成分离，未提交guard abandoned，
  Raster注册N/A，A→B→A／material／真实ABI job替换以及SPP／tile变更失效；
  诊断开关在同来源／seed／语义输入下Raw／guides／samples逐bit一致。
- [Native构建](native-ready-build.log)、[Arena wasm](arena-wasm-final.log)通过。只增加Native Host，
  没有新增Core时钟、作者字段或依赖；wasm编译不证明浏览器实际运行。

复核发现遗漏requested tile／target SPP身份，已补configuration_changed并加GPU回归；
collector显式snapshot时钟与Full/Preview回调乱序也补回归，不宣称已确认自然Native乱序缺陷。
[初次CPU失败](arena-cpu-final.log)是测试按克隆前PathBuf容量预期预算，实际clone缩容；
改为实际moved path精确布局，保活和退款门槛保持。[第二次失败](arena-cpu-02.log)为新时钟测试
同时持六份约337KiB快照导致默认2MiB测试栈SIGABRT；改为inline(never)小helper每次一份，
没有调大栈／超时、没有新增未记账heap，也不缩减256cap。[单项](collector-clock-stack-fixed.log)
与[collector全套](collector-cpu-stack-fixed.log)及最终fullCPU均通过。生产getter返回较大owned
快照，多个并存／深调用栈仍需调用方控制，不把测试栈失败误报为已确认Native崩溃。

## 实际窗口与回放

[应用身份](native-identity.json)：on/off包使用同一冻结binary；本段实际操作on包。
Computer Use真实窗口自动加载Rover／Aristea，固定Raw、512²16SPP、6反弹、Counter、8槽，
[初始画面](native-initial.png)。执行两段Orbit、一次滚轮缩放，切Split后从左侧视口再Orbit；
[缩放后画面](native-step-3.png)和[分屏](native-split.png)证明姿态改变及完整采样。
本段未实际操作Pan；全部三种意图的接线与配置匹配在源码/CPU层检查，不能冒充全窗口轨迹覆盖。

关闭窗口后[实际报告](native-navigation-report.json)成功原子输出，closed/complete/valid/
clock_qualified=true，未截断，inconsistent0，late1。4次工具动作实际产生5个语义请求：
4完成、1被后续输入取代，无pending／取消／abandoned。preview5/5发布与注册、4/5 timely回调；
full4/5三端点达到。该小样本preview发布p95约146.9ms、注册147.1ms、UI命令回调219.7ms；
full各约516.8／516.8／583.1ms，均为条件达到端点样本，不证明整体GUI响应达标。
[分析](native-analysis.json)含完整分母，不能从截图／工具返回耗时制造屏幕p95。

原生SavePanel导出[最终PNG](native-navigation-final.png)及[配方](native-navigation-final-recipe.json)，
新headless严格回放[日志](replay.log)／[报告](replay-performance.json)，[逐字节证明](replay-proof.json)
确认PNG与[回放配方](replay-recipe.json)完全相同。未改变采样输入或颜色输出。

完整生成物与应用包在`/Volumes/App/codex/Cell-raytrace-qa/rt4k/`。
250ms跨窗使低清从未应用是源码可达时序，当前窗口样本没有证明它是卡顿根因，本段不改变策略。
无真实screen timestamp／物理device loss／浏览器GPU／跨平台性能保证；RT3剩余、RT4其余及RT5–RT9继续。
