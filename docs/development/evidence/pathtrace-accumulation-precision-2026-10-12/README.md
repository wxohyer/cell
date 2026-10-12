# V05P 累计精度修复：当前验收记录

日期：2026-10-12。状态：**本版原镜面／历史硬门、受影响 GPU／Web、Native 保存重开及候选344矩阵已通过；整个RT0–RT9仍开放**。

## 实现

内部累计记录96字节，原前80字节字段、顺序和偏移保持，额外16字节为补偿。
所有合法 radiance RGBA 使用同一补偿累计；复用原64 lane整数原子舍入观察数组，
每个lane仅使用自己的槽。没有浮点atomic、跨lane通信、镜面特例或采样数截断。
epoch／resize／派生降噪清零补偿；真实分配、复制、读回、展示和派生上传按96记账。
独立 resolve consumer 已同步96；展示数学和作者格式保持。
详细设计见[模块记录](../../../../render/docs/pathtrace-accumulation-precision.md)。

## 同一候选已实际通过的原门

| 原门 | 当前实际结果 |
| --- | --- |
| 64²／64 SPP 镜面，原 `maxAbs≤3e−7` | 两 ABI 均 `2.384185793236071e−8`；alpha1、invalid0、pending0，EXR全部字节相同 |
| 原四场景×两 ABI、16²／2 SPP／seed137，历史前80字段零 ULP | v7及正确 specialization 的归档v8全部8 pair逐位相同 |
| 实际96记录及额外补偿 | 每pair24576字节；独立投影80字段20480字节／尾4096字节一致；非零补偿实际存在、两 ABI相同 |
| 独立发光 source→正式 import／save／freeze／Job HDR端点 | V05a十个实际Metal Job、2,560个RGBA像素0 ULP，已独立审阅并提交 `541fde2b` |

两项窄硬门的二进制均包含同一完整候选WGSL，原gate／作者项目／历史source pin未换。
C4 source SHA `bbd810a8f8b82be0f4b659655b92de01f38378b4642120a024fccaa89e1582af`，
E8 `a1db68134e1bdba31eff6854d967547ef8087a2433fb586b67b7b9869eaec40d`。

## 发现问题与修复

1. 普通WGSL Kahan首轮镜面仍为 `5.12599945046e−7`，未通过；改用现有可观察中间舍入后通过。
2. 新增v8回放遗漏正式中性Job的 `ADVANCED=false`，case0在第一样本有1 ULP差异；
   按归档真实specialization修正回放后通过。原v7 dispatch、source pin、raw和门限保持，首轮失败不改写为成功。
3. 首轮独立 resolve仍为80字节，发现后同步96并添加全producer／consumer布局检查。
4. 原降噪临时上传测试仍按80字节精确计费；改为实际 `96×1024+VecHeader24=98328`，
   拒绝、pending保留与重试断言保持，未扩大quota。

原始失败、修复和成功日志均在
`/Volumes/App/codex/Cell-raytrace-qa/rt0-rt9-completion-01/v05p`，本页以[文件摘要索引](archive-manifest.json)封存日志、收据和校验器。

## 受影响验证

- Core：463 passed／33 ignored；显式历史GPU门另外执行通过。
- 实际GPU：17 Job生命周期、NoWake、3解析照明、5采样前缀／继续／暂停及8seed白炉／Blend、
  恒定／黑环境五案例两ABI、SSS双ABI作业通过。
- wasm全部render test targets编译通过；实际Chrome WebGPU原9项Promise／FIFO／取消／恢复通过，
  无人工定时或配方改写，来源和完整Recipe保持。
- 当前Web SSS原checker／ROI／独立reference保持：显示MSE比0.0341334≤0.25，
  线性RGB均值最大差0.000165945≤0.015。

Web下载接口未能保存后续Blob报告；实际DOM九项终态、metadata与公共raw SHA已观察，
首个descending完整报告及五个原始readback保留。未伪造缺少的下载收据或修改浏览器偏好。
原有高SPP累计与新算法可出现有意浮点变化，不能把本版2SPP原80字段门外推为所有旧版本输出永久相同。

## 完整候选矩阵与 Native 收尾

当前候选11个资格作业完成：原四来源两ABI实际prepared input摘要全部等于V04，
浴室两个相机／Veach一个相机仍明确Unsupported，未换模型或材质。
候选344作业保持原SPP、8seed、5冷暖配对及原固定同耗时窗口；
前后使用共同原有限噪声reference／ROI，候选自己的reference另列。
归档性能含环境漂移，不把它描述为同会话因果速度或无偏证明。

候选344作业全部终结，[完整链校验](comparison/candidate/matrix/postvalidation.json)为passed、errors=[]，
40组cold/warm、96组质量ABI与4组1024自身参考ABI/ROI全部相等。
[共同参考诊断](comparison/common-analysis.json)包含原/新512条评分、64个八seed组；
候选自身256条诊断单列，原11×11/σ1.5 RGBA SSIM与原ROI/亮尾阈值保持。
同耗时实际SPP不隐去：C4 Cornell原21–26/候选40–42；Rover17–24/27–33；
Instances19–24/17–28；Materials20–26/27–32。它们不授同会话因果速度、独立bias或默认优化采用结论。
四来源C4/256SPP/seed81实际PNG已查看，来源和原画面布局保持：
[Cornell](visual/cornell-compact4-256-81.png)、[Rover](visual/rover-compact4-256-81.png)、
[Instances](visual/instances-compact4-256-81.png)、[Materials](visual/materials-compact4-256-81.png)。

Native固定签名构建两次实际64/64SSS完成；先将camera.x3→3.125草稿后Escape，保存字节不变。
随后重新编辑，明确应用配方，再经文件菜单保存；只有该Recipe的camera.x改变。
正常退出pid29061后同二进制重开pid29687，X3.125正确恢复，实际光追再次64/64完成，窗口显示有效SSS cube；
两个进程均正常返回。保存CAS/publication与签名binary身份经[独立复核](review-final-03.md)核对。
[draft取消](native-observed-02/draft-cancel-02.json)、[保存](native-observed-02/save-03.json)、
[重开收据](native-observed-02/reopen-03.json)分开记录，未伪称有文件形式的Native截图。

两份Thin/Coat测试的forecast与resident上界四处旧80改实际ACCUMULATION_PIXEL_BYTES，
原512KiB总额与32KiB上传额保持；5项CPU和两个正式双ABI GPU门通过，见
[命令与终态](coat-thin-results-03.json)。生产20文件封存SHA未变，这两个额外test文件单独复核。

[最终终态独立复核](review-terminal04.json)再次只读核对344作业、固定窗口、64组Welford方差、32组性能统计和四项独立二维SSIM样本；结果passed、errors=[]。

## 剩余范围

完整独立bias、原室内材质、全部CPU／driver预算及RT0–RT9其它开放项仍在[总清单](../../path-tracing-current-status.md)。
