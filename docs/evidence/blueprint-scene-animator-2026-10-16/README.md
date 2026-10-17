# M6B2b Scene Animator 双端验收

日期：2026-10-16。B2b 实现、分层回归、Native/Web v3 实际运行及保存冷重开已由中心复核，精选原始日志、命令收据和截图随本提交归档。该目录与实现一同提交，提交身份以 Git 记录为准。

本版只开放可信内置 `org.cell.scene_animator` 的 `read_seconds` Query Function 和 `seek_seconds` Write Function。使用实际 Scene Animator、正式 BindingId 与完整组件身份，复用 Runtime 原短借用 proof、当前 Run/代次授权和真实场景推进。seek 范围为 `[0,duration]`，不暗中 clamp；读取真实 sample seconds。首版只支持 Scene 端点，Prefab 不因此获得 Animator 许可。它不代表 B2c、外部 guest Host、M6C 隔离、同步 WASM Function 或实例池已验收。

## 机器门

以下来自原日志和裁剪 meta；每门 `source_equal=true`。专项有重叠，不相加。表中数字顺序为 passed / failed / ignored。

| 层 | 真实结果与范围 |
| --- | --- |
| Core / Definition / SDK | `b2b-core-sdk-runtime-first` 整体 exit101；在 Runtime 红轮之前，Core 212 单元 + 13 integration、Definition 128、SDK 119、macros 9 已各自通过。不能把整条复合命令写成成功。 |
| Runtime 修后 | `b2b-runtime-after-owner-guard-fix`，250 / 0 / 0。原249/1保留；修正同Owner reader占用同步段时writer应NotReady的测试调度，不放宽生产串行门。 |
| Editor / Frontend | `b2b-editor-frontends-after-projection-fix`：Blueprint Editor 93/0/0，Frontend 268/0/2，Scene Editor 82/0/0，SceneView 82/0/3；这里只是各包 lib。 |
| Scene 正式作者接入 | `b2b-scene-author-integration-first`：embedded_behavior 的 animator_context 两项，2/0/0。 |
| SceneHost / App | `b2b-scene-host-animator-first` 7/0/0；`b2b-scene-app-after-metadata-fix` 8/0/0；后加冷导航用 `b2b-binding-owner-v2` 整个绑定专题3/0/0。没有重跑当前1300余项完整App。 |
| 同源绑定 / 冷导航 | 原 `b2b-binding-cold-navigation-final` 2/1，后 `b2b-binding-owner-v2` 3/0；同修订元数据重装与实际 Select 选项/标签专项，不能只把测试名当视觉证据。 |
| 旧 UI 值回归 | `b2b-ui-value-after-metadata-fix` 4/0/0。 |
| Bridge | `b2b-bridge-owner-v7` 2/0/0；bounded Scene 1/0（日志重复结果行不是两项）；view wire、revocation wire、revocation delegation 各1/0。`b2b-bridge-embedded-final-v2` 过滤到0项，不能计作执行覆盖。 |
| 只读/空间接入 | author read lease 10/0；spatial session scope 4/0；spatial bounded slots 2/0。 |
| Web 编译 | `b2b-wasm-check` exit0；最终 Trunk v3 产品 exit0。它们不替代真实 Chrome 操作。 |
| 产品 | Native v1/v2/v3、Bridge v1/v2/v3、Web v1/v2/v3各自构建通过；最终v3全部通过各自watch前后相等检查。 |

精选原命令日志以无损 `.log.gz` 归档，解压后字节及 SHA 与原记录相同，裁剪 meta 同在 `gates/`，完整计数见 `machine-gates-summary.json`。每份裁剪 meta 保留原 meta SHA、实际 argv/cwd/head/exit、完整 watch 清单摘要、选定源文件 SHA 和日志 SHA。原2MB meta不逐份重复复制。静态门的退出码由中心实际执行回执记录到 `static/final-checks.json`，不从日志大小推断通过；格式红轮和复跑绿轮均保留。

## v1、v2、v3 与实际源码

本版构建时 Git HEAD 仍为 B2a 提交 `30b274d9…`，B2b在中心工作树集成；因此 HEAD 不能替代实际源码哈希。`source-correspondence.json` 按实际 cwd 归一比对：

- v1→v2有17个监视路径变化，集中于Bridge view/Inspector、同源作者投影、空间读取与相关回归/文档；不是仅文档变化。v1的运行与负向历史独立保留。
- v2→v3只有 `app/cell_editor/src/editor_documents.rs` 和 `app/cell_editor/src/ui/library_scene_animator_binding_tests.rs` 变化。前者为实际生产修补，故最终双端使用v3复验，不能以v2冒称最终二进制。
- 对应版本Native与Web的重叠App源哈希全部相等。Native/Bridge监视8625或8626个workspace tracked文件；Web gate在`app/cell_editor`执行，只监视398或399个App文件，不能称其独立覆盖整个workspace。
- 最终v3后中心新增 `docs/architecture/format-baseline-registry.json` 的 `library_binding_graph_diff_proof` 两处登记，未改Rust。该登记由`format_registry.rs`的`include_str!`进入产品清单，因此v3产品不含这次新增登记；功能运行结论和最新静态登记门分列。`formats-final.log`原红保留，`formats-final-reviewed.log`复跑通过由中心确认。不能称v3与登记后的当前树逐字节全同。

## Native v3 实际作者与运行

产品：`native-app-v3/Cell Editor.app`；原项目 `NativeSceneAnimatorQA.cell`，Scene asset `asset:01a144c0-7aca-77f3-b33d-819d27bd8554`。以完整Domain Query与真实控件观察分别核验：

1. 初始P4/D47 clean，完整71个semantic nodes、`next_cursor=null`；Inspector有未配置、Animator A、Animator B三个真实选项，A选中。旧观察同选曾被`stale_observation`拒绝；重新Observe后同选A返回`ui_consumed`，前后整份Query结果相等，不把UI消费回执单独当作者接受证明。
2. 正式A→B使D47→48、dirty=true，后续观察显示B选中。立即Observe曾有`unsupported`，随后fresh/settled观察成功；保留两条事实，不推断具体根因。Undo/Redo/Undo后Save，P6/D47 clean，全71节点恢复初始A；Save为Validated，undo0/redo1，cursor seq4。
3. v3实际模型运行打印 `0.25`、`0`，随后 `3.4413818679749966`、`3.1913818679749966`。两真实Animator可见，相位差0.25。真实Run receipt为running、tasks/waiting/faulted_instances均0、diagnostics空；这不代表Scene运行自动结束。
4. 暂停后read撤权generation1→2/read=false，seek仍true；携带旧generation1的seek撤权被拒；携带当前generation2的seek撤权成功，generation3、两项均false。对应原Run/代次request与response保留。此段证明当前授权门，不夸称v3已另触发一个撤权后的reader调用。
5. Stop原Run后，`author-after-final-run`与`before-final-run`整份Query result精确相等。Model/Prefab导航用真实AX确认预览tab on，再回Scene Logic仍为三选项/A、完整Query不变；Bridge `active_view`对Model为None不等同未激活，不据此虚构失败原因。
6. 原进程Quit、旧instance消失后，同v3新instance `9f3ac4f4-64f6-4446-aa3a-88b1895a1b41` 冷开。完整Query与运行前P6/D47基线精确相等，clean、三选项/A。冷Save为Validated、undo0/redo0、cursor seq0。最后实际popup打开三选项→Escape，Query仍等于冷基线；`cold/after-popup-cancel-wait.json` 与 `cold/cancel-history-check-wait.json` 证明完整查询不变、History 0/0、Cursor seq0。

完整Query相等、截图视觉和命令回执各自表述；没有把Domain Query当作未读取的原文档字节、所有History或Cursor。派生比较见 `native-v3/author-comparisons.json`；关键完整Query原件、动作回执、AX和截图同时保留。

## Web v3 实际页面

`served-build.json`确认服务的index与 `web-dist-v3` 相等，SHA为 `1fc79c1e3ab8a4c3234ca59cd298f3c8d3408e39a134374539e0b8d6c405f3f5`。实际运行截图同时显示两个模型与Console `0.25`、`0`、`2.2516699796542525`、`2.0016699796542525`。

正式绑定切换、Undo/Redo和保存后，页面冷重开Scene，实际三实体/模型可见、clean；Logic截图为9nodes/10wires，最终Animator A选中；Delay属性冷开值为2。`web-v3-cold-binding-a.jpg`与`web-v3-cold-delay-two.jpg`分列。截图不能证明Web完整Session Query、History或Cursor相等，也不能补称Web v3实际执行了未记录的撤权操作。

## 历史、范围和交付

历史负向Native v1撤权收据与Web v1撤权fault截图保留于`history/`。早期生产/夹具编译红、App Memory-first准备红、绑定/导航红和旧观察失效均不删除，不反推未捕获的根因；最终对应专题绿门和v3实际fresh成功独立记录。

本版不开放Prefab Animator、不声明App支持同SceneOwner多主实例，不开放任意业务Host/文件/网络；Query跨slice、撤权、首fatal、真实状态推进、完整identity等依靠Runtime/Host回归及上述实际运行各自覆盖。B2c及M6C–M6E候选已并行开发，其源码提交不计作本版或整个M6验收。

`products-v3.json` 记录实际验收的 Native/Bridge 二进制与完整 Web dist 文件摘要。构建后登记只补充源审计目录，不更改库合同、运行/作者 Rust 逻辑、请求 schema 或实际校验器；因此保留明确的产品清单差异，并以当前静态格式门单独验证，不追加一次无功能变化的双端构建。该差异不作为功能通过的证据。后继版本按其源清单重新构建。
