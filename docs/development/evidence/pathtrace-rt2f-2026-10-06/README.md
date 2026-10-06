# RT2f 独立直接光阴影接收层

基线 `f5e6db6a`，范围是临时预览与派生输出，没有修改来源模型／HDR或Project作品。
本段完成中性黑色直接光shadow receiver；环境背景、反射和间接照明仍未覆盖。

## 估计与合成

单位勘误（RT3k）：下述历史“照度”称呼不准确，U/D实际为白Lambert出射辐亮度的
Rec.709加权标量 `Y(E)/π`；按全部primary样本数平均，未除以接收覆盖。算法与历史数据未改。

每个beauty primary miss沿同一抖动射线求+Y水平接收面，用独立随机域取一个现有灯光样本。
无遮挡照度U、被挡照度D、接收覆盖率C分别累积；NPY保存逐像素means。阴影alpha为
`(C/N)*clamp(D/U,0,1)`，U=0取0。单一选光没有BSDF配对，MIS=1。有限样本比值有偏但一致，
不等于完整反射／间接光AOV。几何和物理矩形发光面沿用现有阴影遮挡；Mask／Blend仍是覆盖率。

物体HDR和coverage保持原值。先对物体条件颜色tonemap，预乘物体颜色O，再合成阴影；
透明alpha=`A_object+A_shadow`，PNG将O转straight后sRGB编码，GPU输出O与联合alpha。
缩放先插值U/D/C再相除；同分辨率CPU/GPU通过对照，2倍放大验证统计插值不是alpha插值。
OIDN只改beauty RGB，保留原alpha与UDC，阴影统计本身尚不降噪。

Pixel从32变为48字节，全部GPU分配／读回／发布／上传按实际stride；CPU启用时增加12B/pixel。
128MiB binding及512MiB consumer未提高；2048²被现有设备档案明确拒绝。

## 输入与异步边界

Native环境页开关和高度复用语义UiAction，CLI使用同一共享纯DTO。
启用要求已应用无舞台、当前无舞台recipe且无加载中来源；环境背景改为透明、模式切Trace。
实体舞台或环境背景选择关闭接收层；失败回滚不恢复“舞台＋接收层”组合。
StageRecipe可覆盖legacy kind，因此kind=None但recipe存在也不当作无舞台。
光栅无receiver能力；Split同时检查当前请求和旧已发布帧，暂停旧帧也不得开始不兼容对照。

完整快照保存显式nullable字段；缺失字段、未知字段、来源／shader变化仍拒绝。
CLI拒绝与replay混用当前flag。接收高度随camera frame用f64原点差重定位；新来源按bounds拟合。

## 验证与失败记录

[检查记录](catcher-results.json)保留命令、原始输出与本轮修复期间失败：

- 共享配方9项、CPU图像3项；真实Metal Job10项、shader1项通过。
- Opaque／Mask／Blend、透视／正交、黑照明和非法权重均覆盖；beauty、coverage、guides与SPP不变。
- 实际OIDN2项通过；Arena79项全部通过，含5项明确无Window Native用例。
- controller语义开关、冻结／重开回放和旧receiver展示帧的Split门禁通过。
- Native、default all-targets及两侧wasm编译、fmt、格式登记、文档、依赖边界分别记录。

[关闭对照](disabled-equivalence.json)：三例12份PNG／NPY与RT2e逐字节相同，重放也相同。
三份JSON与当前重导出相同；因新required nullable字段／shader摘要，旧阶段JSON不复用。

[开启与重放](enabled-equivalence.json)：Rover／HDR／柔光箱256²、64SPP，物体beauty／guides
与禁用相同；新增UDC、PNG与重放相同，JSON重导出相同。
[统计](shadow-metrics.json)验证coverage互斥与联合alpha≤1；同一图中的接收统计来自模型与
物理发光面的遮挡，不宣称仅有轮胎接触阴影。[拒绝](refusals.json)记录非法高度、环境背景、
实体舞台、混合回放和设备绑定上限均未创建PNG。

本轮曾因完整debug＋incremental构建耗尽临时盘；仅删除本任务/private/tmp增量缓存，
后续使用既有无debuginfo／无incremental配置。原始NoSpace保留，不清理用户缓存。
默认bundle脚本不接收目的地参数，它更新本任务默认开发bundle；独立RT2b–e QA均保留。
最终[RT2f QA](qa-bundle.json)另存，未在锁屏下启动，不能宣称实际Native点击／窗口重开通过。

## 实际生成物与视觉限制

[透明PNG](rover-transparent-64spp.png)保留联合alpha；黑色背景的图片查看器可能隐藏黑阴影。
[白色背景示例](rover-white-64spp.png)是另一次相同源Rover／HDR、Daylight灯组64SPP运行，
[命令与摘要](daylight-example.json)记录真实输出。该图可见直接阴影，也仍有噪声；没有对PNG
做修图或AI生成，不代表最终质量验收。

![白背景实际Metal输出](rover-white-64spp.png)

原始线性数据保存在证据JSON所列/private/tmp目录。复杂室内、环境背景receiver、反射／
间接光、Native GUI及浏览器GPU仍未验收；本段不能标记RT2整体完成。
