# 独立 Plot 示例

只使用 EUI、eui_components、math 和现有 EUI 窗口宿主，不需要 Blueprint、Player 或项目服务。

```bash
cargo run --locked -p plot_demo
```

界面可切换 sin、exp、倒数、对数、平方根、分段函数及静态测量点列。
拖动平移、滚轮/触控板捏合缩放；焦点下方向键平移，Page Up/Down 缩放，Home 复位。
按钮设置双轴、仅X、仅Y、锁定导航及单位等比例；四个数字框可原子设置范围。
等比例与精确独立范围冲突时拒绝并保留原视图；取消等比例后可重新应用精确范围。
“适配当前数据”只根据当前已完成点列，不能代表整个无界函数。

组件API与预算见 [Plot 使用说明](../../../eui_components/docs/plot.md)。
共享展示页使用 `UI_SHOWCASE_PAGE=plots cargo run --locked -p ui_showcase`，也支持Web。
实现阶段与实际验收见 [实施记录](https://github.com/wxohyer/cell/blob/92fdd4a8417a2a6cf4fa816f6df1a68f6a500772/docs/development/plot-implementation-progress.md)。
