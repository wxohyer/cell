# Cell 精简与全量 Release 对比（2026-10-29）

状态：两包构建、签名、当前格式核验、正确 UI 主采样和两版人工交互验收已完成。
主样本每版 7 个有效新进程；前台干扰、较早的空 Scene 预备数据和现场失败均单列，
不冒充 UI 性能或输入验收。
本轮比较当前默认精简 Cell 与 `all-widgets` Cell，未改动运行器生产代码，
未升级 Rust、Cargo.lock 或第三方依赖；测试样例导出与本记录随本次提交保存。

## 对比边界与配方

两包来自同一干净源码提交 `cb2e7972d814e72ac4062668597237dde5d278e8`、分支 `cell_app`。
当前全量包括九项能力：border-beam、color-picker、date-picker、time-picker、math-formula、
inspector、floating-window、retainer、descriptions。不能套用较早八项的清单。
各自独立选择 `-p cell` 构建，没有将 Editor / Showcase 放入同一次 Cargo invocation。

| 项目 | 两版相同的配置 |
| --- | --- |
| 工具链 / 锁 | 仓库 Rust / Cargo 1.99.0、`--locked`；LFS 957 项核验通过 |
| 平台 | Apple M4、16 GiB 内存、macOS 27.2；本机 Native 构建 |
| Profile | release，`DEBUG=0`、`STRIP=symbols`、`LTO=thin`、`CODEGEN_UNITS=1` |
| 打包入口 | `scripts/package_macos_app.py cell --release --theme light` |
| 名称 / Bundle ID | `Cell.app` / `dev.cell.releasecompare.20261029` |
| 签名 | ad-hoc；各自 `codesign --verify --deep --strict` 成功 |
| 资源 | helper、helper manifest、图标、Info.plist 字节相同 |
| 项目 | 通用包不内嵌项目；每次以参数传同一个冻结的外部发布文件 |
| 唯一功能变量 | 精简不传 `--widget-features`；全量传 `--widget-features all-widgets` |

打包器以 `setdefault` 提供 Release 默认值，本轮明确设置四个覆盖环境变量，
避免继承其它 shell 配方。包元数据的 source HEAD、dirty=false、profile、覆盖值、
helper 摘要和签名策略已逐项核对。`built_at_utc`、控件选择、主程序和签名信封允许不同。

所有本机生成物在 `/Volumes/App/codex/cell-release-feature-compare-20261029`：

- `minimal/Cell.app`、`all-widgets/Cell.app`：实际验收包。
- `bundle-inventory.json`：逐文件字节、分配块、SHA-256、Info.plist、构建回执和签名验证。
- `fixture-validation.json`、`logs/fixture-export.log`：当前格式样例与真实运行器验证。
- `measure.py`、`window_probe.swift` / `window_probe`：本机采样脚本及窗口状态/激活探针。
- `measurements.csv`、`measurements.json`、`results-summary.json`：逐轮数据及分布统计。
- `logs/`：构建、每轮进程、原始日志、内存、窗口状态与单独诊断。

## 程序包大小

主口径为包内 7 个普通文件的 `st_size` 之和，MB 使用十进制 `1 MB = 1,000,000 bytes`。
它不是压缩包大小、Finder 缓存值或 APFS 独占空间。分配块另记，仅作辅助，不能由共享块或
压缩文件的 `du` 数值推断独占磁盘收益。

| 口径 | 精简版 bytes | 全量版 bytes | 精简减少 |
| --- | ---: | ---: | ---: |
| 整个 Cell.app 逻辑大小 | 56,017,377 | 56,688,662 | 671,285，约 1.18% |
| 已签名主可执行文件 | 46,681,584 | 47,352,848 | 671,264 |
| 已签名 helper | 8,934,608 | 8,934,608 | 0 |
| 图标 | 396,169 | 396,169 | 0 |
| 文件分配块辅助合计 | 56,033,280 | 56,705,024 | 671,744；不等于独占空间 |

主程序之外的逻辑差异仅 21 字节，来自请求 feature 的构建元数据；签名信封内容不同但长度相同。
结果证明本配方下确有体积收益，不能据此预设启动或内存也按相同比例改善。

| 身份 | SHA-256 |
| --- | --- |
| 精简 signed exe | `3fd2851bac9441c46d9711e8dc9d88e41ed31baaaf36d96b6754b5d2ede18997` |
| 全量 signed exe | `eaad085a168d2bdf673bd893ac9e09558e834c69fa5b6bddda0e594538897a29` |
| 两版同一 signed helper | `5e4bb4b5f6c59d6ea8003d28b1bbde61e925a871748763e2366afb06863d5a9a` |

## 共同负载与当前格式

正式共同样例来自现有 `native_text_input_fixture`，以 UI 为入口，只有一个基础 TextInput，
无外部函数库、Scene 模型、纹理或音频。输入控件填满运行窗口，初值 `initial` 显示在左侧中间。
它运行真实 Loader、Player、窗口、GPU 和基础 UI，隔离“全量编译但未实例化”的控件成本，不外推为所有大课件的工作集。
两版都不另外创建可选控件，避免改变被比较的实际工作负载。

本轮新增 Native 单元门
`release_comparison_fixtures_use_current_codecs_and_export_on_request`，复用现有正式 fixture、
容器与领域 codec 并 `verify_all`。只有显式设置 `CELL_RELEASE_COMPARE_FIXTURE_DIR` 才导出，
使用新建语义保护已冻结文件，绝不改写用户工程或放宽旧包 decoder。

正式负载 `text-input.cellapp` 为 1,960 字节、1 个 UI 资源，内容身份为
`blob:4f5c220deff7d0aecc9b037d321d8f59020c3327e0fb4377a87d36c7276d8394`。
文件 SHA-256 为 `9c1fee476897410b49d5a2ae26056ab44271185372e5044035f8ce6c977876bb`。
正式采样保存在 `ui-workload/`，与第一批 `measurements.json` 分开。
导出单元门 1 项通过；
两份已签名 Release 对这两份文件分别执行 `--verify` 和 `--headless`，共 8 项均成功。
这些无窗口结果不能替代下面的 GUI 性能和交互验收。

### 选样纠正与原始记录

第一批 `fixture.cellapp` 为 3,504 字节、2 个资源，内容身份为
`blob:f8a7897ba7e6567e647ffba3cebe0b06a6044a1d7cd2133867941b4de47fecc0`，文件 SHA-256 为
`3fcdc2442ce3a1e4d525f02d0590374e1faf7b007a3affaab5ba46174cd80dcd`。
它有空相机场景和 UI 资源，但标准启动只挂 Scene；导航单测还会显式 prepare/mount HUD。
本轮最初误把资源存在当作已经挂载，实际用户反馈没有项目/UI可测后才核实，
不能把 `CELL_LOADED` 或黑色 surface 截图称为 TextInput 已显示。
这批数据仍是同一 Scene 预备负载的有效 A/B 记录，但撤回其 UI 呈现/输入结论。
两包保持原样，改用真正 UI 入口并完整重做正式采样，没有覆盖旧文件或挑选更好看的轮次。

复现导出时选择一个新的空输出目录，两版随后必须共用同一份导出字节；
重新生成会有新的对象身份，需重新冻结摘要，不能当作原始相同输入。

```bash
CELL_RELEASE_COMPARE_FIXTURE_DIR=/Volumes/App/codex/cell-release-replay/fixture \
CARGO_TARGET_DIR=/Volumes/App/codex/cell-runtime/native-target \
cargo test --locked -p cell --no-default-features --lib \
  release_comparison_fixtures_use_current_codecs_and_export_on_request -- --nocapture
```

## 启动与内存测量口径

- 统一前台控制方案下，各版首个有效进程单列，之后原计划 ABBA × 4、各 8 个正式新进程；
  正式 UI 因前台干扰最终各保留 7 个有效样本，达到初始最低 7 个，不 purge OS 缓存。
  因此主结果是文件缓存已预热的新进程启动，不是严格系统冷启动。
- 主启动时间为外部 `monotonic_ns` 从启动打包后的可执行文件到收到完整 `CELL_LOADED` 行。
  该行证明运行输入安装成功，不代表像素已显示或输入事件已响应。
- 单独诊断轮才开启 load / input trace，记录安装后首次 `stage=frame_submitted`。
  只使用外部统一时钟，不能拿 Host 内部 `mono_ms` 减进程启动时间；该事件是 queue present，
  不是屏幕扫描完成，也不自动证明该帧的所有作品资源已经可见。
- 主测量关闭高频 trace。每次安装后等 5 秒，再以 1Hz 取 10 次 RSS 和 physical footprint。
  每轮取中位数，再比较各轮分布；小样本主表使用中位数与范围/IQR，不声称统计显著性。
- macOS `proc_pid_rusage(RUSAGE_INFO_V4)` 提供 RSS、physical footprint 和截至观察时的
  lifetime peak footprint。稳态样本最大值不能冒充内核峰值，RSS 和 footprint 不能相加。
- 比较主 PID；本负载无函数 helper 工作，不将包中 helper 大小当作其运行内存。
  Apple Silicon 的 Graphics/IOSurface 记账也不能当独立显存再加回 footprint。
- 实际窗口矩形、DPR、前台和 on-screen 状态逐轮/逐样本记录；10 个内存采样、进程存活、
  冻结内容身份及相同窗口条件都是有效样本前提。受到焦点干扰的轮次保留原因并剔除重测。
- 采样后 SIGTERM 只用于回收受控进程，不算正常菜单 Quit 验收。交互和正常退出另行记录。

试跑发现直接执行 signed exe 时，窗口可见但未自动置前，且开窗动画中的尺寸会变化。
这些早期试跑单独保存在 `pilot-background/`，不纳入主表。正式协议统一在收到 `CELL_LOADED`
后激活目标，再开始稳态内存观察。**主启动计时终点在激活之前**，不能把它写成前台可交互启动或 Finder 双击首像素时间。
已完成的 Scene 预备采样中，160 次读数均确认目标前台、窗口外框 1280 × 832、DPR 2；
内容尺寸设置为 1280 × 800。on-screen 标记不保证每个像素完全无遮挡，未作该额外声明。
正式 UI 的 140 个有效样本也保持相同几何与前台。UI 安装后、显式激活前的首次窗口探针中，
每版各有 5 轮 Codex 前台、2 轮 Cell 前台；不能假定启动阶段全部在后台或全部在前台。
显式激活之后才进入受控内存窗口，实际时间为安装后约 5.001–14.053 秒。
UI 采样期间只使用与采样器绑定的临时 `caffeinate -di -w PID` 防显示/系统空闲睡眠，
未使用 `-u` 模拟用户活动，未修改锁屏配置；每次采样器退出后断言自动释放。

## 正式 UI 入口结果

真实 UI 已由目标窗截图确认 `initial`，全量版人工编辑后截图显示 `full-ok` 与输入光标；
精简版也显示 `minimal-ok` 与光标，用户分别确认成对暂停/继续后恢复编辑，无错误。
本节使用 `ui-workload/` 的数据，不以接下来的空场景预备数据替代。

主 UI 共尝试 19 个进程：2 个首对单列、14 个有效正式、3 个前台失败作废。
每版 7 个新进程，各有 10 次内存读数，总 140 个；没有将这些读数当成 140 个独立进程。
每轮先取 10 次读数中位数，再跨各版 7 轮汇总；内核峰值另取每个进程观察期内的 lifetime max。
以下内存单位为十进制 MB，分位数采用 Type 7 线性插值。

| 指标 | 精简版中位数 | 全量版中位数 | 本批精简 − 全量 |
| --- | ---: | ---: | ---: |
| 新进程到项目安装（显式激活前） | 183.657875 ms | 198.196833 ms | −14.538958 ms |
| 稳态 RSS | 111.476736 MB | 111.951872 MB | −0.475136 MB |
| 稳态 physical footprint | 140.575800 MB | 145.630288 MB | −5.054488 MB |
| 内核 lifetime peak footprint | 183.649336 MB | 190.825552 MB | −7.176216 MB |

| UI 轮次分布 | 精简版 | 全量版 |
| --- | --- | --- |
| 安装启动 min–max | 173.773–195.763 ms | 178.878–205.756 ms |
| 安装启动 Q1–Q3 | 179.447–190.113 ms | 187.458–201.734 ms |
| 安装启动 IQR | 10.666 ms | 14.276 ms |
| 各轮稳态 RSS min–max | 111.345664–111.837184 MB | 111.214592–112.164864 MB |
| 各轮稳态 footprint min–max | 140.403792–145.728592 MB | 140.117072–145.835112 MB |
| 各轮内核峰值 min–max | 183.419960–200.246328 MB | 182.469712–190.972984 MB |

UI 首对安装时间为精简 197.344 ms、全量 183.055 ms，单列不入主表，也不称系统冷启动。
正式有效序列为精简 `2/5/6/9/10/14/15`，全量 `3/4/7/8/11/13/16`。
`12/17/18` 三轮全量因目标前台未保持而作废，保留全部 raw 和 CSV，未按性能值挑选。
这三轮安装时间分别为 173.147、196.342、168.171 ms，其中两轮反而更快，
故不能把它们悄悄删除后包装为严格预注册随机试验。受到干扰后作了有限补样，
最后按最低每版 7 轮停止，没有无休止抢占桌面或在样本中反复强制置前。
采样前/后系统空闲内存均约 54%，持续接电，无 thermal / performance warning。

**本轮结论**：相同 Release 配方下包体积减少约 1.18% 是已核实的文件差异。
在这份可见的基础 UI 负载中，精简版安装时间、RSS、footprint 的样本中位数也较低，
但安装和内存分布均重叠、启动前台上下文不完全统一、样本量小且有前台干扰剔除，
不能宣布稳定加速、稳定省内存或外推到 EngineLesson / 复杂模型、贴图、音频及长时运行。
它验证的是未实例化可选控件的发行代价，不是这些控件实际创建后的全部成本。

### 正式 UI 的独立帧提交诊断

主采样结束后，两版各另做一次短 trace；先读取安装后的首个 submitted，再做窗口探测，
两进程都经正常终止请求结束，直接子进程退出码为 0。结果保存在
`ui-workload/diagnostic-present.json`，不加入主样本。

| 外部观察时间 | 精简 UI 诊断 | 全量 UI 诊断 |
| --- | ---: | ---: |
| Popen → CELL_LOADED | 213.472 ms | 212.304 ms |
| CELL_LOADED → 后续首个 Host queue-present 日志 | 102.714 ms | 103.898 ms |

这些是成功帧提交的诊断，不是显示扫描完成、首像素或输入响应时延。

## 空相机场景预备数据（附录）

下表内存使用十进制 MB。先对每轮 10 次内存读数取 median，再对每版 8 个正式轮取 median；
峰值取每个进程截至观察时的内核 lifetime max，再汇总各轮。没有将 80 个读数当成 80 个独立进程。
分位数为 Type 7 线性插值，不对 8 个样本报告稳定 P95 或统计显著性。

| 指标 | 精简版中位数 | 全量版中位数 | 本批精简 − 全量 |
| --- | ---: | ---: | ---: |
| 新进程到项目安装（激活前） | 189.050 ms | 194.570 ms | −5.520 ms |
| 稳态 RSS | 117.383168 MB | 117.374976 MB | +0.008192 MB |
| 稳态 physical footprint | 273.663056 MB | 270.845008 MB | +2.818048 MB |
| 内核 lifetime peak footprint | 283.354192 MB | 277.996624 MB | +5.357568 MB |

| 轮次分布 | 精简版 | 全量版 |
| --- | --- | --- |
| 安装启动 min–max | 147.873–216.107 ms | 136.856–214.238 ms |
| 安装启动 Q1–Q3 | 184.180–190.187 ms | 179.728–201.260 ms |
| 安装启动 IQR | 6.007 ms | 21.532 ms |
| 各轮稳态 RSS min–max | 116.523008–117.882880 MB | 116.228096–119.144448 MB |
| 各轮稳态 footprint min–max | 268.076136–274.105424 MB | 268.076112–275.219584 MB |
| 各轮内核峰值 min–max | 278.234192–288.932968 MB | 273.040464–303.481984 MB |

首对单列的安装时间为精简 201.616 ms、全量 192.473 ms；它们也不是严格冷启动。
正式轮共 16 个、每版 8 个，全部有效。加上单列的 2 个，共 18 个新进程。
测试前/后空闲内存约 54% / 52%，持续接电，无系统 thermal / performance warning。

该场景预备批中，包体积减少 671,285 字节（约 1.18%）。启动样本中位数低约 5.5 ms，
但轮次波动重叠、样本量有限，不能据此断言稳定加速。RSS 几乎相同，physical footprint
中位数反而略高，未观测到运行内存节省，不能将其宣传成内存优化或推断发生泄漏。
这是同一基础负载下“未用可选控件仍编译进来”的比较，不是所有课件、可选控件实例化或长时播放测试。

## 空场景预备负载的渲染诊断

有效 trace 轮在安装后先等待首个 `frame_submitted` 再做窗口探测，避免观察器阻塞日志读取。
较早的 90/91 诊断轮因同步窗口探针延迟了 pipe 消费而作废，保留日志但不引用其提交耗时。

| 外部观察时间 | 精简诊断轮 | 全量诊断轮 |
| --- | ---: | ---: |
| Popen → CELL_LOADED | 205.339 ms | 204.397 ms |
| CELL_LOADED → 后续首个 Host queue-present 日志 | 122.491 ms | 123.326 ms |

两轮只作诊断，不并入主样本，不推断显示器扫描、首个作品像素或人体感知延迟。
两版先成功安装再提交；正常窗口交互仍须由实际包验收独立确认。

## 实际包运行与失败留档

两版都运行原打包目录内的签名主程序，未替换成 Debug、Showcase 或另一个 runner。
同一共同 UI 文件由启动参数直接传入，用户无需打开文件对话框寻找测试项目。

| 正确 UI 的验收 | 取得的证据 |
| --- | --- |
| 全量版显示、文字修改、成对暂停/继续 | 用户回复“可以恢复编辑，没有错误”；`full-ui-manual-accepted.png` 显示 `full-ok` 和光标；trace 有两组 pause → resume，无运行错误 |
| 精简版显示、文字修改、成对暂停/继续 | 用户回复“精简版正确样例显示和操作正常”；`minimal-ui-final-accepted.png` 显示 `minimal-ok` 和光标；trace 有 pause → resume，无运行错误 |
| 正常终止请求 | 两个正确 UI 实例均用 `NSRunningApplication.terminate` 请求终止并确认 PID 消失，精简 trace 另见 WindowDestroyed / LoopExiting；不是菜单点击 Quit 的证据 |
| 可观察退出码 | 正确 UI 的短诊断各为直接子进程，正常终止后 wait 返回 0；主采样的 SIGTERM 回收不算正常退出 0 |
| 最终完整性与清理 | 两包全部 14 个文件重新计算 size / SHA 与初始清单一致，deep / strict 签名再验通过；本任务 Cell、采样器和临时 caffeinate 均无残留 |

原生自动化入口会自动读 AX，同类 Cell 曾长时间阻塞，本轮未重复长调用；
使用目标窗截图、进程/日志与独立人工回执分层验收，不将截图黑色 surface 或命令发出当成操作通过。

以下失败均保留原始记录，未改包或生产代码来掩盖：

- 带应用选择及 stdout/stderr 重定向的某组 `open` 参数返回 LaunchServices -10810；
  简化为 `open -n <精确包路径> --args <项目>` 后系统启动与实际 argv 核对成功。
  该路径未取得完整安装日志，不能替代主表的直接进程计时；确定性 UI 加载与人工验收使用原包内 exe。
- 空 Scene 样例没有自动挂载 HUD，曾错误要求用户寻找 initial；较早的场景人工反馈不计入正确 UI 输入验收。
  已以真正 UI 入口重新完成主采样和两版输入验收，旧记录完整保留。
- 场景试跑后的交互阶段曾记录 `runtime Protocol: session is not paused`，继而显示不能运行项目。
  该次没有完整前序菜单 trace，不能猜测是用户顺序、重复命令或特定 feature 引起。
  重启后按明确的 pause → resume 成对操作取得无错误 trace 和人工通过，不抹掉前次失败，未修改 Runtime guard。
- 用户期间打开过另一份发布包；该内容不纳入任何 A/B 计时或内存样本，也不把它当作冻结的共同项目。
- 锁屏后的白色窗口捕获不计视觉通过，直到用户确认解锁后才继续；它发生在旧场景批采样结束之后。
- UI 主样本的 3 次前台干扰未定位来源，不把它们直接归因为产品崩溃或用户操作；有效规则、失败原因和 raw 全部保留。

## 验证、复核与提交范围

独立测试 agent 执行环境、打包、样例、采样、实际运行和最终门；另一个只读审计 agent
独立重算包文件、样本聚合、分位数和有效窗口条件，主代理再次核对后整理文档。

| 自动门 | 结果 |
| --- | --- |
| 环境 / LFS / locked metadata | 通过，LFS 957 项实体化 |
| macOS 打包器单元回归 | 45 项通过 |
| 当前 codec 样例与显式导出 | 1 项通过，仅修改测试模块 |
| 两版 × 两样例 × verify/headless | 8 项通过 |
| 两份 Release 构建与初次/末次 deep strict 签名 | 通过 |
| 正确 UI 主比较 | 14 个有效正式新进程，140 个前台内存采样；3 个作废轮保留 |
| 独立字节与统计重算 | 与清单、CSV、raw 和汇总一致 |

本次提交只增加测试样例导出和结果/导航文档，不改变测量所用生产程序。
两包的 source HEAD 仍是表中干净 `cb2e7972`，本次文档提交不能冒充已重新打包的程序版本。
重新实验请新建生成物目录，冻结新样例摘要后让两版共用；原始验收目录和日志不用于覆盖式复跑。
