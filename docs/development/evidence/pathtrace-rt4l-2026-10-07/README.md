# RT4l：重复导航与跨窗退役回归

日期2026-10-07，基线`27a6249f`，Apple M4／Metal。本轮源码变化仅在Native controller的
`cfg(test)`内；[独立数据复核](verification.json)确认生产部分逐字节不变。
不修改250ms恢复窗口、默认Compact4、质量、调度、shader或作者作品。

## 固定语义轨迹

[计划](fixed-trajectory/plan.json)、[完整结果](fixed-trajectory/summary.json)记录六个Orbit／Pan／Zoom
语义意图，Compact4／Extended8各重复三次，共36请求。Cornell透视相机、256²、Raw16SPP、
seed81、六次反弹、请求tile262144；实际启用8槽设备，共用暖管线但每轮新作业和UI。
每轮先完成并真实注册／GPU resolve初始图，再开始诊断。正式App pump、encode_gpu_frame、
ExternalImageRegistry和对应GPU命令完成路径均执行；无Window／surface，驱动每帧阻塞poll，
测试encoder包含producer resolve，不含UI mesh pass；不能视作真实窗口调度或显示器延迟。

| ABI | 请求／每阶段到达 | preview发布／注册／UI回调p95 ms | full发布／注册／UI回调p95 ms |
| --- | --- | --- | --- |
| Compact4 | 18／18 | 18.424／18.554／20.668 | 644.183／644.879／738.546 |
| Extended8 | 18／18 | 10.830／10.950／12.677 | 463.056／463.172／510.195 |

三端点是Host观察完整front、真实Registry Arc更换、相应UI encoder的GPU完成回调。
full表示第一张正式分辨率／反弹配置完整帧，不要求已经16SPP。随后单独等到Raw16SPP检查点，
36个检查点对应的camera／settings及RGBA、albedo、normal、samples字节SHA一致，全部像素16SPP、
无invalid samples。它证明同输入输出等价，不证明物理正确性。p95为条件到达样本nearest-rank；
仅一条轨迹、三重复，不能推成全部GUI输入p95、纯GPU性能或总体收益。
每意图完成16SPP后才继续，未模拟突发连续输入；固定四→八运行顺序也未随机化。
每ABI18样本的nearest-rank p95／p99均等于最大值；[只读复核](navigation-review.md)保留这些限制。

## 跨250ms两条机制路径

[证据](controlled-cross-window/mechanism.evidence.json)和
[诊断](controlled-cross-window/mechanism.navigation.json)使用真实提交与Core pending状态，
但显式把Host `last_navigation`回拨251ms。没有修改GPU完成guard／metadata；不是自然GPU耗时样本。

1. 旧视角采样已提交、尚未被App退役时接受新导航；恢复时窗口已过，正式配置直接应用，
   该请求没有低清preview三个端点，full完成。
2. 低清完整copy已实际编码完成、尚未交换front时窗口到期；pump先退役并发布低清front，
   再重置正式配置，preview与full三个端点都完成。

因此“超过窗口必丢低清”不成立；第一条验证可跳过低清的机制，不能归因实际窗口卡顿。
现有自然轨迹没有预览缺失证据，保持默认策略。

## 实际窗口

锁屏解除后Computer Use运行两个独立应用；[二进制身份](native-identity.json)相同SHA，
对应M44已构建的生产代码，本轮仅增测试，未重新构建GUI。Rover／Aristea、Raw512²16SPP、
六反弹、tile262144、纹理512、独立随机／高光压缩；四槽与显式八槽各执行同一组四次左拖、
两次滚轮，每次等到16SPP再继续。报告逐项kind、preview/full相机位／settings／size、模式、
tile与SPP完全一致。窗口没有Pan轨迹；无窗口固定轨迹另覆盖Pan。

| ABI | 请求／完成 | preview发布／注册／UI回调p95 ms | full发布／注册／UI回调p95 ms |
| --- | --- | --- | --- |
| Compact4 | 6／6 | 235.333／235.552／249.889 | 661.758／662.137／761.226 |
| Extended8 | 6／6 | 166.600／166.808／175.642 | 516.460／516.663／582.523 |

[四槽报告](native-compact-report.json)与[八槽报告](native-extended-report.json)均valid／complete／
clock_qualified，无截断、superseded或阶段缺失。n6的p95等于最大值；不作总体性能保证，
也不与Cornell无窗口矩阵直接比较绝对时间。本轮未新导出PNG／配方；
[M44真实导航后的严格回放](../pathtrace-rt4k-2026-10-07/README.md)属于前轮证据。

![Compact4最终16SPP窗口](compact-complete.png)

![Extended8最终16SPP窗口](extended-complete.png)

两张实际窗口均显示16/16、模型完整可见，低SPP Raw颗粒仍明显；静态截图不能证明无闪烁或撕裂。
AX状态分别见[四槽](compact-complete.txt)、[八槽](extended-complete.txt)。

## 验证与复现

- [CPU](arena-cpu.log)：133通过、0失败、12项硬件测试默认忽略。
- [新增实际Metal两项](controller-gpu-01.log)：2通过；固定轨迹与受控跨窗退役均执行。
- [测试编译](controller-build-02.log)、[环境／LFS](environment.log)通过。
- 当前仅测试代码和文档变更；Native生产构建／wasm检查沿用M44，未宣称本轮重新执行。
- 原始报告及文件哈希见[清单](artifact-sha256.json)。可控生成物都在
  `/Volumes/App/codex/Cell-raytrace-qa/rt4l/`；专用构建缓存沿用`/Volumes/App/codex/Cell-RT3e-QA/cargo-target`。

从仓库根运行，使用锁定工具链和现有依赖：

```bash
export CARGO_TARGET_DIR=/Volumes/App/codex/Cell-RT3e-QA/cargo-target
export CARGO_INCREMENTAL=0
export CARGO_PROFILE_DEV_DEBUG=0
export CARGO_PROFILE_TEST_DEBUG=0
export TMPDIR=/Volumes/App/codex/Cell-raytrace-qa/rt4l/tmp
cargo test --locked --manifest-path arena/raytrace/Cargo.toml --lib
cargo test --locked --manifest-path arena/raytrace/Cargo.toml --lib native_navigation_m45_ -- --ignored --test-threads=1 --nocapture
```

第二命令必须实际Metal设备，串行运行；输出目录唯一新建，不覆盖原始报告。
导航计量仍默认关闭；窗口复现需要启动前给`RAYTRACE_NAVIGATION_REPORT`新的绝对JSON路径。
本轮验证完成，不表示RT3／RT4其余压缩、refit或RT5–RT9全部完成。
