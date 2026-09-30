# 蓝图走查修正实施记录

日期：2026-09-30。实施依据为[已批准计划](blueprint-correction-implementation-plan-2026-09-30.md)。

## 当前进度

| 工作 | 状态 | 实际证据和限制 |
| --- | --- | --- |
| 基线与中文提交约定 | 已提交约定，完整作者备份已导出 | `4cac4fb8`；只读 ProjectSession 导出修订719的81资源包，包含 Scene119 未保存内容 |
| 同图多事件参数作用域 | 源码及无窗口运行回归通过 | Blueprint Editor 全包 118 通过，0 失败；其中 program_compiler 25 通过，新增 5 项；wasm 检查通过 |
| 主事件图创建、格式和转换 | 尚未实施 | 继续沿用现有正文，尚未新增主图事实或迁移原工程 |
| 当前双发动机用例启动故障 | 已定位并恢复启动 | ForEach 与两个 CallTask 未配置且启用，导致依赖 UI 编译失败；真实运行已恢复 Ready，暂停后的双面板和模型画面已确认 |
| 运行时整周期特效取景扫描 | 窄修与回归通过，完整流畅性仍未验收 | Scene View46通过/1既有忽略，App运行调用方50通过，完整App wasm检查通过；新采样无旧扫描热点，运行期间原生读取仍慢 |
| Inspector 简化、Scene Preview、布局与就绪依赖 | 尚未实施 | 不将前述窄修记为整个计划完成 |

## 只读基线

源码基线 `/Volumes/App/worktrees/2030/Cell`，`interractive@f7defd9a`。原生运行包来自 `/Volumes/App/Cell`，构建清单也是 `f7defd9a`，不是本工作树的新构建。

原 QA 工程为 `/Volumes/App/Cell Projects/cell-embedded-m0-qa.cell`。首次完整分页查询 ProjectRevision709：Scene 文档116、UI文档343，均 dirty；81项资源目录无后续游标。主入口为 EngineTeaching.scene。

EnginePanel 共8图：main 0/0、Play/Pause/Reset 各3/2、Speed4/3、Progress7/3、Mounted40/51、Tick3/2。Scene 有 main0/0 与 SceneReady22/28。Progress 比下午走查文档多了3个未配置试验节点，因此不能用旧副本替代当前作者内容。

GUI 的全项目导出两次返回 `project session read author document failed (Busy): another operation owns the resource session`，没有生成可靠资源包。之后用户明确要求优先修正当前蓝图。未据此保存、丢弃或回滚整个原工程。

## 同图多事件编译修正

编译器现在先沿每个入口的执行边确定可执行节点，再检查这些节点的完整数据依赖闭包。两个遍历分别进行，数据读取不会把数据来源节点的执行后继误当成本入口的流程。

Click 没有 Value 参数时，不再被同图 ValueChanged 的参数节点阻止；另一事件实际读取了不属于自己的参数，或者在共享执行后继处发生非法读取，仍然拒绝，并返回具体图及参数节点。异步 Delay 后仍校验同一次入口的合同；编译与执行不改作者定义。

新增回归验证真实 Invocation 的变量结果及写入次数、跨入口深层数据依赖拒绝、执行交汇拒绝、延迟后参数保留、未连接参数不阻止无关入口。

实际命令：

```bash
cargo test --locked -p blueprint_editor --test program_compiler
cargo test --locked -p blueprint_editor
cargo check --locked -p blueprint_editor --target wasm32-unknown-unknown
```

结果分别为25通过、全包118通过、wasm检查通过。定向测试包含在全包计数中，不重复累计。相关文件 rustfmt、文档检查与 `git diff --check` 通过。未将这些回归作为新主图格式、GUI或旧工程迁移验收。

## 当前工程修复

用户澄清故障发生在修改蓝图之后，要求检查并修正当前作品。新查询 ProjectRevision712、Scene119/UI343：SceneReady 的节点/Pin/连线与709基线一致，仅画布位置改变。

真实“运行项目”失败信息为 `collection type unselected`，定位到 EnginePanel/ProgressChanged 的 `bpnode:01a0f16c-5a98-7fa1-bd69-0b1d118b4651`。同图还有两个未绑定任务的 CallTask，三者启用且未连线。

经原生 Inspector 正式作者路径逐个禁用三节点后，ProjectRevision715、UI346；完整分页语义比较只见这三处 enabled 改变及派生字节计数，身份、位置、连接和其他可见属性保留，Scene119不变。公开查询省略大正文，此比较不冒充原始字节完整对照。

随后工具明确报告用户操作了窗口，最新图变为4节点3连线，三试验节点已被移除。按该最新状态再次运行：ProjectRevision719、UI349 dirty=false、Scene119 dirty=true；Scene、2个Prefab、2个UI实例均 Ready，UI挂载到left/right，诊断为空、故障实例0、运行输入未改作者历史。原Scene未被保存。

原生截图请求随后超时。进程采样表明主线程停留在 `RuntimeSceneState::resample → SceneEffects::sample_inner → program_bounds_instance`：运行每帧重算整周期特效包围盒，该结果只供编辑器取景消费。

窄修将运行采样的 fit 参数设为 false，保留编辑器显式取景。回归对照相同时间、Animator状态和实体变换：当前特效帧与场景投影相等，编辑取景仍生成包围盒。Scene View 全库46通过/1既有忽略，App运行相关50通过，`cargo check --locked -p cell_editor --target wasm32-unknown-unknown`通过。

独立只读 QA 包位于 `target/blueprint-correction-qa/Cell Editor.app`，Bundle ID 为 `dev.cell.blueprint-correction-qa`，读取同一原工程但禁止作者写入。运行超过400秒，Scene/2Prefab/2UI均 Ready、诊断为空、故障0；新进程采样中不再出现旧整周期 bounds 热点。原生暂停控制成功，暂停后截图确认左右面板、Engine A/B标题和两个发动机模型均出现。

运行期间截图仍曾超时，AX读取约86秒、暂停交互约37秒；暂停后截图约0.5秒。这些实测不支持“完整流畅性已通过”。新短采样不足以将剩余延迟归为某个动画函数，不继续凭猜测修改动画算法。双面板的全部播放/速度/进度交互还需后续验收。

## 完整作者备份

原 GUI 导出受 Busy 限制后，临时无窗口工具通过 `DesktopProjectSession::open(..., ReadOnly)` 和正式 `read_author_document`、`export_resource_package` 完成导出，源存储明确只读。按同一 ProjectRevision719 获取 UI349（dirty=false）与 Scene119（dirty=true），导出结束复核版本，资源包校验通过；81资源，32,098,084字节。临时工具源码已移除，未增加正式写入通道。

可恢复内容保存到 `/Volumes/App/Cell Projects/Backups/蓝图修正-2026-09-30-修订719/qa-author-baseline.cellpack`，同目录含两份完整作者正文及版本摘要。资源包保留当前已确认作者内容与依赖，不冒充原项目历史、偏好及入口配置的完整克隆。后续验证项目导入仍需正式命令、身份映射和入口设置。

本机原始证据位于 `/tmp/cell-stage0-baseline/`，编译与测试日志为 `/tmp/blueprint-correction-*.log`。这些临时文件不保证长期保留，上述正文保留此次结论及限制。
