# UI Inspector Slot 分组与锚点预设

基于当前 Cell Editor 暗色界面。左图是展开的 Slot / Padding，右图是锚点预设弹窗。
图片是同一完整 Cell Editor 测试中的真实 Metal 画面裁剪，不是设计示意。

![Slot 与锚点预设](inspector-slots.png)

- Slot 按父容器分组，Padding 四边值独立折叠；根控件不显示 Slot。
- 折叠只改变视图状态，字段 WidgetId 和编辑租约继续复用。
- Padding 复用 Cell 已有的 `item.margin`，不更改存储语义。
- 锚点图标为程序内矢量绘制；九点按空间位置排列，第四行是横拉伸、纵拉伸、全拉伸。
- 当前图标由真实 Slot 解析；自定义锚点、多选不一致分别显示“自定义”“多个值”。
- 修复 Collapse 拉伸排列和单行属性内弹窗空间不足的问题。

验证包含三包单元测试、正式命令提交与保存重开、完整 Cell Editor GPU 画面、wasm 编译。
截图命令为 `cargo test --locked -p cell_editor --lib capture_full_cell_editor_blueprint_gpu -- --ignored --nocapture`。
GPU 使用 Apple M4 / Metal；原生窗口和浏览器实体输入尚待手工验收。
