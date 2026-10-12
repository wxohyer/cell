# C2 最终冻结源独立复核 02

基线 `e2fb532c22b7ced42edec129deab691d16f4fbb7`；冻结产品四文件 SHA 均与 `product-source-freeze-02.json` 一致。此复核无源码修改、无 GUI/GPU 执行。

- 01 发现的 P2 状态区裁剪已修复：Material 72px、Recipe 112px 保持有限高度，已有 ScrollView 包含原 Label，两轴允许滚动。Material set_message 只在真实文字变化时 invalidate_content_layout；Recipe refresh 比较 Label 文字后再失效测量。未新增通用控件或渲染规则。
- 新 `preview_status_scrolls_both_axes_in_a_narrow_document_slot` 遍历真实返回 Widget 树，240×72 多行长文本在 Material 与 Recipe 均产生正纵向范围和正双轴 offset；这证明控件层的滚动行为，不替代 Native/Web 实际窗口观察。
- Material 仍先处理 source reason、read/render error、资源准备中；成功提示才读取 eligible overlay.metadata 或 effective_input 基线。完整候选/Scalar 来源规则、租约与终态错误处理未改。
- Recipe 仍由原 capability.ready 控制可用性，失败不追加成功近似文字；来源版本/候选不匹配仍 invalidates preview。新增文案没有修改 admission、Project Command、作者定义或渲染参数。
- App feature-off 明确无 Trace；feature-on 明确 GUI 降噪 Off 与 OIDN 不执行。原保存值不改写。
- 当前未发现新阻断。旧建议的完整 Definition overlay 提示切换专门回归仍未新增，现来源选择源码正确，可继续复用原完整候选资格回归；不构成此次收尾扩围理由。

剩余验收：最终固定 Native/Web 实际窗口显示、滚动、编辑与保存重开由 Root 完成。设备丢失两项是 CPU 生命周期模拟，不能写成真实 GPU 断连验收。
