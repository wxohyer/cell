# 配方到 Trace 的 CPU 输入工厂

## 边界

`TraceRecipeBudget::reserved_managed_owner_bytes` 默认0，是Host对后续共存管理布局的预留，
独立于旧Trace owner费用。cold构建、derive和前端交接在同一总账基数中checked计入一次，
Statistics保留该来源；它不参与作者Definition、GPU输入digest或保存，也不是allocator许可。
CLI可在Trace配置复制／prepare前传入已知renderer预留；来源读取／解码发生得更早，其峰值
仍由原reader/cache规则承担，不能用此字段宣称加载起点已获完整512 MiB资格。

`trace_recipe_input` 接收正式 Recipe 读取器产生的 `Arc<FrozenRecipeInput>`，通过共享 Model bridge、HDR 转换和 CPU prepare 生成 Trace 输入。模块仅在 `pathtrace` feature 下登记。它不执行 Project 查询、文件或 Blob I/O，不新建 Session，不复制 ModelAsset，不调用 Arena，不写作者正文或历史，也不提交 GPU 作业。

结果表示已封闭来源的派生输入。安装时的 Session、权限、PR、作者 cursor、View lease、options 和候选 generation 仍由 Host 核实；工厂结果不能自行授予显示资格。

## 前端可信交接

`TraceRecipeInput::preview_data(self: &Arc<Self>, RecipePreviewKey)` 从同一个私有工厂结果产生 `Arc<TraceRecipePreviewData>`。它核对 key 的 Project、asset、PR、author revision、完整 cursor/saved/dirty/content-hash 基线、Model root 与环境 version/content/mip-fingerprint（或 Black/Builtin）。错误 key 拒绝，不通过 DTO 内容推断最新权威。

合法交接直接复用 definition、Configured 与 PreparedScene Arcs，附带当前相机、TraceSettings、原 output 与 B/P；强持 `self` 的 `TraceRecipeKeepalive` 使完整 Frozen/phase owner 活到 DTO 释放。Native 使用 Send+Sync Any，wasm 使用 Any。没有 Scene clone、重新 prepare、hash 或额外 I/O。前端公开构造器只能做结构核对，不能独自证明 Configured/Prepared 配对；此方法使用同一个私有结果保证配对。

工厂私有保存原 budget。交接在当前全部驻留量上显式追加 DTO 与新 Arc header 的布局，再与原 managed peak 取最大值，按原 budget 收紧；`retained_cpu_upper_bytes` 是准入上界，不是剩额。其它旧 DTO 的共存量仍由调用方计入 `additional_old_trace_bytes`。

DTO 的 `additional_old_trace_cpu_bytes` 仅投影这份原 caller O。构造器 checked 校验 O 不超过总上界，`retained_owned_cpu_upper_bytes()` 返回总量减 O；原 Frozen、Raster、original-extra-S、proof 和 prepare/scratch 保守量均未扣除。这是保守 owned 上界，不是精确净驻留。新任务累计旧输入时使用该值，加当下额外外部共存量一次，避免把此前借入 O 再递归继承。

key 的 lease/options/candidate generation/kind 原样传递，它们必须由 Host 原安装 guard 验证；本方法不宣称当前权限、Session 归属或候选可显示，不执行 GPU，也不改变作者状态。

## Controller CPU 任务层

`project_controller/trace_recipe_preview.rs` 只消费旧 Recipe reader 的 `recipe_trace_frozen_input`。该 getter 在原 Session 核当前完整作者基线、wanted definition（含 origin bits）、View lease/options/session generation、来源 owner 和完整依赖当前权限后才给输入。任务层不新建 Session、不读资源、不写 Command，也不另建读取 lane 或加入 Session IO admission。

Controller API 为 `request_trace_recipe_preview`、`clear_trace_recipe_preview`、`trace_recipe_preview_data`、`trace_recipe_preview_error`、`set_trace_recipe_external_cpu_bytes` 和 `service_trace_recipe_preview`。状态最多一个 ProjectTaskHost 任务与一个已完成后待核的回执；Busy 保留来源意图，安装尾有界等待。运行期间 service 只 poll；Root 写操作或视图退休走纯取消/排空，任务 Future 和原 Session 回执不因 cancel 被丢掉。Root Command 回执先消费，CPU 准备不阻塞作者写路径。

文档退休使用 `clear_trace_recipe_preview_for_asset(asset)`，只有当前 wanted 等于该 asset 才执行原全局 clear，隐藏的另一配方不能取消当前文档。全局 clear 仍供项目重置。

派发与安装均核原 Session、完整 key 和 Frozen whole Arc。晚到的旧 scalar 结果不能装到新 key；只有新来源已经 fresh 核实且 phase refs/owners/author key 相同时，可保留它的私有 phase，再为当前参数派生新输入。不同基线、whole Model/env/Raster owner、Refs、provenance、Stage 或 lighting 要求 cold。

外部旧 GPU job/前端输入的 CPU 共存量必须通过 external setter 显式提供；本阶段 CPU-only 调用方没有 GPU job。lane 缓存上一份实际 DTO 的 owned 上界作为旧 Trace O。若尚无 DTO，则保守使用 previous managed peak checked 减此前借入 O，再加 DTO/header；factory 每个峰都线性含 O 一次，因此该步骤不递归增长，也没有减掉 source/proof 的 owned 量。

外部量不是作者参数。当前已经准备的 DTO 在量变化时保留 immutable Arc/source/phase，只以 `owned_upper + current_external` checked 重新准入并另存当前 guard；历史 DTO 的 O 与总上界不改。超过 512 MiB 给独立 Budget 错误，不提供 data、不派发，量降低后可恢复同一份 Arc。暂时 Source Busy 也只暂停 fresh 显示资格，不丢旧 DTO 后为相同 key 反复重建。

运行中的准备若外部量变化，原 token 取消、原回执先排空；预算 generation 标记最新量，当前完整资格与预算合法后仅一次新准入派发。重复同步同一量不会增加代次或派发，显式 cancel/clear 不自动重派。已经完成但尾 Busy 的回执按当前 owned+external 重新准入，再消费原结果，不重建 Scene/prepare。Budget 错误与来源错误分开，来源 key/baseline/权限 guard 完整保留。

成功 CPU 回执通过取消/原 Session/意图初筛后，在 fresh 查询或 Busy deferred 之前释放上一份私有 previous/cache。新 result 自身强持完整 source/phase，hot 所需共享 phase 也在它内部保活；外部消费者的旧 DTO 继续计 external。这样 deferred 的 owned 已扣 caller O 后，不会漏掉仍留在 lane 中的另一份 cold phase。失败/取消仍按原回执排空，不据此授予显示资格。

来源尚未就绪时依旧 reader 与 waker 推进，不让未绑定 Model 的初始配方永久驱动 CPU 后台 poll。资格错误或取消不给旧图像新权限。CPU 数据可用仍不是 GPU 完成、窗口绘制或视觉验收。

暂停视图期间，新候选可能只有一次 Source 完成通知；若此时短暂 Busy 留下 100ms retry，旧 DTO 仍保活。`is_pending` 将当前意图且无 source/Budget 终止错误的有限 deadline 计入待服务工作，既有 Host 期限轮询能在到期后继续派发，不依赖额外用户输入或 GPU 采样。Ready 同 stamp 保同 Arc/零重建时会消费并清掉 deadline；sourceNone、终止错误、completed deferred 消费、clear 也清掉过期 deadline，不制造永久空转。

## 接口与保活

公开入口为 `build_trace_recipe_input(source, budget, cancelled)` 和 `derive_trace_recipe_input(source, previous, budget, cancelled)`，返回 `Result<TraceRecipeInput, String>`。

`TraceRecipeBudget` 默认 512 MiB，允许调用方收紧。`additional_old_trace_bytes` 必须包括 Frozen 统计之外仍共存的旧 Trace 输入、PreparedScene 和作业 CPU 资源。零预算、超过 512 MiB、算术溢出或阶段峰值超限均拒绝。

`TraceRecipeInput` 私有构造，提供 `source/configured/prepared/camera/settings/output/source_origin/prepared_origin/statistics` getter。内部 phase-base 强持原 Frozen 输入、ConfiguredModelTraceInput 和 PreparedScene；小视图持当前 Frozen 输入及相机、TraceSettings、原输出参数。配置桥保留 Model owner 与真实几何、材质、纹理来源映射。

## 冷建立与坐标

1. 核对 Recipe source 表达与 Frozen Model root、Project/PR 和已发布来源表；环境表达与原 provenance 一致。显式 pin 保持原版本，floating 保持 `None`，只解析已封闭 snapshot 的版本表。Adapter 返回引用前还要求对应 Model/Material/Texture 存在，缺引用返回 `None`。
2. 从 PreparedResources 借用通过原指纹验证的 primitive 和 mips；`block()` 始终返回 `None`。缺 proof 直接失败，没有重新解码或字节兜底。
3. 以首次 Recipe 的 `camera.origin` 为 B，调用共享 Model bridge 规划与构造。SceneCamera 使用原 Recipe、B 和零 P。
4. 环境 `None` 是明确的 1×1 黑色；Builtin NeutralStudio 是明确的 `[0.04; 3]`；Texture 使用原 exact 半浮点 radiance mips。使用共享 HDR 解码，场景环境始终强度 1、旋转 0，Recipe 强度/旋转仅写入 TraceSettings 一次。
5. 移动相机和环境配置 Model input，准入后执行共享 CPU prepare，取得 P。最终相机与设置从原 Recipe、B、P 计算，保留 f64 的 `(Recipe.origin - B) - P`，最后再窄化；不拿已经重定位的 default_camera 再重定位。

当前支持静态 Model、Stage None、Source/None及显式Lights lighting；legacy Studio/LightBox仍拒绝。
显式灯使用共享Renderer组合器：按实际mesh局部AABB变换八角点所得的保守world bounds，
以最大extent（下限0.01）归一化作者坐标/尺寸，来源frame已减origin，不重复重基。
总analytic灯不超过256；作者灯不超过32。include/disabled分别决定来源灯保留和作者灯追加，
rig intensity只乘作者radiance一次，None不熄灭mesh emission或HDR。矩形width/height/corner
先在f64构造再checked窄化；正值窄为零明确拒绝。此几何转换与Arena共用。
作者参数的四份保守临时copy上界在validate/parameters前准入，旧Model、输出light Vec和
mesh bounds scratch同时计峰值；composition完成后再核实际retained布局。derive仍要求完整
lighting相等，参数/列表/flags变更冷建，曝光热派生复用相同Configured/Prepared Arcs。
Model bridge 的皮肤、材质或纹理格式限制仍按正式能力门拒绝。此工厂保留 output、SPP、batch、display 与 denoise 参数；它没有执行采样、显示 resolve 或降噪，后续消费者须独立判断能力。

## 小视图派生

完整 AuthorKey、Model/env whole Arc、Raster PreparedEnvironment Arc、来源 Ref 表达、environment provenance、Stage 和 lighting 必须与 phase 原输入相同。变化返回需要冷建立的错误，不把旧 PreparedScene 重标为新来源。

相机、TraceSettings 和输出参数更新只产生小视图，并复用固定 B/P、Configured 与 Prepared Arcs；不走投影、指纹、hash、Model copy、HDR decode 或 prepare。旧结果和源保持不变。调用方不能因旧结果仍保活而跳过新输入的 Host 权限核实。

## CPU 总账

S 是 `FrozenRecipeInput.statistics().retained_layout_upper_bytes`，包括源与旧 Raster 共存上界，不能当剩余额度。O 是调用方额外旧 Trace 共存量，W 是工厂 wrapper 与 Arc 控制布局上界。全部运算和平台转换 checked，总账上限始终不超过 512 MiB；它不是 RSS、系统 allocator 或 GPU 预算保证。

| 阶段 | 先准入的同时驻留量 |
| --- | --- |
| 初始 | S + O + W |
| Model 规划/复制 | 初始量 + 正式 bridge 的 projection metadata / managed copy 峰值 |
| HDR descriptor | 初始量 + 实际 Model retained + 公共 descriptor scratch forecast；在调用 prepared.mips 的临时指纹前检查 |
| HDR 解码 | 全部当前驻留量作为 additional_host_bytes，再保守加 proof 与 RGB output 峰值 |
| prepare 估算前 | 初始量 + 配置后实际 retained + 共享 preflight forecast；在 counts/TextureKey 临时数组分配前检查 |
| prepare | 初始量 + 配置后实际 retained + prepare managed peak |
| 成功保活 | 初始量 + 配置后实际 retained + PreparedScene 实际 retained |
| 热派生 | 当前 S + O + W + 固定 phase input/prepared + 新小视图；若当前 Frozen Arc 不是 phase 原 Arc，再完整加原 S |

公开 S 不能证明具体 HDR proof 已计入，因此 HDR 显式重复计 proof，不通过相减猜测共享。不同 Frozen Arc 的隐藏 definition、来源 map 和授权列表共享也无法从公开统计严格分解，热派生保守双计 S；这可能提前拒绝合法的大输入，调用方须明确处理预算错误。

每个读取 proof、规划、复制、HDR 和 prepare 阶段都有取消检查，结束后还有检查。取消与任何错误只丢本次派生资源；不会修改 source、previous 或 Project。

## 验证状态

本轮新增真实 Desktop Project fixture 的五项 CPU 回归：黑色/Builtin/半浮点 HDR 与强度旋转单次映射；大坐标 B/P 与 32 次小视图共享；溢出/收紧预算/不同 Frozen Arc 双计和最终 prepare 后取消；whole owner、环境、lighting 与真实 PR 变化拒绝复用；floating Model root 与错误源表达/缺引用拒绝。预算复核后另加第六项，用同真实场景与 production 准入 helper 检查 preflight 差 1 字节拒绝、恰好边界通过及取消；它不声称完整 cold 在极限预算下必能经过所有更早的 Model/HDR 峰值检查。

前端交接另加第七项真实 HDR fixture，检查正确 key 的同 Arc 交接、错误 author/baseline/model/env 拒绝、DTO 预算收紧以及 Weak 生命周期。最终七项实际全部通过（4.92s，`cpu-05-handoff.log`），交接改后 wasm lib check 通过（7.24s，`wasm-pathtrace-03-handoff.log`）。前端 WIP 的原始编译错误保留为 `cpu-04-handoff.log`，不计作已运行回归。

DTO caller O/owned 账本更新后，同七项再次实际通过（5.53s，`cpu-06-owned-ledger.log`），第七项使用实际保活的 1024-byte 外部共存量检查 `owned = total - O`。Controller 任务层另有八项真实 fixture 回归通过（8.85s，`trace-recipe-host/cpu-07-late-scalar.log`）：Author/Draft/Cancel 与 32 次同 phase；外部预算溢出；真实 CPU 回执尾 Busy 恢复及 Root 一次 Command 优先；body/catalog/blob 强制禁止下 hot32 零 I/O；真实 TaskHost spawner 取消与两个真实 Session 迟到排空；当前完整 Material 依赖权限与 options/lease 退休；初始未绑定配方不自驱无限 poll；晚 scalar 旧 key 不安装且随后热复用。Busy/权限分支只注入传输状态，身份、正文、版本、history 和 Source factory 均来自真实 Project，没有手造 Frozen 私有字段。

当前任务层与 DTO 新字段共同通过 App pathtrace wasm lib check（4.83s，`trace-recipe-host/wasm-01.log`）。未执行任务层的 GPU、浏览器运行或 Native 窗口验收；共享 wasm 构建不能替代这些证据。

动态 external 重准入后任务层实际十一项通过（9.66s，`trace-recipe-host/cpu-08-external-readmit.log`）。新增三项核验 ready O 增减保持同 Arc/零派发与超额拒绝后同 Arc 恢复；running O 多次改变先 drain 后仅最新量一次派发、稳定重复同步不多派；completed deferred O 改变保持同 Arc、不重启。旧八项证据保留为先前阶段，未累加冒充十九项测试。

同改后源码的 App pathtrace wasm lib check 通过（4.85s，`trace-recipe-host/wasm-02-external-readmit.log`），当前仍没有任务层窗口或 GPU 验收结论。

按资产清理与 cold deferred 私有旧缓存收尾后，最新任务层实际十三项通过（10.35s，`trace-recipe-host/cpu-09-scoped-cold-deferred.log`）。两项新增真实案例检查同项目 A/B Recipe 资产清理隔离，以及 HDR→Black cold 输入完成尾 Busy 时旧 input/configured/prepared Weak 全部释放，当前 O 差 1 字节超额拒绝/边界接受、降量后同 deferred Arc 安装且不重启。先前十一项属于历史阶段，不累加计数。

同收尾源 App pathtrace wasm lib check 通过（4.20s，`trace-recipe-host/wasm-03-scoped-cold.log`），没有新增 GPU 或窗口运行证据。

暂停下 deadline 保活与消费修复后，最新任务层十五项实际通过（10.90s，`trace-recipe-host/cpu-11-paused-deadline.log`）。新增两项核验仅一个 actual Source 回执、后不再 request/candidate/update而用既有 Host poll 到期派新 key；同 key Busy恢复保持同 Arc/零派发、retry清空回idle及clear后无pending。`cpu-10-paused-deadline.log` 保留14pass/1fail：夹具等待真实Source时对合法Busy误用unwrap，改沿typedBusy继续，没有增watchdog、删单回执或idle断言。该CPU case不冒称Native暂停像素验收；实窗证据由Root分别报告。

同最后 deadline 消费清理源的 App pathtrace wasm lib check 通过（22.86s，`trace-recipe-host/wasm-04-paused-deadline.log`），与旧阶段检查分开记录。

fixture 经正式 import graph、Command 和 Recipe resolver 构造，未手造 Frozen 私有字段。32 次检查数组指针、阶段统计、ResourceCache 与作者历史；零 hash 依据 hot 路径代码审查，未冒称运行了 hash 计数器。最后取消回归用同一成功路径的最终取消点计数定位，保留此前成功结果与源身份。

共享编译窗口内先实际运行五项 CPU，全部通过；补前置 preflight 准入后，最终六项全部通过（4.65s），改后 pathtrace wasm lib check 通过（8.79s）。另通过 default feature-off Native lib check，命令均使用 `--locked`。原始日志为任务目录的 `cpu-01.log/cpu-02.log/cpu-03-preflight.log/native-featureoff-01.log/wasm-pathtrace-01.log/wasm-pathtrace-02-preflight.log`。CPU 保留既有 linker eh_frame 警告，两个 lib check 保留旧 Base 材质接口 dead-code 警告。未执行 GPU、真实窗口或视觉验收。

测试临时项目位于 `/Volumes/App/codex/Cell-raytrace-qa/rt8/trace-recipe-input/projects`，验证日志、TMPDIR 和专用缓存同样位于 Codex 生成物目录。prepare estimator 的 preflight 临时分配现改为显式共享 forecast 后准入，避免依赖 Model/HDR 更早峰值的间接余量证明。此项解决准入顺序与预算证明边界；并未构造实际超出 512 MiB 的案例。
