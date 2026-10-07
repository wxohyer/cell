# RT4 Extended8 入口审计与最小布局建议

日期2026-10-07；基线`fed3f34f`＋主代理HC01冷热WIP。未改仓库/实现、未Cargo/GPU/CUA/提交；HC01测试结果来自主代理，本次只读核对。真实Web运行仍未验证。

## 1. 当前能力协商事实

- 实际类型是`render::pathtrace::TraceAbi::{Compact4,Extended8}`，本路径没有名为BufferAbi的类型；Extended8目前只是枚举/保留槽声明（`render/src/pathtrace/mod.rs:35–61`）。
- `TraceCapabilities::from_device`读取**实际Device limits**，4 storage＋64 invocations/x为基础；`active_abi`目前恒Compact4，`extended_slots_reserved`只表示Device至少8槽，不能当Extended8已实现。
- `GpuRequirements`只有required/preferred compute storage数，merge取max；`negotiate`按Adapter compute能力与limits分配，普通baseline不降级（`render/src/core/device_profile.rs:3–88`）。
- `gpu_requirements(true)`要求4、偏好8；false要求0、偏好8。偏好失败可以保留光栅/4槽，但这是启动能力回退，不能替代一个显式Extended8请求的失败。
- 正式EUI：`EuiApplication::gpu_requirements`→`initialize_with_requirements`一次request_device；Arena app要求光追；CellEditor feature-on选择optional要求，feature-off继续默认光栅（`eui_winit/src/lib.rs:307,1963`、`app/cell_editor/src/ui.rs:2970`、`arena/raytrace/src/app.rs:1766`）。
- headless使用相同`device_profile::for_adapter`和returned required_limits（`arena/raytrace/src/bin/headless.rs:508–531`）；不能基于Adapter可8槽便假设一个先前只创建4槽的Device也能8槽。
- 当前pipeline/layout、scene上传和main bind group仍是3个只读scene buffers＋pixels；统计枚举不控制另一套算法。

## 2. 显式选择与资格

建议新增requested ABI参数，复用TraceAbi命名，不新建第二个设备域。默认仍Compact4，显式Extended8若Device不够就返回有原因的Unsupported；不默默改回4槽。
检查实际Device的storage-per-shader-stage≥8、64线程workgroup、至少9个group bindings（8 storage＋1 uniform），并继续逐buffer检查大小/驻留；不要只看reserved_slots布尔值。
可在CLI bootstrap前根据显式请求设required=8；正式App不能在滑块/模式切换时再request_device。已有8槽设备内可创建对应tracer；不足则说明需重启/改选已有能力。
能力探测应表示supported layouts；`active_abi`应来自实际已创建tracer，不能把“支持/预留/请求/实际”合为一个字段。

## 3. 最小八槽分配（建议，尚未实现）

保持同一PreparedScene canonical数据；HC01=`0x31304348`，单geometry Vec仍为header16＋hot48T＋cold240T，不新增永久AoS。

| binding | Extended8内容 | 现canonical来源 |
|---|---|---|
| 0 | 256B Parameters uniform | 现TraceUniform，仍16 vec4 |
| 1 | HC01 header＋hot positions，16＋48T | geometry字节前缀至cold_base |
| 2 | cold attributes，240T | 同geometry冷段，只读borrow slice |
| 3 | BVH nodes，48N | packed records的node段 |
| 4 | instances，160I | packed records的instance段 |
| 5 | materials，320M | packed records的material段 |
| 6 | lights，80L | packed records的light段 |
| 7 | texture/HDR/BSDF LUT texels，16X | 现texels |
| 8 | Pixel工作累积，80WH | 现Pixel buffer |

HC01 header继续描述canonical串；Extended8冷读取从binding2的零偏移开始，不能把canonical cold_base误用作独立buffer偏移。三角数量/原float bits/属性顺序/来源ordinal完全保留。
建议从现records分段取bytes，而不另pack四份Vec；公开给tracer的是私有有界borrow slices/小型upload plan。已有CPU typed副本可保留其原角色与计费，不能为8槽新增全量持久copy。
每个空逻辑数组仍需符合实际WGSL binding最小尺寸；如typed `array<Light>` 的minimum可能是80B，不可统一假定16B。具体minimum以真实shader layout验证。额外dummy容量必须计费。
Compact4仍geometry / packed records / texels / Pixel；两者共享相同BSDF、NEE/MIS、Alpha、滤波、采样地址、RR/反弹、材质能力及输出代码，不能Extended8才“暗中支持”另一种物理模型。

## 4. GPU入口最小修改面

- `pathtrace/mod.rs::shader_sources`：提供显式ABI对应实际源码/摘要；保留清楚的默认入口。建议拆共享类型/积分主体与两个binding/loader前缀，避免复制整个integrator。
- 现`trace.wgsl`直接storage访问集中在geometry/load_node/load_instance/load_material/load_light和`load_visibility_material`；后者也直接读records，不能漏掉。ABI前缀返回相同逻辑类型/visibility结果。
- `tracer.rs::new`创建3-buffer硬编码循环需改为布局计划的3或7个只读scene buffers；pipeline/layout按ABI创建，Pixel binding是4或8。
- `scene_bytes`/`advance_upload`需从固定`0..3`改为有界source计划；切分都借用canonical bytes，沿用4MiB/4B对齐分块、真实queue回执与原upload准入，不复制整场景。
- `encode_tile`的entries最后一个Pixel binding不能再固定4；其它binding、read-only标记及minimum必须与选中shader一致。
- **易漏的材质patch**：现写`scene_buffers[1]`，byte offset=`16*(record_offsets.z+20*material+2)`；Extended8应写materials buffer（计划index4/binding5），offset=`320*material+32`。用layout映射函数消除硬编码，不改patch物理语义。
- scene `pin_frame`当前遍历scene_buffers，可自然覆盖7份；所有source/dummy/staging buffer均持独立lease，旧新布局并存/失败时仍保留FramePins。不要因分段而漏pin原texels或cold。
- `RenderJob::set_view`明确复用scene buffers/pipelines；同ABI改camera/settings不重建它们，resize只走现像素/发布buffer路径。布局切换可以明确重建job/重置采样，但须在同Device并按旧新重叠峰值准入，不能每次相机变化重建。

## 5. 数据/预算与回放合同

- canonical payload总字节保持`16+288T + 48N+160I+320M+80L +16X`；Compact4与Extended8只是分组不同。GPU多出来的是空buffer minimum、额外buffer/layout/bindgroup小对象，不是额外整份几何。
- 上式只描述逻辑GPU有效载荷；CPU现有typed+packed records仍双份计费，不能用该式冒充完整retained/峰值。
- 原每binding128MiB、CPU retained512MiB、GPU consumer512MiB及Host总准入不提升；canonical preparation原有上限继续适用，不能借拆binding偷偷让8槽接收4槽拒绝的不同场景能力。
- 7份scene allocation而非3份会改变resource count与旧新layout重叠峰值；max_resources、upload staging、Pixel三份/读回、CPU source owner均按实际登记。
- HC01现有digest承诺的是Compact4上传分组。进入多layout后需明确：**共同canonical input digest**用于证明输入相同，**renderer ABI＋shader digest**用于限定其解释；如需要wire digest，额外逐binding长度/字节流计算，不能把不同分组digest不同误判成模型不同。
- 方案应保持单一canonical digest与准备结果复用，不根据设备能力重新导入/改材质/重排来源ordinal。hit/light仍用同一prepared索引，Alpha随机地址仍用source ordinal。
- `arena/raytrace/src/snapshot.rs`目前单一RENDERER_PROFILE、固定shader_digests及严格renderer对象。最小做法是让已知renderer profile精确映射ABI，并计算对应shader摘要；保存实际ABI资格，不能回放时自动选“最强layout”。
- CLI `--buffer-abi compact4|extended8`属于临时渲染请求/Host快照资格，不是Material/Project作者字段。strict `--recipe`不得再用该flag覆盖冻结布局；回放设备不足明确拒绝。
- 若选择增加显式序列化ABI字段，必须同步strict object keys/schema/profile拒旧，不靠缺省猜布局。旧当前profile拒绝案例应保留；正式格式基线与旧资源读写不因此另建兼容系统。
- `--performance-report`记录requested/resolved ABI、实际Device limits、逻辑payload/物理分配及buffer count；不能只记录Adapter设备名后宣称八槽已启用。

## 6. 已有覆盖与下一段最小验收

- `core/device_profile.rs`已有4项CPU协商：8偏好、4回退、required compute拒GL、optional保留WebGL、merge不降级；目前没有“显式Extended8但Device4必须拒绝”的生产构造回归。
- 现`pathtrace_job`测试经共享profile请求，实际只执行Compact4；HC01 geometry/prepare35、灯GPU1、遍历GPU3、Job17等主代理报告不能当Extended8已过。
- 新增CPU资格测试：actual Device4/8、显式拒绝、defaultCompact4、snapshot不许flag覆盖、不同ABI资格/摘要、布局sum与空灯数组minimum/预算拒绝。
- 同一8槽设备对照两布局：相同canonical输入、camera/seed/SPP/tile；opaque/Mask/Blend、发光三角、黑HDR、guide/receiver、材质patch的HDR/alpha/guides/samples及命中/源ID必须符合原严格门槛。
- reuse/生命周期：同ABIcamera不上传scene或重编译；resize与旧front、取消/abandoned/device invalidation、旧布局未退休时切换/准入失败保持完整旧图。
- 注意GPU harness自身的额外storage：直接给7个scene binding再加rays/results可能超过8。真实8槽合规以RenderJob主入口证明；harness需核对reachable bindings/用有界uniform输入或共享输出，不得申请更多槽后仍声称验证了精确8槽要求。
- Native先按固定资产/五次重复比较；不预设八槽更快。更多bindgroup/buffer和loader成本可能抵消解包改善，无收益则保持Compact4默认。
- wasm检查只证明编译；真实浏览器WebGPU的8槽创建/执行/回退、WebGL光栅保留与默认EUI/Gaussian/Effect回归尚未执行，不由Native GPU通过外推。

本审计不实施Extended8，不修改当前材质能力，不把HC01或八槽的拟定性能收益当实测。
