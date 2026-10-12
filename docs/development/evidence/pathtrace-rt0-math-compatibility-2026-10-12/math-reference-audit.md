# RT0 当前数学／独立参照验收矩阵

只读源码、已有原门和当前已生成报告；没有运行Cargo/GPU，没有改源码、reference或阈值。精确source SHA见math-reference-audit.json。当前repo锚点8f68da12；所有GPU命令须等Root唯一作业结束后串行执行，不因列表已有测试就计为通过。

## 已有可执行矩阵与层级

| 项目 | 真正覆盖与输入 | 原门 | 层级／范围 |
| --- | --- | --- | --- |
| hemisphere LUT平均 | 129×129固定表，方向独立storedhemisphere平均 | entry[2..]完全相同 | CPU结构检查，不证明物理LUT正确 |
| IOR/specular f64 | Schlick endpoint、IOR0/1/1.5/2.5、大值；diffuse/MS能量、independentquadrature/CDF/u24support | 原test所有assert不变 | CPU独立公式／积分，未执行visibility/Job |
| 两ABI WGSL合法 | actualshader+furnace/helper Naga | parse/validate成功 | CPU不是GPU运行 |
| 194白炉 | legacybase white dielectric/metal/彩色半金属，rough0–1、mu极小，8seed×2PMF×4096sample | invalid0；reciprocity<1e-4；能量误差≤0.003+6SEM、PMF paired≤0.006+6pairedSEM | actualGPU生产BSDFhelper，不是完整积分Job；65536诊断不关闭4096原门 |
| F90 terms/PDF/numerical | 67材料case、两ABI，8seed、4096；独立f64投影NDF积分，不走productionVNDF参照 | quadrature<0.00025；SEM≤0.01；deterministicbudget≤0.003；误差≤budget+6SEM；paired≤0.006+6SEM；PDF落独立f32interval、u24support/deltamass精确 | actualGPUhelper；oracle使用productionLUT作为声明输入并独立验证geometry，不代完整外部renderer或NEE/Job |
| Radiometry emission | 8²/16SPP、level0/1/1024…16，binaryexactRGB，CounterHash/Sobol | 原bits exact＋一次sRGB转移/EV−1/0/+1 | actualRenderJob＋独立knownradiance，非参考图拟合 |
| Rectangle/mesh emissive | 16²/256SPP、8seed81…88，h=a=b=1，receiverfootprint有解析上界 | analyticIrradiance1.740839502734206，Lambert0.554126423979572；SEM<0.002；mean error≤footprintBound+5e-5+6SEM | actualGPUJob，真实NEE/receiver；Root当前三radiometry通过另有日志，不由本审计执行 |
| Orthographiccoverage | 64²/8SPP，unit square占32²pixel，centroid31.5 | 每pixel alpha/RGB exact、area/centroid exact | actualGPUJob＋独立几何 |
| uniform/lastbounce/black/nonuniform/RR | 64²/64SPP seed0，纯Lambert0.5/constantHDR1、black0、两行[2,0]、RR0；两ABI | absmean<0.005，uniformRMSE<1e-6；blackRGB完全0；ABI rawexact，invalid0/actual64/scopesempty | actualGPU；涵盖blackHDR和最后bounce，不代全部HDR强亮分布 |
| Mask解析coverage | 0/1/2/3/4opaque checker，nearest/linear，cutoff/factor网格 | 原f32vsf64cutoffassert | CPUanalytic；不执行图像/透明阴影 |
| Mask与guides | 16²/64SPP、8seed[3,17,41,83,127,251,509,1021] | mean≤0.005+6SEM，端点/declaredfallback exact | actualGPU；相机/guide及base过滤 |
| Maskcorrelation | vertexalpha关联、双重mask、verticalreceiver、所有materialmapsLOD0 | acceptedcoverage误差<1e-4；alignedmask误差<0.03；receiverconservation1e-6/2e-6；同图bits exact | actualGPU；不是独立复杂毛发/材质贴图参考 |
| Blend/guideownership | primarymips/AA/两重Blend、两projection/receiver | 原ratio0.35–0.65；redmean<0.006/greenmean<0.006；normalmean等原门 | actualGPUJob；有限采样模型保留 |
| delta MIS | 环境、解析矩形、emissivetriangle mirror | 每channel误差<1e-5 | actualGPUJob；不关闭下面更严格mirror3e-7 |
| SSS NEE | 32²/256SPP、ROI[8,8,24,24]、16场景×两ABI | preregisteredabsmean0.015、point/support>0.005/0.0005、black/blocker≤1e-7、fault不吞黑 | actualGPU＋独立Beer/singlecollision/f64targets；不替代原128²64SPP画质门 |

## 精确执行命令

以下从Cell根执行，环境/target/tmp均沿现Root统一Q；命令只列逻辑参数，不另开并行GPU。所有`--locked`必须保留，stdout保存到新的Q/v05子目录。

### CPU 可独立执行

```bash
cargo test --locked -p render --features pathtrace --test pathtrace_bsdf cpu_ -- --test-threads=1 --nocapture
cargo test --locked -p render --features pathtrace --test pathtrace_ior_specular_reference -- --test-threads=1 --nocapture
cargo test --locked -p render --features pathtrace --test pathtrace_ior_specular_numerics -- --test-threads=1 --nocapture
cargo test --locked -p render --features pathtrace --test pathtrace_environment_texture -- --test-threads=1 --nocapture
cargo test --locked -p render --features pathtrace --test pathtrace_mask_filter f32_cutoff_grid_matches_f64_base_filter_integrals -- --exact --nocapture
cargo test --locked -p render --features pathtrace --test pathtrace_bright_lambert_shader bright_lambert_resolves_both_actual_abi_sources -- --exact --nocapture
```

numerics/environment targets的actualGPU项目前ignored，默认不会运行；不能加全target --ignored后仍说CPU。`pathtrace_bsdf`无filter会执行未ignored的actualGPU白炉。以上已逐测试入口核对，不根据文件名推CPU。

### GPU 串行

```bash
CELL_RT6_NUMERICS_OUTPUT=/Volumes/App/codex/Cell-raytrace-qa/rt0-rt9-completion-01/v05/furnace194-current-01 cargo test --locked -p render --features pathtrace --test pathtrace_bsdf white_furnace_reciprocity_and_pmf_invariance_on_production_wgsl -- --exact --nocapture --test-threads=1
CELL_RT6_NUMERICS_OUTPUT=/Volumes/App/codex/Cell-raytrace-qa/rt0-rt9-completion-01/v05/f90-current-01 cargo test --locked -p render --features pathtrace --test pathtrace_ior_specular_numerics production_f90_terms_pdfs_discrete_mass_and_paired_furnace_match_independent_both_abis -- --exact --ignored --nocapture --test-threads=1
cargo test --locked -p render --features pathtrace --test pathtrace_radiometry -- --nocapture --test-threads=1
CELL_UNIFORM_ENV_OUTPUT=/Volumes/App/codex/Cell-raytrace-qa/rt0-rt9-completion-01/v05/uniform-current-01 cargo test --locked -p render --features pathtrace --test pathtrace_uniform_lambert lambert_uniform_environment_reduces_variance_without_losing_last_bounce_or_black -- --exact --ignored --nocapture --test-threads=1
cargo test --locked -p render --features pathtrace --test pathtrace_mask_filter -- --nocapture --test-threads=1
cargo test --locked -p render --features pathtrace --test pathtrace_mask_filter_correlations -- --nocapture --test-threads=1
cargo test --locked -p render --features pathtrace --test pathtrace_job actual_primary_float_guides_match_aa_blend_and_preserve_mixed_normal_length -- --exact --nocapture --test-threads=1
cargo test --locked -p render --features pathtrace --test pathtrace_job exact_mirror_keeps_delta_mis_for_environment_rectangle_and_emitter -- --exact --nocapture --test-threads=1
CELL_SUBSURFACE_NEE_OUTPUT=/Volumes/App/codex/Cell-raytrace-qa/rt0-rt9-completion-01/v05/sss-nee-current-01 cargo test --locked -p render --features pathtrace --test pathtrace_subsurface_nee subsurface_nee_physical_render_jobs_two_abis -- --exact --ignored --nocapture --test-threads=1
```

freshOUTPUT需先确认不存在；有些helper会mkdir_all/overwrite，Rootwrapper应拒绝复用，而不是覆盖原失败。第二阶段65536只按原trigger做进一步诊断，不能将1944096失败改成65536绿。BrightLambert真实helper需预注册输入和oracle，对应CELL_BRIGHT_LAMBERT_INPUT/OUTPUT；未给新oracle不把该ignoredcapture当现成有阈值的验收。

## 独立 Cycles 当前原门

### Lambert：有效有限endpoint

原project `cycles-reference-01/cell-lambert-02/ControlledR1.cell`，recipe `asset:01a1256b-7192-79d1-baec-7ffcf1637241`。64²64SPP、albedo0.5、specular_weight0、unitHDR、normalortho，Cycles显式DiffuseBSDF rough0。

原meanabs门0.005；后续variance优化另有uniformRMSE<1e-6，不能把前者当全部pixel误差门。独立Cycles参考`cycles-cpu-seed0-spp64.exr`，Blender5.2.0LTS/fbe6228777e7、CPU；两个CellABI同图、原53file/save/reopen资格旧记录存在，当前重新执行须再核来源和二进制。

当前CLI命令模板：

```bash
cargo run --locked -p cell_editor --features pathtrace --bin cell_render_recipe -- --project /Volumes/App/codex/Cell-raytrace-qa/cycles-reference-01/cell-lambert-02/ControlledR1.cell --recipe-asset asset:01a1256b-7192-79d1-baec-7ffcf1637241 --out /Volumes/App/codex/Cell-raytrace-qa/rt0-rt9-completion-01/v05/lambert-current-compact4-01 --timeout 900 --abi compact4 --mode render --format exr
```

Extended8用新独立out目录仅改ABI参数，作者/配方不override。比较使用已有read_exr.py纯reader与preregisteredmean0.005/uniformRMSE1e-6，alpha1/invalid0/sample64/scopesempty/两个ABIexact。

### Mirror：当前真实未关闭，不用旧失败推断当前

旧参照pre-reference-gates-01.json为maxAbs≤3e-7；64²/64SPP seed0、metal1/rough0/baseRGB[.3,.6,.9]、unit白HDR、ortho[0,0,2]→0、NoDenoise。旧Cycles显式Glossy GGX rough0，CPU4threads、64samples、NoAdaptive、NoClamping、BOX1。原producer `/Applications/Blender.app/Contents/MacOS/Blender` SHA60ba7a9b…、buildfbe6228777e7；既有mirrorEXR仍在。

**当前**Root的v05/current-mirror-proof.json已由新冻结CLI实际两ABI复现：maxAbs=5.125999450461549e-7、原门false；currentEXR SHA5a352b...两ABI一致、project不改、原门保留。本审计读取这一新proof，不仅凭旧Oct10记录断言当前失败。

current输出RGB为[.29999998211860657,.5999999642372131,.9000005125999451]。独立f32顺序加64可解释数值，不授物理gate通过，不将expected替换为此均值；Cycles原producer同样原解析门false，Cell/Cycles彼此RMSE0也不能授原3e-7绿。

当前复现入口（此版本producer已冻结，无需修改recipe）：

```bash
/Volumes/App/codex/Cell-raytrace-qa/rt0-rt9-completion-01/v05/bin/cell_render_recipe --project /Volumes/App/codex/Cell-raytrace-qa/cycles-reference-02-mirror/cell-mirror-01/ControlledR1.cell --recipe-asset asset:01a12592-0920-73d1-b6dc-03af52d221ff --out /Volumes/App/codex/Cell-raytrace-qa/rt0-rt9-completion-01/v05/mirror-current-recheck-compact4-01 --timeout 60 --abi compact4 --mode render --format exr
```

同out不可复用；E8新目录。这个是当前Cell累计precision缺口＋独立producer校准缺口，具体修复边界另见precision-candidate-audit.md。不得改64SPP/作者RGB/原3e-7、伪造readback或将f32解释误差当放宽物理门。

### SSS：原Native独立小亮窗门可复验

原PR27项目 `/Volumes/App/codex/Cell-raytrace-qa/rt6/advanced-materials-integration-01/native-project/enabled-checkpoint-01/AdvancedMaterialsEnabled.cell`，128²64SPP seed0/depthD/G32/RR32、原环境32×16小亮窗、原cube[-1,1]³，camera[3,2,4]→0/Yup/orthohalf1.8。

原独立reference为Q/rt6/material-quality-closure-01/reference/cycles-isolate-transparent-4096-01/reference-topdown.rgba32le，262144B。CPU4096＋2048收敛、原系数sigma_t[.8,.4,.266666…]/albedo[.8,.6,.3]/HG.3，Transparent白surface空接口。**不要直接执行已版本化subsurface-v1/cycles_reference.py的GlassIOR1脚本当这个有效参考**；Glass边界参照失败已隔离并保留。f64解析box/HG与纯Beer独立验证另在原reference目录。

ROI7676、提前固定中心射线erosion2；displayMSEnew/old64≤0.25，linearROImeanmaxdiff≤0.015，不改Narkowicz/sRGB/exposure0。先当前正式CLI渲染原PR27真实RecipeId（从保存catalog读，不能猜新ID），然后已有checker：

```bash
python3 /Volumes/App/codex/Cell-raytrace-qa/rt6/material-quality-closure-01/reference/compare_native_quality.py --reference /Volumes/App/codex/Cell-raytrace-qa/rt6/material-quality-closure-01/reference/cycles-isolate-transparent-4096-01/reference-topdown.rgba32le --new-png /Volumes/App/codex/Cell-raytrace-qa/rt0-rt9-completion-01/v05/sss-current-01/image.png --new-linear /Volumes/App/codex/Cell-raytrace-qa/rt0-rt9-completion-01/v05/sss-current-01/image-topdown.rgba32le --output /Volumes/App/codex/Cell-raytrace-qa/rt0-rt9-completion-01/v05/sss-quality-current-01.json
```

PNG与linear必须来自同实际run，正式EXR转topdownrgba用既有reader；不能拿自身1024SPP替代Cycles4096。原reference、old64PNG及ROIindexSHA验证后才比较。此门不授PrincipledSSS、全部geometry/grazing/多材质/source支持。

## 原范围的剩余事项

- Mirror当前原3e-7门与其独立producer校准尚未关闭；源参数/归档不能改。
- 大室内/通用transmission的独立Cycles对应参考仍不足，来源映射及generic运输先解决，不能以现Lambert/SSS或自身高SPP片宣所有材质。
- bright/smallHDR对所有opaque/alpha/emitter/medium的一致PMF/NEE/MIS完整矩阵未被uniform一项覆盖；现SSS NEE和radiometry各只授匹配有限case。
- 原16/64/256及同耗时，5冷/5热、8seed完整输入/独立参照、PSNR/SSIM/边缘/firefly，不能由supportedsource344次数和自身1024variancebaseline全部授green。独立analytic有效case可闭合math子项，self1024只测方差。
- 两ABIcount/invalid/scopes、fulllegacy80、mask/blend/lifecycle、保存与重开/实际浏览器分别证据，不互相替代。

数学与独立参考接口都已存在，下一版可以从真正mirror precision缺口作可回退改进，保留原两sampleLegacy门和所有阈值；本审计不实现、不把候选或旧日志标为当前通过。
