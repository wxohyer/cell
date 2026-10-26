# BorderBeam 官方对照与实施范围

本轮按用户要求，参考 Ant Design 开发 EUI 基础装饰容器。流光用于吸引注意，
不表达进度、错误、选中或键盘焦点；内容本身继续使用原有控件与事件机制。

## 基线与证据口径

- 检查日期：2026-10-26；Cell 开始基线：`1b1542f7c30bfca7bc3f8160b80cd678eb40b0b6`，工作区干净。
- **Cell source fact**：开始时没有 BorderBeam 类型或声明式标签。已有
  [FrameContainer](../src/widgets/frame_container.rs) 负责背景、描边和阴影，
  [ProgressBar](../src/widgets/progress_bar.rs) 负责有数值语义的进度展示。
  二者不能代替无业务状态的循环边框装饰。
- **Cell source fact**：现有 Renderer 已有彩色连续 AA 折线，Scene 已负责动画推进、
  主题偏好、树遍历和子内容的命中。新增容器应复用这些公共能力。
- **Ant Design reference fact**：本次读取的
  [官方中文页面](https://ant.design/components/border-beam-cn/) 标注版本 **6.6.8**。
  页面、官方源码和真实浏览器观察分别记录，不将官网演示当作 Cell 的运行证据。
- **Ant Design reference fact**：源码核对使用可读取的官方 `master`：
  [BorderBeam.tsx](https://github.com/ant-design/ant-design/blob/master/components/border-beam/BorderBeam.tsx)、
  [style/index.ts](https://github.com/ant-design/ant-design/blob/master/components/border-beam/style/index.ts)、
  [util.ts](https://github.com/ant-design/ant-design/blob/master/components/border-beam/util.ts)、
  [hover.tsx](https://github.com/ant-design/ant-design/blob/master/components/border-beam/demo/hover.tsx)。
  这是本次读取的上游分支内容，不冒充锁定的 6.6.8 发布源码。
- **Recommendation**：用一个单内容装饰容器承载效果，不增加 Overlay、焦点作用域、
  业务 Action、数值模型、Project writer 或平台专属实现。

## 对照矩阵

下表参考列为 **Ant Design reference fact**，基线列为 **Cell source fact**，
实施合同列为 **Recommendation**。最终结果以[合同](border-beam.md)和
[本轮验收](border-beam-acceptance.md)为准。

| 维度 | 官方参考 | Cell 基线 / 差距 | 本轮最小合同 | 验收方式 |
| --- | --- | --- | --- | --- |
| 用途 | 持续移动的装饰性边框 | 只有静态 Frame 和进度组件 | 独立 BorderBeam，内容与业务状态由原控件拥有 | 导出、类型、Action 和语义检查 |
| 组合 | 装饰实际容器，沿其边缘显示 | 已有单子节点容器和 Slot 布局 | 单内容包装，不增加内外边距；子节点身份保留 | 测量、排列、真实按钮和输入 |
| 流光数量 | 默认一条，多条沿路径均分 | 没有此能力 | 正整数与明确几何预算 | 多条相位、非法 count 原子拒绝 |
| 动画 | 默认一圈六秒 | 已有共享帧调度 | 使用真实时间增量，持续动画仅请求 Paint | 时间步长、停止、隐藏与离屏回归 |
| 尺寸 | size 默认 100，含义为方形渐变层边长 | 不能用 Progress 弧段代替 | 计算移动方形与边框的交集，允许大尺寸同时照到对边 | 大小、拐角和对边几何 |
| 颜色 | 单色或 0–100 渐变色标，预留透明尾迹 | 已有主题色、彩色 AA 图元 | 有界色标、透明尾、主题继承与显式覆盖 | 色标、透明度、换肤与非法输入 |
| 边缘 | 线宽、外扩与圆角 | Frame 已有边缘配置 | 显式覆盖，受支持的直接宿主可继承 | outset 0、圆角更新与裁剪 |
| 悬停 | 演示用样式显示并恢复动画 | 有统一指针事件 | 提供 EUI 的 hover-only 策略，不复制 DOM 事件 | 子内容与边缘悬停、退出停止 |
| 减少动态 | 隐藏装饰流光 | 已有 MotionTheme | 共享偏好隐藏流光，不保留循环唤醒 | mesh 消失、needs_frame 停止、内容保留 |
| 输入与可访问性 | 装饰不替代焦点或状态 | 已有统一输入/语义树 | 不抢焦点、不拦截内容、不伪造 ProgressIndicator | 点击、键入、Tab 和无事件回归 |
| 平台与接入 | React / CSS 组合 | Rust、XML/CSS、作者树、Native/Web | 同一 Widget 和声明式工厂，领域适配不另写一套 | 纯验证、作者元数据、Native/Web 分门 |

## 优先级与非目标

必须提供基础、多条、单色和渐变、尺寸、速度、线宽、圆角、外扩、悬停策略和减少动态。
参数更新不得重建内容；非法候选整份拒绝，不能先改变部分字段再失败。
动画不能使布局持续失效，关闭或不可见时不应继续提交无效帧。

后续可按实际需求增加更复杂路径和宿主外观适配。本轮不复制 React ref/DOM 注入、
CSS 任意长度表达式或样式选择器 API，不增加发光后处理、独立 GPU shader 或业务状态机。
Showcase 只修改演示视图状态，不把颜色、速度等控件更新变成项目作品修改。

## 源码核对与适配差异

**Ant Design reference fact**：官方样式采用方形渐变层、90% / 50% 锚点、随切线自动旋转，
路径为圆角矩形且路径圆角取 `size`；层透明度为 0.95。显示遮罩继承宿主圆角，二者不是同一圆角。
多条流光通过不同负延迟均分相位，默认外扩读取宿主边框宽度；CSS 支持检测与 DOM 定位只属于浏览器实现。

**Recommendation / Cell 适配**：EUI 使用自己的单内容树，直接 Frame 继承真实边缘、四角与描边；
其他内容可显式指定形状。独立 `hover-only` 和 `enabled` 是方便宿主控制的 EUI 参数，
官方 hover 演示由外部样式控制，不将这两个参数冒充上游 API。
官方对不合法的数量和时长有回退/取整，EUI 对外部配置采用明确预算和整份拒绝，避免作者数据静默改写。
颜色沿边框中心线取样，再复用共享连续 AA 描边；它保持方形覆盖语义，但不声称等同完整二维 CSS mask 的像素结果。

## 官方浏览器实际观察

**Ant Design reference fact / 官方运行观察**：独立研究 agent 在 IAB 打开官网 6.6.8，
看到了基础卡片右侧的蓝色短高亮。渐变示例完成 Ocean → 点击可见 Sunset 文本 →
选中项和正文切换、色标显示 0 / 49 / 100，卡片底边出现暖色高亮。
初次 radio 操作未成功，未将其计为有效链路；截图只在工具记录显示，没有归档 PNG。

页面中的 count、size 与 3 / 6 / 12 秒说明已读取，但没有对完整一圈作计时，不能据此报告实测周期。
hover 示例移入操作的 CDP 工具调用持续约 961.5 秒后由总控中断，未重试；
因此官方 hover 后出现、移出后隐藏、减少动态与焦点不计为运行通过，只保留文档和源码证据。
该工具耗时不作为官网或 Cell 的输入响应、帧率及 CPU 性能数据。

## 验证轨道

自动门检查预算、几何、调度、主题所有权、声明式和子内容事件；编译门检查 Native 与 wasm。
运行门使用正式 Showcase 的 BorderBeam 页；视觉门实际观察流动、拐角、尾迹、裁剪和深浅主题。
工具读取不到 Native 画布细节时保留限制，不能用成功启动或 Web 结果替代 Native 交互验收。
