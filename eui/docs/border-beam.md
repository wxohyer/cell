# BorderBeam 边框流光

需显式启用 `eui/border-beam` 或 `eui/all-widgets`，默认不编译；跨层构建见[按需编译](widget-features.md)。

`BorderBeam` 为一个内容子树增加沿边缘移动的高亮。它是基础装饰容器，
没有进度值、选中值或业务事件，不替代焦点环、错误边框及原有内容控件。
源码在 [border_beam.rs](../src/widgets/border_beam.rs)，
公开配置在 [config.rs](../src/widgets/border_beam/config.rs)，
几何与颜色计算在 [geometry.rs](../src/widgets/border_beam/geometry.rs)。

## 职责与依赖

| 类型 / 模块 | 职责 | 边界 |
| --- | --- | --- |
| `BorderBeam` | 持有唯一内容、装饰配置、私有动画相位；透传测量、排列和子树访问 | 不复制内容，不拥有作品状态或历史 |
| `BorderBeamConfig` | 原子验证颜色、数量、时长、尺寸与开关 | 不把非法外部值静默截断为有效作者参数 |
| `BorderBeamColor` / `BorderBeamGradientStop` | 主题、单色、有序渐变与透明尾迹 | 不新建主题、纹理图集或颜色编辑器 |
| `geometry` | 计算方形渐变与圆角边框相交的颜色与有界网格 | 复用 Renderer 彩色 AA 折线 |
| 声明式适配器 | XML/CSS、纯作者校验、构建和原地换肤 | 复用同一配置校验，不新增绑定或作者 writer |

依赖沿现有 `eui → math / graphics / animation / input`，不增加 crate 边。
Native 与 Web 使用同一 Widget；窗口与 GPU 提交仍由 Host 负责。
层级上它与 FrameContainer 同为基础容器，不放在应用级 `eui_components`。

## Rust 使用

```rust
use eui::prelude::*;

let content: WidgetRef = Box::new(Button::new("打开项目"));
let mut beam = BorderBeam::new(content);
let mut config = beam.config().clone();
config.count = 2;
config.duration = 6.0;
config.outset = Some(0.0);
config.radius = Some(8.0);
beam.set_config(config)?;
// 将 beam 交给正式布局或 UiScene；子按钮继续拥有自己的输入和 Action。
# Ok::<(), eui::BorderBeamConfigError>(())
```

`config()` 返回当前合法配置；`set_config()` 先校验整份候选，成功后静默替换，
失败保留原配置和动画相位。相同配置不会制造失效；装饰参数变化只需要 Paint。
`animation_phase()` 只供诊断观察，不是作品时间轴或另一个运行状态来源。

## 参数与资源预算

所有长度按逻辑像素解释，时长按秒解释，浮点值必须有限。

| Rust 字段 | XML / CSS | 默认 | 范围与含义 |
| --- | --- | --- | --- |
| `color` | `color` 或 `color-gradient` | `Theme` / `theme` | 二选一；主题色、单色或 1–16 个有序色标 |
| `count` | `count` | 1 | 整数 1–16，均匀错开动画相位 |
| `duration` | `duration` | 6 | 0.1–3600 秒，完成一整圈所需时间 |
| `size` | `size` | 100 | 0–4096，移动方形渐变层的边长；0 停止装饰 |
| `line_width` | `line-width` | 1 | 0–256，边框显示带宽；0 停止装饰 |
| `outset` | `outset` | `None` / `inherit` | 显式 −4096–4096；正值向外扩，负值向内缩 |
| `radius` | `border-radius` | `None` / `inherit` | 显式 0–4096，统一四角；继承时保留宿主四角 |
| `enabled` | `enabled` | true | 只开关装饰，不禁用或删除内容 |
| `hover_only` | `hover-only` | false | 仅宿主区域悬停时显示与推进装饰 |

渐变色标百分比为 0–100，顺序不能下降，相等位置可表达硬边；不自动排序。
公开百分比映射到方形渐变的前 70%，后 30% 留作透明尾迹，另保留颜色自身的透明度。
主题模式从共享 Theme 派生主色与高亮，不引入控件私有主题。

`outset/radius` 未指定时只识别**直接** `FrameContainer` 子节点。
其他组合容器没有通用边框语义，需显式给出；不会穿透任意内容子树猜测背景所在位置。
继承边缘使用 Frame 的实际填充矩形，保留外边距，不能把其整个布局占位当作边框。
流光不增加布局留白，向外扩的部分仍受祖先裁剪；需要贴边裁剪时使用 `outset="0"`。
极粗线宽在实际绘制时限制为显示矩形短边的一半，避免内侧边缘翻转；这不是作者参数截断。
极小 `size`（不超过 0.0001）作为不可绘制装饰停止调度，配置中的原值仍保留。

## XML / CSS

```xml
<BorderBeam id="featured" count="2" duration="6" size="100"
            line-width="1" outset="0" border-radius="8"
            color-gradient="0:#1677ff,52:#36cfc9,100:#95de64">
  <Frame background="#18222e" border-color="#425166" border-width="1"
         corner-radius="8" padding="16">
    <Button text="打开项目"/>
  </Frame>
</BorderBeam>
```

```css
BorderBeam.featured {
    count: 2;
    duration: 6;
    size: 100px;
    line-width: 1px;
    outset: 0;
    border-radius: 8px;
    hover-only: true;
}
```

必须有且只有一个内容节点；多内容先用 HBox、VBox、Frame 等正式容器组合。
`size` 表示流光方块而非容器宽高，实际宽高由父 Slot 或 SizeBox 指定。
时长与渐变百分比为无单位数；长度允许裸数字或 `px`，不接受 CSS 任意长度表达式。
`color="theme"` 恢复主题色，单色支持现有颜色解析；渐变采用
`百分比:#十六进制色,...`。两个颜色字段同时出现会拒绝，非 ASCII 颜色在解析前拒绝。

注册表声明单内容 Slot、无标准 Value 绑定、无业务 Action。
构建与 `UiDocument::validate_authoring` 使用同一有界解析器。
CSS 重算只更新成功准备的配置，不重建子控件；未声明字段随默认值，宿主通过 setter
实际接管过的字段在换肤时保留。作者、发布和 Player 经 `cell_ui_eui` 使用同一注册表；
配置更改仍须走原有属性 Command，本文不新增持久格式或 GUI 专用写入能力。

## 输入、动画与视觉适配

容器只观察悬停，不捕获指针、不消费子控件事件、不成为 Tab 焦点。
Button、TextInput 等保持原来的身份、焦点、值绑定和一次提交语义。
装饰本身不发布可操作语义节点，语义遍历继续访问唯一内容。

时间相位沿共享 `update_frame` 推进；颜色与几何交给同一个 Renderer。
关闭、零尺寸/线宽、全透明颜色、不可绘制的退化边框、未悬停、减少动态或可见视口外时停止装饰动画。
减少动态采用共享 MotionTheme，隐藏效果而不是换成持续闪烁的静态边框。
停下后应复用现有 Scene 网格，不能靠 Showcase 周期性刷新读数维持动画。

Ant Design 的实现使用 DOM 子节点、CSS motion path 和遮罩；EUI 用原生单内容树与
CPU 彩色边框几何适配。保留方形 `size`、相位分布与尾迹含义，不承诺浏览器 CSS 与
Native 抗锯齿逐像素相同。边框以中心线采样颜色，再生成连续 AA 描边；小圆角与超粗
线宽下，它是对 CSS 完整二维遮罩的近似。大 `size` 可能同时照到上下或左右两边，这是模型本身的结果。
沿运动方向使用方形 90% / 50% 的锚点，方形按路径切线旋转；运动路径圆角由 `size` 决定，
宿主边框圆角决定显示带，两者职责不同。轮廓和运动路径按几何配置缓存，交点、颜色与平面缓冲复用；
通过方形边界、色标平面与直线/圆弧的解析交点补齐采样，避免极小 `size` 被稀疏轮廓点漏掉。
单条提交点数受限于共享 Renderer 的 2048 点预算，不为每条流光分配一份独立大数组。
官方对照、已知差异和验收范围见[参考](border-beam-reference.md)与
[验收记录](border-beam-acceptance.md)。

## 演示入口

```bash
UI_SHOWCASE_PAGE=border-beam cargo run --locked -p ui_showcase
```

正式演示位于[UI Showcase](../../examples/eui/ui_showcase/README.md)“边框流光”独立页面。
包含数量、速度、尺寸、颜色、宽度、圆角、裁剪、悬停、启停和共享减少动态开关。
编译、测试、真实窗口和实际浏览器观察分别报告，入口存在不代表全部验收已经通过。
