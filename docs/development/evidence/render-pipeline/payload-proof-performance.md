# Payload 与 batch metadata 证明复用

2026-09-16，macOS 本地测试构建，Rust 1.90.0。项目以 `ProjectAccessMode::ReadOnly` 打开：
`/Volumes/App/Cell Projects/Effects_Reference_Flow_Soft_2026-09-15/projects/Petrol_Engine_Effects.cell`。
没有调用作者写入、save 或 discard。

## 修改与边界

- 封闭 `VerifiedBlob` 必须实际 hash，强持有原始不可变 Arc；更换分配或 `Arc::make_mut` 不继承证明。
- 读取器/producer/cache/outer 链首次 payload hash 由四次降为一次，warm cache 可为零。
- cache 内部两个强引用不重复收费；外部仅保留证明也保持 Raw 分配计费。
- every-load header 授权、最终根/版本检查与当前 descriptor/role 的 Model typed 检查保留。
- Project 读取端口和 canonical decoder 自身的校验不在这次去重范围；hash 不是授权。
- 跨 load 不缓存 typed 结论；primitive fingerprint 不涵盖 skeleton joint count 等全部验证上下文。
- batch 内仅对访问到的 resource 懒建一次借用 metadata 证明，替换原任务队列前释放借用。
- 无共享 cache 的后续旧块仍重新 hash，不把它报告为已优化。

## 定位证据

只读采样发现渐进 `SceneLoadPlan::step_inner` 对同一 Model 的每个 blob 都执行完整
`AssetDocument::validated` 和 `ModelBlobUses` 重建。暖加载的 6245 个测试线程样本中，
5310（约 85%）处于该 metadata 证明构造位置。它不是必须保留的每-role payload typed 扫描。
[采样摘录](payload-proof-profile-excerpt.txt)只用于定位，不用于计算速度提升。

## 最终未采样测量

同一个最终二进制、同一个新建 CPU cache、`previous=None`，连续读取两个完整 FULL 快照。
“首次”指 CPU cache 初始为空；没有清 OS 文件缓存。口径包含 CPU 解码/复用，**不是 GPU 或 GUI 首帧**。

| 指标 | 首次 | 第二次 |
| --- | ---: | ---: |
| 快照耗时 | 7237.40 ms | 1944.47 ms |
| payload 读取 | 502,837,700 B | 0 B |
| cache preparations 累计 | 643 | 643 |

共享 Raw 502,837,700 B，decoded 505,805,820 B，总计 1,008,643,520 B。
两快照的 Raw 与 decoded geometry Arc 相同；最后释放并 clear_unused 后计费归零。
Project revision 93、author revision 7、dirty=true 和 Catalog/Scene 一致性断言均通过。
**1.94 秒仍未达到 0.1 秒**，也不能与 Blender 界面打开时间直接混比。

未修复逐-blob metadata 重建时，同一测试的一次未采样结果为首次 19,292.77 ms、第二次
13,980.10 ms。两次运行可能受并行桌面/构建负载影响，不以它们宣称精确提升倍数。
采样运行的 7.842 秒暖加载不作为性能基准。

最终二进制 SHA-256：`db69370ff3bac2ea4c9458ff8be3edfaeaa5495dcdeee44d9a7c5479482aaaed`。
测试入口：`effect_performance_tests::current_main_scene_shared_cpu_resources --ignored --exact`。

## 回归

- Cache 16、Asset snapshot 19、Scene/progressive 12、sealed proof 3 项通过。
- 覆盖污染 previous、授权撤销、错误身份、同 Blob 不同布局/typed bounds、证明独立保活、
  超额输出在 hash 前拒绝，以及多 blob 同 resource 的 batch metadata 计数。
- Native app 测试构建、`scene_editor`/`cell_3d` Web 库检查通过；未将它们冒充浏览器画面验收。
- [原始验证日志](payload-proof-validation.txt)。实现合同见[共享 CPU 资源](../../../../editor/scene/docs/shared-cpu-resources.md)。
