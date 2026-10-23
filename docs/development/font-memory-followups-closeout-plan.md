# 字体迁移后续事项：代码审查与重点收尾计划

> 状态：用户已于 2026-10-23 批准 C1 → C2 → C3 → C4；四阶段实现、验证和旧代码清理已完成，范围与保留限制见[实施记录](font-memory-followups-closeout-progress.md)。
> 开发：Sol 6.1 / High；独立测试与实际运行：Sol 6.1 / Low。实现可并行，验证与提交按阶段顺序。
> 日期：2026-10-23。审查基线：main `52b35d0c42bd0e2e3525482c69ef9641f7930465`。
> 执行模型：审批后的编码统一使用 **GPT-6.1 Sol / High**（`gpt-6.1-sol`，`high`）。

本计划承接[后续事项](font-memory-refactor-followups.md)与[当前验收结论](font-memory-refactor-acceptance.md)。
只选择能恢复可信回归、打通实际字段观察、消除测量干扰的重点工作；同时删除这些路径中已无实际用途的旧代码。
原字体 F0–F4、性能、Native/Web 证据继续保留，不因本次计划改写为已完成。

## 一、当前审查结论

| 事项 | 当前事实与依据 | 本次决策 |
| --- | --- | --- |
| Button 主题变色触发布局失效 | `builder/styles.rs:126` 先应用 Medium，显式字号 16 暂变 14；`button.rs:1082` 锁存 layout_dirty，随后恢复作者样式仍为 Layout。本轮在 main 单项复现失败 | C1 修复真实样式应用缺陷 |
| 两项 Plot Sampling 断言失败 | `plot_tests.rs:319/541` 要求空几何；`plot.rs:603–625/722` 与现行文档要求保留上次完整结果 | C2 修正过期预期，强化一致性断言；保持生产策略 |
| Inspector 有界观察不可达 | 真实 Cube 长度路径上的 Collapse、Visibility 未声明 bounded 结构访问；叶 InputNumber 也未声明 bounded semantics。旧 QA 在结构查询处拒绝 | C3 限定为该字段的可靠只读观察，包含祖先裁剪与隐藏规则 |
| 探针报告污染生命周期观察 | `font_memory_probe.rs:32/193/224` 累积 stage Values，再组装完整报告；锁定 serde_json 1.0.151 的 json! 按引用序列化，`drop(report)` 不释放原 stages/geometry | C4 收敛报告所有权与旧诊断接口；新测量独立归档 |
| Native Player 暂停/Stop | 旧记录操作的是课件自身按钮，不能证明 Native Shell 暂停失效；正常 Quit 也不等于 Shell Stop | 保留为独立验证项，本轮不直接改 Player 生命周期 |
| 窗口、选中态、OpenPanel | 现有记录包含工具拒绝、投递与项目身份未确认，没有足够证据归因产品代码 | 保留验证清单，复现后才能提出代码修复 |

证据入口：[Button 实现](../../eui/src/widgets/button.rs)、[声明式样式适配](../../eui/src/declarative/builder/styles.rs)、
[主题合同](../../eui/docs/theme.md)、[Plot Host](../../player/src/ui/host/plot.rs)、
[Plot 运行合同](../../player/docs/plot-runtime.md)、[已采纳的 Plot 连续性策略](plot-interaction-fix.md)、
[内存探针](../../eui/examples/font_memory_probe.rs)。上表行号绑定审查基线，实施后以函数定位为准。

本轮新执行的命令：

```bash
python3 scripts/check_environment.py
cargo test --offline --locked --release -p eui --test declarative_theme \
  color_tokens_only_repaint_while_metric_tokens_relayout -- --exact --test-threads=1
```

环境检查通过。Button 测试为 0 通过、1 失败、6 filtered，失败仍为 Layout 对 Paint。
本轮没有新跑 Plot、GUI、GPU、浏览器或性能采样；Plot 判断来自当前源码和已采纳合同，
既有合并回归记录不冒充本轮新运行。原始审查资料统一在
`/Volumes/App/codex/cell-font-followups-review-2026-10-23/`。
其中 `primary-review.json`、`bounded-review.md`、`player-plot-review.md` 分别记录主审查、
Inspector 独立审查和 Player/Plot 独立审查；`button-theme-baseline.log` 保留本轮原失败。

## 二、实施顺序与交付边界

已批准按 **C1 → C2 → C3 → C4**，四个可独立回退的提交。C1/C2 先恢复可信回归基线，
C3 打通具体字段的观察能力，C4 再收敛测量工具及旧代码。每阶段先保留失败证据，完成实现、
相关测试、必要实际运行和文档后提交；独立验证代理复核，主代理负责整合与最终证据检查。

### C1：Button 声明式样式一次应用

**目标：** 只改变颜色时保持 Paint；真正改变最终字号、尺寸或布局属性时才请求 Layout。

范围限于 `eui/src/declarative/builder/styles.rs`、`eui/src/widgets/button.rs`、相关主题/Button 测试及文档。
先计算最终 preset、作者覆盖和运行时拥有状态，再一次应用最终样式与尺寸元数据。
避免通过多个 setter 产生暂时布局变化；不靠事后清空 layout_dirty 掩盖先前真实失效。
直接 `Button::set_size` 的公开含义、显式几何优先级、style_mut 所有权及输入行为保持。

验收：原失败用例通过；覆盖默认/显式字号、small/medium/large、显式 padding/width、
重复同主题、运行时拥有样式，以及已有脏布局不能被主题更新清掉。
运行 declarative_theme、button_acceptance、受影响单元测试；最终完整 EUI 全目标通过。
实际 Showcase 切换深浅主题，核字号、按钮几何、文字裁剪和焦点稳定；Native/Web 分别记录。

提交边界：`修复 Button 主题更新的瞬时布局失效`。

### C2：Plot 测试与已采纳展示合同一致

**目标：** 两项旧测试恢复为有意义的回归，保护“旧完整结果 → 新完整结果”的展示策略。

优先只修改 `player/src/ui/host/plot_tests.rs` 与相邻测试说明，不改变生产采样器、预算或调度。
在参数变化/普通处理器未静止之前保存旧曲线完整快照；Sampling 期间逐点比较旧结果，
验证 parameter_revision 的冻结时机、双曲线对同一参数元组的最终结果，以及 pump 不推进 active_time。
这里保护的是完整参数快照及每条曲线的完整结果；不新增不同耗时的所有 series 必须同帧发布的屏障。
首次没有任何结果时仍应为空；故障、明确空定义域及 Stop 的失效清理继续由相应用例保护。
不得只删除 `points.is_empty()`，也不得把生产代码改回清图来迁就旧断言。

验收：两原用例、整个 Plot Host 测试组与相关运行控制回归通过；旧状态、代际与新结果断言均保留。
若发现现有生产路径不能满足这些强化断言，保留失败并另报最小根因；不在本阶段暗改采样/调度政策。
测试代码独立提交不必重新声称 GUI 已验证；在最终综合运行时观察更新期间无空白闪烁。

提交边界：`更新 Plot Sampling 回归以保护完整结果保留与替换`。

### C3：真实 Cube 长度字段的有界只读观察

**目标：** 从真实 Inspector 获取当前 Cube 长度字段的身份、只读语义和可见几何；
隐藏、折叠、现有 modal/overlay 门拒绝、过期索引或预算不足时正确拒绝/返回不可操作状态。
几何范围限定为 viewport/body/client clip，不新增任意兄弟节点的像素遮挡分析。

源码范围为 `eui` 的 Widget bounded 合同、bounded semantics 收集器、Collapse、Visibility、
InputNumber，以及必要的 Editor 实际模板回归。复用 `semantics_subtree_bounded(number_id)`
组合现有 identity、translation、clip 和焦点作用域，不新建第二套全树扫描器。

具体工作：

1. Collapse 和 Visibility 增加显式有界结构访问。Collapse 使用稳定、可直接定位的 child slot，
   区分 HeaderExtra 与正文，不能以遍历所有 item 换算索引；Visibility 保留隐藏内容身份，活动访问遵守状态。
2. 为现有有界收集器增加窄的按 child slot 裁剪读取能力。Collapse 正文使用各自 body_bounds，
   HeaderExtra 不受正文裁剪；统一祖先路径和子树收集的变换/裁剪合成，避免两套算法漂移。
   默认控件仍使用现有父级 clip；未知支持、真正越界 slot、预算耗尽一律拒绝。
   合法但缺少 HeaderExtra 或正文不活动的固定槽返回 None，扫描预算仍按潜在槽计。
3. InputNumber 补只读 bounded semantics 和零子节点声明，复用与旧 semantics 相同的描述逻辑。
   保持 sensitive、只读、禁用、字符串与选项预算；不新增 guarded SetValue 或作者写入口。
4. 用实际模板包装链验证，而非只测 VBox/ScrollView：Workbench/SideBarHost/TabView →
   Inspector ScrollView/Frame/VBox → Collapse → 两层 Visibility → InputNumber。
   已有支持的容器不重写，兄弟控件不因本次目标而批量开放语义。

`with_widget_bounded` 只是结构读取，不返回祖先坐标/clip，也不等同于完整语义快照。
原 TargetGeometry 自写 walker 属于未正式接线的私有 QA；成功调用它不能代替正式语义几何验收。

验收矩阵至少包括：展开/折叠/开合中、Visible/Hidden/Collapsed、HeaderExtra、多个 item 的独立正文裁剪、
滚动与视口边缘、祖先禁用与 modal scope、索引失效、目标替换、非法 slot、扫描/节点/深度/字符串预算。
在实际 Editor 选中 Cube 后，用当前窗口、已接受 mesh 与实际输入 target 交叉确认字段几何；
折叠/隐藏后不能把已不可见字段当作有效目标。
只读观察前后 Project/Document revision、dirty、history、选择与焦点保持；不绕过 Input/Command。
Native/Web 分开验收；正常退出及重新打开后仍可定位同一作品字段。

提交边界：`补齐 Inspector 数值字段的有界观察与逐子项裁剪`。

### C4：探针流式报告与退役诊断代码清理

**目标：** 报告历史不随 cycle 持续驻留；生产字体 API 只暴露真实后端统计。

实施分为同一诊断边界内的两部分：

- 引入有界 stage 输出器，逐 stage 写入临时流/最终报告 writer，输出后释放临时 Value，
  避免保留完整 `Vec<Value>` 和最后再复制完整数组。完整 JSON 的字段、stage 顺序、所有统计和几何仍可回读；
  无 `--output` 的 REPORT 也必须通过流式序列化或有界 spool 完成，不能回退为完整内存历史。
  临时文件归任务生成目录，成功/失败均有清理与错误回执；最终路径继续遵守不覆盖已有输出的合同。
- 移除以下已退役的生产诊断兼容层，并迁移仓库内消费者；保留真实的 BackendCacheStats/Residency。

| 清理对象 | 当前调用证据 | 迁移方式 |
| --- | --- | --- |
| `FontCacheStats`、`BackendFaceCache::stats()`、`FontManager::parsed_font_cache_stats()` 及导出 | 实现恒为全零；只有探针与一个测试消费 | 探针读取 backend_cache_stats；测试改验真实 metadata/outline/raster 计数，不以常量零证明低内存 |
| `FontManager::trim_unused_parsed_fonts()` | 仓库仅两个测试调用，转发到当前 backend trim | 调用方直接用已有 `trim_unused_backend_faces()`，删除别名 |
| 探针累积 stages 和报告复制路径 | lifecycle 每轮追加，最终 report 再复制 | 有界输出器替代后完整删除旧路径，不留第二套实现 |
| InputNumber 重复语义描述、收集器两套裁剪合成 | 随 C3 引入新路径时可能形成重复 | 在 C3 内委托同一 helper/合成实现，不并存复制逻辑 |

这是显式的公开 Rust API 收敛，批准本计划即批准上述名称的删除及仓库消费者迁移；
没有证据证明仓库外调用方不存在，变更说明必须列出替代接口。
**报告格式不迁移：** schema_version=1 的 `parsed_faces_retired=true` 与历史全零 `parsed_faces`
仅在探针序列化兼容出口保留，注明 retired；不得把新 backend 数值塞进旧 Fontdue 字段。
旧二进制、JSON 和历史结论保留，旧测试名/外部配方若受影响须有明确映射。

明确保留：`candidate_tests.rs` 中仍执行的后端回归、仍有复现用途的 ignored 冷进程探针、
Unicode 断行兼容数据与 LICENSE/NOTICE、旧验收 JSON 与 QA 源补丁。名字含 candidate/legacy
不构成删除依据；旧 staging 目录是历史生成物，本计划不擅自清除。
不顺带删除字体 fallback、错误恢复路径、生产预算或其他模块的 dead_code 豁免。

验收：完整新旧报告语义对比（排除预先列明的时间/PID/输出路径，UUID 做身份双射）；
所有 stage、几何、owner/cache 计数不可遗漏。覆盖 stdout/文件输出、写入失败、输出已存在、
临时文件回收、最大 cycles/atlases/repeat 参数；报告层无按周期增长的活对象历史。
固定同工作负载复测十轮 create/drop，采用原 cycle2→10 低水位规则 **增长 <5% 且 <20 MB**，
原始 footprint、RSS、owner/lease 和报告器开销分别列出；不手动 trim 或变更采样预算取得通过。
若未达门槛，保留失败并检查剩余来源，不以字段归零或估算减法替代进程测量。
本轮 CPU 探针结果不替代 Native/GPU 或完整产品生命周期。

提交边界：`收敛字体诊断接口并流式输出内存探针报告`。

## 三、最终集成验收与停止条件

- 每阶段运行受影响测试；C1/C3 后完整 EUI，C2 跑 Player Plot 组，C4 跑字体/探针与调用方。
  最终复核 Showcase、Editor 字体组和真实 shared_ui_atlas GPU 门；公共 EUI 改动增加 wasm 检查。
- 使用当前构建的 Native/Web Showcase 检查 CJK、文本选区、InputNumber、公式及主题切换；
  这也补合并时因 UI 工具超时未完成的输入/公式检查。工具拒绝或未知投递不当产品失败，也不重复写入。
- 文档 check_docs、Rust fmt、diff --check；依赖边界如无变化仅核现有检查，不新增形式性依赖。
- 每项结果标明源码、测试、运行、视觉与限制。失败未定位不得通过扩大预算、删除断言或绕过访问合同收尾。
- 当前任务生成物统一放 `/Volumes/App/codex/cell-font-followups-review-2026-10-23/` 下实施子目录。
  不搬运、删除或覆写旧字体证据；构建缓存来源可追溯，避免复用未验证的跨源码 workspace 产物。

## 四、明确延期的验证清单

Native Player 应区分课件自己的播放变量与 Shell RunState；后续用正式 Pause/Resume/Stop 入口，
观察暂停前后多个时刻的 active_time、课件角度及状态，再验证恢复和 Stop 退休。若只证实操作未送达，
修验收手段而不改 Player。窗口/OpenPanel 后续要把 PID/窗口、实际 ProjectId/路径和原 Session 回执关联。
这两类本轮不批准重构或无复现修补。

真实 IME、Native 跨显示器 DPR、Web live DPR 恢复、音频听觉与全产品 startup/交互 P95 等
仍按原验收文档单列；本次四项完成不自动关闭这些平台/产品项。

## 五、审批范围

用户已批准上述四个实现提交及对应验收、文档与明确列出的旧 API 删除。
实施开始复核 main 仍为 52b35d0c；使用独立工作区并行开发，由主代理逐阶段整合并提交。
若基线变化或诊断指向更大架构/格式迁移，先报告具体影响并调整计划，不自行扩大范围。
