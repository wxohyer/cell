# 冷恢复代码整理与峰值内存优化

## 基线与目标

本轮固定基线为 `8790c6ad82d653eb766f2b59cd8eb322b983b771`，其
[CI 41825254361](https://github.com/wxohyer/cell/actions/runs/41825254361)已完成正式
100／600／800 全部四阶段冷开、独立重建 600／800 后复跑、228 项 Native 回归、
16 项真实 Chrome 测试及 wasm 检查。与更早版本的同输入对照证明打开耗时和 CPU
改善，但 800 档峰值 RSS 略升，不能据局部分配减少认定峰值内存已经改善。

`refactor/cold-open-memory-20261104` 同时处理代码可读性和真实峰值内存：减少重复
实现，按职责拆出状态验证，在完整校验后的最后使用点结束临时所有权。本文在本轮
验证前固定改动与验收范围；候选是否通过及 RSS 变化以该候选自身 CI 和原始收据为准。

## 代码职责

| 位置 | 职责与整理范围 |
| --- | --- |
| [Desktop Storage](../../storage/src/desktop.rs) | 同步共用打开文件与同一 FD 的 metadata 获取，保留各调用点的路径检查、取消和长度判定顺序 |
| [Web Storage](../../storage/src/web.rs) | 共用文件值、目录和缺失的判定，避免为只判断目录的调用构造无用 metadata |
| [Hybrid Storage](../../storage/src/web_hybrid.rs) | OPFS 父路径按原顺序直接迭代，去掉临时组件 Vec；Content 的权威与 fallback 顺序保持 |
| [历史账本](../../project/src/reference_format/history_ledger.rs) | 共用 Fact 校验、最终 Value 构造和计数更新，保留不同入口的错误文字、预付和原子替换顺序 |
| [账本 stepper](../../project/src/reference_format/history_ledger/stepper.rs) | 调用相同同步规则，保留需要跨步骤存活的拥有所有权的计划 |
| [冷恢复入口](../../project/src/reference_format/load.rs) | 保留 Image／Entry 解析、WAL 顺序恢复及最终会话装配 |
| [StateRoot 验证](../../project/src/reference_format/load_state.rs) | 从原 load 文件移动三个状态验证函数，保留私有调用路径和原受控 Future，不增加异步包装 |

同步 Runtime 和 Save 的账本 transition 改为借用原事实数组，避免仅为遍历复制整份
计划；原预算预收保持。可续接 admission 仍须持有自己的计划，不能视作旧版删除。

## 临时数据的存活范围

释放点都位于原最后使用之后，不提前跳过完整正文、当前权限、身份或来源校验：

- Full 正文的临时 canonical 编码完成长度及 hash 比较后，只保留已计算的长度，
  在 typed root 解码前释放正文，减少两份大对象同时存活。
- exact 历史／当前正文完整比较后释放当前临时编码；旧编码仍按原资格用于 Saved
  acted proof 移交，不能提前丢弃或变成跨作业缓存。
- 每个 StateRoot 的物理目录、Saved 读取缓存等在原最后一次相关读取后结束所有权。
  EntryReuse 仍留到后续回执读取完成后的当前规则复核；账本、完整闭包及输出状态
  保留到各自的验证完成点。
- 完整逆向 WAL 链先照常验收，再从 Vec 尾部借用最旧帧，完成回放后 pop。顺序仍为
  旧到新，避免让已处理帧存活到打开结束，也不把拥有正文的帧移进跨 await 的局部变量。
- 最终 Saved 和历史已拥有需要的不可变根后，释放验证期载体，再构造运行态历史
  投影；投影确认完毕后释放临时对象批。

所有释放都只改变真实对象的存活范围，不退回 Stage／Resident 已消费费用，不重置
原总作业预算。预算余额、allocator 分配请求和 OS 峰值 RSS 是不同指标。

## 清理与保留的依据

删除的是合并到共同入口的重复实现、只为判断目录而构造的 metadata，以及不再需要
的临时容器和复制。原测试名称与断言保持，失败记录继续作为历史证据。

默认 Storage 条件读取用于已有同步／异步后端兼容；Hybrid fallback 用于当前 OPFS
缺失或 stamp 失配；独立 Saved 证明、当前权限复核和错误分支仍属生产路径。这些
代码都有现行职责，不因名字含有 fallback 或 legacy 而删除。

本轮不改变当前 Reference 格式、API 权威边界和领域扩展方式；类型无关规则继续遵守
[存储解耦契约](../architecture/storage-type-independence-contract.md)和
[项目内存权威契约](../architecture/project-memory-persistence-contract.md)。

## 验收

[冷开 workflow](../../.github/workflows/cold-open-convergence.yml)绑定本轮分支，比较
基线改为完整 `8790c6a` SHA。原 S0 harness、比较脚本、精确测试清单、预算和超时
保持；先执行整个变更集的固定工具链 rustfmt，再进行实际构建和回归。

候选须独立完成基线的 20 个生命周期冷子进程、228 项 Native 回归、16 项真实 Chrome
及 wasm；600／800 同输入 ABBA BAAB 各跑 8 次，两个版本各 4 次。另保留原格式、
预算、文档和测试脚本门。语义通过不自动等于峰值内存优化成功：需独立报告实际
`open_ms`、逐次 user＋system CPU 时间与峰值 RSS 的中位数及全部样本。

比较命令和证据格式沿用[性能对照说明](blueprint-cold-open-performance.md)，将其中
基线 SHA 替换为本轮的 `8790c6ad82d653eb766f2b59cd8eb322b983b771`，候选设为本轮
已提交的完整 SHA。CPU／RSS 覆盖整个新子进程，包括完整正文核对及退出；OS 页缓存
未控制，不构成冷磁盘、GUI 或 600／800 浏览器性能证明。
