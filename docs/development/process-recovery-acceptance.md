# 实际旧程序与进程终止验收

2026-09-06，macOS arm64。[结果](evidence/recovery/process-recovery.json)与
[构建身份](evidence/recovery/builds.json)记录二进制摘要、原始错误和各断点恢复状态。
生产源码基线为 b06927d，验收探针只调用公共接口，不增加生产故障钩子。

| 程序 | 原始源码 | 实测 |
| --- | --- | --- |
| v1 | 10f5d5f | 打开自己的 v1 夹具；拒绝固定 Catalog 屏障及最终新格式 |
| Head 2 | 14b31ab | 打开 Head 2/Session 2；拒绝作者身份 epoch 3 |
| Head 3 | 18852e0 | 打开 Head 3/Session 2；拒绝草稿引用屏障和最终 Head 4 |

旧程序使用同一历史 compatibility_probe 调用真实 DesktopProjectSession::open(Writable)，
保留各版本原始生产源码。v1 没有受 Git 管理的 Cargo.lock，因此离线生成锁文件后构建，
摘要已记录；这不是复现当年的发布二进制。其它两个版本使用其受管锁文件。
正向对照避免把错误版本的二进制、租约冲突或启动失败误认为格式门禁通过。

9 个断点由实际 DesktopFsStorage 完成指定操作后暂停，监督脚本发送 SIGKILL：

- v1 安装固定 Catalog 屏障、发布新 Head；
- 草稿升级暂存意图、Head 4 格式屏障、Session 3 引用 Head；
- 普通保存安装 Content、发布 Head、写归档、移除活动日志。

每个原始工程保留被杀进程的真实租约，由新程序重开、回收死进程租约并恢复。旧格式门禁在
另一个副本验证，移除副本租约以排除不同版本租约解析的干扰；拒绝前后逐文件摘要一致。
Head 4 前的纯暂存阶段仍允许旧 Head 3 程序打开，安装屏障后才拒绝，这是设计约定。
v1 在最早固定屏障处以缺少 Catalog 字段的格式解析错误拒绝，最终以版本错误拒绝。

草稿升级保留 saved baseline、dirty draft、dirty 标记和文档版本。保存中断后恢复为完整
新保存版本，clean 草稿与 Content 一致；第二次恢复不修改持久数据。
13 项记录包括 4 个正向/版本门禁对照和 9 个强杀恢复场景。

这些证据证明进程终止恢复，不等同于掉电、存储设备缓存失效或 Windows 执行。
Head 2/3 夹具使用历史元数据真实结构和独立 saved/dirty 字节；UI/Blueprint 身份转换本身
另由领域集成与逐边界故障测试覆盖，不能把本探针说成旧编辑器的完整 UI 验收。

## 重跑

本节记录的是当时的历史验收方法，不是当前基线的验收指令。旧兼容探针已退出当前源码；
需要追溯时，从上述历史源码基线 b06927d 恢复
`project/examples/compatibility_probe.rs`，再分别建立三个独立 checkout；各自使用独立
`--target-dir` 构建，保存二进制并校验正向对照。v1 使用 `--offline` 生成其缺失的锁文件，
另外两个使用 `--locked`。下列参数对应 [d1610d8e 的验收 checkout](https://github.com/wxohyer/cell/tree/d1610d8e9423d5765edc0f57f21752e339359f14)；该版本同时包含包装器与探针，当前工作树不再提供两者：

```bash
cargo build --locked -p cell_project --example process_recovery_probe
python3 scripts/check_process_recovery.py --current target/debug/examples/process_recovery_probe --old-v1 /path/to/v1-probe --old-head2 /path/to/head2-probe --old-head3 /path/to/head3-probe --output /tmp/cell-recovery-unique.json
```

脚本只创建并删除自己的临时项目；没有读取或终止用户项目/进程的入口。监督进程只终止自己
启动的子进程，输出文件必须不存在。
