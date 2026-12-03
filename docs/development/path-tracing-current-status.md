# RT0–RT9 当前总进度与剩余任务

RT0–RT9原条款盘点日期：2026-10-13。初始盘点基线：`e798fefc4b866b4710f1c7c0f03eef82f1f5e8d0`；整体审查生产基线：`f33f4c28`。
近期缺陷与用户实施顺序补充核对：2026-10-18；下表不替代后文各RT条款的原版本证据。
状态：**整份RT0–RT9计划尚未完成；已批准的C0–C5有限基础版已完成收尾**。

2026-10-12整体审查及建议发布范围见[收尾计划](path-tracing-closeout-plan-2026-10-12.md)。
C0已在`e2fb532c`提交并收束V06a2.1，UI/能力说明与错误反馈由`5ba8932e`收束。
最后的原cutout Mask视觉阻断由固定候选04修复，原素材与门限不变；Native/Web实际画面和保存重开通过。
[执行记录](path-tracing-closeout-status-2026-10-12.md)登记C0–C5有限交付与实际证据，
原RT0–RT9验收状态和后续范围继续保留。

本页是当前状态入口；[原计划](path-tracing-implementation-plan-2026-10-05.md)保留范围和原门，
[历史实施记录](path-tracing-implementation-progress-2026-10-05.md)保留各日期事实。
[机器条款清单](path-tracing-completion-items.json)给出唯一编号、正式 owner、缺口、依赖与可复用证据。
“已有实现”不表示已完成整阶段验收，条款数量不换算为完成百分比；条件项仍按原计划条件执行。

## 2026-10-21 项目开关与暂停 Model 浏览器

当前开关位于「系统设置 → 渲染 → 模型预览光追」，使用独立于项目的用户偏好。见[模型预览器](model-previewer.md#模型预览光追)。
以下为初次接入记录。

用户追加授权项目设置“开启光追”和模型浏览器接入，本轮按该窄范围实施。
旧项目默认关闭；保存开启后未播放动画的 Mesh 使用当前视图相机启动临时 Trace，复用正式输入工厂和
Recipe producer。用户追加内燃机暂停时可光追的要求后，节点动画按所选片段/暂停时间取样；
播放时光栅，暂停后重新 Trace。高斯/蒙皮仍不支持；Material/Scene、Compare、文件输出、批量与Bake未随此扩展。
实现和当前实际验收状态以[本轮记录](project-model-pathtrace-2026-10-21.md)为准；
不把该局部入口计作原计划完整视口阶段完成。

## 2026-10-20 四项审查修复收尾

从本轮最新 main `30d04af0` 建立 `codex/pathtrace-four-fixes-20261020`，
完成取消发布回执退役、HDR 正能量暗区采样支持、偏斜解析面积灯求交、窄 Spot 柔边四项修复。
分阶段提交、独立 GPT-6.1 Sol 轻度验证及最终 Native 取消恢复、出图、冷开保持已完成；
完整 render 库 492 通过/43 忽略，实际 GPU 门另行执行，共享 wasm 与 feature-off 编译通过。
细节、提交、原始失败与最终证据见[四项修复记录](path-tracing-four-fixes-2026-10-20.md)。

多像素 HDR 的离散提案身份已更新，旧固定 seed 零 ULP 图像证据不作为本版保证。
Spot 修前已有的中心暗环仍可见，保留为待定位视觉问题；不把当前衰减修复描述为完美平滑。
本轮没有继续下表第 2–6 项产品计划，也未新增 Web 实际运行或性能结论。

## 2026-10-18 用户实施顺序与当前所在位置

第一项缺陷修复已完成阶段性收尾。原五项已在main `9649448f`之上的
`codex/pathtrace-audit-fixes`修复并提交，随后按追加授权修复极小几何及阴影端点；
最终生产源码为`5e417e81`；按用户要求到第一项结束，第2–6项留待后续，
不把已有基础能力计为本轮新增产品入口。

| 顺序 | 范围 | 本次核对状态 |
| --- | --- | --- |
| 1 | 五项缺陷，先守住高级材质动态更新与编辑恢复 | 已阶段性完成。原五项完成；Aniso/闭介质危险更新明确要求重新prepare，普通Opaque保留；原五项版本Native/Web输入恢复、Undo/Redo和保存重开通过。极小几何修复已验收；最终阴影端点E5核心门、246项CPU、短回归、32Job SSS及新Native两次64SPP Trace/重开通过。历史RGB零ULP门6/8对失败按20处旧自遮挡兼容变化记录；最终Web只复验共享wasm编译。 |
| 2 | 正式GUI出图、CPU OIDN及Recipe控件 | 正式单Recipe CLI的Job/PNG/EXR/OIDN/取消与收据已有；GUI仍Off预览，无完整文件输出。seed/display/background/filter/denoise控件待接入。 |
| 3 | 真实glTF扩展、组合/贴图与二次过滤 | IOR/specular/emissive strength等有限映射已有；transmission/clearcoat/volume/anisotropy正式映射、高级maps/组合与secondary/shadow/emitter footprint待补。 |
| 4 | Model/Material/Scene Trace与同镜头Compare | 正式Trace仅Recipe；三类视口、Compare及旧图身份、Draft、拾取/Gizmo、交互失效链待接入。 |
| 5 | Trace缩略图及批量生产 | 光栅缩略调度/缓存和单Recipe CLI已有；Trace producer、source×recipe批量、结果清单/隔离及100图门待补。 |
| 6 | 独立Bake | Project事务/资源基础可复用；UV表面、AO/辐照度、结果资源、原子绑定、光栅消费与保存重开专用链未实施。 |

近期事实分别见[五项修复](path-tracing-audit-fixes-2026-10-18.md)、
[极小几何修复](path-tracing-scale-fix-2026-10-18.md)、
[阴影端点修复与当前验收](path-tracing-shadow-endpoint-2026-10-18.md)。
当前正式入口限制同时见[Editor README](../../app/cell_editor/README.md#渲染配方作者编辑)。

## 当前阶段概况

| 阶段 | 已有能力 | 最早剩余边界 |
| --- | --- | --- |
| RT0 | 严格配方、线性/guide/sample捕获、阶段报告、历史重复基线 | 原RT0 12hash一致再现与持久入口已恢复；窗口捕获机制已补，CPU准备/BLAS/TLAS观测已补，静态实际上传/读回/首CPU图观测已补；来源分段/managed高水位与真实cold-warm已补；当前四qualified来源344项完整矩阵已封存；原室内、独立bias/数学、GUI/Web及完整预算覆盖继续 |
| RT1 | 正式核心、feature、4/8槽、Host pump、最小化、Web async共享/FIFO/取消恢复 | 独立Arena同版锁定入口已恢复；真实device loss与关闭/平台覆盖；不把RT9 bake前置为已完成 |
| RT2 | 8灯/8展示、相机/HDR/EXR/catcher、三模式、严格GUI–CLI回放 | 全原复杂室内/材质案例与完整矩阵 |
| RT3 | 实际guide/OIDN、primary mip、BSDF/PMF、Sobol、显示/线性、SSS质量 | secondary/shadow/emitter footprint、贴图运动细节、同尺寸/同耗时收敛矩阵 |
| RT4 | 有界SAH、4/8槽、共享缓存、CPU/GPU refit、Arena姿态 | 完整当前冷热性能/p95/峰值；正式Project TRS/refit策略；11项CPU生命周期Missing |
| RT5 | 九块Material、纹理/HDR、Command/Draft、Native保存重开、正式Recipe/CLI | diffuse roughness、常用glTF扩展映射、完整feature-off/多字段/平台作者验收 |
| RT6 | 有限Thin/Solid/rough glass/coat/anisotropy及原数值门 | 独立coat normal/扩展maps、完整参数域与原浴室案例 |
| RT7 | Sheen/SSS有限范围已验收 | 薄膜/色散/漫透射、bevel/displacement/procedural、DOF/Bloom/AgX/白模、Native GPU降噪 |
| RT8 | 正式单Recipe CLI与Trace producer、共享作业服务 | Trace thumbnail、正式Model/Material/Scene视口、source×recipe批量与100图标门 |
| RT9 | 项目prepared/publication/原子提取基础可复用 | UV表面/AO/辐照度/Bake资源/一次原子绑定/光栅消费与全链路 |

## 推进顺序与每版交付

1. **V01：RT0入口复原。** 先修复可复现的Arena `--locked`失败，同版wgpu补丁与必要依赖边同步；
   Native/Wasm检查、现有测试、原Cornell实际出图和严格回放验证后提交。
2. **V02：RT0同耗时与测量。** 复用现成snapshot/capture和Host pump；明确未到target与实际SPP，
   不把暂停捕获当完整目标完成，不用timeout失败输出冒充成功。补分段/峰值和原件归档。
3. 按原计划的真实依赖和收尾版本范围调度。RT0固定当前能力域的输入与对照；复杂室内依赖RT5/RT6后补，
   不再要求所有后续材质、平台和完整预算条款先于RT1关闭。已有实现优先补对应证据，保留原算法与数值门；
   原条款仍逐项追踪，不用空feature或无调用源码关闭功能。
4. 每版记录源码/输入/参考/环境资格，分别报告编译、测试、实际运行与视觉；原始失败不覆盖。
   实际所需门通过才提交。不能执行的平台明确保持未验；不以静态推断或单张图替代。

## 已交付小版本

- **V01（2026-10-12）已验证：** 恢复Arena同版本锁定入口，原headless5项测试、Native构建、Wasm检查、实际Cornell与严格回放五类字节对照通过。[证据](evidence/pathtrace-rt0-entry-2026-10-12/README.md)。RT0其它条款保持开放。

- **V02（2026-10-12）已验证：** 诊断采样窗口保持原target并在whole sweep暂停/排空，默认5payload等价、target先完成端点、五重复和原三场景机制通过。[证据](evidence/pathtrace-rt0-time-window-2026-10-12/README.md)。完整RT0分段/峰值/归档/矩阵继续。

- **V03a（2026-10-12）已验证：** 正式Core八类CPU阶段与精确BLAS/TLAS次数，固定Host计量及完整事件门；原三配方Metal与V02五payload逐字节一致，Cornell开关等价。[证据](evidence/pathtrace-rt0-cpu-stages-2026-10-12/README.md)。下一版补真实上传/读回/首完整图；RT0整体开放。

- **V03b（2026-10-12）已验证：** 实际编码work摘要及原callback/retire计量，上传ready、ticket读回、首完整CPU图；三原配方+两ABI/开关payload严格等价，真实多chunk与17项Job/NoWake GPU门通过。[证据](evidence/pathtrace-rt0-encoded-work-2026-10-12/README.md)。继续来源分段、峰值、归档与原矩阵，RT0整体开放。

- **V03c（2026-10-12）已验证：** 19来源阶段、原账本精确managed高水位，专用空cache真实Node与随后warm；12真实Metal进程、原配方/两ABI/off/timed身份及五payload严格等价。[证据](evidence/pathtrace-rt0-source-peaks-2026-10-12/README.md)。接下来历史raw恢复与原完整矩阵；预算覆盖/物理未知继续保留，RT0整体开放。

- **V04a（2026-10-12）已验证：** 旧e810 shader三实际Metal作业12原hash全部命中，持久/旧入口24hash通过；当前四来源supported与原室内Unsupported真实记录。[证据](evidence/pathtrace-rt0-history-recovery-2026-10-12/README.md)。随后V04b已完成344项当前qualified来源矩阵；历史恢复不单独关闭RT0。

- **V04b（2026-10-12）已验证：** 当前四qualified原来源344实际Metal作业、两ABI/8seed/3SPP/5pairedcache/same-time全部终结，完整请求/来源/metadata/count/byte门及诊断统计通过。[证据](evidence/pathtrace-rt0-current-matrix-2026-10-12/README.md)。未qualified室内、独立bias/UI/完整预算等原门继续，RT0整体开放。

- **V05M（2026-10-12）有限范围已验证：** 当前解析／黑环境／Mask／194白炉与46光栅通过；修正陈旧材质记录大小断言与测试目标平台边界。Native首次SSS、Scene/UI正式编辑保存与进程重开完成。[证据](evidence/pathtrace-rt0-math-compatibility-2026-10-12/README.md)。该批次mirror原3e−7门失败；随后V05P已修复并通过，历史失败记录保留。

- **V05a（2026-10-12）有限范围已验证：** 发光强度Exact导入、Node原精度保留，96tools/9Node及901既有App回归通过；正式来源6CPUcase／10MetalJob HDR端点、独立2,560像素零ULP通过。[证据](evidence/pathtrace-emissive-strength-2026-10-12/README.md)。Veach透射／体积与完整阶段继续开放。

- **V05P（2026-10-12）有限范围已验证：** 通用可观察补偿累计、真实96字节预算和展示布局；原镜面3e−7与历史8pair零ULP在同源GPU已同时通过，9项实际Web与受影响GPU回归通过。候选344完整链校验、512共同参考诊断与Native当前构建应用/保存/重开64SPP完成；Thin/Coat真实stride预算回归通过。整个RT0仍开放，继续最早CPU生命周期预算缺口。[当前证据](evidence/pathtrace-accumulation-precision-2026-10-12/README.md)。

- **V06a.1（2026-10-12）有限范围已验证：** 私有CLI在首次IO前建立原512MiB同域已知布局准入，cache真实leader／typed factory／输出及受控失败Owner共用keeper；47资源CPU、10Modelbridge、最终managed6/Trace17及全wasm tests/feature-off通过。原镜面3e−7、历史8pair零ULP、十个发光Metal端点及两ABI真实pending取消均再次通过。[证据](evidence/pathtrace-source-admission-2026-10-12/README.md)。Provider/catalog/descriptor与公开逃逸/异步尾部仍保留11Missing，继续V06a.2，未关闭RT0。

## 条款与剩余清单

以下实现/证据是本次只读盘点；所有开放项逐版推进后更新。首轮盘点生成物在
`/Volumes/App/codex/Cell-raytrace-qa/rt0-rt9-completion-01`。

## RT0

| 编号 | 条款 | 当前状态 | 剩余工作／闭合依据 |
| --- | --- | --- | --- |
| RT0-01 | 固定模型、环境摘要、相机、光照、曝光、贴图准备profile、种子和设备信息 | 待补齐／验收 | 原未qualified室内与独立参考来源继续；原producer归档未找回，恢复的是认证原hash数值再现 |
| RT0-02 | 分转换/解码、BVH、上传、首完整图、采样、降噪、readback/编码耗时与峰值内存 | 待补齐／验收 | 当前qualified域矩阵已完成；未qualified原室内/独立参照/GUI屏幕/map-ready/driverNode物理与完整预算覆盖继续 |
| RT0-03 | 原光栅、Scene/UI编辑、缩略图/headless对照；小型数学场景 | 待补齐／验收 | V05P候选mirror3e-7/历史前80零ULP已通过，463Core/17Job与9Web回归通过；候选344与当前Native保存重开已通过；完整独立参照/GUI统计和CPU生命周期预算继续 |
| RT0-04 | 成功/不支持/失败均记录，不把本机模型全标可用 | 待补齐／验收 | 完整全计划来源资格矩阵继续；室内transmission/volume来源保真按原RT5/6补齐，当前完整质量scope未通过 |
| RT0-A | 固定配方可重复；同SPP与同耗时都有线性与元数据；阈值从波动定 | 待补齐／验收 | 原未qualified室内／匹配独立bias参照与原图降噪／GUI交互等全计划通用门继续；self1024不当无偏，drivercold未知 |

## RT1

| 编号 | 条款 | 当前状态 | 剩余工作／闭合依据 |
| --- | --- | --- | --- |
| RT1-01 | 提升核心不同时改BSDF/BVH，Arena去重复实现 | 待补齐／验收 | 旧lifting输出raw断链仅SHA；当前故意RT3/RT6变化不能继承旧逐位结论 |
| RT1-02 | pathtrace默认关闭，App/frontend转发；OIDN/bake按需feature | 待补齐／验收 | bake feature需要随RT9真实能力接入；不能用空feature宣称完成 |
| RT1-03 | 冻结Job状态机、profile/reasons；4/8ABI选择，初始保留4槽 | 待补齐／验收 | 本次未运行GPU；旧8槽结果不代替当前源码 |
| RT1-04 | 启动required/preferred固定profile；不预留8则回退4或重启提示；模式不新设备 | 待补齐／验收 | Arena锁定入口已恢复；required/preferred profile、设备不足8槽拒绝/回退、模式共享设备的完整原平台资格继续 |
| RT1-05 | 无surface继续pump；DeviceResources/inflight复用 | 待补齐／验收 | 本次未重跑当前Arena最小化；Web后台/隐藏不由Native证明 |
| RT1-06 | Core拆poll/submit/额度；Host统一有限准入，缩略图不等整设备空闲 | 待补齐／验收 | 不授CPU/GPU耗时上限或已提交抢占；不同Host仍需各自运行 |
| RT1-A | feature关/开；提升等价；最小化/cancel/resize/loss/late/close；无窗口同配方 | 待补齐／验收 | 物理device-loss恢复/清理不能由budget.invalidate或偶发driver崩溃替代；当前feature/源码全组未本次重跑 |

## RT2

| 编号 | 条款 | 当前状态 | 剩余工作／闭合依据 |
| --- | --- | --- | --- |
| RT2-01 | 模型/scene/HDR库、source cameras/原灯/环境、支持原因 | 待补齐／验收 | 真实复杂室内sample完整材质运行未在所查证据找到；import preflight不等render acceptance |
| RT2-02 | 对象/场景/输出重组右侧；Raster/Trace/same-camera Split | 待补齐／验收 | 本次没有当前窗口重验；Arena Web Host明确Native-only |
| RT2-03 | 8light+8stage可编辑，修改变Custom | 待补齐／验收 | 当前8+8没有重跑；source model不是全部室内 |
| RT2-04 | 照明/可见背景/接地独立，环境+灯，原灯选择 | 待补齐／验收 | 默认背景图不能证明灯光独立；真实GUI接地历史存在锁屏限制 |
| RT2-05 | 合法来源manifest，EXR实际decode/render | 待补齐／验收 | 未核对旧EXR本机cache当前可用，非支持DWA/deep/multipart等 |
| RT2-06 | shadow catcher/实体地面互斥，透明PNG合同 | 待补齐／验收 | 原首版只直接光有限一致比值；GUI Native/Browser操作未由RT2f解锁，当时锁屏 |
| RT2-07 | 共享RenderRecipe参数，先临时只读导出；项目与HDR资源RT5 | 待补齐／验收 | 不是未实现；Arena原临时状态与正式Project作者合同不能混称 |
| RT2-08 | baseline1/v1作业snapshot+内容/依赖/import profile，CLI严格核对 | 待补齐／验收 | 旧JSON固定shader/profile不能自动兼容当前；当原RT0raw丢失不得改hash复用 |
| RT2-A | 8+8、model+room、背景照明/ground only、自定义保持、GUI/CLI same seed，复杂材质不替换 | 待补齐／验收 | 真实完整室内、部分ground/catcher交互及当前完整case组需补；MathCornell不自动算资源库复杂室内 |

## RT3

| 编号 | 条款 | 当前状态 | 剩余工作／闭合依据 |
| --- | --- | --- | --- |
| RT3-01 | 实际 beauty 样本产生浮点 guide；filter/coverage 一致；预算计新增存储 | 已有实现待闭合 | RT0 固定当前 source/profile 后重用实际 guide/alpha fixture；完整细边运动是 RT3-13。 |
| RT3-02 | 用途正确 mip/footprint；512/1K/2K/原图；总预算 | 待补齐／验收 | 实现并验收剩余 footprint 传播及 emitter/shadow 一致性；严格预算、精确 source/profile 和真实运动细节对照。质量档是否正式 App提供须先归属方案。 |
| RT3-03 | f/cos/PDF/delta；视角能量 lobe 概率与补偿 | 已有实现待闭合 | 当前版本复用原严格数值门，未支持组合依RT6/7按其批准范围闭合。 |
| RT3-04 | 环境/灯光 PMF、发光贴图权重与原 MIS | 已有实现待闭合 | 复用原 PDF/sample/支持 fixture，在当前同 source/profile 上核验；footprint缺口归 RT3-02。 |
| RT3-05 | 固定随机维度/seed；有据低差异/分层档案 | 已有实现待闭合 | 复用独立整数oracle/prefix/pause/tile与8seed；原算法来源固定，不据Sobol名称授无偏。 |
| RT3-06 | 线性HDR/显示/预乘alpha/导出；曝光复用累积 | 已有实现待闭合 | 不同平台出口逐层区分；若后续要求Web正式图像出口，沿已有CLI/Host合同归RT8，不伪装观察raw。 |
| RT3-07 | 白炉与解析场景 | 待补齐／验收 | 先RT0封存当前 source/相机/贴图/显示/预算与注册门，再补该原验收范围，保留失败/未知能力，不降原门。 |
| RT3-08 | 掠射角与 roughness 网格 | 待补齐／验收 | 先RT0封存当前 source/相机/贴图/显示/预算与注册门，再补该原验收范围，保留失败/未知能力，不降原门。 |
| RT3-09 | 黑 HDR 与强光 | 待补齐／验收 | 先RT0封存当前 source/相机/贴图/显示/预算与注册门，再补该原验收范围，保留失败/未知能力，不降原门。 |
| RT3-10 | Mask/Blend 边缘 | 待补齐／验收 | 先RT0封存当前 source/相机/贴图/显示/预算与注册门，再补该原验收范围，保留失败/未知能力，不降原门。 |
| RT3-11 | 原图与降噪图分别量化 | 待补齐／验收 | 先RT0封存当前 source/相机/贴图/显示/预算与注册门，再补该原验收范围，保留失败/未知能力，不降原门。 |
| RT3-12 | 多 seed 平均不能引入新能量偏差 | 待补齐／验收 | 先RT0封存当前 source/相机/贴图/显示/预算与注册门，再补该原验收范围，保留失败/未知能力，不降原门。 |
| RT3-13 | 同尺寸细节与闪烁运动对照 | 待补齐／验收 | 先RT0封存当前 source/相机/贴图/显示/预算与注册门，再补该原验收范围，保留失败/未知能力，不降原门。 |
| RT3-14 | 每项独立前后对照 | 待补齐／验收 | 先RT0封存当前 source/相机/贴图/显示/预算与注册门，再补该原验收范围，保留失败/未知能力，不降原门。 |
| RT3-15 | 16/64/256SPP、8seed及同耗时双轨 | 待补齐／验收 | 先RT0封存当前 source/相机/贴图/显示/预算与注册门，再补该原验收范围，保留失败/未知能力，不降原门。 |
| RT3-16 | 线性/显示PSNR/SSIM/边缘/firefly-invalid与独立偏差参考 | 待补齐／验收 | 先RT0封存当前 source/相机/贴图/显示/预算与注册门，再补该原验收范围，保留失败/未知能力，不降原门。 |

## RT4

| 编号 | 条款 | 当前状态 | 剩余工作／闭合依据 |
| --- | --- | --- | --- |
| RT4-01 | 保持BVH2；有界binnedSAH、退化回退、取消/深度限制 | 已有实现待闭合 | 在RT0当前固定source再测当前builder；性能门由重复波动决定。 |
| RT4-02 | 共享索引/紧凑求交；非求交属性拆分；全驻留/上传峰值 | 待补齐／验收 | 共享索引/真正属性去重候选必须按原算法、完整字段身份与全生命周期峰值做对照；无收益保持关闭。 |
| RT4-03 | 同算法增强8槽对照4槽；材质能力一致 | 已有实现待闭合 | 当前全部支持材质的双ABI原raw门复用；设备不足8明确拒绝，不暗换能力。 |
| RT4-04 | 测驱动批次；只证实遍历瓶颈后才BVH4/有限特化 | 待补齐／验收 | 先分离纯builder/traversal与Host计量，在原场景矩阵确认瓶颈；再决定是否需要BVH4，禁止先实现后拼收益结论。 |
| RT4-05 | 实例TRS TLASrefit、emitter面积；形变/拓扑refit-rebuild策略 | 待补齐／验收 | 先现Project TRS Command/持久identity入口设计，接shared candidate Host worker；定义质量度量/自动rebuild触发与失败保旧图/作者，按GUI+currentGPU验收。 |
| RT4-06 | Cornell冷/热load与trace独立比较 | 待补齐／验收 | 依RT0固定实际作品/import/材质资格；每场景≥5冷/热重复、分开转换/解码/BVH/上传/首图/trace/denoise/readback/编码，保source/hash/环境干扰。 |
| RT4-07 | Rover冷/热load与trace独立比较 | 待补齐／验收 | 依RT0固定实际作品/import/材质资格；每场景≥5冷/热重复、分开转换/解码/BVH/上传/首图/trace/denoise/readback/编码，保source/hash/环境干扰。 |
| RT4-08 | 重复实例冷/热load与trace独立比较 | 待补齐／验收 | 依RT0固定实际作品/import/材质资格；每场景≥5冷/热重复、分开转换/解码/BVH/上传/首图/trace/denoise/readback/编码，保source/hash/环境干扰。 |
| RT4-09 | 大室内冷/热load与trace独立比较 | 待补齐／验收 | 依RT0固定实际作品/import/材质资格；每场景≥5冷/热重复、分开转换/解码/BVH/上传/首图/trace/denoise/readback/编码，保source/hash/环境干扰。 |
| RT4-10 | 全性能阶段/至少5冷热；16/64/256SPP与同耗时 | 待补齐／验收 | RT0统一波动和门；driver编译/加载/上传/trace/导出分开，串行环境资格与未执行格显式登记。 |
| RT4-11 | 结果/命中/法线/索引稳定 | 已有实现待闭合 | 复用这些正式productionbuffer门在当前scene/layout，不授跨所有driver逐位一致。 |
| RT4-12 | 取消响应与前台影响不退化 | 待补齐／验收 | 按固定交互工作负荷测cancel latency/最长停顿/前台影响；物理pipeline Drop no-op/opaque driver未界定不得冒称退款。 |
| RT4-13 | 真实输入→完整新图p50/p95、停顿、停止→正式图、混epoch撕裂 | 待补齐／验收 | 复用collector但冻结真实输入/首完整发布/呈现时间边界，重复当前实际App Native/Web，各metrics先波动后门。 |
| RT4-14 | 峰值CPU/GPU工作集与完整生命周期不退化 | 待补齐／验收 | 先逐owner解决 RT4-20..30，定义managed闭包与明确opaque排除；另测GPU peak及old/new/refit/resize/readback重叠，不简单相加统计或进程RSS。 |
| RT4-15 | 无收益可选优化不默认开启 | 已有实现待闭合 | 每新候选保同源对照/前后/失败原件；门不过关闭，保持能力/预算原语义。 |
| RT4-16 | 纯BVH与纯traversal瓶颈证据 | 待补齐／验收 | 定义稳定builder-only/traversal-only测量，不能把benchmark harness flags变作者/生产第二实现。 |
| RT4-17 | 完整Scene/refit复制/上传旧新峰值 | 待补齐／验收 | 正式Project接入后核所有旧candidate/job/source/input域共存以及额度拒绝/退款；依RT4-05/14。 |
| RT4-18 | 不同ABI材质能力与当前严格兼容 | 待补齐／验收 | 保持原源/固定原Pixel80零ULP；新增WebE8须独立设备资格与验收，不由wasm通过推定。 |
| RT4-19 | 共享pipeline/真实FIFO Browser阶段与性能限定 | 待补齐／验收 | 沿当前串行真实device证据保scope；完整互动p95/并发吞吐/总CPUphysical仍依RT4-13/14。 |
| RT4-20 | 完整CPU Missing: NativeDriverAndExternalActors | 待补齐／验收 | 原生driver/外部actor：确定managed边界与opaque排除，不能用opaque bytes0授全部RSS。 保留Incomplete直到真实证明，不以RT6已知117MB、Web持源297548377B或单phase上界关闭。 |
| RT4-21 | 完整CPU Missing: HistoricalCallbackAndSignalTails | 待补齐／验收 | callback/signal历史尾：有界数量/代次/实际完成后退休，取消不得丢真实回执。 保留Incomplete直到真实证明，不以RT6已知117MB、Web持源297548377B或单phase上界关闭。 |
| RT4-22 | 完整CPU Missing: RegisteredLedgerExternalWeakAndOrdinaryDropTails | 待补齐／验收 | 外部Weak/普通Drop尾：登记与退出控制布局，strong0不代表Weak/控制块已释放。 保留Incomplete直到真实证明，不以RT6已知117MB、Web持源297548377B或单phase上界关闭。 |
| RT4-23 | 完整CPU Missing: LedgerOpenAndRetiringFrameLifetimes | 待补齐／验收 | open/retiring帧：数量/回执/完成callback保活生命周期与限额。 保留Incomplete直到真实证明，不以RT6已知117MB、Web持源297548377B或单phase上界关闭。 |
| RT4-24 | 完整CPU Missing: PipelineExternalOwnersRetirementAndEviction | 待补齐／验收 | pipeline外部owner/退休/驱逐：缓存/租约/creation/wasm detachedPromise真实settle，driver存储仍排除。 保留Incomplete直到真实证明，不以RT6已知117MB、Web持源297548377B或单phase上界关闭。 |
| RT4-25 | 完整CPU Missing: AdditionalDomainServicesAndScopedRegistryOwners | 待补齐／验收 | 设备domain额外服务/registry owners：枚举全部服务闭包/有界共存。 保留Incomplete直到真实证明，不以RT6已知117MB、Web持源297548377B或单phase上界关闭。 |
| RT4-26 | 完整CPU Missing: WgpuOwnedWrapperAndCallbackStorage | 待补齐／验收 | wgpu wrapper/callback存储：Cell边界与opaque区分，不能由sizeof占位覆盖未知量。 保留Incomplete直到真实证明，不以RT6已知117MB、Web持源297548377B或单phase上界关闭。 |
| RT4-27 | 完整CPU Missing: ReadbackNativeErrorStorage | 待补齐／验收 | readback原生错误存储：错误文本/回调/result保活上界、完成排空。 保留Incomplete直到真实证明，不以RT6已知117MB、Web持源297548377B或单phase上界关闭。 |
| RT4-28 | 完整CPU Missing: StatsResultCountAndRetainedLifetime | 待补齐／验收 | stats结果数量/保活：限制外部retain和查询结果，不仅一次query临时值。 保留Incomplete直到真实证明，不以RT6已知117MB、Web持源297548377B或单phase上界关闭。 |
| RT4-29 | 完整CPU Missing: HostCallbacksReportsAndFailureStorage | 待补齐／验收 | Host callback/report/failure：失败路径/并存报表/未知写结果的有界保活。 保留Incomplete直到真实证明，不以RT6已知117MB、Web持源297548377B或单phase上界关闭。 |
| RT4-30 | 完整CPU Missing: SourceLoaderPhaseBeforeFactoryAdmission | 待补齐／验收 | V06a.1 known source/cache/factory同域基础已通过； loader早于factory准入：storage/provider目录/授权map/decode/第三方scratch与当前旧source同驻留，需要前置完整预算。 保留Incomplete直到真实证明，不以RT6已知117MB、Web持源297548377B或单phase上界关闭。 |

## RT5

| 编号 | 条款 | 当前状态 | 剩余工作／闭合依据 |
| --- | --- | --- | --- |
| RT5-01 | 唯一Pbr模型/纹理角色/预算；v1中性与严格拒绝 | 待补齐／验收 | 先按原架构登记diffuse roughness语义/DTO/预算/中性wire、命令/渲染闭合；后阶段字段不提前实现，保严格v1和旧拒绝。 |
| RT5-02 | Material参数/纹理与Recipe语义、schema/Diff/Refs/一次tx | 已有实现待闭合 | 逐新字段复用唯一DomainAdapter/Command，不设GUI写旁路；最新source后相关tests由Root阶段重用。 |
| RT5-03 | HDR/glTF分批映射；required/optional、copy重绑、需求读 | 待补齐／验收 | 按RT6/7已有明确参数/真实source语义分批补映射、Loss与sidecar身份；不把KHRvolume误thin、不改array位置当ID。复杂样本等对应能力后复验，copy/pin保持闭包。 |
| RT5-04 | float texture字节/对齐/nonfinite/decode/display/thumbnail/GPU；RGBA8不变 | 已有实现待闭合 | 复用原format/half全域有限转换/role/GPU/upload/thumbnail门；不同GPU平台实测单列。 |
| RT5-05 | feature-off保存/重开/再次编辑；旧bin非中性拒绝明确 | 待补齐／验收 | 封存featureoff实际bin，正式Command往返/重开再次编辑所有新增块；旧bin固定身份运行strict拒绝，禁止升级历史作品迁移作通过。 |
| RT5-06 | Raster逐材质能力/近似可见；作者不因Unsupported丢字段 | 已有实现待闭合 | 新增glTF/字段逐支持原因显示，RT6/7未支持项显式拒绝；不将oldunsupported状态当current单scalar。 |
| RT5-07 | GUI/无窗口同Command等价 | 待补齐／验收 | 先RT0固定当前项目/source；复用现正式Command/DTO/授权/历史/Storage并按本条缺项补验，平台/CPU/GUI/GPU分层，未执行不计通过。 |
| RT5-08 | Draft不改dirty/revision/history | 已有实现待闭合 | 先RT0固定当前项目/source；复用现正式Command/DTO/授权/历史/Storage并按本条缺项补验，平台/CPU/GUI/GPU分层，未执行不计通过。 |
| RT5-09 | 确认一次事务/无变化零history | 已有实现待闭合 | 先RT0固定当前项目/source；复用现正式Command/DTO/授权/历史/Storage并按本条缺项补验，平台/CPU/GUI/GPU分层，未执行不计通过。 |
| RT5-10 | 取消/冲突/撤权/迟到未知写结果 | 待补齐／验收 | 先RT0固定当前项目/source；复用现正式Command/DTO/授权/历史/Storage并按本条缺项补验，平台/CPU/GUI/GPU分层，未执行不计通过。 |
| RT5-11 | Undo/Redo完整值/引用/身份 | 待补齐／验收 | 先RT0固定当前项目/source；复用现正式Command/DTO/授权/历史/Storage并按本条缺项补验，平台/CPU/GUI/GPU分层，未执行不计通过。 |
| RT5-12 | Save/reopen完整作者/References/saved_images | 待补齐／验收 | 先RT0固定当前项目/source；复用现正式Command/DTO/授权/历史/Storage并按本条缺项补验，平台/CPU/GUI/GPU分层，未执行不计通过。 |
| RT5-13 | 完整Diff与依赖授权/当前root | 已有实现待闭合 | 先RT0固定当前项目/source；复用现正式Command/DTO/授权/历史/Storage并按本条缺项补验，平台/CPU/GUI/GPU分层，未执行不计通过。 |
| RT5-14 | 当前普通v1不变、历史文件仍拒绝 | 已有实现待闭合 | 先RT0固定当前项目/source；复用现正式Command/DTO/授权/历史/Storage并按本条缺项补验，平台/CPU/GUI/GPU分层，未执行不计通过。 |
| RT5-15 | feature-off扩展完整往返不丢字段 | 待补齐／验收 | 先RT0固定当前项目/source；复用现正式Command/DTO/授权/历史/Storage并按本条缺项补验，平台/CPU/GUI/GPU分层，未执行不计通过。 |

## RT6

| 编号 | 条款 | 当前状态 | 剩余工作／闭合依据 |
| --- | --- | --- | --- |
| RT6-01 | IOR/Fresnel/specular、粗糙/光滑透射、thin-wall、TIR、Beer | 待补齐／验收 | Thin仅smooth/nonmetal；Solid仅factor1/white/scalar、外部相机；扩展贴图缺口另列RT6-03。不能标完整日常材质域 |
| RT6-02 | 分层clearcoat及正确能量/PDF配对 | 待补齐／验收 | 一般rough IOR/roughness及独立层normal/map不齐；不能将234rows有限资格泛化任意coat |
| RT6-03 | 清漆独立normal/map；玻璃透射/各向异性扩展图 | 待补齐／验收 | TextureUsage无CoatNormal/CoatWeight/CoatRoughness/Transmission/Aniso用途；活动Solid/Aniso及rough coat拒绝maps。独立coat normal也没有作者字段 |
| RT6-04 | 补完glTF常用扩展导入、开放transmission/clearcoat样本 | 待补齐／验收 | KHR transmission/volume/clearcoat/aniso不在supported_extension；required拒绝，optional只留source loss；不能用Cell手工作者项目替代glTF支持 |
| RT6-05 | 玻璃球/杯、不同厚度、嵌套、粗糙玻璃、车漆、拉丝金属独立参照 | 待补齐／验收 | 未找到完整玻璃球独立图、车漆真实有图模型、Aniso曲面完整品质矩阵的当前封存验收；现有平面/函数/材质球不能全替代原案例集 |
| RT6-06 | 浴室保留原材质与相机运行 | 待补齐／验收 | 源/版本证据没有浴室真实正式导入+原材质原相机出图；搜索命中只有原计划提及 |
| RT6-C01 | 介质栈封闭壳体/嵌套/预算/非法几何诊断 | 有限范围已验收 | 父阶段其它范围继续；有限子条款通过不关闭父阶段 |
| RT6-C02 | 透明阴影声明近似；普通NEE焦散限制披露 | 有限范围已验收 | 父阶段其它范围继续；有限子条款通过不关闭父阶段 |
| RT6-C03 | Alpha Mask/Blend coverage与光学transmission分开 | 有限范围已验收 | 父阶段其它范围继续；有限子条款通过不关闭父阶段 |

## RT7

| 编号 | 条款 | 当前状态 | 剩余工作／闭合依据 |
| --- | --- | --- | --- |
| RT7a-01 | Fuzz/Sheen与布料边缘、准确近似档案 | 待补齐／验收 | Sheen color/roughness/weight扩展图未表示；专门布料边缘/复杂织物画质验收未找到，scalar canonical不是完整矩阵 |
| RT7a-02 | RGB薄膜干涉：weight/IOR/nm厚度/map与膜厚网格 | 待补齐／验收 | 作者/输入/两后端闭包/Inspector与膜厚网格全部未实现 |
| RT7a-03 | 波长色散与棱镜对照 | 待补齐／验收 | 无dispersion作者/波长采样/折射色散或棱镜case；RGB Beer不等于dispersion |
| RT7b-01 | 薄片漫透射与厚度模型区分 | 待补齐／验收 | 没有独立Lambert/diffuse translucency作者closure；不得将thin specular或Raster背面补光授漫透射完成 |
| RT7b-02 | SSS与均匀介质：尺度、路径长度、能量与预算 | 待补齐／验收 | 活动SSS拒maps；IOR非1粗糙界面、曲面厚薄/实例尺度综合独立图矩阵不足；异质介质明确不扩入 |
| RT7c-01 | shader bevel半径/采样，轮廓不变 | 待补齐／验收 | 无bevel作者/邻近几何采样/法线替换profile；mesh生成不是shader bevel |
| RT7c-02 | displacement height/scale与必要细分，更新bounds/BVH且预览导出几何一致 | 待补齐／验收 | 无displacement作者图/细分预算/派生几何链，不能用TRS refit替代顶点改变 |
| RT7c-03 | 程序纹理与投影输入 | 待补齐／验收 | 未找到正式PBR程序纹理输入/evaluator/投影profiles；不扩任意节点网络 |
| RT7d-01 | 相机景深，镜头/焦点/光圈单位 | 待补齐／验收 | 没有lens aperture/focus DOF作者/射线采样；orbit focus_distance是pivot，非DOF |
| RT7d-02 | HDR Bloom只作用场景，不影响EUI/linear export | 待补齐／验收 | 无HDR提取/downsample/合成生产pass；有字段不授功能 |
| RT7d-03 | AgX、曝光/对比/饱和度固定顺序色彩控件 | 待补齐／验收 | RecipeDisplayProfile无AgX，contrast/saturation/gain控制链未实现（EV gain≠全色彩控件） |
| RT7d-04 | 白模临时材质覆盖 | 待补齐／验收 | 无正式Trace白模临时override；FlatColor不是物理white BSDF且不可修改作者材质冒充 |
| RT7d-05 | 后处理不污染EUI/linear，改曝光不清累计 | 待补齐／验收 | 新增DOF/Bloom/AgX/白模还不存在，对新功能的层次/失效矩阵未验 |
| RT7e-01 | Native GPU OIDN评估与适配，CPU/raw fallback明确 | 待补齐／验收 | 没有Native GPU device/interop适配或评估结果；GUI TraceRecipe仍Off-only；不应称CPU实现完成GPU阶段 |
| RT7e-02 | 如需WebGPU降噪：模型/权重/调度/精度/预算 | 原计划条件项 | 原计划是条件分支，尚无Web降噪模型；若未选WebGPU，不应无条件扩成新必做项 |
| RT7-total-01 | 材质/贴图/展示/输出矩阵逐项有实际结果 | 待补齐／验收 | RT6-03/RT7a/b/c/d/e缺口仍多；不能scalar三canonical+shader分支替代整个architecture matrix |
| RT7b-C01 | 均匀RGB/HG介质与SSS低采样quality子域 | 有限范围已验收 | 父阶段其它范围继续；有限子条款通过不关闭父阶段 |
| RT7d-C01 | 旧display共享、曝光不清raw、linearEXR无display | 有限范围已验收 | 父阶段其它范围继续；有限子条款通过不关闭父阶段 |

## RT8

| 编号 | 条款 | 当前状态 | 剩余工作／闭合依据 |
| --- | --- | --- | --- |
| RT8-01 | 现coordinator/授权缓存增加可选Trace thumbnail generator固定配方 | 待补齐／验收 | 未接Trace thumbnail generator，THUMBNAIL_PROFILE1不是TraceRecipe配方身份 |
| RT8-02 | Model/Material与Scene视口接同服务、实际mode/reasons | 待补齐／验收 | 只有Recipe可Trace，正式Model/Material/Scene视口未Trace；保留Gizmo/Draft/runtime/旧图等待与picking完整冻结未测 |
| RT8-03 | 批量source×recipe，驻留复用，PNG/linearEXR+manifest | 待补齐／验收 | 无正式batch service/CLI source×recipe清单、跨Job驻留/结果列表 |
| RT8-04 | 正式CLI同核心同配方无隐藏窗口 | 待补齐／验收 | 单Job CLI完成子域；批量CLI/Model/Scene共享仍缺，完整CPU lifecycle loader/owner契约仍Incomplete |
| RT8-05 | pause/resume same-process、cancel/timeout/failure isolation/bounded concurrency/interactive priority | 待补齐／验收 | 未有批量job scheduler完整暂停恢复/失败隔离；pipelineFIFO专项不等于batch功能 |
| RT8-06 | 缓存完整source/environment/material/algorithm/color；export/hit复核权限 | 待补齐／验收 | Trace thumbnail/output cache完整Recipe/HDR/display/denoise身份未实现；不能把pipeline key当图片缓存key |
| RT8-07 | 100图标/取消切项目/cold-hot/dependency/reopen/bounded memory | 待补齐／验收 | 无100-Trace批量实际清单、取消/换project/冷热/重开/峰值统计；任意100个CPU测试不替代 |
| RT8-08 | GUI配方与headless一致、后台UI响应统计 | 待补齐／验收 | 批量GUI vs无窗口完整源/参数/输出等价、无隐藏窗口与背景任务UI响应尚未验 |
| RT8-C01 | 正式单Recipe无窗口组合入口 | 有限范围已验收 | 父阶段其它范围继续；有限子条款通过不关闭父阶段 |

## RT9

| 编号 | 条款 | 当前状态 | 剩余工作／闭合依据 |
| --- | --- | --- | --- |
| RT9-01 | 已有UV AO/直接-间接-组合漫反射辐照度，coverage/chart/overlap/padding/mip/坐标 | 待补齐／验收 | 无UV texel surface/chart/overlap校验或AO/irradiance Bake；FX bake_view和FBX animation bake不属本阶段 |
| RT9-02 | 抽象采样起点复用积分器；方向性作为后续 | 待补齐／验收 | 无UV surface launch；不复制第二相机integrator，directional output原计划后续不先扩入 |
| RT9-03 | file export与publish/apply两个明确目的地 | 待补齐／验收 | 无Bake CLI/UI source定义、Bake file results、项目候选目的地；PNG写出本身不授Bake完成 |
| RT9-04 | 创建结果资源+绑定已有Scene，一次atomic transaction/Undo | 待补齐／验收 | 不存在Bake domain候选/Scene binding；Extraction现仅一个artifact且不支持auxblobs/arbitraryassets，ImportGraph仅新资源不足完整Texture/blob+Scene绑定 |
| RT9-05 | source依赖/UV/geometry-transform/light-range/algorithm档案与失效 | 待补齐／验收 | 无Bake descriptor dependency与实例UV/atlas binding；共享Model不同实例不能误复用照明 |
| RT9-06 | runtime/光栅消费避免双重照明并reference比较 | 待补齐／验收 | 无irradiance/lightmap用途/消费E÷pi或实时光贡献禁用策略 |
| RT9-07 | 显式自动UV展开，固定license/version/resourcebudget | 待补齐／验收 | 显式autoUV backend未实现；不能仅因为UV0–3存在授自动展开 |
| RT9-08 | AO known occluder/UV seams-overlap/sharedinst/direct-indirect/no-double-light | 待补齐／验收 | 原六类图像与几何case均未执行，不从GLB导入/普通render tests外推 |
| RT9-09 | GUI/CLI/Agent命令等价、冲突取消失败Unknown/Undo/保存重开 | 待补齐／验收 | Bake应用没有命令，所以所有Bake专用write/GUI/reopen/failure等价未验；通用Project tests不授Bake流程 |

## 共用门禁

| 编号 | 条款 | 当前状态 | 剩余工作／闭合依据 |
| --- | --- | --- | --- |
| COMMON-Q | 固定来源；16/64/256SPP+same-time，>=5cold/hot，>=8seed；error/memory/latency记录 | 待补齐／验收 | V04b当前四qualified来源344项矩阵已通过；原未qualified室内、独立bias/降噪、GUI/Web与完整预算仍需补齐 |
