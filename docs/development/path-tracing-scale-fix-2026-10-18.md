# 极小局部三角形的尺度稳健性修复

基线 `2d5ab3c8`，分支 `codex/pathtrace-audit-fixes`。接续
[五项修复与漏交复现](path-tracing-audit-fixes-2026-10-18.md)，本轮修复已确认的
局部 `2^-50` / `1e-15` 加倒数实例变换、世界几何不变时的静默漏交。
源码、作者格式、ABI槽数、世界几何、随机采样、光强和原验收阈值保持既有合同。

## 阶段

| 阶段 | 范围 | 状态 |
| --- | --- | --- |
| G1 | 普通/闭介质求交、几何法线、UV微分尺度处理 | 已提交 `12db4978`；闭介质整场景在G3收尾 |
| G2 | 发光面采样和命中PDF使用同一几何法线 | 已提交 `e2f3793b` |
| G3 | 原数值门、共享Web编译、实际应用和最终证据 | 全部所列回归、Native及独立QA通过 |

本机生成物位于 `/Volumes/App/codex/Cell-pathtrace-scale-fix-2026-10-18`，构建复用
`/Volumes/App/codex/cell/build-cache`。全部Cargo操作使用1.99.0工具链与锁定依赖。
GPU实际结果限定本轮Apple M4/Metal，两个storage ABI分别以4/8槽设备运行。

## 计算边界

普通局部幅度保留原表达式。风险幅度在叉积、行列式与单面裁剪之前，以正二次幂共同
缩放边、原点差和未归一化方向，因此保持原世界射线参数t。AABB以精确零判平行，
避免非零小方向被固定阈值当作平行。UV微分的异常尺度也在长度平方之前处理。
几何法线的异常分支先缩放两条边，再共同缩放normal matrix，最后复用safe_normalize；
普通Surface和闭介质outward使用同一helper。

闭介质继续原double-f32 q求解、共享边符号、邻接标签和allow_zero规则。
异常坐标的正二次幂缩放同时用于相邻三角形；进入/离开介质的plane-distance符号
采用同一范围处理。闭介质仍只授Beauty和完整D/G深度，未扩大诊断/作者能力。

这不是对所有f32输入的完备数值证明。极端非均匀比例、巨大本地偏移相对极小边和
GPU已经丢失的subnormal数据仍需独立资格/诊断设计；现有CPU明确拒绝的超大属性或
小行列式实例保持拒绝。不得将当前均匀尺度矩阵外推为任意薄片、解析小矩形或任意设备。

## 固定测试与证据

原复现普通三角形命中1380像素，两个tiny表达命中0，invalid/diagnostic均0。
修前命令和图保留在本轮`geometry-before`；每个后续运行使用独立目录。
手动example同时保留显式ignored回归，捕获差异exit1、运行失败101、全部等值exit0。
数值probe直接调用正式shader函数并与独立f64比较，fixture输入不代表正式Scene ABI；
完整Job另行覆盖prepare、上传、tracked提交、真实完成和读回。

## G1 已运行结果

原复现实际exit1；修复后两个ABI的普通、`2^-50`、`1e-15`、`2^-80`、`2^16`
表达在Beauty和closest-depth共20图通过，均1380命中、中央覆盖1、invalid/diagnostic=0。
精确二进制表达与参考RGBA最大差0；十进制depth差至多5.96e-8，保留原1e-4门。
四份普通参考的原始RGBA与修前逐字节相同。非发光/无作者法线/方向光的12图亦通过，
避免仅凭自发光主体绕过Surface几何法线问题。

91个生产函数GPU案例/ABI通过独立f64求交及法线oracle，包括前后/双面、平行、外部、
maximum相等和正负t、倾斜/非均匀/镜像；普通案例逐bit等于冻结旧表达式，两ABI原始输出
逐字节相同。2^50仅为纯函数探针域，完整Scene仍按原资格拒绝，不据探针授作者输入支持。
该测试初次编译因测试代码误用未声明serde_json而失败，改为标准库文本记录后重跑通过，
没有新增依赖。完整闭介质Metal首次编译较慢，混合及实际闭壳结果在G3集中登记。

发光采样仍保留原表达式时，新增实际GPU确认tiny的NEE=0、PDF=0且BSDF端MIS权重=1；
普通参考在独立Lambert目标内。修前记录和后续修复分目录保留。

[G1原始日志、数值读回与源摘要](evidence/pathtrace-scale-fix-2026-10-18/g1/archive-manifest.json)。

## G2 发光采样与PDF

`sample_light`和`emissive_pdf`两处都复用Surface的`geometric_normal`。世界面积、光强、
CDF/选择概率、随机地址、BSDF、MIS公式及epsilon均未改，避免半修复造成proposal不一致。
两ABI的mesh emitter场景只由相机后方发光面照亮普通接收面：depth1仅NEE、depth2有
连续BSDF-hit/MIS，两个估计器1024个像素均实际不同。各尺度12图均通过；二进制表达
RGBA差0，十进制depth2最大差5.96e-8。无自发光的Surface12图也再次通过。

独立f64面积积分目标RGB约[.221651,.332476,.443302]；depth1实际均值约
[.221563,.332344,.443125]，depth2约[.221813,.332720,.443626]，保留原2%+2e-4门。
独立生产PDF探针的全部6行得到PDF=.5、正BSDF端MIS权重=.28840044，修前tiny为0/1。
探针的record adapters不代表真实ABI，真实Job另行覆盖完整上传与运输。

原镜面参数64²/64SPP/seed0、metal1/rough0/base[.3,.6,.9]/单位白HDR/正交不改，
两ABI对精确十进制f64的最大误差2.384185793236071e-8，通过原3e-7门；alpha1、
actual samples64、invalid/diagnostic0，两ABI逐bit相同。该Core重建不冒充原作者项目或
旧Blender producer验证。全部5项（1CPU解析、4实际GPU）通过。

初版测试发光面半宽2/高度1的普通参考先偏暗约8%，tiny BSDF-only反而接近独立目标。
源码显示法线偏移起点与固定distance-2epsilon在宽角时可能把光源自身纳入阴影区间；
该独立候选保留原失败，尚需专门blocker事件复现。正式尺度回归收为半宽1，使最小
cos=1/sqrt3有明确余量，独立积分同步该几何，原门未放宽。后续应单独修复/验证宽角
NEE可见性，当前不据本轮通过宣称任意面积光源可见性正确。

[G2修前/修后日志、积分与PDF收据](evidence/pathtrace-scale-fix-2026-10-18/g2/archive-manifest.json)。

## G3 调用闭合与最终验收

最终只读审查补齐两处外部plane-distance调用：known-owner零距离边界过滤，以及
SSS直接连接穿越的介质栈更新，均改为`solid_crossing_distance`。源断言禁止这些位置
回退到raw算式；普通域仍返回原q计算。全shader搜索的raw调用只剩Solid内部已同尺度
求解及wrapper普通分支。91行实际GPU探针追加正/零/负plane t、numerator/denominator
符号、非平行有限非零分母和UV微分，独立f64 oracle通过。UV参考用平面投影/Gram求解，
没有镜像生产cross算法；两ABI全部输出字节相同。

冻结源的库回归241通过/16忽略；新增两个target的解析/数值fixture及实际GPU通过。
实际历史4场景×2ABI的完整前80字段零ULP通过；包含count2、finite、受光和非空guides。
feature-off与共享wasm32编译通过，Web使用既有`Cell-raytrace-wasm-target`缓存，通用runner
默认target字段不代表Web实际cache。本轮没有重建/运行浏览器应用，旧Web页面不代表此候选。

Native沿正式helper-pinned流程打包。独立QA项目复制自上轮GUI项目；旧活跃lease随拷贝
保留后，正常退出旧应用，经正式重开恢复，没有手动删lease或改author JSON。
经GUI导入`ScaleTiny.glb`、绑定/Apply/Save，正常Quit并用最终源重启，再次完成16/16SPP，
绿色发光面可见；模型正文和blob确认原局部顶点约1e-15、node scale约1e15未被烘焙。
保存的精确asset/revision与新导入sidecar匹配。初次最终打包因测试文件在构建中变化而
被source freeze检查拒绝，冻结后重建成功；以最后sealed构建及源SHA为准。

按用户要求独立启动GPT-6.1 Sol轻度测试代理：两个新target普通CPU门共2通过/5忽略；
5忽略不算其GPU通过。代理另用computer use真实切换光栅→光追，观察5/16到16/16及
可见绿色面，未改作者值。结果已转发给三名实现负责人，均无需回修。
[独立QA报告](evidence/pathtrace-scale-fix-2026-10-18/g3/qa-agent-report.md)记录其明确范围。

最终源码的原SSS白炉、吸收、散射、前向/后向各向异性和混合权重共12作业通过，
各16²/256SPP、actual samples256、invalid/diagnostic0和错误scopes空，原白炉.015及
Beer/独立analog-walk .012门保持。12份RGBA与补SSS外部调用之前的普通场景逐字节相同。
这证明既有普通SSS质量门保持；没有据此声称已实际拍摄tiny-local SSS专用端到端场景。

随后的tiny-local闭玻璃壳五尺度×两ABI共10图通过；仅使用正式允许的Beauty。
所有主射线normal guide为+Z、有效非空，单位白环境无吸收的输出保持单位radiance，
invalid/diagnostic0；各表达的RGBA差0，避免将全白miss当作透射通过。更早混合场景
的10图覆盖全场景Solid specialization下的普通tiny三角形，亦全部通过。

完整SSS运行约651.5秒，后续复用同源管线的闭壳运行约15.0秒。实际曾观察到Metal
编译服务持续工作，但没有独立阶段计时和旧版冷缓存对照，不将总时长等同纯编译耗时，
也不宣称本轮已完成冷编译优化或性能对比。所有截图/原始读回留在本机目录并有完整SHA索引。

[G3收据、独立QA、最终Native源身份及截图](evidence/pathtrace-scale-fix-2026-10-18/g3/archive-manifest.json)。

## 后续数值验证里程碑

| 项目 | 当前状态 | 退出条件 |
| --- | --- | --- |
| 宽角mesh emitter阴影端点 | 尺度修复时发现，后续已实施[独立端点修复](path-tracing-shadow-endpoint-2026-10-18.md)，最终`5e417e81`共享回归、32个SSS与新Native两次出图/重开通过，第1项阶段收尾 | 固定blocker事件、独立积分、真实1ULP挡板与变换一致性；历史RGB兼容变化、精度边界和最终源码/运行证据见后续文档 |
| 更广极端形状/平台 | 均匀尺度以外未授通用支持 | 大本地偏移、极端非均匀/skinny、subnormal与更多后端独立资格/诊断验证 |
| 闭介质冷编译 | 观察到较长等待，无旧版对照 | 同设备/配置/冷缓存基准，评估单调用wrapper结构，不以未测优化失效当前正确性证据 |

手动回归使用新的输出目录：

```sh
CELL_PATHTRACE_SCALE_CAPTURE_DIR=/Volumes/App/codex/Cell-pathtrace-scale-fix-2026-10-18/new-opaque \
cargo test --locked --offline -p render --features pathtrace --example pathtrace_scaled_geometry -- --ignored --test-threads=1

CELL_PATHTRACE_SCALE_CLOSED=1 CELL_PATHTRACE_SCALE_GLASS=1 \
CELL_PATHTRACE_SCALE_CAPTURE_DIR=/Volumes/App/codex/Cell-pathtrace-scale-fix-2026-10-18/new-glass \
cargo run --locked --offline -p render --features pathtrace --example pathtrace_scaled_geometry
```
