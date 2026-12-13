# Pathtrace 资源改进实施记录

## P00：固定基线与有界验证入口

- 远端基线：Main `27b8704696d42f1467fe773ead6e7f24f585c6a7`。
- 实施分支：`codex/pathtrace-resource-refactor-20261106`。
- 本阶段仅修复光源 GPU 测试的失败退出，增加专用 CI，并记录资源布局口径。
- 工具链沿用根 `rust-toolchain.toml` 的 Rust `1.100.1`；构建和测试使用 `--locked`，
  不升级依赖、不改变采样、图像质量门、资源上限或生产调度。

本地工作环境只有固定提交的部分源码快照，未安装 `cargo`、`rustc`、`rustfmt`，也不具备
本次 GPU 执行条件。因此本记录不声明本地编译、格式检查、Rust 回归、GPU 或性能验收通过。
专用 CI 的结果必须关联它实际检出的提交；基线及其它分支的通过不能替代本阶段验证。

### 已知失败与本次修复

基线 [Rust CI 41997217920](https://github.com/wxohyer/cell/actions/runs/41997217920)
的 Ubuntu 光源提案测试在 `Device::poll` 返回超时后由 `unwrap` 引发 panic；清理期间，
迟到的映射回调对已经关闭的接收端执行 `send(...).unwrap()`，再次 panic 并导致进程中止。
超时的 GPU 执行或后端原因尚未归因；不能将后续清理修复称为根因性能修复。

光源测试 harness（`../src/pathtrace/prepare/light_gpu_tests.rs`）现保留原 30 秒 poll 上限，
等待本次提交并返回有阶段标识的原始错误；测试失败同时记录场景、Adapter、参数与种子。
成功 poll 后检查映射回执，不再执行无界 `recv`。接收端已关闭时，迟到回调安全结束。
两条不需要 GPU 的回归覆盖超时后迟到回调、成功映射、映射失败与缺失回执。

### 基线资源公式

以下是源码布局推导，单位 `1 MiB = 1,048,576 B`，不是驱动实际显存、峰值 RSS 或时间测量。
依据为 [tracer](../src/pathtrace/tracer.rs)、[prepare](../src/pathtrace/prepare.rs)及
[累积精度与像素布局](pathtrace-accumulation-precision.md)。

设像素数 `N = width × height`：

| 项目 | 基线字节数／边界 | 解释 |
| --- | --- | --- |
| 累积 Pixel | `96 B` | sum、count、catcher、albedo、normal、compensation，各 16 B |
| 累积缓冲 | `96N B` | 生产 storage stride，不能用历史前缀的 80 B 代替 |
| 单次完整发布复制 | `96N B` | 从累积缓冲复制到 presentation back |
| 单次完整读回 | `96N B` | readback staging 的内容，另有解码结果及管理开销 |
| 累积＋两份完整展示缓冲 | `288N B` | 两份展示缓冲都已扩容时；构造时 front/back 各只占 96 B |
| 三角形记录 | `288 B/triangle` | 400,000 个记录为 115,200,000 B，未包含其它场景缓冲 |
| 消费者工作集上限 | `512 MiB` | 同时还要计入场景、读回及在途保活资源 |
| 设备 storage binding 上限 | 读取实际设备限制 | 若为 128 MiB，则单个 `96N` 缓冲必须单独满足该上限 |

| 分辨率 | 像素数 N | 单个 `96N` 缓冲 | `288N` 三份像素缓冲 |
| --- | ---: | ---: | ---: |
| 256 × 256 | 65,536 | 6 MiB | 18 MiB |
| 512 × 512 | 262,144 | 24 MiB | 72 MiB |
| 1280 × 720 | 921,600 | 84.375 MiB | 253.125 MiB |
| 1920 × 1080 | 2,073,600 | 189.84375 MiB | 569.53125 MiB |

因此 1080p 在 128 MiB storage binding 上限下已不能分配单份累积缓冲；即使设备允许更大
binding，两份完整展示缓冲加累积也超过当前 512 MiB 消费者上限。这是给定条件下的布局
推导，不表示所有设备都具有相同限制，也不表示构造时已经分配三份完整图像。
读回、resize 旧新共存及在途资源会另占预算，表中三份缓冲不是完整峰值上界。

薄透射当前每个完整 sweep 都读回并验证，随后才能发布及开始下一 sweep；普通快照频率
不能用于估算这条路径。后续若用 GPU 摘要替代整图验证，仍须保留 owner、epoch、mutation、
尺寸、SPP 及完整 sweep 关联，保持 reset／cancel／refit 对旧证明的失效语义。
快照、最终输出和现有 OIDN 输入仍消费完整图像；本阶段未改变这些行为。

### 专用 CI 范围与日志

[pathtrace-resource.yml](../../.github/workflows/pathtrace-resource.yml)只在上述分支 push 时触发，
同分支新提交取消旧运行；Ubuntu 与 macOS 独立执行且不互相提前取消。
每个 job 最多 75 分钟，各执行步骤另有时间上限。没有自动重试、全 workspace 测试或 Clippy。

| 验证层 | 实际命令范围 | 边界 |
| --- | --- | --- |
| 格式 | `cargo fmt --package render -- --check` | 不受其它包的格式错误阻断；本包失败仍保留为失败 |
| 失败处理 | lib 中 `pathtrace::prepare::lights::gpu_tests::readback_` | 两条新回归，不申请 GPU |
| 核心 lib | `pathtrace::`，排除上一行已单独运行的两条 | 含普通 GPU 测试；默认 ignored 仍不计通过 |
| 输入、图像和正式 Job | preparation、image、oidn、job、sampling_job、radiometry 六个 `pathtrace_*` target | OIDN SDK 的 ignored 用例未启用 |
| 显式 GPU 生命周期 | pipeline_cache、refit、cancel_retirement、fixed_no_wake 四个 `pathtrace_*` target | 明确传入 `--ignored --test-threads=1` |
| Shader | 开启 pathtrace 的 `shader_validation` target | 后端编译验证，不是图像质量或浏览器运行证明 |
| WebAssembly | `cargo check --locked -p render --features pathtrace --target wasm32-unknown-unknown --lib` | 仅编译；没有执行浏览器测试 |

各验证步骤使用 `!cancelled()`，前一步失败后继续收集其它结果；失败状态不被吞掉。
Bash 的 `pipefail` 保留 cargo 的退出码，输出经 `tee` 保存；末尾 `always()` 上传日志，保留
14 天。主动取消或 runner 强制终止时，未运行步骤不能视为通过，日志上传也不作必达承诺。
环境日志记录提交、OS 和工具链；GPU 测试输出实际 Adapter／后端信息。托管 runner 的
软件后端与共享负载不能作为用户机器的 GPU 性能结论。

### 测量与停止条件

当前已具备上述可复核的字节公式；准备耗时、首图延迟、每 sweep 验证耗时、GPU 完成耗时、
峰值 RSS／显存尚无本阶段实测值。CI 总时长混有下载、编译和共享 runner 噪声，不作为加速比。
后续阶段必须在同提交、输入、分辨率、SPP、种子及后端下记录改变的指标，单列编码工作计数
与完成耗时；既有 `work_summary` 计数不能冒充 GPU 时间。

P00 以两条错误退出回归及专用 CI 的相关检查结果为验收依据。若原 GPU 超时仍发生，保留
单次失败和原始诊断，不重复放宽超时、不以重试刷绿，也不在本阶段扩展为调度重构。
未通过项记录为未通过；不能为了关闭阶段降低测试断言或删除原质量门。

## P01：32 字节展示记录

`PresentationPixel` 仅包含 RGBA 均值和 receiver 统计量，各 16 字节。独立 pack pass
读取 Pixel96 并写入展示 back；完成回执、过期拒收和 front/back 交换沿用原状态机。
Resolve 仍先插值 receiver 统计量，再计算遮挡比值。Native 与 Web 异步准备都会在 Ready
前创建 pack pipeline；它与 trace 共用缓存 entry，源代码参与缓存身份。

原始累积、Kahan、guide 和完整快照仍为 96 字节。降噪展示上传直接写均值，不构造
`mean × SPP` 的合成累积。两次完整发布后的像素负载为 `96N + 32N + 32N = 160N`，
1080p 为 316.40625 MiB，另有场景、在途资源及一份 256 字节已准入的发布 uniform。
`publication_copy_bytes` 记录 pack 输出字节，不代表全部 GPU 访存或完成耗时。

新增 ABI/Naga 与实际 GPU pack 测试覆盖 32/96 字节分工、旧 epoch、零样本、receiver
均值及完整原始像素不变；已有 Job 测试更新了降噪上传额度和发布计数。静态检查通过，
Rust、GPU、WebAssembly 验证等待本阶段 CI；未填写未测的速度或实际显存改善。

## P02：每轮 GPU 校验摘要

严格校验材质每个完整 sweep 仍须通过验证才能发布或继续采样。没有图像消费者的中间轮
改为回读 32 字节摘要，包含已检查像素数、最小/最大 SPP、invalid 总数、诊断位、数值
错误位和首个坏像素位置。64 线程组内先归约，再合并全局整数原子量；保持原设备能力门。
校验覆盖实际 epoch、SPP、radiance/compensation 有限性、guide 和 receiver 的原范围及容差。

凭据只能由真实已映射 ticket 生成，仍核对 owner、epoch、mutation、尺寸和当前配置。
摘要不构造 `TraceImage`、不调用图像准入/冻结、不增加 `snapshot_serial`。首次、每 64 SPP、
最终输出和显式请求仍生成完整快照；取消、reset、旧 owner 和失败提交沿既有失效路径处理。
完整快照的验证也拒绝非有限 radiance，使两条发布校验路径一致。

新增生产 kernel 坏值注入测试与 65 SPP Job 生命周期测试，检查 3 次完整快照、62 次摘要、
摘要在途的显式快照、取消和重置。既有 R1 测试改为分别核对 sweep 与快照数量，未放宽
R1 允许的 SPP/材质资格。Native/Web pipeline 准备都包含校验 shader，仍复用原缓存 entry。
静态检查与实际 Rust/GPU 执行分开记录；当前 runner 尚未给出任何测试步骤执行证据。

## P03：有界的纹理预览降采样

Base-only 来源使用逐级三行缓存，不再先展开完整 float4 图像和整条 mip 链。过滤仍在
线性域按原面积核执行，f64 累加后逐级落为 f32；输出 RGBA8 的量化不参与下一级过滤。
法线保留均值长度。作者提供的 mip 链只复制选中层，不重建、不补尾；原始来源保持不变。

预估不分配索引，分别报告 RGBA8 输出与临时 scratch；scratch 包含行缓存、绑定映射和
描述符，超过 16 MiB 时在分配前拒绝。4K 单来源在常见 64 位布局下约使用 0.38 MiB
scratch，512/1024 输出分别约 1.33/5.33 MiB。这是布局推导，不是 RSS 测量，且不包含
已存在的原始 RGBA8 数据。输出与正式渲染 texel 仍受原 MAX_TEXELS 准入边界限制。

八项定向 CPU 测试覆盖三种用途与奇数/非方形尺寸的逐字节一致性、4K 两档派生、作者链、
缓存共享、取消原子性和含 metadata 的预算边界。所有派生成功前不替换材质索引或纹理。
静态 diff 检查通过；未把独立算法诊断或布局估计记作 Rust 测试执行结果。

## P04：分页累积与有界分块快照

累积页表（`../src/pathtrace/tracer/accumulation.rs`）使用固定 64 槽内联存储，每页取
96 MiB、实际 storage binding、最大 buffer 和单维 dispatch 上限的最小值。默认
128 MiB binding 下，1080p 分为两页。所有页保持 Pixel96；相机、采样 key 和随机序列
使用全局像素编号，只有 storage 下标转换为页内编号。Compact4 的 binding 数量不变。
resize 先成功准入所需的新页，再替换页表；失败保留原尺寸及全部旧页。

展示 pack 按页写入同一个 Presentation32 back，全部完成后才退休 publication receipt。
GPU 校验也将所有页归约到同一份 32 字节摘要；单页通过不能授予整轮发布资格。
采样参数和租约先全部准入，再编码该 tile 的各页，避免预算失败留下半个 tile 的写入。

分块快照（`../src/pathtrace/tracer/snapshot.rs`）只分配一个不超过 8 MiB 的 staging。
每块由 Host 正常批次提交，真实 map 退休并 unmap 后再复用；页尾短块仅解码实际复制的
像素数。快照期间冻结 owner、epoch、mutation、尺寸、配置和所需 SPP，拒绝采样与 resize。
初始未采样配置也可冻结，保留 opaque Job 取消后产生零 SPP 图像的旧行为。

整幅 CPU 图像在首块解码前一次准入，完整数组只分配一次，半成品始终私有；末块通过
原校验后才 freeze 并增加 snapshot serial。私有数组先释放，随后才释放准入 guard。
reset、类型错误、map 错误及失败提交会丢弃半成品；失败提交与普通用户取消分别处理，
禁止把失败提交继续编码成新快照。原始 GPU Pixel、Kahan 与 guide 语义保持不变。

### Host 接口与计账

- `RenderJob::retire_completed_with_owned_image_admission` 支持跨帧 `G: Send + Sync + 'static`，
  闭包仍可借用 Host；一次快照中 guard 类型保持不变。
- 旧非 `'static` 图像准入入口保留单次小图。低层 `PathTracer::encode_readback` 对超过
  8 MiB 的请求在 staging 分配前明确拒绝，大图通过 Job 调度。
- CLI、Arena raytrace 和资产预览改用 owned 入口。预览把跨帧私有数组纳入存量预算，
  续块只补最终 Arc 开销，避免再次预留同一幅图像；retiring 图像继续计入存量。
- 页表、快照状态内联尺寸由实际类型布局计入；快照锁 Arc 与 boxed guard 载荷分别进入
  renderer 元数据和整图准入上界。续块交接时的两份 signal Arc 共存也进入已知峰值，
  当前帧仍只注册一条 readback。没有让最终 `TraceImage` 反向持有其预算 owner。

布局上，1080p 的累积及两份完整展示共 316.40625 MiB，加单个 staging 后不超过
324.40625 MiB；这是像素负载，不包含场景、其它在途资源或 resize 旧新共存。
资源总量仍受原 512 MiB consumer 预算约束。**4K 未开放**：整图 Presentation32 仍需
单 binding，默认 128 MiB 限制会明确拒绝，分页不能绕过整幅工作集准入。

新增小型实际 GPU 回归覆盖跨页 tile、两种 ABI 与采样器的 Raw96 前缀/继续采样一致性、
末页错误 SPP、扩容失败原子性和冻结锁；CPU builder 回归覆盖块顺序、完整性、guide、
receiver 与诊断。预览 CPU 回归覆盖续块不重复计账。这里只记录源码及静态检查结果，
没有本地 Rust 编译、格式或 GPU 通过记录。

## P05：定向验收与 Host 接入检查

分页快照集成测试（`../tests/pathtrace_paged_snapshot.rs`）包含两项显式 ignored 的 GPU 用例，
专用 CI 通过 `--ignored --test-threads=1` 执行，未增加自动重试：

| 用例 | 条件与断言 | 用例总 deadline |
| --- | --- | --- |
| 1080p 完整快照 | 实际设备限制为 128 MiB storage binding、512 MiB GPU 账本；16 SPP 的首次及最终快照；每块不超过 8 MiB、整图准入各一次、完整 samples/guide/诊断、单次发布为 `32N`；低层大图拒绝不占资源 | 180 秒 |
| 中途失败与取消 | 512×256；guard 类型变化拒绝、resize 排空后新 epoch 恢复、用户取消完成既有快照、提交失败只排空且保留旧 Arc/serial、采样前取消得到零 SPP 完整图 | 90 秒 |

上述 deadline 覆盖用例内的提交和轮询，单次最终等待仍有界；没有放宽原生产资源上限。
工作计数核对实际编码字节、ticket、采样及发布事件，不把它们称为 GPU 完成耗时。

CI 还增加以下窄范围 Host 检查，保留原 render 核心、六个普通集成 target、四个生命周期
target、shader 和 WebAssembly 检查。各步骤独立保留失败状态和日志，总 job 上限仍为
75 分钟；runner 提前终止时后续步骤属于未执行。

- 构建 EUI Host 前运行仓库现有 `scripts/check_environment.py`。
- Native `asset_preview` 只执行 `continuing_snapshot_does_not_reserve_its_image_twice`；
  同次编译覆盖更换 owned admission 后的预览端。
- `asset_preview` 的 `wasm32-unknown-unknown --lib` 编译。
- Arena 独立 workspace 的 `cargo check --locked --manifest-path arena/raytrace/Cargo.toml`。
- Native CLI 与 Editor 测试的 `cargo test --locked -p cell_editor --features pathtrace --lib --no-run`。
- `cell_project::domain_relations` 与 `blueprint_editor::generic_sdk_reference` 两个现有
  集成测试目标的 `--no-run` 编译。上述编译及环境检查安排在 GPU 验收之前。

### 本次交付的验证状态

实现提交按 P00–P05 分开；P05 提供验收用例与入口，**不代表未执行的验收已经通过**。

| 项目 | 本次实际状态 |
| --- | --- |
| 阶段文件及远端提交差异 | 已逐阶段核对路径、父提交和完整远端 tree；未从部分本地快照覆盖其它仓库文件 |
| 空白、CI YAML 与 Bash 脚本 | 已做静态检查；不等同于 rustfmt、编译或执行 CI |
| 本地 Rust／GPU | 无 cargo、rustc、rustfmt；实际 `cargo fmt` 尝试返回命令不存在，未执行 Rust、Naga、GPU 或 WebAssembly 验证 |
| 远端 CI 证据 | P03 对应 [run 42081447909](https://github.com/wxohyer/cell/actions/runs/42081447909) 的 Ubuntu job 返回 failure、macOS 返回 cancelled，均没有可取得的测试步骤或日志；不能据此归因到某个源码测试 |
| 性能与内存 | 只给源码布局推导；未取得同机耗时、GPU 时间、RSS 或实际显存测量，不报告加速倍数 |

分支尚需在具备 Rust 1.100.1、仓库依赖与可用 GPU 的环境中执行上述有界验收。
运行结果须对应确切提交；不以其它版本通过、ignored 数量或无日志的启动失败替代结果。
P06 之后的独立改进仍按原计划另行推进，本次没有扩大到这些阶段或修改依赖版本。

## 编译跟进：2026-11-06

用户报告编译错误后，从基线 [Rust CI 41997217920](https://github.com/wxohyer/cell/actions/runs/41997217920)
取得实际 rustc 日志，确认 UI／Scene Editor 和项目关系测试的六处 `E0283`。
这些位置在实施分支中仍存在；同类源码检查另外发现 Editor 自动化、Plot 和蓝图 SDK
测试中的七处查询，共修复八个文件中的十三处表达式。

原因是 `SemanticName` 同时支持 `Borrow<str>` 与默认的 `Borrow<Self>`，对字典调用
`get(&"name".parse().unwrap())` 等方法时，`parse` 的目标类型无法唯一确定。
修复直接使用已有的字符串借用接口，例如 `get("blueprint.property_value")`。
这些名称均为合法固定名称；`SemanticName::from_str` 不做规范化，故查询语义和原断言
保持一致，也不再为查询构造临时名称。

同一基线日志还报告 Arena 独立 workspace 的 `--locked` 失败。其 EUI 锁记录仍是旧字体
依赖，DB 锁记录缺少 `flate2` 边，独立 manifest 也未继承根 workspace 的字体补丁。
修复沿用根锁的既有版本，同步这部分依赖闭包以及 harfrust、skrifa、read-fonts 的本地
path patch；不升级原有第三方依赖。锁引用和校验和只作静态核对，仍需 Cargo 验证。

CI 将 Native Host 和相关现有测试目标的编译提前到 GPU 验收前，使用 `--no-run`，
避免编译错误留到后面的 Host 步骤才暴露。没有删除失败检查或增加自动重试。
本地仍无 Cargo／rustc／rustfmt；源码修复、锁图检查及 CI 脚本语法检查均不能替代
本提交的实际编译通过记录。
