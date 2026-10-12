# V05a App caller source / HDR endpoint gates

所有权仅 `app/cell_editor/src/recipe_render_job_cli_tests.rs`。编译前等 Root 确认 Pixel96 生产源码冻结和目标目录空闲；以下命令须串行执行并核对终端退出码。工具链、依赖及锁沿现仓库，使用 --locked --offline。

## 无 GPU 的 CPU 源链验证

```sh
CARGO_TARGET_DIR=/Volumes/App/codex/Cell-raytrace-qa/rt5/material-app/cargo-target cargo test --locked --offline -p cell_editor --features pathtrace --lib recipe_render_job_cli::tests::formal_imported_emissive_strength_saved_recipe_source_is_exact_without_gpu -- --exact --nocapture
```

需实际运行 1 test，内部 6 case。缺省 `{}` strength=1、0、原 Veach 523.258 白色和 12048.2 非1色、白纹理及彩色纹理。全部是本次自有单 quad GLB，不改原 Veach 文件或配方。

## Root 独占执行的真实 Metal HDR Job

```sh
CARGO_TARGET_DIR=/Volumes/App/codex/Cell-raytrace-qa/rt5/material-app/cargo-target cargo test --locked --offline -p cell_editor --features pathtrace --lib recipe_render_job_cli::tests::formal_imported_emissive_strength_cli_gpu_two_abis_exact_hdr_endpoints -- --ignored --exact --nocapture --test-threads=1
```

需实际运行 1 ignored test，内部 5 source cases × 两ABI = 10 shared formal CLI/Job renders。所有 256 pixels 的 scene-linear RGBA32F EXR 与独立 `f64 factor * strength -> f32 once` endpoint 逐bits相同，最大0 ULP；两ABI全EXR bytes一致。彩色纹理case仅作CPU来源身份/像素绑定验证，本测试不声称其实际GPU采样色度等价。白纹理GPUcase使用1×1 whiteRGB，独立端点不依赖sRGB近似误差。

每个新case使用 `tempfile::TempDir` 在本目录分配唯一目录；输出leaf `compact4`/`extended8` 事前不存在。成功及失败的GPU fixture均保留，禁止手工创建输出leaf、覆盖已有report或拷贝旧输出冒充新执行。每case成功后生成 `endpoint-evidence.json`，实际Job报告/EXR分别在两ABI输出目录。进程日志打印每个fixture的绝对路径、project和recipe ID，可以随后用正式 `cell_render_recipe` binary 做独立调用；选择新的out leaf和 `--format exr --mode render --abi compact4|extended8`，不改作者SPP/配方。

报告严格验证：GPU实际ABI、Metal backend、三GPU error scopes、validation=true、完成/min/max/mean SPP全为1、invalid=0、pendingframes=0、EXR SHA、display-transform=false、保存的完整作者Recipe定义一致。Source是正式Lifecycle Command、ImportGraph staging/一次apply、RecipeApplyRequest与SaveAll；冻结/出图不改writer/history/revision/作者bytes，并经只读Session重开验证。

这是独立源语义端点；不替代原64 mirror、8seed、16/64/256质量门，不授予完整Veach场景支持、完整RT5或RT0–RT9关闭。当前handoff-before-compile.json只记录代码计划与hash，不能当作编译、运行或GPU通过证据。

## Actual CPU handoff

`cpu-source-test-01.log`: exit 0; actual 1 test passed / 0 failed / 932 filtered, six source cases completed; compilation 36.07s, execution 7.90s. `cpu-handoff-final.json` records the final owned-source and actual App test binary SHA256. Both the CPU source test and ignored GPU endpoint test compiled. GPU execution remains pending with Root; this CPU receipt does not grant GPU acceptance.
