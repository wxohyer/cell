# Cell Editor CLI C5c 保存配方检查与渲染接入记录

## 隔离与当前状态

2026-10-20，本阶段仅在 `/Volumes/App/codex/Cell-editor-cli/c5c/source` 实施，私有起点
`c2283b2893940e9b89bb150082d94d0d22845b78`。该 snapshot 是较早 C5b pre-runtime
隔离来源，**不是已完成阶段提交**；预检在
`/Volumes/App/codex/Cell-editor-cli/c5c-preflight/handoff.json`。原 05de、C5a/C5b 源码与
证据不在本阶段改动范围，C6/C7 也不在本副本实施。

**C5c 自身CLI adapter范围的测试、实际运行与效果检查门已完成**：default/pathtrace自动、
OIDN feature编译/focused facade、CPU inspect、双ABI Native Metal PNG/EXR、独立读回/
不覆盖、共享wasm与静态均有证据，Root已查看最终两张PNG。`gui=false`，没有执行GUI/CUA；
本新增范围没有修改GUI作者、输入、preview或renderer，不再以另做未改GUI renderer作为
本阶段退出门。**最新父修候选已构建并完成有界实际复验；父C5b已完成并提交f45a2ad9，
C5c代码与本轮验收记录按同一独立阶段提交交付，实际提交身份见Git。OIDN SDK/实际降噪未验收。**

Root按原用户“每阶段测试、运行看看效果、同步文档并提交”和“目前只开发cell_editor_cli”
及V2计划§7/§10复核后作此范围决定。`c5c-gui-gate-scope-review.json`的纠正版SHA为
`22e9d38b93a676fb66bc4cb0945a3ce349b576dbd666fe9fb05b9dd58012403b`：C5c仅新增CLI
adapter/feature/原owner保活，Shared Recipe/renderer/GUI input/preview未改；表面上的共享
生产差异均有父C5b修正归属。原先文档追加的“GUI待手动解锁才可C5c关闭”没有本阶段
源码范围依据，现撤除为当前门禁；旧日志中gui=false/phase_complete=false保持原样，不
回写为GUI通过。C6明确GUI与CLI运行对照、C7安装后GUI/attach链路门仍保持。

旧RenderRecipe专用CLI历史GPU/预算不替代新frontend验收。生成物、QA项目、日志、报告与
候选均位于 `/Volumes/App/codex/Cell-editor-cli/c5c/`；原05de/C5a/C5b/C6/C7未由本次文档修改。

最初隔离起点不包含 C5b 后续 strict Settings decoder。随后 Root 按
`/Volumes/App/codex/Cell-editor-cli/c5c/c5b-parent-corrections.json` 回移14条父生产路径，
保留原 C5b frontier、strict whole Settings、GUI Session Rc 与 Native Settings 支持；这是
父阶段基线修正，不是 C5c 新功能。本副本现已按实际存在的
`project/src/command.rs::deserialize_whole_project_settings` 合并原 C5b registry7dc29 的
Request/Remote nested field 审计，并保留 recipe producer/Storage理由。最终整合仍只合
C5c delta、保真实最新 C5b 事实，并重新核最终源码/编译 registry 身份，不能整份覆盖
旧快照或把父修正当 C5c 成果。

## 已落实际入口与参数

`cell_editor_cli::recipe::execute(args, &mut dyn Read)` 是独立 Native Saved facade，
在 main 的 LocalTransport/Provider 构造之前分派；没有 Native RPC、Checked 作者写入、
operation registry 或 batch recipe。它只调用原
`recipe_render_cli::Options::parse_from`、`inspect_recipe` 与
`recipe_render_job_cli::render_recipe`；原 API 自己管理同一正式只读 Provider/来源资格、
预算、GPU/OIDN、取消、输出与报告，CLI 不新建 Provider、renderer 或源解析器。

```bash
cell_editor_cli --json recipe inspect --project /Volumes/App/codex/Cell-editor-cli/c5c/qa/Recipe.cell --recipe-asset ASSET_ID --out /Volumes/App/codex/Cell-editor-cli/c5c/outputs/new-inspection
cell_editor_cli --json recipe render --project /Volumes/App/codex/Cell-editor-cli/c5c/qa/Recipe.cell --recipe-asset ASSET_ID --out /Volumes/App/codex/Cell-editor-cli/c5c/outputs/new-render --job-timeout-secs 900 --abi compact4 --format png
```

以上是命令合同；下面的本轮执行记录使用确切 candidate/fixture 路径与完整原始请求，
不把占位 ASSET_ID 的示例当作执行证据。`--project`、`--recipe-asset`、`--out`
必填；默认 Saved，显式 author Unsupported5。只接受独立项目，不接 instance/session、
JSON/file body、no-wait/transport timeout-ms、output/overwrite 或 sampling/尺寸/SPP/
batch/曝光/材质/降噪作者参数覆盖。`--profile` 不属于 recipe，不改变 Player raster 范围。

| 选择器 | 实际转发与含义 |
| --- | --- |
| `--job-timeout-secs 1..3600` | 默认900秒，经原 Options 的 `--timeout` 秒参数进入原 job deadline；不是 transport 等待毫秒 |
| `--abi compact4|extended8` | 原 ABI 请求，默认compact4；inspect 仅记录请求且 actual_abi=null，不创建 GPU；render 记录/核实际 ABI，不静默降级 |
| `--format png|exr` | 原容器选择，默认png；exr 只在 render 有效，不改变保存配方/采样/display 合同 |
| `--oidn-library ABS_PATH` | 原显式 Native 库 selector；还需可选 feature 与配方本身的 OIDN 选择，缺依赖明确失败、不自动 Off |

项目、out、OIDN 路径须可无损 UTF-8；已有 output parent 若 canonicalize 成非 UTF-8 也在
原工作前拒绝，不能输出 lossy locator。typed 原 PathBuf 仍保留。enabled 入口读取 pipe
的一个字节核 body 为空；非空/读取失败拒绝，终端由 main 提供 empty reader，不阻塞等
不存在的 JSON。feature 未启用或 wasm 的合法命名调用则 Unsupported5，execute 不读
stdin、不访问 Provider 或输出；原参数语法错误仍按普通解析错误处理。

## feature、依赖与 owner 生命周期

CLI `default=[]`；可选 `pathtrace=[cell_editor/pathtrace,dep:cell_storage]`，
`oidn=[pathtrace,cell_editor/pathtrace-denoise-oidn]`。这没有关闭既有 `cell_editor` 默认
作者 feature/传递 GUI 依赖，不声称是后续最小发布 profile 收口。`cell_storage` 新增
optional workspace 边仅取得原 typed CancellationToken：程序库
`execute_with_cancellation(args, reader, 原token)` 取消后继续 await 同一原 future，
不读写 Storage/Project、不创建新的来源、不丢 future 伪装取消，也不生成 CLI Pending。
Cargo.lock 仅 CLI 依赖 metadata 增加已存在 cell_storage，没有工具链或依赖版本升级。

`RecipeExecution` 保原 outcome、原 Native report_path，以及 enabled 模式的原
RenderFailure owner。main scope 在 stdout/stderr、output failure 与退出路径之外持有它；
若 gpu_unsettled/denoise_unsettled，报告后以原 owner 仍存活的进程退出，不能先 drop
LocalTransport/错误转换而误认已排空。程序库调用者取得同一 owner，应按原 retry_drain
合同保留/排空；没有把 String 解析成新的权限/超时类别或重新启动 job。当前 facade 没有
新增 signal handler，deadline 与显式库取消沿原 token/协作 drain。

## 结果、报告与输出合同

成功 value 只含原 typed getter 的 mode、source_policy=saved_recipe_read_only、
report_path、warnings、retry_safe:false。render 失败保 generic recipe_failed，同时取原
RenderFailure 的 gpu_unsettled、denoise_unsettled、retained_denoise_known_peak_bytes，
原 owner 不经 BridgeError 丢弃。非 UTF-8 的已完成报告路径 race 不输出 lossy 路径：
CLI 明确失败并保 completed_report_available/report_path:null，程序库仍持 exact PathBuf。

`cell.render_recipe_inspection` / `cell.render_recipe_render_report` schema1 artifact 仍由原
有界 writer 编码/发布；没有从 human stdout 或磁盘报告重解析造回执，没有新 report
family/Native Request。json! 仅作原 CLI reply 的 scalar producer，不伪造 scanner 所见的
free serde 调用；大图、报告树与 retained GPU/denoise owner 不进入 JSON。

输出沿原**项目外全新目录**合同，没有 overwrite；不用 C5a/C5b 单文件交付器。原 partial
image/report、flush/sync、fresh source/权限核验、no-clobber 与最后 report.json 完成标记
保持。图片已发布但报告未完成不能声称完整成功；成功标记后清理失败是原有界 warnings，
不自动重试覆盖。完整来源/ABI/颜色/EXR/取消与读回规则见
[原 RenderRecipe CLI](../../app/cell_editor/docs/render-recipe-cli.md)。

已知 CPU layout 子集继续原 ≤512 MiB 准入；loader/Host 生命周期、RSS、外部 owner/
历史 callback、GPU driver/compiler 等 Missing/未完整边界按原报告保留。inspect CPU 报告
不是 GPU 出图，Native 小渲染通过也不能扩写为完整预算或所有 Recipe/视觉能力通过。

## 格式与依赖登记

本阶段无新格式族/header；原 CLI reply 增加 recipe.rs 的 nested producer/codec-entrypoint
审计，原两个 report owner/encoder 不改。无新增 free serde_json/ron production 调用，
json! producer 单独源检，无 scanner 豁免。父源码修正前的 registry
`079d4f6a55a27259ce0903fd970eee797a63c6dfba6fce1d8e3f80d374bc81dd` 与
`logs/check-format-initial.log` 为 prefinal 历史，不能作为修正后候选输入。现在已合并原
C5b7dc29的两条 whole-Settings 手工 decoder 审计及 command.rs codec来源，保 C5c
recipe producer，完整 registry 冻结为
`913cab9de9eba478768914ab6069ae2f4d7e47aff79e4607ea37fab6f87eb2da`。
`logs/check-format-parent-correction-freeze.log` PASS86格式族/89headers，已通知主代理/
唯一验证路径。正式候选必须编译该实际来源输入；后续最终整合仍需重核完整身份，不以
磁盘文件代替编译证明。新增 Settings 是父阶段审计，没有新格式族/新free serde调用。

新增 reviewed 边 `cell_editor_cli -> cell_storage` 精确标 optional pathtrace，仅原
CancellationToken；已有 CLI→Editor 理由补原 Recipe helper/owner 生命周期。依赖图由原
workspace generator 的 locked/no-deps metadata 生成，图的 optional label 是声明，不是
C5c 构建/运行结果，也不证明 feature 已消除所有 Editor 默认依赖。

## 已核门禁与剩余范围

早期任务根validation-summary/candidate-manifest及source-budget-fixed-candidate保留原窗口；
当前最新来源是 `source-busy-parent-fixed-candidate/candidate-manifest.json` 与同目录
root-candidate-review.json。新2507/f9d只做下列有界复验，旧双ABI四图矩阵仍属前次913窗口。
本轮自身CLI范围门已闭合，Root查看最终两ABI PNG是实际新增CLI的有限产物效果验证；
GUI/CUA未执行，不将其写成通过，也不额外要求未改变的GUI renderer。

| 门禁 | 当前结论 | 证据范围 |
| --- | --- | --- |
| default feature-off/严格输入 | 已通过本轮自动与实际 | default117；真实inspect/render在stdin持开时退出5、无输出、项目不变；body/来源/连接/参数负例保持明确退出 |
| 原Options/owner/取消facade | 本轮自动与源码范围已通过 | pathtrace120；OIDN facade4含原owner保留/pre-cancel/body/nonUTF8；原RenderFailure保持，不虚构Pending或重放 |
| CPU inspect | 已实际通过 | 两ABI请求的inspect、可见fixture inspect均cpu_prepared/actual_abi=null；项目文件不变与重复目录拒绝 |
| 双ABI Native render | 已实际通过限定小fixture | Apple M4/Metal，compact4/extended8各PNG与EXR，16×16/2SPP/off、samples全2/invalid0/pendingframes0、原GPU error scopes verified |
| 独立解码/文件完成标记 | 已通过 | PNG Pillow解码、EXR ImageIO/sips识别及尺寸，完整文件SHA对report、report.json存在、无partial残留；不是全EXR像素语义重验 |
| 不覆盖与只读来源 | 已实际通过 | 原目录重复render exit1、项目和既有image/report字节不变，五次visible调用均project_unchanged |
| OIDN feature/SDK | feature与4项facade通过；SDK未验收 | 最终oidn binary已构建，但未加载SDK/执行OIDN；off配方拒selector不当作missing-library证明 |
| Native/shared wasm/静态 | 本轮要求范围已通过 | final pathtrace/oidn构建，Editor pathtrace shared wasm，docs825/format86族89headers/deps/fmt/diff |
| 自身CLI运行/效果门与GUI范围 | CLI自身门完成；gui=false/GUI未执行 | Root范围复核确认没有GUI作者/输入/renderer新增，不追加GUI renderer退出门；C6/C7明确GUI门保持 |
| 最新父修候选/阶段交付 | 2507/82/f9d新候选三profile构建与inspect/Compact4 PNG/不覆盖已核；父C5b已提交f45a2ad9，C5c代码与验收记录同一独立阶段交付 | 新候选包含父Busy与readonly QA helper；旧双ABI/EXR矩阵不回填新窗口，gui=false不变 |

## 自动测试与原始失败

各profile存在大量重叠，**不相加成独立测试总数**。日志保留真实feature与来源窗口：

| 范围 | 已核结果 | 日志 |
| --- | --- | --- |
| CLI default | 117 passed、0 failed | `logs/cli-default-tests-private-endpoint.log` |
| CLI pathtrace | 120 passed、0 failed | `logs/cli-pathtrace-tests.log` |
| CLI oidn focused | 4 passed；不是全profile/SDK执行 | `logs/cli-oidn-facade-tests.log` |
| 原Editor recipe CPU筛选 | 原批44 passed、1 failed、5 ignored；失败后仅该项确切复验1 passed | `logs/editor-recipe-cpu-tests.log`、`logs/cleanup-warning-exact-regression.log` |

default最初 `logs/cli-default-tests.log` 为exit101，其中3个process_contract失败来自QA-owned
endpoint目录0755不合正式私有端点要求。调整为0700后，受控重复117通过，没有放宽产品
权限检查；原失败保留，不把它写成当时已通过。

原CPU批次的cleanup-warning项撞到历史hardpath父目录不存在；旧共享fixture helper
实际创建了3个历史父目录。只读盘点确认临时fixture已drop、没有历史文件/链接被覆盖，
随后非ignored helper改用 `std::env::temp_dir()` 继承任务TMPDIR，Root仅移除证明确为
本轮新建的三个空目录。盘点/受限清理在
`qa/historical-hardpath-post-test-readonly-inventory.json`、`qa/historical-empty-dir-cleanup.json`。
既有祖先、文件和链接未清理，ignored历史generator不执行。修后仅cleanup-warning exact
回归1项通过，没有为凑全绿重跑原44或把44+1称为已重验全组；5 ignored也未记通过。
fixture/test修正未改生产CLI或Renderer数学。

## 原始Native与可见fixture窗口（历史保留）

`validation-summary.json.actual_cli` 保留19个feature/input/inspect实际调用：包括default
两命令stdin保持打开仍退出5、两个ABI的CPU inspect与各一次重复目录exit1，以及body、
transport毫秒/seconds范围、author、instance/session/file/no-wait/overwrite、坏ABI、项目内
输出等负例。退出码与原结构化错误逐项保留，所有记录的源项目文件SHA保持。

首轮正式Recipe未设光照/自发光，两个ABI产物全黑。原图、原report及
`qa/png-independent-decode.json`保留，**黑图不计可见图形验收**。后续只经正式typed
Material/Recipe作者Command保存新 `qa/VisibleRecipe.cell`：emissive=[2,.6,.2]、black
background，16×16/2SPP/denoise off，PR2、full-published且writer已释放；描述在
`qa/visible-fixture.json`。这是真实保存作品参数，不是CLI override、shader改动或输出后修图。

`qa/visible-actual-results.json`记录final pathtrace binary的五次新调用：inspect一次，
compact4/extended8各PNG与EXR；全部exit0/project_unchanged=true。四个render均实际ABI
匹配请求，Apple M4/Metal，completed/min/max SPP=2、invalid_samples=0、gpu_pending_frames=0，
validation/out_of_memory/internal scopes均verified。已知managed CPU peak约61.04–61.10MB，
仍只属于原known subset，完整RSS/loader/driver/lifetime门不因此关闭。

| 产物（两ABI相同） | 文件SHA-256 | 文件字节/独立读回 |
| --- | --- | --- |
| PNG | `b8ab0df0fbd7d6702601671a7242260642ba7b922453e50f5859826405c492ac` | 1132；Pillow12.3.0读16×16 RGBA，12非黑/244黑、alpha全255 |
| EXR | `06f507ec91abbd7cae6b45b8bfda1c319c3e8408b0c3ccf43c17c578d1f0a851` | 4749；macOS ImageIO/sips识别OpenEXR与16×16，未声称逐浮点像素完整重验 |

独立证据 `qa/visible-independent-decode.json` 核两ABI相同PNG geometry mask、decoded RGBA
SHA `2231ec017d49a3e638fe912a009837dda7532f23414271f3bfaeeef4f6f318ca`，每文件hash均
与report相同，report.json完成标记存在、partial_files=[]。Root与文档owner查看Compact4
原PNG看见黑背景微小暖色三角形；这只证明该16×16保存fixture可见，不扩写成一般场景
画质或GUI交互/视觉门通过。

`qa/visible-nooverwrite-proof.json`用同final binary对已有compact4 PNG目录再次render，
exit1/recipe_failed，source与原image/report保持；gpu_unsettled/denoise_unsettled=false、
retry_safe:false。它验证不覆盖，不能把拒绝的重复调用算成第二次成功出图。
上述19调用、五次visible与不覆盖补证各有范围，另有历史黑图，不捏造去重后的运行总数。

命名 `negative-oidn-missing-feature` 的实际错误是原denoise=off拒绝oidn-library selector，
名称过宽已明确更正：它证明保存参数guard，不证明缺SDK/feature加载失败。本轮OIDN仅
编译与4项facade回归，未加载Native SDK或验证真实降噪/画面；在途GPU取消等ignored
历史功能门也不由pre-cancel替代。

## 早期候选身份与静态（历史保留）

较早任务根 `candidate-manifest.json`登记其2506项Rust/Cargo/toolchain/registry输入、82个LFS实体，
build_source_mismatches=[]、build_entity_mismatches=[]，编译registry为913cab。环境检查
因剩余812个baseline LFS pointers实际exit1，未全量拉取，不写环境全通过。

| 候选 | SHA-256 | 字节/窗口 |
| --- | --- | --- |
| default | `95c443275b9239f2d239f116859888fd9753d8060bef677dcb01064fd0e8b6b1` | 205045408；原build-input-before，feature-off与default结果 |
| pathtrace-final | `e97aa59f7beea2f3cade17ccc4615b748185bb29e70a06903ce6ae9afd44bc15` | 245330480；build-input-final-before，可见fixture五调用/不覆盖 |
| oidn-final | `b95696c1641459947e5e529ff0e44b294c0264ed4e4560c16634a76c3a53ef8d` | 245726032；final构建，无SDK执行 |

早期pathtrace/oidn二进制及fixture/test修前SHA在manifest原封保留，不把旧before窗口
换写final。final源差异只在正式可见fixture与两个CPU test临时父目录；生产CLI/Renderer
未改。fixture新SHA为 `edd4790faeba487743d6a4d34b3592df205d86a85a599b61c7434bf5f054fb03`。

`logs/editor-pathtrace-wasm-check.log` 是Editor pathtrace lib的共享wasm检查通过，不能
扩大为完整CLI wasm产品或Web渲染运行。最终静态为docs825、format86/89、依赖/fmt/diff
通过，见 `logs/final-check-docs-after-fixture.log`、`logs/final-check-format-after-fixture.log`、
`logs/final-dependencies.log`、`logs/final-rustfmt.log`、`logs/final-check-diff-after-fixture.log`。
本轮文档收口另跑docs/diff，源码、registry与候选保持冻结。

已知CPU layout ≤512MiB仍是子集，GPU driver/compiler/RSS/loader/Host生命周期缺口保持。
该窗口确未启动/操作GUI，旧 `phase_complete=false`、`commit_created=false` 保留其当时
记录。后来Root范围复核已移除本新增CLI delta没有依据的额外GUI退出门，未把gui=false
改成GUI通过；该时点的整合等待状态保留在原记录，不能继续把“未解锁GUI”当C5c自身技术阻塞。

文档收口窄检查 `logs/check-docs-closeout.log` / `logs/check-diff-closeout.log` 通过；
只更新本副本的Docs，不改Rust/Cargo/registry，不运行Cargo，不直接带入正在冻结的C6。
需由Root按C5c文档delta合并，不能整文件覆盖C6新增内容。


## 前次FINAL来源绑定与范围决定（913窗口）

前次FINAL目录是 `source-budget-fixed-candidate/`，属于913/2506窗口。Root在同目录
`root-final-candidate-review.json`在其复核窗口独立流式核对**2506个当时编译输入零漂移、三个实际
binary SHA一致**，同源五次实际调用报告exit0/project_unchanged，四render为Metal、
2SPP、两个实际ABI与PNG/EXR匹配、invalid0/pending0；并亲看两张最终PNG均为黑背景
小暖色三角形。这满足本新增CLI wiring的实际运行/看效果要求，不是一般质量评测、
GUI输入/渲染或声音证明。原不覆盖与独立Pillow/ImageIO读回保持各自范围。

| FINAL实际binary | SHA-256 |
| --- | --- |
| default | b1b661065d27ac70a09bcdabf9a480c16dd2f770e42235623bcb660f1b026217 |
| pathtrace | a9d8b3a3f823148fbedac2e6be6988da72782fd300a1d1df7f82f1041287b7fc |
| oidn | 69ae19973c122e6ce3ce34eb91af94df2d6eee7a2debebf7fcec06d129076c36 |

FINAL实际编译registry为913cab9d…，82实体零漂移，包含此前C5b多版本source-budget
修正的两路径；这些父修已在这次FINAL来源证明内，不能继续声称当前source无对应候选。
早先scope审计误选任务根旧manifest而提出source-identity caveat，现由纠正版明确撤回；
旧manifest与原报告不重写，不能把审计选错证据窗口误称产品源漂移。
早期Pillow12非黑/244黑mask数字仍属旧窗口；最终PNG字节SHA相同，加上FINAL独立读回
与Root实际看图，分别记录，不把历史binary身份换成新的。

Root完成上述FINAL复核后，父C5b connected-export瞬态Busy可靠性窄修已按
`c5b-busy-parent-correction/manifest.json` 的old/new SHA guard带入本C5c：三个生产路径
与原resource_package_session测试，共四文件。父阶段memory-first-authoring下的新exact1已
通过，初次测试脚手架E0308及其Ok包装修正由父阶段保留；这不是C5c CLI adapter新功能。
本轮按Root授权仅将同一父manual audit delta合入本C5c原recipe登记，保持86family/89headers与原Serde调用数；
该时点 `final-busy-registry-freeze.json` 绑定2506+82且父修新候选未建，不能把
父exact1当作C5c实际复验。后来父readonly helper补齐为2507，当前新候选与实际见下节；
原freeze/candidate仍保持其当时输入，源码、CLI delta与提交窗口分层。

因此，上述2506/三binary零漂移是父修带入前的真实FINAL窗口，原审计误选旧manifest的
警告撤回结论仍成立；后来的四路径变化有明确父修来源，不是未解释的C5c源漂移。
不能倒填成这些旧binary已经包含后续父修。“自身CLI门完成”覆盖已实测的adapter delta；
当前整合以父C5b实际提交f45a2ad9为基线，仅合入本delta并重新核编译身份/相应验证；
代码与本轮验收记录按同一独立阶段提交交付，实际身份见Git，不虚构commit。

OIDN只有feature编译/4项facade，没有Native SDK加载/真实降噪；≤512MiB仅known布局
子集，不是完整RSS、loader、driver或Host生命周期上界。EXR独立检查为容器/尺寸/hash，
不是另一次完整float像素色度验证；也未扩展到大场景质量、GUI/CUA或音频。
C6/C7自己的明确GUI/运行/安装门没有因C5c范围澄清被取消。


## 最新父修完整候选：f9d/2507与有界实际复验

当前 `source-busy-parent-fixed-candidate/` 包含父C5b Busy生产/测试修正及已accepted readonly
package_versions_qa target，source/resource mismatches=[]，2507编译输入、82实体、registry
f9d5575518f19e521c48f7d87997878d657128ab8c8d2143b64df8b62f375d02。
同目录root-candidate-review.json由Root重核四binary SHA，三profile(default/pathtrace/oidn)
构建exit0；clean-related只是准备，不算第四次profile构建，也没有重跑117/120/4整组。

| 新窗口binary | SHA-256 |
| --- | --- |
| default | 68fd58e762294d5c61676de80b3eb2e91cb68e2ba308de30efc9309700481085 |
| pathtrace | d7fc02ec1044305ad10db4c2a3603d0dae865f29a230129623a108b58d9ae484 |
| oidn | 58c5fa169fde0e62b259c397a29e734bd203e937e2c0f11316906c37b08bdd9c |
| helper/pin | 704330b7751637d97daca727b1482a4b075c4bd71d4bebdbe8cab179310f01e9 |

actual-recipe-results.json/actual-recipe-proof.json记录一次inspect exit0/cpu_prepared/
actual_abi=null与一次Compact4 PNG render exit0/Metal/16×16/2SPP；全部源项目字节保持。
QA最初误把inspect状态断言为completed，qa-inspection-expectation-error.json保留原诊断；
正确合同是cpu_prepared/no_gpu_job，**只修QA断言，未重跑inspect**，原命令/源状态正确，
不计两次成功inspect，也不是产品bug。后续render完成与report标记/无partial独立证明。

同一原输出目录再render exit1，原项目/image/report字节保持，不算第二次成功render。
新independent-png-decode.json以Pillow12.3.0核16×16 RGBA、12非黑/244黑、alpha全255，
encoded SHA为b8ab0df0fbd7d6702601671a7242260642ba7b922453e50f5859826405c492ac，
report_hash_matches=true。Root亲看这份新PNG为黑背景小暖色三角形；不是借旧截图证明新binary。
新窗口只覆盖inspect/Compact4 PNG/不覆盖与只读纯度，**旧双ABI PNG/EXR四图矩阵仍属旧窗口**，
不回填为本次重跑，也不把旧source身份替换成f9d。

所以当前父code已有对应新候选与有界实际结果，不再以“newbuild pending”为事实。
C5c自身CLI运行/效果门完成，gui=false/未改GUI的scope审计结论保持；父C5b正常退出/
后态补验已通过并提交f45a2ad9。C5c代码与本轮验收记录按同一独立阶段提交交付。
OIDN SDK/实际降噪、完整512MiB RSS/loader/
driver/lifetime与EXR全浮点色度证明等限制不变，不扩GUI或声音结论。
