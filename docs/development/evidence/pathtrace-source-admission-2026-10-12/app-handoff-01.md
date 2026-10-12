# V06a.1 App 同域基础接线交接

基线`2c6190e3c7806b96f46492c52590a21d9c4ea5ae`。八个owned文件已冻结，完整SHA见同名JSON；App agent停止编辑/Cargo，不提交、不运行GPU/Native UI。

## 实现

1. 正式CLI在首个新GpuErrors Arc/deadline/control owner/IO之前创建唯一512MiB CPU域，预留原H、report、typed控制header和原Recipe字节上界。Provider/catalog/descriptor/serde/private heap仍未取得完整合同。
2. 严格optional-domain Cache原真实producer准入由Cache agent实现；App将真实cache+entry receipts原子cover，继承同一opaque keeper。冻结环境prefilter与Root新增model-bridge事前callback、后续factory各typed forecast接同域。P已有S/cache/report/H/control，scope cover减去单独fixedcontrol，不P+C0或先refund。
3. CpuLedger保原checked数值拒绝边界，成为同域facade；stats/报告至少max原P和domain实际已保留峰。sourceSome但caller cap更小时，existing peak超cap事前拒绝，不改旧receipt/stats。未带domain的旧public入口沿同实现。
4. Frozen/Trace/PhaseBase/Inspection/cache与outer CLI保持samekeeper；Trace和PhaseBase末字段保证包装器内对象先Drop。RenderFailure预算字段在原Job/denoise之后，正常handler/retry排空保留。裸prepared/plan/payload/reportVec逃逸和public未排空failure直接Drop的async尾部仍Missing，不泄漏或另建callbackAPI。
5. 原8MiB/64MiB ReadBudget、Recipe256KiB、device512MiB、frameCPU/upload16MiB、shader/sampling/作者格式及完整11Missing保持。

## 文件

- `app/cell_editor/src/recipe_render_cli.rs`
- `app/cell_editor/src/recipe_render_job_cli.rs`
- `app/cell_editor/src/render_recipe_input.rs`
- `app/cell_editor/src/trace_recipe_input.rs`
- 对应既有`recipe_render_cli_tests.rs`、`recipe_render_job_cli_tests.rs`、`trace_recipe_input_tests.rs`
- `app/cell_editor/docs/render-recipe-cli.md`

不编辑其他owner文件。Root拥有model bridge事前hook；另外两agent拥有admission/cache。Cargo.lock/toolchain/manifest与基线字节相同，所有render shader与基线字节相同。

## 验证与时点

- 环境检查通过；LFS实体化，无GPU探测。Rustfmt及diff检查通过。
- 第一编译失败的4个测试接线错误保留在`app-cpu-build-01.log`；修正仅旧freeze测试显式import、三个preflight测试传None，原gate不改。
- 早一轮五组affected CPU共52passed/0failed/5ignored；这轮未显式TMPDIR，旧tempfile正常销毁，不倒填目录。日志/命令在`app-cpu-results-01.json`。
- final04新增6项managed CPU通过；final05 Trace17项通过（原9+新增2+Controlled6）。两轮有2测试重叠，不能相加为23独立项。显式TMPDIR=`Q/v06a1/tmp`，不运行ignoredGPU。
- 早一轮wasm lib/pathtrace check exit0、31.03s，早于最终caller-cap/两个末scope字段。**当前最终源**fullwasm/featureoff/正式CLI编译由Root接管，旧wasm不能冒充覆盖新字段。

Native/GPU原mirror/history/emissive/cancel门由Root独占，未由本交接授通过。整个CPU源loader/RSS/driverprivate仍未完整，后续V06a.2继续正式Project/db/Loader所有权接入。
