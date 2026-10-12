# RT0 V03a：正式 CPU 准备阶段观测

日期：2026-10-12。版本基线：`667a33b9661cf6d5ffe898f3d26f3291956119b6`。
本版补齐 RT0-02 中 Core CPU 准备的真实阶段边界；RT0 与整份 RT0–RT9 计划仍开放。

## 改动与口径

正式 `prepare_with_cancel_and_observer` 与原取消／资格入口进入唯一内部实现。
Core 只发同步借用的 Begin／成功 End，未增加时钟、分配、PreparedScene 字段、ABI 或 shader 改动。
Host 可选固定 collector 只在 performance report 开启；普通加载及严格配方回放均复用原 loader 和预算路径。

八类阶段为 Preparation、MaterialsTextures、GeometryPacking、逐源 mesh BLAS、TLAS、
LightProposal、EnergyTables、WirePacking。BLAS／TLAS 事件紧贴实际 builder 调用。
Preparation 包含全部阶段，GeometryPacking 包含 BLAS／TLAS；父子耗时不可当互斥成本相加。
这些是 Host Instant 的 CPU builder 墙钟范围，排除 loader IO／转换／导入／组合／光栅、
Core 外的 Host 估算准入、后续 pose refit，不是 GPU timestamp、纯遍历时间或屏幕首图。

Collector 为八个固定槽及八层栈，本机 managed inline 大小 **928 B**，包括 CpuOwned lease token；
既有账本与 allocator bookkeeping 仍不在此计量内。无逐 mesh Vec 或异步保留的 observer。
成功报告核对必有阶段各一次、BLAS 次数等于原 source mesh 数、序号连续从 0 至 n−1。
失败／取消不补 End；不完整、不一致或漏阶段拒绝成功报告。这不是整个作业 512 MiB 生命周期证明。

## 编译与测试

- Arena lib：166 passed、0 failed、15 ignored。
- Headless：6 passed、0 failed。
- Render lib（pathtrace）：443 passed、0 failed、32 ignored；含新增三项 Core 观测回归。
- Native Headless build、独立 Arena wasm32 lib check：通过。
- Host 新增四项回归：嵌套耗时与逐 builder 次数、失败／错序未闭合、实际 Cornell 必有阶段及数量、
  10,000 个 mesh 事件固定容量／准入拒绝／释放归零。
- Core 回归比较 observer 开／关、原入口及无资格入口的 input digest、managed bytes 和两 ABI 全部输入片段逐字节；
  另验证 builder 取消、奇异几何失败和提前取消没有成功 End。

命令及退出码见 [validation.json](validation.json)。两个工作区格式、566份文档、依赖、diff检查与128条唯一清单/原计划SHA核对通过，见 [gates.json](gates.json)。两个早期 Headless 联编失败为新增宏缺少 `anyhow::`，
已修复；原日志 `headless-tests-01.log`／`02.log` 保留于生成物目录，不覆盖成通过。

## 实际运行与结果

固定 V02／V03a 两个二进制，串行实际运行 Apple M4 / Metal。
原 Cornell、材质球、Rover 配方均为 256²、16 SPP；seed 分别 7／11／13，原背景、光照、贴图和来源不改。
Rover 使用原 Perseverance GLB 与原 aristea HDR；严格 Cornell 回放不改目标、相机或 profile。

| 配方 | 完成阶段 | 实际 BLAS／TLAS | 对 V02 的四 NPY 与 PNG |
| --- | --- | --- | --- |
| Cornell | 全部必有阶段各一次 | 7／1 | 五类逐字节相等 |
| Materials | 全部必有阶段各一次 | 2／1 | 五类逐字节相等 |
| Rover | 全部必有阶段各一次 | 249／1 | 五类逐字节相等 |

Cornell 另做 V03a observer Off，对 V02／V03a On 五类 payload 逐字节相等。
所有有报告的实际输出 min=max=target=16、invalid=0；Core profile、输入摘要、冻结配方及 shader 摘要一致。
比较身份字段仅排除必然不同的 `executable_path`，保留两个路径和二进制内容 SHA。
首轮对照 harness 错将不同二进制路径要求相等而停止；payload 已通过，该 harness 修正后仅复用已记录 exit0／SHA 的 Cornell 输出，
继续材质球／Rover，无降低 payload 或 profile 门。原原因保留在 `runtime-harness-failure-01.json`。

三张图已实际查看，保持原 16 SPP 噪声和构图；本版不作质量提升或性能收益声明。
完整对照、设备、阶段与二进制 SHA 见 [runtime-proof.json](runtime-proof.json)，源码身份见 [source-proof.json](source-proof.json)。
原始 NPY、报告、命令、日志和冻结二进制统一在 `/Volumes/App/codex/Cell-raytrace-qa/rt0-rt9-completion-01/v03a`。

## 尚未关闭

来源转换／解码拆分、真实上传／readback／首完整图、准确 GPU managed 峰值与外部未计量范围，
完整预算生命周期、历史 raw 恢复、原计划的同 SPP／同耗时及冷／热重复矩阵继续。
只读审计先提出 owner 大小与缺失阶段配平两项，已修复并复核；审计自身未执行 Cargo／GPU。
原计划范围和验收门限保持。[当前清单](../../path-tracing-current-status.md)分别记录后续条款。
