# Rust 1.99.0 升级验证

日期：2026-10-05；源码起点 `main@bae1bf03`。官方 stable 通道 manifest 日期为2026-10-01，
版本为1.99.0；核对[发布公告](https://blog.rust-lang.org/2026/10/01/Rust-1.99.0/)
和[当前发布说明](https://doc.rust-lang.org/stable/releases.html)。

仓库从1.90.0固定升级到1.99.0，保持minimal profile，显式包含rust-analyzer、rustfmt、clippy
及wasm32-unknown-unknown。三个profiling workflow改为激活所在checkout的rust-toolchain.toml；
正式CI的wasm列表删除已经不存在的cell_blueprint包，使用当前统一应用。
依赖版本与Cargo.lock逐字节不变，摘要见[结果](results.json)。没有修改历史验收记录中的旧环境版本。

新版弃用的16处Atomic.fetch_update调用改为同义try_update，保持闭包和内存顺序。
参考[标准库说明](https://doc.rust-lang.org/std/sync/atomic/struct.Atomic.html)：旧方法是新方法的别名。
数学曲线的两处新增Clippy循环提示改为逐坐标迭代，保留插值表达式、顺序和有界检查。

## 实际验证

- [最终workspace/all-targets测试](workspace-tests.log)：4188通过、0失败、64按现有条件忽略。
  这是最终源码复验，包含应用、领域、渲染、控件、集成与all-targets生成物；不把benchmark smoke当性能提升证据。
- [wasm编译](wasm.log)：cell_storage、cell_project、cell_editor通过。
- Input无默认feature与ecs配置的[原生测试](input-minimal.log)、[ecs测试](input-ecs.log)、
  [最小wasm](input-minimal-wasm.log)、[ecs wasm](input-ecs-wasm.log)通过。
- [实际Metal](metal.log)：2项通过，Apple M4；包含主相机/参数网格像素以及暂停、重绘、预算与资源退休。
- [rustfmt](fmt.log)通过；[环境与LFS](environment.json)通过；文档与diff检查通过。

磁盘余量有限，因此验证缓存位于 `/Users/wcr/.cache/cell-rust-1.99-validation`，
使用 `CARGO_INCREMENTAL=0`、`CARGO_PROFILE_DEV_DEBUG=0`、`CARGO_PROFILE_TEST_DEBUG=0`。
未调整优化级别或debug assertions，未删除原构建缓存。全部Cargo构建使用--locked --offline。
一次对话中断后的/private/tmp日志丢失，随后在项目QA目录重新验证并保留本目录原始记录。

## 验证限制

严格Clippy未通过：[新工具链](clippy-1.99.log)仍报告math的两处manual_range_contains和一处
needless_range_loop；[旧1.90同源码复核](clippy-1.90-baseline.log)具有完全相同的3项问题。
本次新增的两处循环提示已消除；没有通过放宽lint或删除测试伪报全库零告警。
默认feature下的Project Recovery告警属于当前非默认功能的既有声明，本次没有删除这些能力。

当前profiling workflow仍依赖历史包名editor和已删除的epoch注入函数，
不是改Rust pin就能恢复的当前测量协议。本轮只统一工具链选择，不宣称profiling CI已经运行通过。
没有重新执行GitHub CI、Windows/Linux运行或Native/Web窗口交互；本机自动、wasm编译与实际Metal结果独立记录。
