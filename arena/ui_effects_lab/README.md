# UI 特效实验室（ui_effects_lab）

9 个 HTML 草稿（实际 8 个特效）整理优化的 native Rust + wgpu 版。
一个渲染核 + 一套 CPU 状态机，形变全是 GPU 解析场（无布料模拟）。
自包含独立 workspace，不修改 cell 任何代码（wgpu 只读 patch 引用 vendored 版）。
设计与草稿分析见 DESIGN.md / ANALYSIS.md。

## 运行

```bash
cd arena/ui_effects_lab
cargo run --release
```

离屏截图（每特效一帧，shots/ 不进 git）：

```bash
cargo run --bin shots -- shots/
# 云机无 GPU：VK_ICD_FILENAMES=/usr/share/vulkan/icd.d/lvp_icd.json cargo run --bin shots -- shots/
```

## 操作（键盘调参，审阅点①选 c）

| 键 | 作用 |
| --- | --- |
| 1–8 / 点击左侧栏 | 切换特效 |
| 空格 | 触发（戳击/甩出/吸入/揉纸/消散/播放暂停） |
| Tab 或 Q/E | 选参数（右下参数条，选中高亮，窗口标题显示名与值） |
| - / = | 调参数 |
| , / . | 拖进度（消散/吸入类，ash 可倒放） |
| R | 复位 |
| T | 明暗主题 |
| C | 卡面切换：程序化日落 / UI 卡片贴图 |
| Esc | 退出 |

鼠标：拖动卡片、点击戳击、快速甩出、拖向垃圾桶松手吸入、拖动画布越界回弹。

## 特效清单

1. 果冻边缘 jelly — SDF 距离权重修圆角锐角（见 ANALYSIS.md 根因）
2. 软体惯性 soft-drag — 抓握滞后 + 体积守恒挤压 + 撞边回弹
3. 节点画布回弹 rubberband — 全 SDF 节点/连线/边框 bow 场同源
4. 拽角吸入 corner-suck — 解析漏斗映射 + SDF 垃圾桶
5. 揉纸删除 paper-crumple — 折痕噪声驱动位移与明暗，两段时序入桶
6. 滑动消散 swipe-dissolve — 90ms 速度估计 + 余烬前沿 + 颗粒拖尾
7. 消解 dust — 噪声阈值 + 继承卡面色的圆形软边颗粒
8. 灰飞烟灭 ash — 确定性颗粒（9000 实例），进度纯函数可回放

## 已知限制

- 参数面板一期键盘调参（无滑杆面板、无文本渲染，参数名/值在窗口标题）。
- 卡面图片拖放替换未做（二期）；当前双美术程序化生成可切换。
- 手感与帧率需本机验证；云机 llvmpipe 只验逻辑与截图。
