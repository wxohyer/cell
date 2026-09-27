# Slot 边距输入与对齐控件改进

基线为当前 Cell Editor 界面；本目录取代同日早期截图中的 Padding 标题和文字对齐按钮。
下图来自完整 Cell Editor 的 Apple M4 / Metal 离屏绘制，保留实际像素比例。

| 边距折叠 | 边距展开 |
| --- | --- |
| ![边距折叠](compact.png) | ![边距展开](expanded.png) |

- Overlay Slot 按边距、水平对齐、垂直对齐顺序排列，其他尺寸属性随后显示。
- 边距汇总框折叠后仍可编辑；相等时显示单值，否则按左、上、右、下显示四个逗号分隔的数。
- 单值统一修改四边，四值分别修改；只接受有限数值，格式错误保持作品原值。
- 水平和垂直对齐采用虚线参考线与条形图标；保留选择状态、主题与键盘控制。
- 根据追加反馈，折叠箭头最终为 90°，保持视觉居中和原点击区域。

原生窗口输入验证使用测试生成的临时项目，未编辑用户项目：已确认连续输入四边值、
统一数值、非法 `1,2` 后修正、展开分项及点击水平居中/垂直拉伸。
测试中发现“编辑 UI…”进度被当作失败，导致仍聚焦的汇总框回显旧值；现在 pending
只在作者版本变化或非忙碌时的新错误后结束，并有针对该时序的回归。
相同值确认不再重复派发命令，避免 Enter 后失焦触发无效提交。
固定高度输入框发生错误时保留可编辑区域，以错误边框和辅助功能说明反馈。

验证入口：

```sh
cargo test --locked -p eui -p eui_components -p ui_editor -p ui_editor_frontend --lib
cargo test --locked -p cell_editor --lib declared_ui_inspector_fields_commit_once_and_survive_save_reopen
cargo test --locked -p cell_editor --lib capture_full_cell_editor_blueprint_gpu -- --ignored --nocapture
cargo check --locked -p cell_editor --target wasm32-unknown-unknown
```

已通过相关库测试、草稿不写入/一次确认/撤销重做/保存重开测试、原生构建及上述 GPU
截图测试。GPU 在沙箱内曾返回 `NotFound`，允许访问 Metal 后通过。Web 本轮验证为
wasm 编译，不等同于浏览器实体输入验收。
