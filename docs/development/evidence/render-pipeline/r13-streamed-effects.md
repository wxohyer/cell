# R13：特效正式帧预算与分块上传

2026-09-16，Rust 1.90.0，macOS / Apple M4 / Metal。整理基线`8c0e12b`。
验证来自R13 dirty集成工作树，含core上传服务及并行调用方，不是纯HEAD测试。
应用调用方改用预算接口和实际Cell项目验收由主集成任务另外提交/记录。

## 实现和接受语义

`prepare_managed_with_budget`消费共享帧预算，返回完整Prepared或Pending(None)。
静态源通过设备scheduler分块，纹理与已完成Static资源共池；proxy增量打包并共享CPU许可。
相机、排序、实例仍按视图冻结，创建前先预留准确动态字节。
合法输入的资源全部Ready才接受新sample；坏资源按实例隔离并报告warning。
时间/视角变动不重启相同内容上传。None时保留旧机械、FX、相机和时间组合，不能混叠不同样本。
旧同步入口保留兼容并明确不属于Host速率预算证明。

## 实际GPU回归

构建：`CARGO_TARGET_DIR=/Volumes/App/Cell/target cargo test --locked -p render --lib --test effects_gpu --no-run`。
复制测试binary后执行`--test-threads=1 --nocapture`；[构建记录](r13-fx-streamed-build.txt)、
[Metal结果](r13-fx-streamed-metal.txt)。**8/8通过，0.87秒**；该总耗时包含初始化和回读，不能换算为实时FPS。

新增三项验证：

- 64×64 canonical atlas大于单帧1024 B额度，每次staging均不越界；双视图合计只打包104 B quad，
  一次纹理/几何有效载荷上传，最终进入Static同一TexturePool。接受后packed CPU许可归零。
- Warm sample本帧动态余额不足返回None，尚未创建新冻结buffers；下帧可接受。
  超过整帧cap明确失败。坏atlas不会阻断另一个合法实例。
- plain来源的消费者可独立取消，另一个仍完成；未提交destination释放，旧帧pins阻止提前驱逐。
  packed quad/cylinder/model三个代理的真实像素与原同步路径一致。

原有HDR/depth/atlas/sort、纹理共享、规范身份拒绝、auxiliary惰性/预算回归也在这8项中执行。
最终FX测试binary SHA-256：`ece00df4a96e8615033363cf05956f53ae00a7b479fcf9f02828f057ffbb9574`。

## Web与限制

`cargo check --locked -p render --test effects_gpu --target wasm32-unknown-unknown`
[通过](r13-fx-streamed-wasm.txt)，含同一异步测试体；没有将编译称为浏览器实际执行。
Host及共享队列的独立验证见[R13上传/Host](r13-upload-host.md)。
本阶段没有声称流体模拟、透明物体/高斯的全局OIT，或所有CPU验证已按时间分片。
完整作者身份/权限仍由资源快照宿主负责；GPU缓存命中不能替代授权。
真实内燃机的运行、暂停、停止、预览与画质验收另由应用集成记录。
