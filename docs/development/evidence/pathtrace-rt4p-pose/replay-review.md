# M49 Native pose replay 最小接入审计

读取基线 `raytrace` / `7f6a2b78`；开始时工作区干净。本报告只读现有CLI/snapshot/loader/capture/CPU owner路径；未编译、测试或运行GPU。新pose schema由主代理实现，以下是接入边界，不表示它已落地。

## 已有正式顺序

- `arena/raytrace/src/bin/headless.rs:128/192`：严格read_snapshot → Snapshot.load → loader读取/compose/prepare。
- `snapshot.rs:521–645`：load先检查模型/环境原文件长度及SHA、转换工具，然后验证实际GLB receipt、source scene/import snapshot、环境receipt、base prepared SHA、material indices、source camera及固定origin相机。
- `loader.rs:61`：LoadedScene.base是compose之前的原model；LoadedScene.scene是stage/environment/lighting compose之后的CPU输入，prepared是后者的不可变GPU准备。不能把这两种instance ordinal混用。
- `headless.rs:225/282`：相机和trace settings按prepared.origin恢复，包含receiver/grounded设置。MR patches仍是配方material_overrides，不改canonical prepared数据。
- `headless.rs:380–496`：output_snapshot在GPU之前冻结，可先写write-recipe。当前plain SnapshotCapture只保存base，freeze计算base SHA；新pose必须在此保留，不能丢失后再把base误标有效输入。
- `headless.rs:544–591`：Job构造与ABI资格 → settings/MR patch/tile →正常advance至is_complete。最终Raw图像先用于NPY，再按已有OIDN/display顺序写PNG。

## 建议的最小prepare_pose契约

`Snapshot::prepare_pose(&LoadedScene, budget, cancelled) -> Result<Option<Arc<InstanceRefitCandidate>>>`

1. 独立调用仍应验证Snapshot及exact loaded source/base资格，不假设调用者必定刚经过load。无pose返回None；静态replay路径保持原行为。
2. pose的完整worlds按prepared原source ordinal排列，必须对应**loaded.scene.instances**，包含临时stage新增实例；不能只取loaded.base.instances。若schema仅允许原model pose，必须在Host明确补齐stage身份世界矩阵后才传Core，不能静默截断。
3. 在借用/分配worlds之前按schema的矩阵数量与字节上限准入，validate count/ordinal/finite affine，检查取消。最终由正式 `cpu_prepare::prepare_instance_refit_with_budget` 准入并注册candidate及base共享keeper；不可裸Arc::new绕过Host CPU owner。
4. base仍不可变；检查artifact base SHA，再由candidate.render_input_digest检查effective SHA。digest是base静态流加三动态段的canonical域；不能用dynamic_digest代替，不把MR参数混入该SHA。
5. 相机、近远裁剪、receiver、环境旋转、随机种子及SPP全部照原配方，不重新fit、不改origin。CameraSnapshot可用candidate.bounds进行范围校验，origin仍是base.origin；移动后对象离开镜头不是自动fit理由。
6. 失败或取消丢candidate/worlds临时owner，loaded base与原文件不变。没有GPU创建、上传或Project作者迁移。

## CLI落点与Job

在load返回后、LoadedScene拆字段之前准备pose，可把此工作纳入现有load_wall_seconds，更新描述为包含pose validation/preparation；若单列计时，必须也加入accounted_wall_seconds，不能让它成为未说明的性能残差。

保留candidate Arc、base/effective预期SHA直到输出资格检查。构造Job仍传loaded.prepared；设置settings及MR因素后、首次advance之前调用set_instance_refit_tagged(candidate,固定CLI暂态tag)。这是一次同步CPU结果，不需要异步request ticket；两个reset在首次pump前可以正常coalesce。base-return candidate的changed0 no-op允许，但仍验证其effective SHA。

Job已有初始upload/refit门槛、旧工作退役及first-new-sweep读回策略，继续使用原target/tile/advance/poll。不要直接改PreparedScene、Job完成计数或裸scene buffer；不需要新domain/editor链。

## 输出资格必须闭合

### 早期write-recipe

GPU前写recipe代表一个**CPU-qualified desired job artifact**，不是完成输出证明。SnapshotCapture应冻结pose及effective SHA，与既有来源/参数/ABI一起序列化；无pose仍使用static资格。pose静态base必须继续写base SHA，不能改base_prepared_input_sha256的含义。new_for_tracer当前仅接受static base，不能用它去通过已applied非base姿态。

### 完成后的PNG/NPY

在创建任何完成输出前统一检查：

- Job.is_complete；image尺寸、target sample数、finite/invalid及epoch与当前Job一致。
- 无base upload/refit pending；tracer.applied_prepared_input_digest成功且等于CPU-qualified effective SHA（无pose时base SHA）。ABI等于冻结配方。
- MR factors/camera/settings/display/denoise分别匹配冻结参数；canonical SHA不证明临时MR。

目前 `capture.rs:61–111` validate_image+snapshot.validate仅检查尺寸、debug/background及过滤资格，**不证明image来自该scene/pose**。最小本段可在CLI进入Raw/filtered capture和PNG之前做共同实际Job检查；不要把只传TraceImage+Snapshot的公共函数描述成已经验证GPU scene身份。

NPY原有metadata-last协议可复用：它保存完整recipe并列recipe SHA，Raw/filtered使用相同pose-qualified snapshot，不改线性RGB/coverage/guide/samples语义。新的pose不必复制进16KiB manifest；完整pose存recipe，manifest沿用recipe文件SHA。取消/输出失败仍不发布complete metadata。

### performance report

complete=true除了既有batch.valid/sample_pixels，还要求上述effective资格。identity保留base SHA，另写effective SHA及pose存在/身份摘要；frozen_recipe_sha256涵盖序列化pose。不能只报base SHA使不同姿态看似同一实际输入。

当前geometry统计来自performance_prepared（base）且BVH topology/build统计不变，可以保留但明确历史build/base retained范围；candidate retained/peak需独立字段或明确报告未覆盖，不能把base retained当本次全部CPU输入所有者。batch non_sampling自然包含base/refit copy，不谎称GPU timestamp或单纯sampling GPU耗时。

## 必须验证的最小闭环

- 无pose旧路径；base-return pose；非均匀/negative TRS pose：重读artifact → source/base/effective核验 →两ABIJob →同seedRaw/guides与M46 exclusive同位。
- world数量/ordinal、base/effectiveSHA、profile、finite/singular、source SHA变化、取消/预算拒绝均在GPU/output之前失败，原loaded/base不变。
- frozen camera origin与MR保留；pose重写recipe与NPY的recipe SHA一致，Raw/filtered共同有效输入。
- 真正出版PNG/NPY/perf前pending/不匹配effective拒绝，不生成complete=true；性能计时与owner范围明确。

尚未验证新schema的实际字段、严格解析/资源上限、序列化、CLI接线、文件重开、GPU输出或Native窗口。本报告不作它们已经通过的声明。
