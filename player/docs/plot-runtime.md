# Plot 运行适配

Plot仍是独立eui_components控件。Player从已冻结UI绑定读取稳定系列、函数/端口与变量映射，
在原RunSession中取得弱持有的数值函数能力；不读取作者文档，不在Widget中执行VM。

## 更新与一致性

ApplicationRuntimeHost在原调度tick后的安全点调用pump_plots；独立RuntimeUiHost.pump也复用
同一入口。协调器只消费可靠批结果/提交下一波，不嵌套tick。一个波次最多256点，曲线默认
128次采样、0.3逻辑像素弦法向误差目标、100000步、12MiB累计VM保留计费；所有波次共享整曲线预算，Run自身8任务/内存
与帧步数门禁继续生效。这里的retained_bytes是VM计费，不能解读为进程RSS或GPU占用。

普通UI事件处理器可能在系数写入之间yield。Host等待该实例普通任务与事件队列静止，才冻结
完整有限Number参数；未静止时保留上次完整几何并明确显示Sampling/上次结果。
等待期间收取已有数值任务的可靠结果以释放预留，但不提前发表半参数结果；
无关handler结束后恢复原终态，不取消/重采样稳定曲线。真正参数/视图变化才退休旧代，
每条曲线的最新完整结果原子替换该系列展示；不同耗时的系列可以在不同安全点完成，
不要求所有系列同帧发布。fault、明确空定义域仍清除旧图。
异步长期不结束的UI处理器会保持更新中，
应把系数确认放在有界、可完成的处理器中。数值函数本身禁止隐式变量、Host、等待和副作用。
没有实际变量变化时parameter_revision不增长。变量、视口/像素、实例变化均淘汰旧任务，
发布前使用当前快照；单系列VM失败显示Error，不把系统错误当数学空洞。

Host回归用两个独立系数的完整参数元组检验冻结时机：普通handler未静止时，
parameter_revision保持原值，Sampling逐系列保留上次完整分段、点列及顺序；
队列静止后整份参数变化只增长一次revision，各系列完成时验证最终元组的数学结果。
首次尚无结果保持空图；非有限数值结果、明确空定义域和Stop分别验证清图/身份退休，
每次受测pump前后均比较Run active_time，禁止采样协调器隐式推进时钟。

轮询先消费所有完成波次，再跨owner/series轮转准入下一波。临时容量不足保留原请求，最多600个
安全点后明确失败；永久预算/身份/协议失败终止该曲线。隐藏、close、stop退休任务；pause不推进
VM/轨迹时钟。重建或主题变化按展示epoch重新投影Host缓存，epoch不是业务版本。

## 受控视图与Host

正式视图从冻结声明建立，Widget只提供绘图区像素和统一Input产生的意图。UI查询读取Host配置，
禁止读Widget视口当业务权威。单位等比例使用真实物理绘图区尺寸归一化；采样代际另保留量化像素。
非法范围/轴组合原子拒绝，revision为非负Int，耗尽不回绕。程序设置默认不回送交互事件。

| 操作 | 封闭值/行为 |
| --- | --- |
| set_viewport / set_x_range / set_y_range | policy=exact或contain；exact遇等比例冲突拒绝 |
| set_navigation | pan_axes/zoom_axes=none,x,y,both；aspect=independent,equal_units；等比例拒绝单轴zoom |
| get_viewport | 返回四范围、revision与parameter_revision |
| reset_view | 恢复声明视图/导航，不改系数 |
| fit | mode=both（当前完成曲线双轴）、y、annotations；padding为0..1；无数据available=false |
| set_curve_visible | 只接受当前绑定的PlotSeriesId Name，不创建函数 |
| set_annotations | org.cell.plot精确名义Array/Struct/Enum；128项、标签256字节、总32KiB |
| append_trace_point / clear_trace | 通道来自绑定表，4条×2048点；segment非负；lifetime=0持久或至86400秒 |

标记/轨迹expected_parameter_revision>0须匹配当前接受快照；0表示等到本轮完整参数快照确认。
轨迹的同通道连续更新在安全点合并末值，每个实际parameter_revision最多一条；在Run active_time
上设定寿命，最老点超量淘汰。Plot只接分段有限几何，不识别顶点或判别式。

plot.viewport_changed是独立多字段事件：x_min/x_max/y_min/y_max:Number，revision/interaction:Integer，
reason:Name（interaction或resize）。作者必须选择真实Plot目标；它不是原value事件的对象载荷。

将点标注的标签写为 `@drag:vertex 顶点` 可让用户拖动该点。Plot 的
`plot.point_dragged` 事件传递 `id`（String，此处为 `vertex`）和绘图区世界坐标
`x`、`y`（Number）。蓝图处理器决定如何约束坐标、更新变量和重新设置标注。

正式教案的复杂普通函数在高分辨率下曾触发整曲线VM累计保留预算，已根据真实包测试
收紧Host默认点数，保留12MiB和Run全局门禁。本次交互修复在同128次预算下改为
预留细分、按层覆盖区间、视口外曲率估计和保留中点，将误差目标提高到0.3逻辑像素。
质量耗尽由Sampler发布Limited，
不会把VM错误变成数学缺口或只截断后伪报Ready。独立可信Rust Plot仍保留4096默认采样，
BlueprintCurveJob的显式SamplingConfig也不被改写；此处是Player消费层的交互质量策略。

具体基线复现、测试和实际候选见[交互与刻度修复记录](https://github.com/wxohyer/cell/blob/92fdd4a8417a2a6cf4fa816f6df1a68f6a500772/docs/development/plot-interaction-fix.md)。
