# RT0 V04a：原哈希一致的历史再现与当前来源资格

日期：2026-10-12。当前基线`09934337a8f996169d7c435129559b24869f24b1`。
本版恢复原RT0数值文件的可访问路径并核对当前原来源，不改变算法／原门；RT0整体与完整计划继续开放。

## 原记录与断链

原capture指向`/private/tmp/cell-raytrace-ca75-captures-20261006/rt0`，根和旧debug目录已经不存在。
原[12个portable哈希](../pathtrace-rt1-2026-10-05/baseline-equivalence.json)保留。
限定检查177个PNG／NPY没有原hash，未找到认证原producer binary；当时未登记binary SHA、严格recipe或完整source receipt，
本版不倒填它们。当前NASAcli输入虽仍存在，不能仅凭存在或mtime认定历史source未变。
审计见 [history-audit.json](history-audit.json)。

独立RT4a归档仍完整：33job的231个必要文件在Q，180项原payload／PNG／recipe哈希全部吻合，
两冻结binary及三原来源也吻合，见 [history-artifact-inventory.json](history-artifact-inventory.json)。
它的seed／profile／shader不同，不当RT0原件替身。

## 隔离历史构建与实际再现

在Q完整archive `e8107a92799405347841bb7e232327ca6aa804fb`，旧1.99.0工具链与源码保持。
独立复核3680 tracked blobs，仅三个tracked修改：Arena Cargo.lock、lib接线、Headless诊断flag／序列化；
新增capture writer精确来自首次tracked `126f0c57`，只在原completed image后、denoise前只读输出NPY。
未改来源载入、shader、采样、readback、数学或RGBA／guide值。
Trace旧shader SHA `73bcacd06f54f5a65d09766dcee53366768b7dcd61fabe317bff0024c6336dfd`，
resolve SHA `acf96d737daa290f43f8ab5c61e4303ddf8fedf6b2095875bd4a0f04d4e19e83`均与原Git逐字节一致。
325个LFS实体均与原oid一致，SimSun为10,499,104B；archive-proof的lfs空list仅未枚举git archive自动实体化，不表示无LFS。
ignored Node_modules使用同lock的依赖目录，另有运行产生的专用target／asset-cache；不是源码改动。

原Arena lock本身不能`--locked`构建，初始失败已保存。只在隔离副本离线重解析：
移除23个不可达项、7项仅依赖列表变化，保留包没有新version／source／checksum；原lock保存。
随后Native构建以`--locked --offline`通过，工具链／依赖未升级。
证据：[legacy-lock-change-proof.json](legacy-lock-change-proof.json)、[legacy-capture-shim-proof.json](legacy-capture-shim-proof.json)。
初次proof探测错误地使用src/trace.wgsl路径，实际shader在shaders；原错误保留，最终独立全源码核对通过。

按原256²／16SPP／6反弹／无降噪／EV0，seed7／11／13及原背景、Rover NASAcli/HDR/lightbox运行三实际Metal作业。
所有作业完成、invalid0、min/mean16；三个PNG与九个beauty／albedo／normal NPY全部精确匹配原12SHA。
[reconstruction-proof.json](reconstruction-proof.json)登记新binarySHA和命令。
这是**原哈希一致的重新再现**，不是找回原producer／原文件；原文件已缺失，未宣称与仍在原件直接bytecompare。
独立核对见 [independent-review.json](independent-review.json)。

## 路径恢复

实际持久数据在 `/Volumes/App/codex/Cell-raytrace-qa/rt0-rt9-completion-01/v04/reconstruction-e810-attempt-01`。
`restored-captures-root/rt0`连接这些数据；仓库`captures/rt0`直接指向持久Q路径，避免再依赖临时目录。
原`/private/tmp/cell-raytrace-ca75-captures-20261006`作为兼容软链接连接同Q根。
每case暴露原direct channels与明确的raw子目录，两入口共24项原hash核对通过。
旧兄弟目录未凭空补成存在。链接为本机ignored生成物，版本化证明见 [restored-link-proof.json](restored-link-proof.json)。

## 当前实际来源资格

固定当前V03c binary和原内容／参数，不修改配方来通过资格检查：

| 来源 | 当前真实结果 |
| --- | --- |
| 原RT4a Cornell／Rover／100实例 | supported；256²16SPP，seed81，原相机／HDR／光照／背景，raw＋当前strictrecipe完成 |
| 原内置Materials | supported；同16SPP资格，完整捕获 |
| 原modernbathroom相机1／3 | Unsupported：材质扩展保真未表示，包含transmission；未替换材质或场景 |
| 原Veach room相机0 | Unsupported：transmission／volume语义未表示；未替换场景 |

这些室内素材实际存在且已有Draco／Meshopt decoder，不能把材质失败说成缺少压缩解码器。
它们保留在未通过清单，不计质量／性能green；后续按原RT5/6材质来源范围补齐。
[资格记录](current-fixture-qualification.json)包含实际命令／错误／身份，失败不发布success report。
资格运行可能与隔离历史CPU编译重叠，不用于性能统计。
100实例不是100图标，RT8范围保持。

## 后续原矩阵

344个当前实际作业已经登记并串行启动：四qualified来源×两ABI、每组5真空派生cache/5随后warm、
16/64/256SPP×8seed81–88、同耗时双轨，以及1024SPP seed999自方差参考。
同耗时窗口先由warm重复中采样段median冻结；无预设加速比／PSNR最低值，无人工延迟。
Builtin的derivedcache不适用，OS／driver cold未知。
该矩阵尚未结束，不能授完整通过；独立full-source bias reference与未qualified室内仍missing，
self高SPP不当无偏证明。原图／降噪／UI响应和预算覆盖按原条款继续。
文档569份、diff检查、128条原编号与原计划SHA核对通过，见 [gates.json](gates.json)。
本版[当前总清单](../../path-tracing-current-status.md)只关闭本次实际证明的原hash路径恢复，整阶段保持开放。
