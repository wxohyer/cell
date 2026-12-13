# Button：类型、状态与输入

## 核心职责与入口

| 项目 | 说明 |
| --- | --- |
| 核心类型 | `Button`、`ButtonStyle`、`ButtonEvent` |
| 实现 | [控件源码](../src/widgets/button.rs) |
| 职责与边界 | 离散激活与按压反馈；应用命令由宿主处理。 |


Button 是基础 `eui` Widget，不拥有业务异步任务、表单提交或项目事务。
宿主接收既有 `Activated` 动作，设置 loading 并在任务完成后恢复；程序设置状态不发用户动作。

## 参考和范围

本轮参考日期 2026-10-23，基线 `6edd4f48`。参考
[Ant Design Button 文档](https://ant.design/components/button-cn/)、
[官方样式](https://github.com/ant-design/ant-design/blob/master/components/button/style/index.ts)及
[尺寸令牌](https://github.com/ant-design/ant-design/blob/master/components/button/style/token.ts)。

| 维度 | 官方参考 | Cell 基线 | 本轮决定 |
| --- | --- | --- | --- |
| 类型 | primary、default、dashed、text、link | Primary、Secondary、Text | 补齐 Dashed、Link，保留 Secondary 和 XML secondary 兼容名 |
| 尺寸与形状 | 三档尺寸、圆形、胶囊形 | 单一尺寸，图标固定领先 | 24/32/40px，图标起始/末尾，纯图标正方形，圆形/胶囊形 |
| 状态 | danger、ghost、disabled、loading | 禁用与基础交互色 | 语义状态可组合，颜色仍来自 Cell 主题；加载阻止重复激活 |
| 输入 | 点击和键盘操作 | 共享 Pressable 在按键时立即激活 | Enter 按下、Space 释放激活，重复键和取消有明确处理 |
| 布局 | 内容居中、不换行、块宽度 | legacy layout 忽略可用宽度 | 遵守尺寸约束，实际字形居中，窄槽裁切，block 使用可用宽度 |

官方 demo 的实际观察、Cell 自动回归、Native/Web 运行和视觉验收分别记录，
不能由上述源码合同推断运行通过。AntD 的 DOM 链接跳转、表单 submit/reset、ReactNode、
预设颜色全集、延迟加载 API、中文自动字距和点击波纹不在本轮范围。

## API 和声明式

保留 `Button::new`、`with_style`、`set_icon_ref`、`set_enabled` 和
`ActivationFocusPolicy`。新增 `set_kind`、`set_size`、`set_shape`、
`set_icon_placement`、`set_loading`、`set_danger`、`set_ghost`、`set_block`。
读取分别为 `kind/size/shape/icon_placement` 和 `is_loading/is_danger/is_ghost/is_block`。
通过 `Button::set_icon_size` 指定图标边长，默认 16 逻辑像素，按钮仍按父级分配的槽位接收点击。
现有 `ButtonStyle` 结构体不新增必填字段，显式视觉样式继续可用。

```xml
<Button text="保存" type="primary" size="medium" on-click="save"/>
<Button text="删除" danger="true"/>
<Button text="更多" type="dashed" shape="round"/>
<Button text="搜索" icon-ref="cell/navigation/search" icon-placement="end"/>
<Button icon-ref="cell/navigation/search" shape="circle" semantics-label="搜索"/>
<Button text="处理中" loading="true"/>
<Button text="不可用" disabled="true"/>
<Button text="占满可用宽度" block="true"/>
```

XML `type` 支持 primary、default/secondary、dashed、text、link；
size 支持 small、medium/middle、large；shape 支持 default、circle、round。
`enabled="false"` 保持兼容，disabled 为 true 时优先禁用。
文本绑定保留原协议；loading 由宿主通过 Widget setter 控制，不新建绑定值协议。

声明式样式先从主题取得类型基线，再应用显式 size preset，最后叠加作者的字号、
padding、width 等字段；运行时通过 `style_mut` 接管后保留整份样式。
主题更新一次写入最终样式和 size 元数据，以最终几何比较决定 Paint/Layout，
不会先对实际按钮重新应用 preset 而产生短暂的 Layout；已有失效仍被保留。
公开 `set_size` 继续表示重新应用整档 preset，即使传入当前 size，也会覆盖已自定义的
字号、padding、最小尺寸与圆角。声明式更新不调用这个公开 setter。

## 输入、绘制与宿主职责

启用按钮使用 Pointer 光标，键盘焦点提供独立轮廓。移出释放、Escape、
指针取消、失焦、禁用或进入加载态均取消待确认按压。Space 持续按住不重复激活。
loading 保留作者 enabled 状态，拒绝指针、键盘及语义激活；加载结束不合成点击。
禁用和加载时不发布辅助功能 Activate，纯图标应设置 semantics-label。

加载动画仅在需要时请求下一帧；其他过渡结束后休眠，遵守减少动画设置。
按钮文本保持单行，完整语义标签不因可见裁切丢失。
block 填充宿主分配的可用宽度，布局容器仍决定最终槽位。

## 验收入口

[UI Showcase](../../examples/eui/ui_showcase/README.md) 的 General 页面提供类型、危险、
幽灵、尺寸、形状、前后图标、块宽度、禁用及一次真实的定时加载演示。
回归覆盖声明式错误值与兼容别名、标准 Runtime 输入、取消和重复抑制，
以及几何、动画、语义状态。最终验收必须分别检查 Native 和 Web 的实际窗口。

## 本轮验证记录

独立测试与 Computer Use 使用 GPT-6.1 sol low。官方 demo 实际切换三档尺寸，
观测到 24/32/40px，并点击图标按钮观察到 loading。
Cell Web 在 WebGPU Showcase General 页检查浅色、深色及密度切换，
双击任务按钮后只增加一次启动与完成计数；Enter 触发后捕获真实加载中态。
文字、前后图标、纯图标、虚线和两行 block 的截图分别复核。
本机原始日志、截图和验收应用集中在 `/Volumes/App/codex/cell-button-refactor/qa`；
这些运行生成物不作为源码依赖。

自动回归包含标准 UiRuntime 的 Space 松手、Enter 按下与重复抑制，
Escape／失焦／禁用／移出取消，loading 拒绝指针、键盘和语义激活，
加载保留焦点、减少动画休眠、尺寸限制、主题重应用以及显式几何优先。

Native 验收应用成功构建、签名并启动，取得深色 General 首帧并复核文字、图标、
虚线和 block 的实际显示。随后 Computer Use 的 Native 点击与浏览器重绑均超时，
因此 Native 自动点击不记为通过；最终重建后的 Web 刷新也未再次确认。
已有 Web 交互截图来自同轮候选；其后尺寸元数据恢复及减少动画计时补丁由自动回归覆盖。
本轮没有将编译或视觉首帧冒充完整 Native 交互验收。

最终 `cargo test --locked -p eui -p ui_showcase` 退出码为 0：
共 973 项通过、0 失败、4 项忽略（Showcase 56 项通过、1 项忽略）。
最终 Button 独立专项 9/9、减少动画任务计时专项 1/1 另行通过。
Native 构建、wasm 检查、Web Trunk 构建、fmt、check_docs 与 diff 检查通过。
