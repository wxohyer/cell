# Plot：独立通用函数绘图

Plot 属于 eui_components，直接绘制点列与通用标量函数。它不依赖 Blueprint、Runtime、
Player、Project，不识别“二次函数”类别。函数库/蓝图可通过外部适配交付同样的曲线快照。

```rust
use eui_components::{Plot, PlotView};
use eui_components::plot::Sample;
use math::Color32;

let mut plot = Plot::new();
plot.set_initial_view(PlotView::new([-8., 8.], [-5., 5.])?)?;
plot.set_function("sin", "sin(x)", Color32::from_rgb(243,151,58),
    |x| Sample::valid(x.sin()))?;
// 无定义/溢出由函数源明确报告，而不是把系统错误变成空洞。
plot.set_function("reciprocal", "1/x", Color32::from_rgb(60,160,240),
    |x| if x == 0. { Sample::gap() } else { Sample::from_finite(1./x) })?;
# Ok::<(), Box<dyn std::error::Error>>(())
```

独立窗口：[plot_demo](../../examples/eui/plot/README.md)。通用交互展示页：
`UI_SHOWCASE_PAGE=plots cargo run --locked -p ui_showcase`。

## 数据与更新

- `set_function` 保存可信应用提供的不可变函数源。改变参数时替换同key源，取消旧代次。
  重采样保留上一完整曲线作为明确标注“更新中（上次结果）”的预览；新代完整结果原子替换。
  错误、显式空定义域和删除仍清除，不把预览当作当前参数的Ready结果。
- `set_points` / `set_sampled_curve` 接受分段数据，保留明确断点。最多4系列，每条静态曲线最多16384点。
- `set_domain` 可限制采样x区间；view只决定可见范围，不改变定义域。
- `set_annotations` 提供通用点/水平线/竖线，不解析数学公式，最多128项。
- 采用 math::plot::FunctionSampler 的请求/响应规划；可以用同一规划对接外部受控求值器。
- 函数仅在 `update_frame` 分预算计算，render/measure/hit只读缓存。默认每次更新最多256次调用，
  单曲线最多4096次求值、12层细分、0.3逻辑像素弦法向误差目标。完成/隐藏后不持续求值。
- 普通Rust回调为可信短时代码，调用次数预算不能抢占一次无限运行的闭包。
- 小预算为自适应细分预留空间，按层遍历覆盖整个区间，保留已求值中点；
  结合视口外三点曲率转折估计，避免把预算耗在不可见一侧。
- 无效点断段；无法在预算内确认的区间不连线，状态为Limited；非有限Valid结果为Error。
  有限采样不能证明任意黑盒曲线无遗漏，高频函数应缩小范围或使用明确的分段数据。

## 视图与交互

`PlotView`包含有限且严格递增的x/y范围。范围非法时原子拒绝；单位等比例下，
`set_view`的精确范围若不匹配绘图区比例则拒绝，`contain_view`只扩大范围以容纳请求框。
`set_x_range` / `set_y_range`、`reset_view`、`fit_data`复用相同校验。

`set_navigation(pan_axes,zoom_axes)`分别控制平移与缩放轴；单轴缩放与EqualUnits冲突时拒绝。
Plot尺寸始终来自Slot，不随自然函数范围撑宽父布局；世界f64坐标先裁剪再转换为f32绘制。
`world_to_screen` / `screen_to_world`共用绘图区正逆变换。

默认自主模式维护自己的运行视图。`Plot::controlled()`只发ViewChanged通知与
`take_view_request()`意图；外部校验后调用set_view投影已接受视图。宿主业务Query读取自己的
已接受范围，不以Widget缓存为权威。两个模式都不写作品文档。

输入通过统一Input→EUI：鼠标捕获、滚轮、Zoom语义、键盘。锁定后不消费父滚动；
拖动结束使用释放时最终坐标，Escape/失焦恢复手势开始视图。Page Up/Down等键盘导航
提供无需鼠标的入口；Home复位。

### 可拖动的标记点

在 `PlotAnnotation::Point` 的标签中写 `@drag:sample 采样点`，图面只显示“采样点”。
第一个空白字符之前的 `sample` 是稳定标识，每个可拖点应使用不同标识。
省略空白和后续文字可得到无标题的可拖点。普通点、水平线和竖线仍是只读注解。

点标签按实测文本尺寸在绘图区内排列，避开标记点和已放置的点标签。空间不足时隐藏无法放下的文字，保留点及其命中区域。

主指针按下时优先捕获距离不超过 12 个逻辑像素的最近可拖点。平移锁定时仍可拖点。
移动与释放按初始抓取偏移计算世界坐标，限制在当前绘图区，坐标不变时不重复发送。
动作是 `UiActionKind::Moved`，载荷为 `UiActionValue::Property`，其中 `key` 是标识，
`value` 是 `UiPropertyValue::Vector2([x, y])`。Escape、失焦或指针取消时，已移动的点
会发回起始坐标。Plot 不写入注解，宿主负责约束和回显。Cell 运行时通过
`plot.point_dragged(id, x, y)` 将请求交给蓝图处理，课堂运行中的拖动不更改作者文档。

正式作者绑定见[Plot绑定](../../ui/docs/plot-bindings.md)，蓝图运行桥接见
[Player适配](../../player/docs/plot-runtime.md)；职责边界见
[批准设计](../../docs/architecture/blueprint-plot-design.md)。

## 刻度位置

声明式属性 `tick-placement="frame"`（默认）把刻度与数字放在绘图区左边/下边；
`tick-placement="axes"` 沿x/y坐标轴放置。坐标原点出视口时，标注锚到最近绘图区边缘，
原点在视口内时只显示一处0，避免两轴数字重叠。该属性只改变绘制，不改变视口或触发采样。

```rust
use eui_components::{Plot, PlotTickPlacement};
let mut plot = Plot::new();
plot.set_tick_placement(PlotTickPlacement::Axes);
```

Inspector的“刻度位置”提供“坐标轴/Plot边框”选择，走同一正式属性Command和保存路径。
Showcase“函数绘图”页提供两按钮即时对照。
函数曲线仍使用真实求值点和连续AA折线，不用可能越过定义域或产生过冲的插值补造函数值。
静态点列保留调用方明确给出的折线。

## 外部受控提供者

`set_view_mode(Controlled)`可在无活动手势时将已有声明Plot交给宿主。
`set_external_status`只适用于外部点列/快照系列，不运行函数或创建Widget采样任务。
`set_trace`/`remove_trace`/`clear_traces`提供最多4层、每层2048点的分段轨迹；
宿主负责时间、淘汰和数学含义，单点段也可见。轨迹不占四条函数系列额度。
正式运行适配位于cell_ui_eui/Player，基础组件依然不依赖Blueprint、Runtime或Project。

`sampled_curve`、`trace_curve`和`annotations`提供只读展示数据，便于检查/导出；
业务状态仍由提供者持有，运行Host不从这些getter推导参数或权威视图。
