# UI 特效实验室（ui_effects_lab）

9 个 HTML 草稿（实际 8 个特效）整理优化的 native Rust + wgpu 版，另加揉纸 demo 版与揉团消解共 10 项。
一个渲染核 + 一套 CPU 状态机，形变多为 GPU 解析场；揉纸 demo 版原样移植草稿的 compute 布料算法。
独立 workspace，不修改 cell 任何代码；EUI 类库只读 path 引用，wgpu/字体栈 vendored patch 复制 cell 根配置（见 EUI_REQUIREMENTS.md）。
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

## 操作（二期：EUI 参数面板）

左侧特效列表、右侧参数滑杆面板（全部中文标签 + 滑杆下方注释、真实范围、即时生效、可滚动至 16 项）、进度滑杆、
触发/复位、明暗主题、卡面切换、复制参数 JSON 均为 cell EUI 控件
（声明式 ui/lab.eui.xml/css，token 样式）。拖放 PNG/JPG 到窗口替换卡面。
键盘快捷键保留：

| 键 | 作用 |
| --- | --- |
| 1–9、0 / 点击左侧栏 | 切换特效 |
| 空格 | 触发（戳击/甩出/吸入/揉纸/消散/播放暂停） |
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
9. 揉纸 demo 版 paper-crumple-demo — 原样移植 paper-crumple-webgpu.html：compute 布料（Verlet + 12 邻居约束 + 空间哈希自碰撞）、demo 参数/时序/飞行入桶，与解析版并存对比；参数含纸团半径/褶皱力度/收拢拉力/扭转、网格密度（24–128 列，改动重建重放）、揉皱/停顿/飞行/沉降各段时长、法线柔和/采样半径/光照包裹、弯曲刚度/褶皱频率/布料阻尼/飞行弧高
10. 揉团消解 crumple-dissolve — demo 布料原地揉成团（不飞行），停顿一拍后同噪声场阈值消解 + 余烬颗粒完全消失；参数同上，飞行/沉降换为消解时长/上浮高度/余烬强度。法线柔和默认 0.88 + 采样半径 4 格 + 光照包裹 0.45，折面明暗渐变过渡、无锐利网格硬边（调到 0 可对比逐面硬法线）

## 已知限制

- EUI 缺口见 EUI_REQUIREMENTS.md（ImageViewport 绝对指针流等）。
- GPU 设备重建后拖放图片需重新拖放。
- 手感与帧率需本机验证；云机 llvmpipe 只验逻辑与截图。
