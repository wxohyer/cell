# V05P 候选矩阵独立校验与共同参考诊断入口

所有新增文件在本 Q 目录；不修改仓库、V04 归档、正在运行的 producer 或 renderer 产物。

## 执行

在 344 项全部产生可解析 terminal 后，使用以下 CPU 命令；每份结果仅以 `open("x")` 发布新文件，不覆盖旧证书，不自动重试渲染。

```sh
PYTHONDONTWRITEBYTECODE=1 /Users/wcr/.cache/codex-runtimes/codex-primary-runtime/dependencies/python/bin/python3 /Volumes/App/codex/Cell-raytrace-qa/rt0-rt9-completion-01/v05p/comparison/candidate/postvalidate.py
PYTHONDONTWRITEBYTECODE=1 /Users/wcr/.cache/codex-runtimes/codex-primary-runtime/dependencies/python/bin/python3 /Volumes/App/codex/Cell-raytrace-qa/rt0-rt9-completion-01/v05p/comparison/common-metrics.py
```

第一步写 `candidate/matrix/postvalidation.json`；未全部 terminal 时退出 2、stdout pending、不写证书。`--inspect-completed [--jobs ID,...]` 只读 stdout，明确不授整体通过。第二步要求原与新两份完整通过证书、脚本 SHA 和参考计划相符，写 `common-analysis.json`。

## 校验范围

- 固定 344 原请求（源、配方、种子 81–88、16/64/256 SPP、两 ABI、原 timed windows），command → report → frozen recipe → numeric metadata/snapshot → 五实际 payload → result 完整链；实际 counts 与 sample_pixels 相符。
- 八项双 ABI qualification 与各自 shader/renderer/prepared identity 相符；实际 prepared digest/原源文件、相机、材质、灯光和全部参数与 V04 相等。仅 Node 工具源码 SHA 的显式变化不当作准备后内容变化。
- 三原 Unsupported 有原请求和真实 unsupported GLB 诊断，不能计入成功，原完整计划仍未关闭。
- 40 对冷暖缓存身份/五 payload 等字节；96 对质量 ABI 与四对自身 1024 参考 ABI 等字节、ROI 相等。
- 候选 time-budgets 文件与原 V04 完整字节相等。候选 warm median 不重算窗口。

## 共同参考诊断

`common-reference-plan.json` 封存原 C4 1024/seed999 的实际五 payload、metadata、snapshot，四固定 ROI 和原亮尾阈值。原/新两轮 512 条质量和 timed 记录共用这些参考，256 条候选 own-reference 仅另列，不参与前后评分。64 个八种子组列 sample variance 与均值对共同有限采样参考的误差，不能称为独立物理 bias。所有 timed 行列真实 SPP/target、原窗口和实际 sampling+drain；整体漂移、超调和不同实际 SPP 不隐藏。80+80 perf 仅描述统计，不据档案间非同时运行授稳定速度提升或默认采用。

采用原 11×11 Gaussian/σ1.5 PNG RGBA SSIM，与历史 7×7 grey 定义区分。无新增图像、速度或 adoption 门；不重渲原基线、不改配方。

## 当前检查与限制

纯读检查 274 已完成 jobs：errors=[]，观察时 70 未 terminal；没有完整证书/analysis。CPU syntax/import/source guard 正常。最终脚本 SHA 见 `validator-inspection-01.json`；后续 Root 在完整结果上执行。未验 344 总体、共同指标输出和独立偏差参考；不授 GUI、OS/driver cold、driver VRAM 或原全部 RT0 完成。
