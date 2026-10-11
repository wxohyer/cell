# 材质组合合同

Aniso（各向异性金属）、Sheen（微纤维光泽）、SSS（次表面散射）共用完整作者材质、
正式光栅与路径追踪入口。作者保存范围与 renderer 当前能力分别校验：合法作者值可以保存，
超出渲染能力的组合返回明确 Unsupported，并保留原参数。本文记录当前整合规则和验证状态；
各材质的物理模型与实时近似见[Aniso](anisotropic-metal.md)、[Sheen](cloth-sheen.md)、
[SSS](subsurface-scattering.md)。

## 统一作者状态与活动判据

`PbrExtensions` 的九个成员由同一严格 schema 读取、校验和保存：`ior`、`specular_weight`、
`specular_color`、`transmission`、`clearcoat`、`volume`、`anisotropy`、`sheen`、`subsurface`。
重复或未知字段拒绝；中性扩展保留原 wire 形状。作者编辑使用完整 DTO、Project Command、
Draft 和统一保存历史；renderer 派生字段不能反写作者状态。

| 材质 | 活动判据 | 关闭后的作者状态 |
| --- | --- | --- |
| Aniso | `strength != 0` | 旋转等参数保留 |
| Sheen | `weight != 0` 且 tint 至少一个通道非零 | roughness／tint 保留；全零 tint 没有活动纤维层 |
| SSS | `weight != 0` | radius／scale／anisotropy 保留 |

同一材质最多启用上述一种高级 closure。任意一种活动时，也不能同时启用活动 clearcoat
或 transmission。统一检查在 Domain 到 Trace 映射、Recipe 映射、Trace 准备和 Raster
材质入口生效；各材质仍需通过自己的数值、基础 PBR、贴图和几何能力检查。
作者 schema 不因这个 renderer 限制删除合法组合，拒绝不会清零参数。

关闭时先走非活动路径，不窄化无关的极端作者参数；恢复对应的原 GPU 字段、旧 BSDF
概率和输入档案。全高级材质关闭的回归比较完整准备字节与摘要，不能只检查记录大小或 tag。
作者侧三个新增块不需要增加文件版本或迁移旧格式。

## 固定 ABI 与字段解释

Pathtrace Material 保持 32 条 vec4／512 字节，Raster MaterialUniform 保持 432 字节。
两种 Trace ABI（Compact4、Extended8）消费同一个 canonical CPU owner，材质类型来自
派生判据；所有复用字段必须先按类型解释。

| 消费者／字段 | Aniso | Sheen | SSS |
| --- | --- | --- | --- |
| Pathtrace 活动判据 | `emission.w > 0` | `specular_color.w == -1` | `flags.z == 2` |
| Pathtrace 参数 | `emission.w` 强度，`flags.w` 旋转位值 | `coat_tint.xyz` 加权 tint，`.w` 粗糙度 | `coat_factors.x/y` 相位 g／weight，`specular_color.w` IOR |
| Pathtrace 派生数据 | `coat_factors.w` 动态能量表偏移 | 固定 LTC 系数 | `coat_tint.xyz` 世界单位 sigma_t |
| Raster 活动判据 | `coat_tint.w > 0` | `specular_map_flags.z == 1` | `specular_map_flags.z == 2` |
| Raster 参数 | `coat_tint.w` 强度，`params.y` 旋转 | `volume_log.xyz/w` 加权 tint／粗糙度 | `volume.xyz/w` 平均自由程／weight，`volume_log.w` 相位 g |

Pathtrace `flags.z == 1` 仍代表实体玻璃；其 `coat_tint.xyz` 是 sigma_a。Sheen 的负 tag
不会与非负透射 IOR 混淆。Raster 的 closure tag 是类型枚举，不能把 Sheen 与 SSS 按位叠加。

SSS 的 `coat_factors.x` 是相位 g，**非零 g 不能被误判为 clearcoat**。
清漆判据先确认 `flags.z == 0` 且 `specular_color.w != -1`，再检查正清漆权重；
普通清漆、rough Lambert coat、rough PBR coat 共用该解释。准备 owner 在场景组合判断之前
生成清漆事实，因此 SSS 的 g 不会引入 Clearcoat 专属 RR 设置要求。

Aniso 动态能量表在纹理／环境后、固定 BSDF 表前，按 f32 `(roughness,strength)` 位键
去重，最多 16 组。两 ABI 共用 texels 与绝对偏移；Extended8 将动态表放在纹理绑定，
固定表独立绑定。已有 texel、驻留、暂存和取消预算继续生效；表生成失败不发布部分 owner。

## 不同物体与场景档案

同一材质的互斥规则不禁止不同物体分别使用不同 closure。准备 owner 根据冻结后的完整
材质事实生成输入档案，不要求宿主手动提供“组合支持”开关。

| 独立物体组合 | 当前光追通路与输入档案 | 限制 |
| --- | --- | --- |
| 单一 Aniso／Sheen／SSS，加普通 PBR | 相应专用 prepared profile | 继续通过各材质能力检查 |
| Aniso + Sheen | `COMPOSITE_SURFACE_PREPARED_INPUT_PROFILE` | 表面 BSDF wrapper 消费各对象自身参数 |
| Aniso／Sheen + 独立 Thin／Coat | surface 组合档案；保留 Thin／Coat 场景 specialization | 原 Thin／Coat 场景与设置限制继续生效 |
| SSS + Aniso／Sheen | `COMPOSITE_CLOSED_PREPARED_INPUT_PROFILE` | 闭介质几何、相机与深度约束继续生效 |
| Solid + Aniso／Sheen／SSS | closed 组合档案 | 介质不相交或严格嵌套，使用原有界 owner 栈 |
| Solid／SSS + 独立 Thin／Coat | 明确 Unsupported | 当前闭介质积分器没有独立 Thin／Coat 表面层分支 |
| Thin + Coat | 明确 Unsupported | 沿用原首版场景互斥限制 |

surface 档案为 `cell-pathtrace-material32-composite-surface-anisotropy-sheen-v1`；
closed 档案为 `cell-pathtrace-material32-composite-closed-anisotropy-sheen-subsurface-v1`。
表中“通路”描述当前准入与调用实现；混合场景 GPU 像素、Snapshot 重放和编辑器验收状态
见下节，不从独立材质结果推定。

Sheen 评估／采样是外层 wrapper，非活动时直接转 base BSDF；Aniso 的方向能量、双轴
评估／采样保留在 base 内部。base sampler 使用 base evaluator，避免重复包装 Sheen。
Thin 的 `t=0`、Coat 的 `weight=0` 和 closed integrator 的普通物体分支继续调用外层
wrapper。SSS／Solid 的介质边界与体内事件使用各自 tag；普通物体仍使用自身 BSDF。

closed 场景继续由统一实体几何资格验证闭合、流形、连通、正体积、自交与严格嵌套关系。
相机需处于每个介质包围盒外，near plane 不能穿过包围盒；8 个实体、每体 16,384 面、
64 MiB 几何暂存与已有工作预算继续生效。SSS 仍采用有限深度随机游走，体事件无 NEE；
增加其它表面材质不会授予新的介质能力。

Snapshot 的 Solid renderer specialization 名称代表共用 closed pipeline，实际 prepared
档案区分玻璃、单一 SSS 和 closed 组合。输入摘要覆盖档案、完整材质／几何／texels与
相关准备事实，Shader SHA 也参加身份校验；重放必须重新核对输入档案、摘要与 specialization。
只增大 profile 白名单不能替代这些一致性检查。

## 当前集成验证状态

2026-10-11，`raytrace` 的 `cea67aed` 基线整合三份 candidate。当前来源与验收摘要见
[集成证据](../../docs/development/evidence/advanced-materials-2026-10-11/summary.json)。
本机完整日志、原始浮点图、正式项目、Native 应用包及固定项目快照保存在
`/Volumes/App/codex/Cell-raytrace-qa/rt6/advanced-materials-integration-01`。

| 检查层次 | 当前集成结果 | 解释 |
| --- | --- | --- |
| 作者格式、导入、Command | Material 15、Import 18、Scene unit 23、Project 14 通过 | 完整九成员、关闭保值、Draft／Cancel／一次事务、冲突、Undo／Redo、保存重开；原始日志在 `author-merge` |
| asset_preview 单元 | 182 passed、0 failed、11 ignored | 已包含三个新组和合并 Draft；ignored 项未冒充通过 |
| Editor 调用方回归 | Material 69、CLI 12、Raster input 8、Trace input 15 通过 | 四组共 104 passed；两个 fixture generator ignored，未用它们替代本轮正式项目生成与实际 Native 验收 |
| render 单元 | 最终 429 passed、0 failed、32 ignored | 首轮 3 个 current Shader SHA 钉子失败，更新当前来源后复跑；历史冻结 Shader 字节与 hash 不变 |
| Naga／来源合同 | 三个新材质来源与七个既有 probe 通过 | 所有 probe 的 Surface 尾部统一；Extended8 补齐动态纹理 binding 6 与固定系数 binding 7 |
| 数值 GPU probe | Aniso、Sheen、SSS 两 ABI 通过 | Apple M4 / Metal；保留真实源、输入、输出、error scopes，未改原门限 |
| 正式单材质 RenderJob | Aniso 108 area-light jobs 与 furnace；Sheen 12 jobs；SSS 12 jobs 通过 | authored tangent／handedness／非均匀变换、NEE／MIS、方向能量、吸收、权重与关闭路径；准确 case 数见各测试记录 |
| 混合场景 RenderJob | 22 次 64×64 / 64 SPP、两 ABI 通过 | Surface 与 Closed 都实际执行 Aniso／Sheen；Solid／SSS 检查独立 Beer 公式；11 对原始图逐字节一致、invalid=0、scopes 为空 |
| Raster | Aniso direct／IBL、Sheen direct／studio、SSS 像素与关闭恢复通过 | 真实几何与 HDR；既有玻璃吸收／恢复回归通过，仍为各文档声明的实时近似 |
| Snapshot | 2 条组合回归通过，各覆盖 3 场景 × 2 ABI | freeze／encode／decode／fresh prepare／verify；错误 transport、profile、ABI、digest 拒绝；不代表文件来源重载或 GPU Snapshot 回放 |
| 既有材质数值回归 | 194-case 原始 BSDF furnace、实体玻璃 slab 与 oblique/Cycles jobs 通过 | 当前集成 Shader 执行；历史 raw 字节门的独立失败见下节 |
| Native 作者验收 | 三材质各关闭保存重开，再恢复启用保存重开通过 | 关闭快照 PR23、启用快照 PR27；正式解析比较完整 Material，最后仅旋转／纤维粗糙度／散射倍率三字段与初始不同 |
| Native 实际运行 | 三配方 128×128 / 64 SPP 窗口运行完成 | Aniso／Sheen 为 Compact4 Opaque；SSS 为 Compact4 Solid、`CELL_SOLID_TRANSPORT=1`；六张光栅／光追截图保留 |
| 正式 CLI 来源与 GPU | 三配方 completed、min/max SPP=64、invalid=0、三类 error scopes 通过 | Read-only PR27 快照；实际冻结 sources 与独立 CPU inspect 完全一致，材质 revision 对应恢复后的 published Head |
| Web | render、asset_preview、scene_editor 的 wasm32 pathtrace 检查通过 | 本轮未进行 Web 浏览器实际运行 |

混合场景首轮保留为 `composition-tests/composition/gpu-01`。旧 Surface 灯偏向金属，
Sheen ROI 独立 f64 面积积分期望为 0.000328927，实际 0.000328903，低于预先固定的
0.001 差异门。增强 fixture 保留原灯并增加朝向布料的面积灯；独立 32/64 阶积分收敛后
期望约 0.0054774。原门、64×64、64 SPP、反弹与所有其它条件均未降低，`gpu-02` 全部通过。
首轮失败没有覆盖或删除。

### 未关闭的质量与严格兼容检查

1. **SSS 小亮窗、64 SPP 的 Native 图像存在明显稀疏噪点。** 本轮验证了真实闭介质通路、
   数值、保存重开和采样完成，没有授予这个光照条件下的高质量视觉验收。当前体内事件
   无 NEE、无降噪，有限深度随机游走也不是 Cycles Principled SSS 的完整替代。
   Raster 的包裹漫反射只是一项实时近似，不能用其干净画面证明光追低采样已收敛。
2. **历史 Material30 v7 与当前 Material32 的严格 Pixel80 字节门未通过。** 两 ABI 的
   case0 都只有 pixel125 B、pixel136 G 的累积色各差一个 ULP，最大绝对差
   `1.4901161193847656e-08`；其余六组 ABI/case 原始字节完全相同，当前两 ABI 彼此完全相同，
   counts／guides／finite／lighting／scopes 均通过。与上一版 exact 原件比较，全部场景上传
   和两次 Uniform 字节仍完全一致。四轮局部分派／算术隔离试验未改变这两处差异，均已还原；
   没有更新历史参考、降低门限或添加旧 Shader 生产回退。离线 Naga／AIR 的中性核心算术
   相同，但无法据此确认最终 Metal ISA 的原因，因此不宣称历史 GPU 原始字节兼容。

`legacy-neutral-regression-01..04.log` 与固定 raw 原件保留全部失败。
`render-rust/neutral-diagnostic-conclusion.txt` 记录排除输入变化的证据和离线分析限制。
此前独立工作树的 GPU／Cycles 证据继续标注原来源，不外推为本轮完整 renderer parity。
