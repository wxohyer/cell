# Blueprint 平移性能证据

结论、口径与限制见[测试报告](../../blueprint-pan-performance-report.md)，实现顺序见[方案](../../blueprint-pan-performance.md)。

## 原始性能数据

每份 JSON 保留三个场景全部逐帧数据；schema 2 使用非阻塞 poll/yield 观察队列完成，包含
驱动调度，不是 GPU timestamp 或显示延迟。不同轮次的后台负载未隔离，不能挑选最低值
作为唯一结果。采样命令先写出 JSON，再做预算断言，失败数据不会丢失。

| 文件 | 用途 |
| --- | --- |
| [before-88e6c18.json](before-88e6c18.json) | 最初冻结原版基线；生产代码为 88e6c18 |
| [before-recheck.json](before-recheck.json) | 最终连续复测的原版数据 |
| [after.json](after.json) | 最终优化版复测；CPU P95/P99 门禁通过，GPU 完成门禁未通过 |
| [after-contended-failure.json](after-contended-failure.json) | 最终生产构建的一次失败采样，CPU 分位数未达 10 ms |
| [after-earlier-steady.json](after-earlier-steady.json) | 较早稳态对照，生产逻辑相同、辅助统计字段较少 |
| [environment.json](environment.json) | 硬件、工具链、尺寸、样本数、计时口径 |

## 构建与来源

- [before-harness.patch](before-harness.patch)：可应用到干净 88e6c18 副本的完整测试支持补丁。
  它只增加性能测试入口和只读 History 辅助查询；不修改原版生产热路径。
- [before-build-evidence.json](before-build-evidence.json)：原版构建交接时记录，含生产源码核对、
  测试补丁和二进制 SHA-256。其中 future/timed_sampling 字段描述交接时状态；实际采样结果
  以上述已保存 JSON 及运行日志为准。
- [after-build-evidence.json](after-build-evidence.json)：最终改动源文件、锁文件、可执行文件
  SHA-256、构建/运行命令及原生窗口验证范围。
- [manifest.json](manifest.json)：本目录证据文件的 SHA-256；不包含自身和本 README。

重建原版时，在独立的 88e6c18 checkout 应用补丁，运行 `python3 scripts/check_environment.py`
确认 LFS 字体等资产实体化，使用独立 Cargo target 目录，然后执行：

```bash
CELL_BLUEPRINT_PAN_REPORT=/tmp/blueprint-pan-before.json \
cargo test --locked --offline --profile perf -p cell_editor --lib \
  blueprint_pan_performance -- --ignored --nocapture --test-threads=1
```

原版不带新缓存门禁；测试成功只表示完成采样与作品一致性断言，不表示性能达到 10 ms。
优化版 CPU/完整门禁及显式 GPU 像素回归命令见测试报告。

## 验证日志与图像

- [blueprint-tests.log](blueprint-tests.log)、[eui-tests.log](eui-tests.log)、
  [components-tests.log](components-tests.log)、[render-tests.log](render-tests.log)、
  [hierarchy-test.log](hierarchy-test.log)：相关功能回归。
- [render-gpu-test.log](render-gpu-test.log)、[layer-gpu-test.log](layer-gpu-test.log)、
  [cache-gpu-test.log](cache-gpu-test.log)：显式 GPU 像素回归。
- [wasm-check.log](wasm-check.log)、[native-build.log](native-build.log)：平台构建证据。
- [before-recheck-run.log](before-recheck-run.log)、[after-run.log](after-run.log)、
  [contended-failure.log](contended-failure.log)：原版、最终 CPU 门禁及失败运行日志。
- [全部取景](fit_200_visible.png)、[1:1 局部](one_to_one_local.png)、
  [鼠标平移](mouse_drag_fit_200_visible.png)：最终采样结束后额外 readback 的整应用画面；
  图像读回在计时之外，不是计时帧中的额外操作。

原生窗口验证使用本次独立生成的工程，未修改用户已有工程。图像文件为离屏验证生成物，
与原生窗口交互观察分开记录。未测的显示延迟和完整视觉状态矩阵见报告限制。
