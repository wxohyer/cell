# R13：设备上传服务与 Host 帧额度

2026-09-16，Rust 1.90.0，macOS / Apple M4 / Metal。整理基线为`8c0e12b`。
下面的测试来自该集成工作树中的R13未提交改动及并行调用方，不是纯HEAD构建；
本提交只收录上传、帧预算、typed adoption、Host及合同，应用调用方由后续集成提交衔接。

## 已验证边界

- 同物理键single-flight；每消费者独立工作集，destination只在最后复制fence完成后发布Ready。
- 超过帧额度的buffer/texture拆分上传，宽纹理行可分列，staging行填充也收费。
- 取消、关闭、失败准入、aging、inflight保活与typed pool adoption不重复收费。
- 共享服务只缓存成功初始化；临时消费者预算失败可重试，服务不反向拥有设备域。
- packed/sort/scratch内存许可共用scheduler的CPU限额，克隆不重复收费，最后owner释放。
- 全部可见producer共享CPU/动态上传额度；Host只pump一次，保护队列份额及呈现槽。
- 完成世代覆盖其它producer先行收割；暂停/遮挡继续退休，零进展不忙循环。
- 回读ticket跨重建唯一；Host成功提交后才订阅portable signal，早完成也只通知一次。
  queue-done与实际map通知分开；未提交任务由caller guard标abandoned。

## 命令与结果

构建使用`CARGO_TARGET_DIR=/Volumes/App/Cell/target`及`--locked`。
测试二进制复制到`/private/tmp`后执行，防止其它构建覆盖；GPU测试在允许访问真实Metal的环境运行。

| 入口 | 结果 | 原始记录 |
| --- | --- | --- |
| `cargo test --locked -p eui_winit --lib --no-run`；对应binary `--nocapture` | Native构建；26/26 | [构建](r13-host-resource-build.txt)、[Host](r13-host-resource-tests.txt) |
| render lib binary `core::frame_resources::tests --nocapture` | 8/8 | [帧预算及signal](r13-frame-resource-tests.txt) |
| render lib binary `core::upload_scheduler::tests --nocapture` | CPU 5/5；7项GPU默认ignored | [CPU](r13-upload-cpu.txt) |
| render lib binary `core::upload_scheduler::tests --ignored --test-threads=1 --nocapture` | Metal 7/7 | [GPU](r13-upload-metal.txt) |
| `cargo check --locked -p eui_winit --lib --target wasm32-unknown-unknown` | 通过，覆盖render依赖与Host | [Web编译](r13-host-resource-wasm.txt) |

最终Host二进制SHA-256：`cd6ada354ef878905df0f710f653d0f8b9fd9db35354fe8afd6319bde0a25b66`。
最终frame/scheduler CPU测试二进制SHA-256：`245f7062193e35e00aa753bde54d22a0c21a3987deb6fdb3a85f478610a34aaf`。
Metal scheduler记录在最终FrameResource signal补充前执行；该补充由之后的Host26、frame8和Web检查覆盖。
UNIFORM大buffer前缀绑定的具体使用由Gaussian调用方另验，不把usage当作整个buffer的绑定范围。

## 验证限制

这里的wasm证据是编译，不是浏览器执行。Host策略单测不等于实际窗口/缩略图交互验收；
Cell内燃机场景、运行暂停/停止和最终画面由主集成任务单列。
CPU字节额度只限定已接入的打包量；UI mesh/atlas与未迁移入口独立，不声称全部上传或CPU时间已受限。
DeviceBudget是逻辑驻留账本，不是驱动显存读数。

环境检查的工具链、锁定metadata及本次EUI五个字体均满足；simsun为10,499,104 B。
全库检查另有135个Arena/历史证据等LFS对象未实体化，因此没有报告全库环境检查通过。

合同见[分帧资源上传](../../../../render/docs/frame-resource-uploads.md)和
[EUI Host](../../../../eui_winit/README.md#资源准备上传与回读)。

整理时限定Rust路径的`rustfmt --check`和暂存`diff --check`通过；
[全库文档检查](r13-resource-doc-check.txt)通过，295个Markdown文件。
