# RT2a Native 与逐项 Metal 出图

基线 `126f0c57` 加 RT2a 实现。设备 Apple M4／Metal；所有来源文件只读。

## CLI

[preset-runs.json](preset-runs.json) 保存 16 项完整命令、stdout/stderr、退出码、线性 beauty
统计和 PNG/NPY SHA-256。材质球，128×128，4 SPP，seed 17，不降噪；8 灯组逐项运行，
8 展示方案用 softbox 灯组逐项运行。每次 fresh 目录的 capture 明确拒绝 invalid samples。
这些是功能 smoke，没有重复性能／完整画质比较。

原始结果位于本机 ignored `arena/raytrace/captures/rt2a-current/`，不作为相对文档链接。

## Native

用户正在使用的 RT1／RT2 窗口保留；操作在独立 `dev.cell.raytrace.rt2qa-ca75` QA bundle。
真实 NASA Rover，768²／16 SPP／OIDN。

1. 进入场景／展示，以 Select 按稳定 key 选择 round-pedestal；实际 GPU 出图。
2. 整体比例从 1 改 0.8，显示自定义展示；构件锁定后尺寸／材质字段禁用。
3. 切到环境页，打开 HDR 对话框并取消。
4. 返回展示页，0.8、自定义、圆台、锁定和相应字段灰态全部保留，渲染完成。

[native-stage-state.txt](native-stage-state.txt) 为取消后的当前 AX 树；没有保留文件对话框中的
用户目录清单。截图确认实际接触阴影、实体圆台、Rover 与页签／参数布局：

![取消后保留自定义圆台与锁定](native-stage.png)

另实际切换 daylight，方向灯宽／高禁用；灯组强度改 0.6、单灯方向 X 改 -0.3，显示自定义
灯组并完成实际渲染。切回环境后仍为 Aristea、强度 1、旋转 0、白背景。当前参数见
[native-studio-state.txt](native-studio-state.txt)。

![自定义日光及实体圆台](native-studio.png)

单个 Native 模型画面不替代 16 项 CLI 出图或完整 RT2 的其他门禁。
