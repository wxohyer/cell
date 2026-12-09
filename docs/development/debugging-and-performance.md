# 调试、性能与现场证据

## 调试

崩溃先收集准确提交、平台、原始日志或堆栈、复现动作及最小工程；不要用旧报告推断当前原因。
蓝图执行调试从[执行内核](../architecture/blueprint-execution-kernel.md)与[工作台](../../app/cell_editor/docs/workbench-workflows.md)开始。
GUI 行为先在实际应用重复原操作；自动化应区分语义命令、真实输入、观察结果和作者状态。
项目问题分开报告打开、恢复同步、保存选定版本、重开和权限错误。

## 性能基准

前后使用同一作品、构建 profile、平台、后端、窗口尺寸及负载；分别标注冷启动、稳定样本和峰值。
不要用分配请求字节替代 RSS、GPU 内存或操作延时。保留原始记录、命令和提交号。
可从 [首改采样](../../scripts/measure_document_first_edit.py)、
[冷打开批次](../../scripts/run_cold_performance_regressions.py)和
[样本对照](../../scripts/compare_project_open_samples.py)选择对应采样入口；
参数以脚本 `--help` 为准。前后同名指标不代表采样口径相同。

旧版测量与立项证据见[历史索引](../history/README.md)；当前测试入口见[构建与验证](build-and-test.md)。
