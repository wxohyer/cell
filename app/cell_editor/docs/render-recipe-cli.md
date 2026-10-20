# 无窗口 RenderRecipe 检查命令

`cell_render_recipe` 是 Native、`pathtrace` feature 下的正式只读入口。提供已保存配方的
授权读取、资源冻结和 CPU 检查报告。`--mode render` 接共享 RenderJob 与受准入控制的
tone-map/PNG 或线性 HDR EXR 输出；GPU 功能验收单独记录，不把 CPU 编译和测试当出图证明。
作者指定 OIDN 时需可选 feature 和显式 Native 库，不能自动改为 Off。

独立 `cell_editor_cli recipe inspect|render` 的 C5c facade 已接入本页同一
Options/inspect_recipe/render_recipe API，采用 `--job-timeout-secs` 区别 transport毫秒，
保原取消/RenderFailure/输出与报告；没有第二renderer/Provider或NativeRPC。实际新增
feature/命名入口与本阶段已核结果和未验收项见 [CLI C5c](../../cell_editor_cli/README.md#保存配方检查与渲染c5c)
及 [C5c记录](../../../docs/development/cell-editor-cli-c5c-evidence.md)；该轮已取得新facade的
双ABI Metal PNG/EXR、独立解码及Root实际看图，完成C5c自身CLI运行/效果门，不借本页历史GPU结果。
gui=false/未执行GUI；本delta未改GUI作者/输入/preview/renderer，不追加GUI renderer退出门。
最新2507/82/f9d父修候选已完成inspect、Compact4 PNG与不覆盖复验；旧双ABI/EXR矩阵仍属原窗口。
父C5b已提交f45a2ad9，C5c代码与本轮验收记录按同一独立阶段提交交付；OIDN SDK未验收，C6/C7明确GUI门保持。

## 使用

```sh
cargo run --locked -p cell_editor --features pathtrace --bin cell_render_recipe -- \
  --project /absolute/Project.cell --recipe-asset ASSET_ID \
  --out /absolute/NewInspectionDirectory --timeout 900 --abi compact4 --mode inspect
```

`--project`、`--recipe-asset`、`--out` 必填。超时为 1–3600 秒，默认 900 秒；ABI 接受
`compact4` 或 `extended8`，默认前者。在 `inspect` 模式中 ABI 仅为请求记录，没有 GPU，因此该检查报告的
`actual_abi` 为 null；`render` 报告记录并校验实际 ABI。`--mode render` 使用作者尺寸、SPP、batch、曝光和显示 profile，不提供参数覆盖。重复、未知参数以及过长
参数拒绝；main 直接消费有界参数迭代器，不预先复制整个 argv。

`--format png|exr` 是宿主容器选择，默认 PNG；EXR 仅在 render 模式有效，不修改保存配方。
PNG 执行作者曝光/显示曲线并写 straight RGBA8。EXR 写 scene-linear Rec.709 的 RGBA32F，
不执行曝光、显示曲线或 sRGB 编码，保留作者采样与降噪选择。报告分别记录 image encoding、
color space、alpha encoding 和 display-transform applied；PNG 继续提供 png_encoding。

EXR 首范围为 Beauty、无 shadow catcher。透明背景保留原预乘线性 RGB 与 coverage；环境
背景已在原 radiance 中，输出 alpha=1；固定白/灰/黑在线性域合成并输出 alpha=1。debug 与
catcher 明确拒绝，不漏掉阴影继续出图。单层 RGBA 不代表可在任意新背景下重建玻璃折射。
文件是单 part、scanline、FLOAT 四通道、无压缩，包含 Rec.709/D65 chromaticities；按
[OpenEXR 官方布局](https://openexr.com/en/latest/OpenEXRFileLayout.html)写入。配方作者格式不变。

EXR encoder 只借用原 TraceImage，预准入一个 16W 字节行缓冲及真实控制/哈希/小数组布局，
分配后核对 capacity。offset table 按解析偏移逐项写，不分配全表、不 Seek；SHA覆盖真实
顺序字节。不产生全图浮点/RGBA转换副本；预计大小、取消、实际 IO 错误与最终fresh权限
检查沿 PNG 的原发布链。内部第三方 EXR encoder 的未知 scratch 不被填0或借输入预算替代。

## 来源与权限

同一个正式只读 ProjectSession 注册 ThreeD 和 RenderRecipe Adapter，读取已保存配方、
冻结完整 Model/环境闭包，再调用共享 CPU factory。无需窗口、Controller、Surface 或 Arena。
不改作者参数，不执行 Command，不修改项目文件或历史。未绑定模型、缺失或未授权资源、
未支持的材质/配方能力均明确失败，不替换为默认球或中性材质。其他编辑器的未保存状态
不属于此只读磁盘 Session；报告明确记录读取到的 saved revision 和 dirty=false。

报告发布前与公开 `Inspection::report_bytes` 调用时均在原 Session 再核外部变更、完整
作者身份和所有来源权限。报告中的确认时间仅证明该次核实，不是未来授权令牌。
`report_bytes` 是 async；调用者应消费或释放返回的报告，不把多份留存报告视为预算内缓存。

## 预算与取消

读取与冻结沿既有 ReadBudget、资源数量和缓存 payload 上限。冻结完成后要求缓存 settled，
使用 `ResourceCache::settled_residency_upper_bytes` 统计完整缓存 payload 与管理开销。
缓存和 Frozen 来源可能共享 payload，但公开统计无法证明完整去重，因此 factory 的 caller
共存量保守再计整个缓存、作者字节、路径和 4 MiB 报告预留。来源 S 与 caller 共存量在
Trace 准备前 checked 准入，后续共享 factory 对复制、HDR、prepare scratch 与 retained
峰值继续执行同一 ≤512 MiB 总预算。

报告中的 CPU peak 至少覆盖原 factory 峰值与同域实际已预留峰值（包括控制布局与保守历史 grant），
不是整个 loader 生命周期或 RSS 的精确峰值。`loader_peak_contract` 明确保留 settled 观察发生在
读取之后，以及 Provider/catalog/descriptor/公开逃逸的未完整边界。没有提高缓存上限，
也没有移除 PreparedResources 所需的 accounting cache owner。

报告最多 1 MiB。`encode_report` 先向有界计数 writer 序列化，准入后才分配输出 Vec，再
向有界 writer 写入；不构造 JSON Value 树。格式为
`cell.render_recipe_inspection` schema 1，格式身份与版本必填。

固定 deadline 覆盖检查与后续公开报告生成。计时线程取消同一 CancellationToken；
读取、准备和写报告按检查点协作退出。调用者应 cancel token 后继续 await 原 future；
丢弃 future 不代表已取消。超时不是操作系统 I/O 的强制抢占。薄 binary 没有新增信号处理器，
程序库调用者可以显式取消。

## 输出发布

输出必须是项目外的全新目录；已有 leaf（含 symlink）拒绝。已存在的父目录先 canonicalize，
所以现有父目录 symlink 会跟随到真实目录。发布前再次核 canonical 输出与项目别名。
此策略不声称防御恶意并发替换父目录的全部文件系统攻击。

`create_dir`、`create_new(report.partial.json)` 和 `hard_link` 保证不覆盖已有目录或
最终 `report.json`。写完、flush、sync 并重新核权限后，hard-link 发布同一完整文件作为
成功标记。发布前失败可能保留 partial 供调查，不报告成功；发布后 partial cleanup 失败
仍是已完成报告，并通过有界 warning 返回，不能盲目重试覆盖。项目 Storage 不拥有外部输出。

## 验证边界

本模块定向回归使用真实 Project 创建、导入、Command 和保存，再只读打开，核项目字节与
历史不变；覆盖参数拒绝、报告大小、原 deadline、外部变更、取消、错误 kind、未绑定来源、
不覆盖、缓存预算正/负边界和发布 cleanup warning。测试生成物归 `/Volumes/App/codex`。
Native 编译、实际无窗口调用、GPU 和视觉验收按当次源码身份单独记录。正式入口已经执行小型 Metal 出图回归；当前范围与限制见下方执行记录，不将 CPU 检查报告作为图像证明。

## Render 模式与预算验收边界

Render 使用同一只读 preparation helper，ABI 的 4/8 storage slots 通过正式设备协商明确要求，
Extended8 不静默降到 Compact4。共享 RenderJob 每次最多一个有限 batch，FramePins 与
真实 tracked submission 绑定，只有成功提交后才注册 Job completion callback。
设备 poll 后消费真实完成回执，最终每像素 sample count 必须等于作者目标、invalid count
必须为零；Validation、OutOfMemory、Internal 三种 GPU scope 涵盖构造与 dispatch，全部 pop
确认无错误后才进入输出。设备同时注册 uncaptured handler：仅保留首条类型和至多 512 字节
UTF-8 消息，原子标记由 pump 与发布边界检查，统一进入原失败排空路径。scope 内捕获的错误
可能到最终 pop 才报告，不承诺实时侦测所有 driver fault。注入分类回归不等于真实 OOM/设备丢失验收。

保存配方支持 `off`、`oidn`、`oidn_prefiltered`。后两者仅用于 Beauty，要求编译
`pathtrace-denoise-oidn` 并提供 `--oidn-library ABSOLUTE_PATH`；缺少 selector、库加载或符号
失败、feature关闭会在设备创建前拒绝。Off或inspect携带selector也明确拒绝，不降级、不改作者值。
取消、超时和其他 pump 错误统一取消
原 Job 并最多用 5 秒继续排空真实回执，reset 仅使旧 readback retire without decode，不重放
采样或项目命令。未排空时 `RenderFailure` 保留一个原 Job/Domain，调用者可 `retry_drain`
再次排空，不能将错误当已安全退休；薄 binary 持该 failure 到失败退出。Adapter/device 请求、
GPU error scope pop 与 OS I/O 仍依底层协作完成，不承诺强制打断。

设备与 Instance 创建前即 checked 准入已知最小共存量：SPP=1 一份 image/Arc；SPP>1
按共享 Job 的 first/final readback 计旧、新两份 image/Arc；另外检查最终 image+RGBA Vec
和固定 PNG scratch。报告预留已经在来源 factory 的 caller/base 中，没有扣成免费额度。
这些早检查保留每次真实 readback/RGBA capacity 的动态复核，不缩小或覆盖作者输出尺寸。
V06a.1 的动态已知布局检查经同一个 managed scope 原子 cover，原 checked 数值限额不变。

CPU 账本检查来源/缓存/prepare peak、有限 frame prepare/upload 预留、公开 Job/Frame header、
旧/新 image、实际 readback capacities、RGBA、PNG 固定块和报告共存，已知布局总额 ≤512 MiB。
**这不是全部 CPU heap 的完整证明**：正式 plan 已预留声明的 renderer metadata 子集，
但外部 owner、历史回调和 loader/Host 生命周期仍缺完整边界，
GPU driver/compiler 私有内存也不属于可计 payload。Render report 的 `cpu_budget_contract`
明确保留此缺口；整体生产 CPU 预算验收尚未关闭。GPU 物理资源由有限 DeviceBudget 单独管理。

PNG writer 仅编码 RGBA8、filter 0、zlib stored DEFLATE。只分配一次至多 65535 字节 block Vec，
先准入再 reserve，实际 capacity 超额即拒绝；准入 guard 保持到最后写入。每行/块检查取消。
输入已由正式 display profile 转成 sRGB RGBA8；首版不写 ICC 或 sRGB chunk，不是线性 HDR 导出。
不生成完整编码 PNG Vec，不用 Arena 图像算法。若 F=(4W+1)H、B=ceil(F/65535)，输出大小
严格为 F+17B+75；PNG CRC、Adler32 与 SHA256 流式生成。存储块 PNG 较大，属于首阶段限制。

Render 输出 image.partial.png 或 image.partial.exr 与 report.partial.json，flush/sync 和原 Session fresh guard 后，
无覆盖发布 image.png 或 image.exr，最后发布 report.json 作为完成标记。图片已发布而报告失败时明确返回
“image.png / image.exr published but render success report absent”，不声称完整完成。成功标记后的清理失败是 warning。
Render schema 为 `cell.render_recipe_render_report` version 1；inspect schema 与 CPU-only 含义保持。

CPU 回归与独立 PNG decoder 验证和 ignored Metal 功能测试分开记录。Metal 测试使用真实
Command 保存的 16×16、2 SPP Recipe；这不是 CLI 参数 override。其范围包括两 ABI、PNG/hash、
真实 pending sampling/readback 取消及 readback budget refusal，运行前需独占功能窗口。

## 静态配方执行 profile 与固定读取帧

CLI 在全部已保存参数设置与实际 ABI 核对后，对原共享 Job 做首次 static profile qualification。
每个 active pump iteration 在 poll/retire/图像 decode 前核固定参数和原 owner；Core encode 再次校验。
Frame 的原 CPU/upload16MiB限额保持，读取metadata使用Fixed(capacity1)，真实signals首次take后
留在本帧scope末，不订阅wake，不复用已封闭frame，也不制造完成回执。

profile mismatch只阻新工作，原取消/错误清理使用qualifier保存的原设备，消费既有回执；drain中
不重复new-work guard，不重新qualify或申请新设备。最终图像导出与两个发布点再核profile。
public domain/参数漂移不能被当作同一已授权作业；未排空仍保原RenderFailure Job。

新增profile Arc的精确heap布局属于正式 plan 的 renderer known 子集，在Trace prepare前
作为Host reserve计一次，后续image/export不会把它当免费。这个已知upper进入同域receipt，但仍不是完整生命周期
CPU permit，未知Hmetadata/owner及loader边界继续未闭合。
static profile/Fixed Source接线与实际小调用方GPU证据分别记录，不以旧CLI历史GPU替代新源。

## Trace prepare 前的已知 renderer 预留

render 的 prospective RendererManagedPlan 与实际设备用同一个限额builder和请求ABI。
已知 renderer metadata heap、原 frame work allowance 和 Host 的已知直接layout共存量通过
reserved_managed_owner_bytes 进入 CPU factory，在Trace复制/准备前 checked准入，独立于
旧Trace费用。inspection旧入口保持reserve0，作者参数不因Host reserve变化。

factory返回的managedpeak已含该H；render后续ledger直接使用此base，不再次叠加32MiB/
headers/profile Arc。GpuErrors owner与其callback Arc用真实Layout extend/padding计算，
不能用猜测控制头当完整未知Host开销。Job资格化后复验同ABI/原限额/已知金额，但plan始终
Incomplete；只移除实际资格覆盖的 missing。报告schema不新增，预算说明保持
已知subset准入与未知loader/lifetime边界；非实际RSS，不授完整CPUpermit。

CLI 使用 `qualify_static_recipe_profile_with_no_wake_frames` 和该 Job 的
`new_static_recipe_frame` 工厂。私有资格绑定原限额、owner 和不复用的帧序号；容量精确为1，
take 后封闭，每帧最多产生一个 signal。普通、其它 Job 和已封闭的 frame 在分配前拒绝。
受限 signal 的 Native/Web `on_complete` 在创建 callback Box 前拒绝订阅。
实际严格路径把 Missing 数量从普通资格的12减为11；prospective仍为13。外部 signal/Weak、
历史 callback、在途退役帧、驱动与 Host/loader 等生命周期缺口继续保留。

作者读取的256KiB `OperationContext` 仅应用于 Recipe 文档。模型与环境冻结使用独立
上下文并复用同一取消token，按既有8MiB描述、64MiB载荷预算执行；后续来源、缓存、
Trace准备及输出继续共用原512MiB已知布局预算。合法几何块不能被作者文档大小上限
提前拒绝。显式调用方传入较小来源限额时仍保留该限制；拆分上下文不证明整个loader
heap或SDK工作集已经有完整生命周期许可。

source loader在factory前已经读取/解码，settled cache是after-load观察，仍不证明起点整个
512MiB预算。Host报告/错误、native actors、callbacktails、wrapper/privateheap等剩余missing
继续保留。生产report仅一次stats取Copy标量并drop，不把返回统计树的历史数量默认为0。

## V06a.1：同域已知 CPU 准入与受控 owner 移交

正式 CLI 在自己的首个新 `GpuErrors` Arc、deadline控制owner或I/O之前创建唯一
`ManagedSourceAdmission`，上限仍为512MiB。构造本域前以实际Layout核domain控制费；
随后预留原renderer H、4MiB报告overlap、明确的CLI控制header和原256KiB作者文档的已知
字节上界。Provider、线程/MPSC私有heap与serde owned树没有因此被虚构为0或完整受管。

仅这个严格私有路径使用ResourceCache可选同域constructor；通用未带domain的入口及其
1GiB cache总限额保持。真实cache leader在producer开始前取得同域已知output/scratch/
有界控制布局grant，同key follower复用既有producer。其保守grant直到最后受控scope owner
退休，不把cancel/clear/eviction当退款。scope仅提供数值准入和保活，不能授Project权限。

冻结环境的既有typed forecast在prefilter之前cover；factory的projection/planning/texture
scratch通过共享model bridge窄callback在实际分配前cover，后续model copy、lighting、HDR、
prepare与retained阶段也使用各自原forecast。旧未带domain入口沿同实现，callback为noop；
模型、配方、材质、采样和shader数学不因准入改变。

原阶段总峰P仍包含S、完整settled C、report与H；将cache和entry的**真实receipt**在同域
mutex内合并，只新增不足金额，成功后旧receipt变为consumed，不能先退C0再取P，也不能
计P+C0。domain固定control独立计一次：若数值P已经包含它，cover amount使用P−control。
后续scope grow是整个阶段绝对峰，不是新增owner增量。一般factory若请求更小caller预算，
既存scope历史峰已超该上限时在新分配前拒绝，原receipt和统计不改变。已保留的历史保守grant可能大于
当前P，报告取至少max(P,实际同域peak)，不能只报告较小factory数值。新控制布局按本平台
sizeof/Layout计入，没有手写旧header常数或扩大上限。

Frozen/Trace/Inspection/cache保持同一opaque keeper，derived Frozen保持原keeper；
Trace wrapper与PhaseBase的最后字段也保留该same-scope alias，确保其内部配置/PreparedScene/
plan在本包装器销毁时先退休，header变化由原sizeof forecast自动计入。
Inspection退出不能给仍活Trace或RenderJob释放金额。外层CLI owner在成功与错误清理期间
持续持有它，`RenderFailure`的预算字段排列在原retained Job/denoise之后。受控错误handler
与显式`retry_drain`移交原owner，只排空原作业，原取消/重试行为保持；不重发采样。

**仍未完整：**首次Provider/open/manifest/catalog、descriptor读取/JSON树、外部source
getter、公开裸raw/decoded/mip/报告Vec逃逸，以及直接丢弃未排空failure后的callback/worker尾部。
仅把keeper放failure不是异步退休证明。本版不故意泄漏未知owner、不新增callback平行API，
调用者仍应保留failure并排空。原ReadBudget的8MiB描述/64MiB载荷、作者256KiB、frame CPU/
upload16MiB、device物理512MiB和renderer完整11项Missing保持；不授整个512MiB源loader、
RSS或driver内存验收。完整Project/db/Loader事前合同留后续V06a.2，不能以本版数值snapshot
或CPU编译替代原实际GPU/Native/Web门。

## V06a2.1：Project 首次打开的同keeper已知布局

CLI entry现在立即构造严格ResourceCache/keeper，并将原H/report/control entry真实receipt
原子合并后才进入provider或I/O。source freeze复用该cache与已消费entry，不第二次计费。
唯一512MiB域保持；随后原P仍取已有scope保守金额与阶段峰的max，不P+C0或预先退款。

Project窄数值port的privateApp adapter只持samekeeper，不拥有Project身份、权限或writer。
adapter actualArc/header Layout在Arcnew之前追加；Handle只是包住同一个已存在Arc，没有
per-read receipt Box或第二ledger。`ManagedCacheScope::atomic_add_known`在一个receipt
mutex内读当前金额、checked add并cover，失败原amount/peak/owner不改；不能先snapshot
再相加造成竞争丢费用。consumed witness在keeper锁外drop。

每次严格打开用新的原DesktopProvider/registry，Some(handle)只能沿正式Readonly路径；
Provider和Future已知布局在构造/Box前由同handle追加。同步配额拒绝返回Result error，
不能再分配一个未准入的boxed errorFuture。已有None或不同handle的Session不被回溯标记
为同预算资格，原普通None入口共享旧实现。

Native选定的manifest与publisherHEAD原始读取按fd metadata得到实际N，以已知Vec/helper
布局在分配前逐次追加；保留原HEAD64KiB规则，不给manifest新增64KiB限额。具体fd长度/
增长/截短、原权限/格式/recovery验证由Project/db唯一现入口完成，App不另建作品规则。
openFuture、ProjectSession、Inspection/Trace/failedOwner保持同keeper；错误与显式drain
继续保留已预留金额直到受控owner退出，不能把读取函数返回或取消当退款。

这一步仅覆盖声明的Rust控制与选定rawVec。**JSON输入长度不是serde owned树预算**；
catalog/session/journal/recovery/descriptor图、DB其他读取、canonicalPath/privateRuntime、
WebJS/异步尾部及公开bareArc/报告Vec仍未完整。原11Missing、8MiB/64MiB/256KiB、512MiB、
作者格式、sampling/shader及质量门不变，不据port存在授全部source-loader或RSS验收。

## 独立进程出图记录（2026-10-09）

HEAD `3fe84a68` 的当前工作树构建正式 `cell_render_recipe` 二进制后，以两个独立进程
分别请求 Compact4 与 Extended8；读取实际保存的 256×256、16 SPP、batch 2048 薄片配方，
未使用参数覆盖。两个进程 exit 0，实际 ABI 与请求一致，每像素精确 16 SPP、invalid 0、
pending 0，三类 GPU error scopes 均核实。两份 RGBA8 PNG 全字节相等，独立解码核 CRC、
zlib、filter 与像素；项目 109 个文件的前后 SHA 完全相同。

本轮 CLI binary SHA 为 `0227e4a4c383ddabc8715b8f6747781aadfc95ffd547675aea0f1a21adb628a2`；
输出 SHA 为 `88d320e4d671125dc39b782d4e11089138c6c029e611fd4f76b9c44317048bb4`。
实际生成物位于 `/Volumes/App/codex/Cell-raytrace-qa/rt6/clearcoat-author/native-current-01`，
原报告、日志与 `cli-standalone-proof.json` 保留。前置源码快照 134 项与打包核对没有漂移。
这是工作树来源的功能记录，不声明全部 Core WIP 已提交；16 SPP 平面夹具不是 DropMesh
质量对照、HDR raw/guides 对照或性能门禁，CPU 完整生命周期预算仍未关闭。


## 正式 CLI 的可选 OIDN 后处理

`--oidn-library` 只选择 Native Host 依赖，不覆盖保存配方的降噪模式。Off 不初始化库或worker，
输出容器读取join后的派生HDR，原Raw保留采样、诊断与来源校验。App直接调用共享 `render::pathtrace::denoise_oidn`，不依赖Arena。

一次渲染只创建一个专用CPU worker：先加载显式库/初始化并回Ready；GPU完成后借用原Raw Arc，
用实际 `retained_buffer_bytes` / `forecast_buffer_bytes` 和 clone layout向原ledger申请共存预算，
获得Grant后才滤波。完成事件不是线程退出证明；只有join后才把派生图交给所选PNG/EXR出口。
原raw仍用于SPP、diagnostics、source与权限校验，未向严格RenderJob上传或安装降噪图。

Rust准入覆盖raw、旧/新增worker容量、返回TraceImage，以及PNG的RGBA/scratch或EXR的row scratch共存阶段，
保持原512 MiB限制。SDK滤波器、权重、线程与private runtime占用仍未知，不是完整RSS上界；
renderer仍为11项Missing的Incomplete。辅助预滤波使用既有guides副本原位执行，不把SDK额外pass
当成零成本；报告分别记录实际auxiliary_passes及滤波时间。

取消/原deadline通过AtomicBool送到共享progress callback。未响应progress的SDK阶段可能超过
cooperative deadline：正常错误先尝试有界drain，未退出时typed RenderFailure保留原worker、raw
和已准入计费记录，`denoise_unsettled()`与`gpu_unsettled()`分开。`retry_drain()`只排空原owner。
丢弃未退worker会cancel并join，可能继续等待，不会用JoinHandle默认Drop静默detach。

Render report保持schema 1，新增可选 `denoise`对象；Off省略该字段。记录实际mode、所选canonical
库文件路径/hash、worker Rust forecast/actual、返回布局、raw epoch/snapshot与分阶段耗时。
文件hash是所选文件身份，不冒称整套运行SDK模块身份。`total_seconds`目前是setup加滤波/复制/
校验阶段时长，不包含等待GPU或Host grant的间隔，也不代表线程调度及退出的完整墙钟成本。
整体耗时继续以既有 `wall_seconds`为准；SDK内存用coverage字符串标为未知，不填数字0。

OIDN只处理线性HDR RGB，保留原alpha、samples、guides与shadow-catcher信息；透明foreground条件化
由共享实现完成；PNG随后执行一次保存的display profile/exposure与sRGB编码，输出straight-alpha RGBA8，
EXR直接输出派生HDR的associated RGBA32F。
不能对已tone-map的PNG重新降噪或静默以Raw冒充请求的OIDN结果。发布前仍复核原保存来源与权限。


EXR 的 coverage 严格要求 `[0,1]`；超出即拒绝，不采用 PNG 的容忍裁剪。
仅已声明的 row、Vec/control/hash/receipt 与128字节scalar/header allowance进入此出口预测；
compiler/iterator frame、allocator和调用方IO/RSS没有由该预测获得完整CPU资格。
