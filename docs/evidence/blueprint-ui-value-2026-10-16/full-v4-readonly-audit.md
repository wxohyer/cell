# App full-v4 四个既有测试红：只读证据边界

本次仅查看当前源码及 `logs/app-final-full-lib-v4.log`，没有 Cargo、源码修改或窗口操作。全库日志仍由 Runtime 验证者负责完成和冻结；本文不把日志交错当作 CPU/并发因果证明，不把四个不同症状合并为一个已知根因。

## 1. imported_png_opens_a_real_image_preview_tab

实际断言位于 `ui/document_tabs_tests.rs:1052` 的 `image_asset_point`，在真实 double-click 和 `image_wait_preview` **之前**。因此这次失败不能称为 PNG decode、图片预览加载、图像画布或工具按钮回归。

已记录事实（full-v4:1266–1269）：

- Project model 为 Ready，`checker.png` 的 Image entry 存在，状态 Clean，open/select 能力为 true。
- Browser bounds 为 `(312,533)..(896,778)`，Tiles 模式、两区显示标志为 true、当前目录为正确 project root。
- 最终 asset/source scroll offset 都为 0。
- `visible_asset_entries()` 返回六个默认文件夹及目标图片等资产。
- `entry_bounds(target)` 最终仍为 None。

这些事实彼此不矛盾：`visible_asset_entries()` 在 `project_browser/mod.rs:251` 使用 `visible_range(clip, 1)`，是含一行 overscan 的缩略图兴趣列表。`entry_bounds()` 在 dragging.rs:105 起须通过完整 item bounds、当前 scroll offset 与实际 viewport 的正面积交集；不能用兴趣列表存在推出可点击。六个前置目录、有限 Browser 高度与 Tiles 排布使目标可能在折叠线下，这是源代码支持的解释路径；本次没有记录实际 tile columns、tile rect、viewport rect、scroll max，不能直接算出真实目标像素行。

测试 helper 的可见性恢复是有限步骤：若无 entry bounds，先送一次真实 wheel `-10000`，再最多16次 `+160`；只要某次 wheel 后 offset 没有变化就立即 break，并非等待某个异步 readiness 的超时循环。scroll 点的 x 取 AssetView content bounds 中点，y 为 Browser.max.y−16；这个点没有针对 actual viewport/hit target 作断言。源码默认 Browser 内容区域延伸到其底部，没有证据支持“这里必然点到了 footer”；也没有实际 hit path/overlay/clip 日志证明点确实落在可接收 wheel 的 ScrollView 内。

最终 offset=0 只证明最终状态，不能区分：wheel 未被消费、当帧 max_scroll/布局范围尚不可滚、点被其他表面命中/阻挡、或后续投影/恢复覆盖了滚动。`Fixture::settle` 主要排空作者/发布/操作标志，不在其循环中执行真实帧；`image_show_browser_root` 在直接修改 Browser view 状态并 persist 后仅送两帧。后台模型/视图投影与几何的先后是需要进一步测量的候选边界，尚无证据证明发生了哪一种竞态。Ready 不能单独证明所有 retained geometry 已按最新内容稳定，也不能单独否定几何缺陷。

若将来再次定向复现，最小应增加的只读证据是：每次 scroll 前后 actual viewport/content bounds、max_scroll、scroll delta消费结果、hit target/path、overlay/focus fence、目标 item rect/clip 与 model/snapshot generation。当前不要求为 B2a 扩大这项修补范围。

## 2. material_inspector_real_down_keys_and_enter_publish_highlighted_material

full-v4:1480–1483 明确记录：最终材质槽仍 Inherit，期望保存 Material；Enter 那一帧 runtime-generated `actions=[]`，但完整 UI trace 显示 Enter 经 Capture 到达一个 Target，再 Bubble，propagation_stopped=false。因此不能说“Enter 没送进 EUI”。`real_material_input` 在 app.update 后、process_frame 前克隆 actions，空动作已发生在 Widget 输入产出阶段；只说 Project Command 拒绝不能解释该帧为何没有生成 SelectionChanged。

断言前已通过的夹具条件：指针 Down 实际打开 Select；Release 后仍 open；开始时 focused_widget 为 material Select；初始 selected=inherit(index0)，目标 Material index=2；两次真实 ArrowDown 后均仍 open 且作者 revision 未改变。**没有逐帧记录 highlighted index，也没有在最终 Enter 前重新记录当前 focused_widget、select是否仍原id/启用、目标option key和相关来源代次。** 日志中的 Target UUID 没有与最终当前 Select identity 同时打印，不能仅凭那个 UUID 断言仍是原字段。失败也先于后续 revision 断言，不能据空 action 声称整段历史完全未变。

可能需要区分菜单内部高亮/焦点、行或选项重建、来源失效等阶段；本次无证据选定其一，更无证据把它归为 PNG 的同一 scroll/geometry原因。

## 3. parametric_curve_conversion_and_view_mode_are_distinct_transactions

full-v4:1492–1495 只报告：view mode 为 None，期望 Some(component)。在这条断言之前，测试已经确认已发布的作者组件为预期 Free closed Bezier 曲线且4点，revision=before+1。故曲线 conversion 的那笔作者修改已达到该测试所要求的结果；红点是之后的一次视图模式开启。

这里使用 `queue_frame`：先 app.update，再用测试提供的 UiAction 列表替换 frame.actions，随后 app.process_frame。它是应用路由回归，不是这次实际 pointer 命中测试。mode control id 已取到，Activated 已注入，但没有 handler返回、当帧当前选中实体、动作携带版本/组件kind与当前 snapshot/readiness 的比对记录。正式 `scene_parameters` 路由只有版本、entity、kind、selection、可编辑曲线点等守卫同时满足时才设置 mode；view getter 还取决于 active record 是 Scene。None 可以表示未成功开启或后续被退休，日志没有区分。不能由此推定曲线数据转换失败或物理点击缺失。

## 4. parametric_dimension_gizmo_updates_draft_and_confirms_one_command

full-v4:1525–1526 的红点是20次 Update 后 `scene_visual_component().is_some()` 为 false。测试在此前已取得 Cube component 和测试准备出的 parameter handle point，并完成 Begin和20次注入Update；每次循环的作者 revision 与 component.kind 都仍等于开始值，这符合未确认Draft不写作者的要求。

但测试没有在 Begin/首个Update后分别断言或记录 Draft接受、visual component、capture/lease或退休原因，最终 None 不能区分“从未建立有效 Draft”和“曾建立后某次更新被来源/几何守卫退休”。此处 getter 读取的是当前 active Scene preview 的 transient interaction，尚未到 End 或正式作者确认断言；不能报告“确认命令丢失/作者数据丢失”。同样，这些手势通过 `gizmo_frame`/`queue_frame` 注入设备无关动作，不证明真实当前屏幕指针曾按下或命中。

## 测试配置与汇报边界

- full-v4 原日志必须保留红结果及其最终 argv/source_equal/完整汇总。日志中多个测试交错，至多说明存在并行执行；本文未据此确定线程数、CPU峰值或共享状态根因。
- 日志中的 `injected controller task panic` 对应 `panicking_task_reaches_ui_and_releases_busy_gate ... ok`，属于已通过的故障注入，不应计作第五个失败。
- Root已授权 Runtime 验证者在 full-v4结束后逐项 exact一次；如果都绿，再跑明确 `--test-threads=4` 的完整门。单次 exact绿表示当前隔离配置未复现，不证明原红已经修复，也不建立“CPU导致”的因果链。
- 若后续完整4线程绿，可以报告“相同源在明确4线程配置下全量通过，先前完整配置有四个既有GUI测试红，未复现/原因尚未定位”。不能改写为所有测试配置均绿或已修好这些症状。若任何exact仍红，应保留原结果并向Root报告，不自行扩大B2a的生产修补范围。
- B2a缓存撤权回归/label专项/Native-Web实际验收与这些既有Scene/图片测试分别列证据。本次未提供这些四项的新运行结果、源码修补、产品构建或窗口验收结论。
