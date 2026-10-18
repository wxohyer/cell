# 光追审查缺陷修复与运行记录

基线：`main`／`9649448fbc84302b27eb46522d8642b95018fe01`，修复分支
`codex/pathtrace-audit-fixes`。本批处理2026-10-14审查中的五项缺陷，并真实复现极小三角形候选。
原审查是静态检查与局部CPU复核；本页只按本轮实际测试和运行结果登记。

后续用户授权修复S4缺陷，见[尺度稳健性修复与最终验收](path-tracing-scale-fix-2026-10-18.md)。
本页S4保留当时“已复现、未修复”的冻结记录。

## 阶段与退出条件

| 阶段 | 修复范围 | 退出条件 | 当前状态 |
| --- | --- | --- | --- |
| S1 输入与相机 | 超大有限法线/灯光方向不归零；prepare与共享相机投影、裁剪校验一致 | 修前失败、修后完整prepare回归；普通输入浮点位保持；实际两ABI光照/相机图像检查；文档后提交 | 已提交 `a006a1ec` |
| S2 动态高级材质 | 活动Aniso MR patch要求重新prepare；Solid/SSS变换不绕过闭介质资格 | 拒绝原子性、精确no-op及普通Opaque更新/refit保留；实际Job/两ABI回归；文档后提交 | 已提交 `5f3a1bb3` |
| S3 配方输入恢复 | 全部数值字段非法Confirm结束segment并保留最后合法完整Draft | 真实Widget与正式reducer回归；Native/Web非法输入后继续编辑、确认、保存重开；文档后提交 | 已提交 `e569ca1a` |
| S4 极小三角形 | 同一世界几何的普通表达、精确二进制缩小和原1e-15表达 | 两ABI生产closest/Beauty复现确认，固定原输入与失败图；本轮不扩大为第六项积分器修复 | 已真实复现，工具与证据已归档 |

每阶段只提交对应边界，已通过的检查不无故扩大重跑。核心动态API的保护不新增作者字段或
Project写入路径；正式Recipe仍使用原冻结输入和同设备作业。需要重新准备时明确拒绝，
不修改作者值或静默换材质。原镜面、历史累计与SSS质量门按具体生产组件变化判断是否需要复验。

## 本机输出与验证口径

本机日志、截图、渲染、QA项目、验收应用及临时文件统一位于
`/Volumes/App/codex/Cell-pathtrace-fixes-2026-10-18`。构建使用现有Cell专用缓存
`/Volumes/App/codex/cell/build-cache`、锁定工具链及`--locked`；不升级依赖。
实际GPU、Native窗口和Web运行分别记录，编译和默认忽略的GPU测试不作为运行通过。

本批不新增GUI降噪/导出、通用视口、材质扩展、批量或Bake；这些仍按原路线单独实施。

## S1 实际结果

新完整prepare回归在仅加测试的原主线上得到1通过/3失败，分别证实大有限向量归零、
合法窄FOV被拒和非法正交参数漏检。修后4项全部通过；普通归一化结果逐浮点位保持。
`prepare`直接复用现有`camera::frame`，不添加预览裁剪策略或改变作者字段。

实际Apple M4／Metal，两ABI各9个32²/8SPP非发光光照画面，共18图。大法线、
Directional/Spot大方向、FOV .5与正交unused FOV0的候选分别与既定合法控制比较，
本轮所有RGBA最大差与相对L1均为0；每图都有非空受光主体、finite guides、invalid=0、
diagnostic=0。Root直接查看了两ABI输出。PNG仅为固定可视化，数值断言使用原线性RGBA。

原件见[S1归档](evidence/pathtrace-audit-fixes-2026-10-18/s1/archive-manifest.json)，
[GPU逐图收据](evidence/pathtrace-audit-fixes-2026-10-18/s1/capture.txt)与
[修前失败](evidence/pathtrace-audit-fixes-2026-10-18/s1/s1-before.log)。这些为真实无窗口Core作业，
不冒充Native/Web作者表单验收，后者在S3独立执行。

## S2 实际结果

只加入回归和等价批次验证helper、尚未增加两个守卫时，CPU结果为1通过/2失败/1忽略，
直接证实错误准入。增加守卫后3个CPU回归通过，覆盖patch批次原子性、Glass/SSS交叠与
缩放/移动拒绝、原数据/队列/digest不变、精确packed no-op和普通Opaque refit保留。

两ABI实际Job验证direct/Job/tagged拒绝后的状态保持；合法普通材质pending patch完成真实
64²/4SPP光追后，再次拒绝三种入口，保留同一完成图Arc、逐bit像素、epoch/tag及无新工作。
每ABI7次实际tracked提交、4个采样batch；guide证明有非空几何且受光，invalid/diagnostic均0。
Root查看了实际图像。原`pathtrace_abi`材质patch/相机/resize图像合同、
`pathtrace_refit`两ABI的exclusive对照及恢复base也实际通过。

闭介质限制作用于整个场景，包含只移动其中的普通物体；活动Aniso的相同值MR请求也明确拒绝。
这是要求重新验证派生表/几何资格的有限动态API边界，不影响作者合法值的保存。

## S3 实际结果

原前23字段条件下，新增真实Widget回归稳定失败于`rr-width`。修后width/SPP小数、
非法FOV/near的确认均恢复最后合法Draft，下一字段真实Begin/Confirm及Apply可继续，
完整定义经正式领域reducer核对。开启/关闭pathtrace的完整Inspector组各19项通过；
新增直接遍历4种非法输入，加上原有5个质量字段，不能称28字段输入穷举。

Native沿正式入口、签名helper与默认功能构建；Web使用正式Trunk/web-dev构建，均开启
pathtrace且使用锁定依赖。首轮Mac锁屏后，用户手动解锁，实际窗口验收已恢复并完成。
两个平台都经正式GUI创建项目、导入GLB、创建配方，输入width=1.5、SPP=1.5、FOV=180、
near=-1，确认恢复512/64/45/.01并保留先前合法曝光.25；随后继续编辑64²/16SPP。
Apply后一次Undo回到未绑定来源、512²/64SPP/EV0，一次Redo恢复完整修改；Save后Native
正常退出重启、Web刷新，再经打开项目和配方入口确认模型引用、64²/16SPP/EV.25持久保存。
两个平台重开前后都完成16/16SPP并直接查看绿色发光测试面，Web警告/错误日志为空。
这是最小回归场景的可见性验收，不代表完整艺术场景的质量评价或GUI OIDN执行。

Web首次使用原`cutout.glb`时，默认mip-threshold-v1将细密alpha平均为.5、低于cutoff .6，
得到全裁剪空图；该行为已在RT3j历史证据记录。本轮随后经正式导入切换同组未经修改的
`opaque-endpoint.glb`，完成可见图验收。Native仅导入后者。模型原件SHA、构建/source收据、
实际持久化配方副本、截图及执行记录见[S3归档](evidence/pathtrace-audit-fixes-2026-10-18/s3/archive-manifest.json)。
验收应用与QA项目保留在本机输出目录，未纳入源码版本控制。

## S4 极小三角形已确认的缺陷

实际Apple M4／Metal，Compact4精确4槽与Extended8精确8槽，各运行普通参考、
本地`2^-50`配倒数实例、本地`1e-15`配倒数实例。世界bounds、相机、64²尺寸、
seed137和8SPP保持相同，分别读取正式Beauty与closest-depth，共12图。

| 两ABI结果均相同 | 普通参考 | 精确二进制缩小 | 原十进制缩小 |
| --- | --- | --- | --- |
| Beauty命中像素 | 1380 | 0 | 0 |
| closest-depth命中像素 | 1380 | 0 | 0 |
| 中央256像素覆盖率 | 1 | 0 | 0 |
| invalid / diagnostic | 0 / 0 | 0 / 0 | 0 / 0 |

这证实同一世界几何会因本地尺度表达而静默漏画，属于**已确认、尚未修复**的问题。
Root直接查看参考和空图，并独立解码12份float32读回核对覆盖率。
本轮按用户范围修复五项、复现确认这一项，未修改生产WGSL，不冒称极小问题已修。

可复跑的手动工具为[scale表达复现example](../../render/examples/pathtrace_scaled_geometry.rs)：

```sh
CELL_PATHTRACE_SCALE_CAPTURE_DIR=/Volumes/App/codex/Cell-pathtrace-fixes-2026-10-18/gpu/tiny-confirmed \
cargo run --locked --offline -p render --features pathtrace --example pathtrace_scaled_geometry
```

等值失败但所有捕获完成时明确exit1，环境/断言失败为101，未来等值成立为0。它不是预期通过的
GPU门，不把故意失败测试混入常规套件；关闭feature时example仍可编译，运行会明确exit2。
[原始收据与参考/空图](evidence/pathtrace-audit-fixes-2026-10-18/s4/archive-manifest.json)已归档。
后续修复还需同时验证求交、Surface几何法线、emitter NEE/PDF、普通输入旧像素与原数值门；
不能仅用发光主可见图恢复就认定整个数值路径正确。
