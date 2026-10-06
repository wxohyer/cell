# Native 启动与实际视口补验收

2026-10-06，基线 `10d7d0ca`，macOS Apple M4／Metal。本段修复只读 Arena Host 与布局，
不改变正式 BSDF、选光、采样、显示曲线或作者数据。

## 诊断与修复

实际启动独立 QA bundle，两次 Computer Use 读取超时。进程调用栈定位主线程在
`RaytraceApp::init → AssetCatalog::scan → read_dir → open$NOCANCEL`；尚未进入 GPU 创建。
扫描移到后台后，第二份调用栈又定位 `init → OIDN backend → dlopen`。

初始化现在立即建立空资源目录与原始渲染界面；Host waker 就绪后启动一次目录 worker。
复测发现后台 `dlopen` 仍会持有 dyld 全局锁，阻塞 AppKit `finishLaunching` 的辅助功能初始化；
因此 SDK 探测还必须延后到事件循环中的第一个已发布预览后启动，不在 waker 挂接时启动。
目录、下载环境缓存检查一起在后台，非阻塞 pump 成功候选；失败／取消
保留旧目录和预览，迟到结果不覆盖用户改变的来源。已有数量、深度、读取字节上限保持，
大读取每 64KiB 检查取消。关闭不 join，取消后不不断重启挂起 worker。

可选能力到达前默认原始 64SPP；若没有用户操作，可用 OIDN 只启用派生处理，不重置 Raw 或
目标 SPP。用户控件／命令／视口导航都阻止迟到默认覆盖。Drop 在探测前后检查取消。
已进入阻塞文件系统／dlopen 的调用不能由 AtomicBool 强制终止；不宣称硬超时或硬 RSS 上限。
未修改系统权限。

实际窗口能响应后，状态显示 64/64SPP 完成却中央空白。源码链是 HBox slot 的交叉轴默认
Start，Visibility 只设 grow 分宽；ImageViewport 的固有大小为零，最终实际高度为零。
GPU `.max(1)` 又将它掩盖成 1px 目标。两个 pane 现在显式 cross-axis stretch；非有限／
非正实际 bounds 在创建目标前拒绝。两行状态与导航文本使用紧凑 padding。

## 分层验证

- 8 项新 worker／取消／迟到结果／默认选择回归：挂起假 scanner 不阻塞 pump、取消或 Drop，
  重复 start 不创建第二 worker，失败／断连保持目录，SDK 迟到结果保持用户导航与 Raw。
- 实际 lab.eui.xml 布局回归：Trace／Raster／Split × 两种窗口尺寸，可见 pane 与 viewport
  bounds 相等且有面积，Split 不重叠，UiMesh 包含实际 ExternalImage ID；零尺寸返回 None。
- 普通 CPU 88 项、显式无窗口 Native 5 项、构建与 wasm 分别记录；没有用无窗口 target
  冒充最终 UI 像素。一次新 fixture 误把立即启动 load 的状态当作 next_source，已修断言。
- Computer Use 实际观察 Rover／HDR 光追，切换同镜头分屏，两侧都显示图像。
  关闭后确认测试进程退出，再替换构建重开。中间版首次 cold 启动出现过 5 秒读取超时，
  最终版约2秒返回可读窗口，目录仍在发现；不是重复启动分布或启动 SLA。
  最后一份 dyld 锁等待通过系统活动监视器退出本任务 QA；其它用户应用未终止。
- 实际 GUI 选择 Cornell、768²、64SPP、关闭 OIDN，使用系统 Save 面板导出 PNG／冻结配方。
  CLI 严格回放，PNG 与重导出 JSON 全部逐字节相同：[核对](gui-cli-equality.json)、
  [GUI 配方](native-cornell-recipe.json)、[原始 PNG](native-cornell-raw.png)。
  GUI 计时因显示更改包含空闲，CLI 单次 wall 约50.7秒，不据此作 GPU 性能对照。

| 原始窗口截图 | 结果 |
| --- | --- |
| 完成状态却空白 | ![before](native-output-before-fix.png) |
| 实际光追画面 | ![trace](native-trace-after-stretch.png) |
| 实际同镜头分屏 | ![split](native-split-after-stretch.png) |
| 最终 GUI 与导出成功 | ![export](native-cornell-export.png) |

截图未经裁切、改色或重采样，视口亮度不是 DropMesh 的同配方量化结果。
一份诊断采样观测到物理 footprint 约 2.5GiB；这包括尚未逐项归属的驱动／SDK／UI 工作集，
不能用 512MiB managed CPU 布局上限解释为整进程 RSS。RT4 继续实测内存与 GPU 性能。

本段关闭上述 Mac Native 启动与视口故障；正式 Scene 编辑、Cell Web、整套 RT2/RT3
GUI 门禁以及 RT4–RT9 仍需各自验收。
