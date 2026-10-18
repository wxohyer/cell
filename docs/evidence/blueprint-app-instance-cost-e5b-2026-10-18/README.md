# M6E5b App 同包实例成本证据（2026-10-18）

> Native／真实Chrome新App十二行及最终pair已成功。本轮新文档与精选证据先行准入；E5a已提交`5693864b`；本版最终文档／差异门由提交前收据记录。
> 本页保留原编译、Host加载与工具失败，不借E3后端或E5a GUI记录填补本轮成本。

## 来源与范围

- 合并生产基线：`15e7ad2cd666d35cd9ed36d51cf90c974a803bdb`。
- 本轮初冻结六路径 patch：`abb0687920ec59db509a37bdf0c23248f9a5a0c91bfee5bb6ab8a1d33cfe6bc5`。
- Python后继修正正式typed-ID及真实HeadlessChrome UA token。最终 checker `5ee8508391d8e38b344f885696e7832a30798a95f6e854f53ffe4f87088cf8ad`；tests `041665eb5bf6eca797f554359239e526fc8ce3d93ad4b99925fbac71d68dce9b`。原报告／UA／rows未改；工具核对单独映射，不据其变化重编测量二进制。
- Web 首编失败后只修两处：新 Web 测试用正式 unit `FunctionPackageProjectAdapter`；`recovery_integration.rs` 给既有使用 Native fixture 的 recipe draft 测试加 not-wasm cfg，保留共享 idle_frames 测试。初六路径范围因此增加一个测试 cfg 路径。
- 变更仅 test／tool；`lib.rs` 只有 test cfg 模块注册，无新生产遥测、公开测试 GUI、依赖或格式。
- 原平台预算保持 Native 2ms／Web 4ms、共享 8192／poll256，同 driver epoch 不续期。
- 默认 Fresh；严格单槽复用仍要求显式选择与已有证书、来源、当前授权及完成门。

精确配方、测量边界和解释见[App 实例成本](../../../app/cell_editor/docs/sync-instance-cost.md)。
E5a 的合并产品窗口验收、E4 两模式 Button 与保存冷开均是独立实际证据；本切片新增的是
同一正式保存 Project 的真实 AppHost／VM 有界调用测量，不能当成完整 GUI 延迟。

## 验证状态

| 门 | 当前事实 | 不能扩大为 |
| --- | --- | --- |
| Native test 编译 | no-run 104.562秒 exit0，source_equal；binary SHA `bc102c27d06e1fdcc9bed89a31a13dcdfb51fb485dd4069c27763d33b4f12329` | 不称Release构建或完整GUI |
| Python checker | 最终UA修正后八组/0、AST2/2、whitespace；typed-ID与旧UA失败保原件 | 原多轮不累计为更多独立测试；工具门不充当新App样本 |
| 导出器控制 | 五个合成控制通过；实际正式副本37文件、无lease，manifest和Web同字节 | 合成控制不冒充正式Project运行；37文件是本轮cost项目，非E4保存Button的61文件 |
| Native实际App | 单轮1/0，十二行、同来源／IEEE／账本／实例全部通过；监督外侧14.558秒 | 外侧wall非调用成本，保原ABB构建来源；不称整机静默 |
| Web test编译 | 首红519.77秒/101与修后r02分别保留；最终原Host SHA `59a3d863d80e873e42392989f40bb5246e6af6694948d7d6620c6334e0a5b17c` | 产品Trunk与test wasm不同来源；不覆盖首红 |
| Chrome实际App | r02 1/0/0/6filtered，runner9.934秒／case约.53秒，十二行通过；一个原realm报告，source_equal | 不计入原Host LoadingWasm失败为guest样本，不称物理GUI性能 |
| 最终App pair | Root核对成功，SHA `6328c140ba2c315bb777145e5a0437398214bc8ae01b1346999dc1d0a87db62e` | 不以小样本或单指标宣布稳定全产品收益 |
| 仓库静态／提交 | 新34文件已准入；Root定向Rustfmt四文件exit0，格式基线76类／79头exit0；最终check_docs／diff及独立提交由本版提交前收据记录 | 不重跑已通过成本与工具门，不提前称提交完成 |

## 固定计划与发布

`M6E5b-app-pair-v1` 沿已冻结 Identity 发布，十二条交替计划（每模式一次 warmup，五次正式）。
输入为 index+0.125；完整 IEEE754 比较 independent finite identity oracle。
每模式累计账本初值 initialization 512000000／gas 1000000／output 8192，每调用含 warmup
与复用收初始化 1113、gas2、output8。Same-epoch 再 begin 不改变原 snapshot。

正式 Project 来源的三个 CellId 是原始 UUID，`root_asset` 使用 `asset:UUID`，
`input_variable` 使用 `bpvariable:UUID`。最终 checker 按正式序列化严格验证前缀，
不是修改 Rust 或 harness 配合合成数据。

Frozen archive `sha256:05451171a48fc64095d433e3b245f7afd50e0b3bf5092604eb9e29c8c9a9d130`；
package `sha256:04b6a693e7476135b389b9eaf0e20850cb89a9957921038b4ee06e321456110b`；
module `sha256:3a59d85f9a3529b0424a8e4c2f6459a5a36f93ac4fb8cfd1c99612a229e10575`；
certificate `sha256:ab69ab9d19a3bf1f7d0aec28d8c6cd06050959002119cb76fd3fa8af81f048e3`。
这些冻结身份已由本轮新Native／Chrome报告及相邻保留archive字节核对成功，未用旧运行替代。

成功计划应观察 Fresh 创建6／丢弃6，Qualified 创建1／复用5／空闲1；这是实际内部统计，
不能由七条 UI 输出自行推论。每条 retained `instance_id=1` 是当前 App 工厂的 runtime-local
编号，Fresh 每次新 runtime 也从1起，不能混同于总实例数。

## 原件与精选清单

已准入31份小体积原件及明确标记的派生范围收据，原始内容共107,092字节：23份直接字节拷贝，8份日志／patch无损gzip保存，解压后与Codex来源逐字节／SHA一致。连同两份说明共34个新文件；后继说明的文字更新不改原报告、
统计或样本SHA。完整新增路径／各文件SHA清单位于外部
`/Volumes/App/codex/cell/blueprint-function-library/m6/closeout-2026-10-18/cost/e5b-docs/main-new-files-receipt.json`；
复制计划与原件路径在同目录`evidence-copy-plan.json`。大体积完整源码清单、产品、Chrome
profile与QA项目继续留Codex，不整份提交，已有原件从不改挂新来源。

| 类别 | 原件与限定 |
| --- | --- |
| 来源 | `e5b-source/source.json`初六路径；Web r02 source与两处test-only编译修复；最终两Python单独映射 |
| Native | `e5b-native/native-actual-handoff.json`、`logs/Native-cost-once.log/json`、`report-r01/app-native.json`／archive、37文件QA manifest |
| Web编译首红 | `e5b-web/compile-errors.json`及首no-run日志，三error两source；修后r02日志／harness身份 |
| Web Host首加载失败 | `e5b-web/r02/actual-chrome-r01/result.json`／stdout／stderr／retirement；396.95秒/exit1，无realm报告、无迟到报告 |
| DWARF派生证明 | `actual-chrome-r02/host-dwarf-only-proof.json`／`preparation-receipt.json`，逐section/header/payload原SHA；大binary不入git |
| Chrome r02 | `actual-chrome-r02/handoff.json`、result／request／stdout／stderr／原app-browser.json／archive与fixture manifest |
| 严格pair | `e5b-pair-r01.json`，输入Native报告SHA `368430ac2ad2ae668ddd0041f7a186d61bfa0bbdffb1aad5d31be3e336e83e40`，Chrome报告SHA `3e090a84bc58f2b3f6faa76bee8b0936349a76abae0bd0ba7b8b0965069f20e2` |
| 最终工具门 | `e5b-checker/checker-delivery-headless-fix.json`／`python-tests-headless-fix.log`；旧typed-ID与UA拒绝另保历史，未修改报告 |
| 导出器门 | `cost/exporter-static-check.json`五合成控制；正式37文件导出另列 |
| 最终静态 | Root四文件定向rustfmt已0（`root-e5b-final-rustfmt.json`）、格式基线76／79已0；最终check_docs／diff和独立提交沿本版收据 |

## 结果解释与交付限制

最终pair按平台／模式分列五个正式样本，nearest-rank且本计划p95等于max；warmup原行、零值和粗计时照留。

| 平台／字段（ms） | Fresh p50 | Qualified p50 | Fresh p95／max | Qualified p95／max |
| --- | ---: | ---: | ---: | ---: |
| Native backend total | 0.021542 | 0.006917 | 0.054042 | 0.014458 |
| Native VM advance | 0.153042 | 0.144666 | 0.191917 | 0.276459 |
| Web backend total | 0.065 | 0.025 | 0.2 | 0.025 |
| Web VM advance | 0.25 | 0.205 | 0.61 | 0.27 |

两端都观察Fresh创建6／丢弃6、Qualified创建1／复用5／空闲1。Native backend total中位数
减少，但VM advance的Qualified p95／最大0.276459高于Fresh0.191917，不能省略尾部而宣布
稳定端到端收益。Root据此保持Fresh默认／Qualified显式，无Release或全产品收益承诺。

真实调用拒绝会保留失败行并停止新样本；其它验证失败由原 panic／runner
日志保留，可能没有完整累计报告。Native 的 IEEE754／复用／统计／authority 断言位于
call catch 外，失败会直接终止 test；Web 的 verify_author 错误会生成最小 failed report，
不保留既有累计 rows。它们均不能成为可比结果，checker 拒绝失败或不完整报告。
首失败不重试、不补样；不剔除失败再凑齐五条。

Native dev 与 Web web-dev 构建、时钟和负载不同，不算跨平台倍率；五样本不足以宣布产品
收益，不称 Release 性能。不可抢占的引擎实例化仍可能越过软窗口，预算元数据和 checker
通过也不保证硬实时或零 Timeout。Fresh 继续默认，不改变授权、作者状态、业务错误政策或池资格。

## Host准备失败与来源映射

原Host wasm1,190,549,913B；六个DWARF custom payload1,098,320,052B。
首r01在LoadingWasm处396.95秒/exit1，无原realm报告；不是guest4ms预算拒绝。
原子进程自然退役、retirement找到的late报告0；不推论绝无客体指令执行。
批准的派生Host92,229,829B，SHA `7b61b9318e7628cdd4e13ada690802cf307fb47401280880f90cfee6a5d9faef`，
仅删除DWARF；证明保留所有其它section顺序、header和payload字节SHA及ABI metadata。
原guest package/source/flags/budget不改。r02用独立Codex profile、ChromeDriver155执行；
这是测试Host准备修复，不是guest优化，原大binary不进git。

E5b样本沿原NativeABB／Webr02身份。E5a后续ProjectController切换预检guard、Native-only lifecycle receipt、UI Output Copy晚写legacy与Native Recent读取准入四处修补均不在原成本tick及
只读Web准备路径；不把原样本改挂后继生产构建，不额外重测。全部时间是Native Debug／
Web web-dev特定构建观察，无整机完全静默声明，无跨平台倍率。

## 精选原件入口

- [Native实际报告](native/app-native.json)、[单轮原日志](native/actual.log.gz)、[实际handoff](native/actual-handoff.json)、[保留archive](native/identity.cellfn)。
- [Chrome原报告](web/app-browser.json)、[单轮原stdout](web/stdout.log.gz)、[实际handoff](web/actual-handoff.json)、[保留archive](web/identity.cellfn)。
- [最终pair](app-pair-receipt.json)、[正式副本manifest](fixture/fixture.json)、[来源与编译范围](source-and-compile-mapping.json)。
- [DWARF-only字节证明](web/host-dwarf-only-proof.json)、[原Host加载失败](web-first-host-load/result.json)、[自然退役收据](web-first-host-load/retirement.json)、[首编错误](web-compile/original-errors.json)。
- [最终checker八组](tools/final-checker-tests.log.gz)、[checker映射与原UA拒绝](tools/final-checker-delivery.json)、[typed-ID历史](tools/typed-id-history.json)、[导出器五控制](tools/exporter-controls.json)。

精选保留原字节；日志和patch用无损gzip（mtime=0），解压后原SHA不变，避免忽略规则及原日志空白影响提交。source-and-compile-mapping 是标明来源与原SHA的精简派生收据。
完整大binary、Chrome profile、37文件QA与巨大source map留Codex，不提交。新文件准入已完成；E5a已提交；最终check_docs／diff与独立交付沿本版收据。
