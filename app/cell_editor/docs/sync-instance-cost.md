# App 同步实例成本样本（M6E5b）

本版在合并基线 `15e7ad2c` 上补充 Native 与真实 Chrome 的 App 成本测量入口。
复用行为与选择方式沿用 [M6E4 实例复用](sync-instance-reuse.md)，默认保持 Fresh。
工具不写生产遥测，不增加公开测试 GUI，不改变作品、运行授权、默认模式或执行预算。
本版通过情况与原始失败见[精选证据](https://github.com/wxohyer/cell/blob/41343e6c11923e351eaba16f63021bcdcfe09c79/docs/evidence/blueprint-app-instance-cost-e5b-2026-10-18/README.md)。

## 测量路径与适用范围

Native 沿原正式 Project Command 创建、导入、连接并保存的 UI 项目，在真实
`ApplicationRun`、`ApplicationRuntimeHost` 和 VM 中比较两种模式。新的导出先正常关闭
Project 并消费收尾，再复制正式保存副本；不删除锁、不通过直接字节写入构造作者作品。

Web 从同一 Native 正式保存副本的有限 HTTP manifest 载入字节，使用只读
`ProjectResourceSession<MemoryStorage>` 查询适配器。Project Core 校验、授权读取、冻结闭包、
原包验证、同步函数准备、AppHost 和 VM 都是真实实现。适配器拒绝作者命令与外改操作，
每轮验证原作者文件 SHA、Catalog、History、Revision 与未保存状态。

该路径测量 App 组件执行成本；它不打开编辑器窗口、不注入物理 Button 输入、不测量完整
GUI 帧、绘制、设备输入或产品交互延迟。E5a 合并产品的 Native/Web 实际窗口验收保留其独立
来源，不能作为本测试二进制的计时结果，也不能用这里的时间取代 GUI 实际验收。

## 同包与固定调用计划

两端使用已冻结的 `cell.sync-number.v1` Identity 发布；原 archive、package、module、
certificate binding、完整 Project/Asset/revision 来源、根 UI Asset 与输入 Variable 必须相同。
Project 来源的三个 `CellId` 字段使用原始 canonical UUID；根 Asset 和输入 Variable 沿正式
human-readable serde，分别为 `asset:UUID` 与 `bpvariable:UUID`，不剥前缀重造身份。
Web manifest 绑定 Native 报告原字节 SHA，浏览器另外取得保留 archive 并校验摘要；
正式 prepare 从 Project 原包再走已有校验路径。两模式只共享认证的不可变编译 Code，
各自持有独立的 Run、Owner、Host 和累计账本。

每模式保留一次标明的 warmup 和五次正式样本，总计十二条，输入固定为
`0.125, 1.125, 2.125, 3.125, 4.125, 5.125`。偶数索引按 Fresh→Reuse，奇数按
Reuse→Fresh，逐条保留输入、独立预期与结果的完整 IEEE754 64 位。预期为已知有限输入
自身，不从客体实测输出生成 oracle。第一次创建实例的时间保留在 warmup 原行，不能把
缓存已热或成功重跑称为冷测；准备和编译在调用样本之前且未计入这四个时间字段。

Native 每次调用经过原 driver epoch；Web 每个样本先等待一个独立 RAF，再使用原 driver
新 epoch。原平台策略保持 Native 2ms／Web 4ms、8192 指令预算、poll256，首次实际工作
只锚一次，同 epoch 再 begin 必须保持 snapshot 不变。该窗口跨 builtin 与同步 Function
共享，既不是每函数新建时限，也不是硬实时完成保证。

两端每个模式的累计账本初值分别为初始化 `512000000`、gas `1000000`、输出 `8192` 字节。
冻结 Identity 每次仍收初始化 `1113`、gas `2`、输出 `8` 字节，warmup 和热复用也照收，
不能重置、退费或另开执行信用。成功计划的实际实例统计应为 Fresh 创建 6／复用 0／丢弃 6，
Qualified 创建 1／复用 5／空闲 1；App 工厂的 Fresh runtime-local instance ID 每次都是 1，
不能按这个局部 ID 推论全局只创建了一个实例。

## 时间字段与解释

| 字段 | 实际区间 | 未包含或不能推论的成本 |
| --- | --- | --- |
| `instantiate_ms` | 原后端新实例路径中的 Slot、imports、构造与导出查找 | 不是引擎纯 constructor 的独立时间；复用行 0 不表示整次调用零成本 |
| `execution_ms` | 原同步后端实际执行区间 | 不等同于完整 VM advance 或 GUI 帧 |
| `total_ms` | 原后端本次调用总时间 | 不包含运行前 package/证书准备和编译 |
| `advance_ms` | 同一次真实 `ApplicationRun.tick` 的外侧计时 | 不含 RAF 等待、输入变量更新、结果解析、oracle 与作者状态复核 |

核对器只在两端全部十二条成功、身份、账本和计数完整一致后，为每平台每模式单列五条
正式样本的 min／p50／p95／max，使用 nearest-rank。失败行不能剔除后补成成功计划；
真实调用拒绝会保留失败行并停止新样本。其余验证失败由原 panic／runner 日志保留，
可能没有完整累计报告：Native 的 IEEE754、复用、统计与作者权威断言不在调用 catch 内；
Web 作者权威复核错误会产生最小 failed report，不保留已经采集的累计 rows。
这些失败不能作为可比结果，核对器会拒绝；首失败不重试、不补样原则保持。
零时间或浏览器粗粒度照实保留。

五条正式样本只支持该发布、该构建、该机器当时的观察，不足以自动判定产品收益。
Native dev 与 Web web-dev 的优化、时钟和负载不同，不计算跨平台倍率，也不称为 Release
性能。若后续要判断 Release 收益，需另行记录优化构建身份，在同平台、同包、同计划与可比
负载下重新测量；本版不据样本自动开启实例池，Fresh 继续默认。

## 复现与核对

先由中心分配现有专用缓存，使用锁定工具链与依赖；不可在测量期间临时重编译。Native
实际执行使用新输出目录，保留 stdout、stderr、exit、时间、源码与二进制 SHA。示例：

```bash
CELL_SYNC_REUSE_QA_REPORT=/Volumes/App/codex/cell/blueprint-function-library/m6/e5b/native-run-01 cargo test --locked --offline -p cell_editor --lib formal_app_same_run_reuses_exact_e3_release_and_keeps_author_authority -- --nocapture --test-threads=1
python3 app/cell_editor/tools/export-sync-reuse-fixture.py /Volumes/App/codex/cell/blueprint-function-library/m6/e5b/native-run-01 /Volumes/App/codex/cell/blueprint-function-library/m6/e5b/http-01
```

中心应先独立编译，再直接执行该轮已记录的 test binary 进行测量；上面的 Cargo 命令只是
定位正式 test filter，不以其外侧 wall 充当调用成本。导出器拒绝已有目的目录、活跃租约、
项目副本内符号链接、超预算文件及不匹配 archive。HTTP 服务使用新导出的目录，不改变原 Project。

Web 使用 `cell_editor` 的 wasm test 构建，真实 Chrome 执行唯一过滤用例
`actual_web_app_fresh_and_qualified_cost_same_saved_release`。
HTTP fixture 默认地址为 `http://127.0.0.1:18220/fixture.json`；也可在测试 realm 设置
`__cellSyncReuseFixtureUrl`。原报告为唯一 `M6E5B_APP_REPORT=<JSON>`，同时保存在
`m6e5bAppCostReport` 与页面 `m6e5b-app-report`。这不是增加 Editor 产品入口。

保留 Native 原 `app-native.json` 与 archive、Web 原报告与同一 archive 后执行：

```bash
python3 app/cell_editor/tools/check-sync-reuse-report.py app-pair /Volumes/App/codex/cell/blueprint-function-library/m6/e5b/native-run-01/app-native.json /Volumes/App/codex/cell/blueprint-function-library/m6/e5b/browser-run-01/app-browser.json /Volumes/App/codex/cell/blueprint-function-library/m6/e5b/app-pair-receipt-01.json
```

两个报告旁各需保留 `identity.cellfn`。核对器不认证报告产生进程，仍需中心保留源码、构建、
Chrome 实际运行与原文件 SHA 的证据链。`epoch_anchor` 等元数据也不能独立证明生产政策；
实际锚定由本调用路径的 same-epoch snapshot 检查与既有双策略确定性门共同限定。
旧 E4/E3 三报告 CLI 仍保留，不能用旧报告缺字段推断新 App pair 已通过。

## 实施文件与当前验证

| 路径 | 本版职责 |
| --- | --- |
| `src/lib.rs` | 仅 `cfg(test, wasm32)` 注册 Web 测量模块 |
| `src/ui/recovery_integration.rs` | 仅给使用 Native Project fixture 的既有 recipe draft 测试加 not-wasm cfg；共享 idle_frames 测试保留，生产逻辑不动 |
| `src/project_controller/sync_instance_reuse_tests.rs` | Native 正式 App 原计划、E5b 元数据与调用拒绝行、正常关闭后导出 |
| `src/sync_reuse_cost_web_tests.rs` | Web 只读项目适配及真实 App／VM 样本 |
| `tools/export-sync-reuse-fixture.py` | 预算内的同字节 HTTP fixture 导出 |
| `tools/check-sync-reuse-report.py` | 原 CLI 加严格 App pair 身份／oracle／账本核对 |
| `tools/test-sync-reuse-report.py` | 缺字段与篡改负向、旧 CLI 兼容性等工具门 |

Native 新实际 1/0，十二行全部通过；真实 HeadlessChrome/155 新实际 1/0/0/6 filtered，
runner 9.934 秒、用例约0.53秒，十二行全部通过。最终严格 pair 核对同包、完整来源、
IEEE754、gas、初始化／输出累计账本和实例统计成功，报告 SHA 保留在精选证据。
最终工具门为 UA token 修正后的 Python 八组测试、AST2/2／whitespace；旧 typed-ID 与
旧 UA 拒绝记录保留，不叠加测试数量。导出器五个合成控制与实际37文件同字节副本分列。

| 平台／字段（ms） | Fresh p50 | Qualified p50 | Fresh p95／max | Qualified p95／max |
| --- | ---: | ---: | ---: | ---: |
| Native backend total | 0.021542 | 0.006917 | 0.054042 | 0.014458 |
| Native VM advance | 0.153042 | 0.144666 | 0.191917 | 0.276459 |
| Web backend total | 0.065 | 0.025 | 0.2 | 0.025 |
| Web VM advance | 0.25 | 0.205 | 0.61 | 0.27 |

这五样本确实观察到避免实例化：每端 Fresh创建6／丢弃6，Qualified创建1／复用5。
但 Native Qualified 的 VM advance p95／最大值 0.276459ms 高于 Fresh 0.191917ms；
不能只挑中位数或 backend total 宣布稳定端到端收益。当前保持 Fresh 默认、Qualified 显式，
没有 Release 性能或全产品收益承诺，不计算跨平台倍率。

Web 首编原红 519.77 秒 exit101／source 相等保持；修后原 Host test harness 为
1,190,549,913字节，其中六个 DWARF custom payload 共1,098,320,052字节。首浏览器
尝试卡在 Host LoadingWasm，396.95秒 exit1且无realm报告，不能当作 guest 4ms 拒绝。
原子进程已自然退役，未发现迟到报告；也不据此断言绝无客体指令执行。
经独立逐section证明，只移除 Host DWARF 后派生为92,229,829字节，保留原header、所有
其余section顺序及header+payload字节SHA，包括ABI metadata；客体包、guest代码、预算
和源码／编译flags均未改。新单轮 r02 使用独立Codex浏览器profile和ChromeDriver155完成。
这是 Host 测试准备修复，不是 guest 性能优化或预热后冒称冷测；原大二进制留在Codex目录。

成本来源固定为原 Native ABB构建／Web r02来源。后续 E5a ProjectController 项目切换
预检 guard、Native-only lifecycle receipt、UI Output Copy 晚写 legacy 与 Native Recent 读取准入四处修补均不在原成本tick或只读Web准备路径，不将旧样本改挂成后续生产构建，也不额外重测。
新文档与精选证据已准入；Root对最终四个test-only Rust文件定向rustfmt检查exit0，格式基线76类／79头检查exit0。沿用最终八组Python、导出五控制及本轮实际与pair原门，不重测；E5a已提交`5693864b`；本版最终文档／差异门由提交前收据记录，沿原门独立交付。
