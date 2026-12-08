# 蓝图 Timeline：设计与验收

## 参考与取舍

UE 把播放控制和关键帧轨道放在同一个 Timeline 组件中；轨道会映射为输出，播放期间发出 Update，非循环自然结束时发出 Finished。参见 [Epic：时间轴节点](https://dev.epicgames.com/documentation/unreal-engine/timelines-nodes-in-unreal-engine?lang=zh-CN) 与 [Epic：Editing Timelines](https://dev.epicgames.com/documentation/en-us/unreal-engine/editing-timelines-in-unreal-engine)。

Cell 首个可用切片先把**时间输入、曲线数据和取样**接通。对于四冲程课件，活塞、阀门和可视效果需要从同一曲轴角取样；节点不应从墙钟自行推进或在拖动时重播下游副作用。第一阶段为单 Float 轨、线性插值，`Time (s)` 输入可由宿主时间、课件变量或拖动控件驱动，`Value` 输出可接现有属性命令。播放／倒放的方向由调用者所传 Time 决定。首尾夹紧；Loop 模式按时长取模。不是 UE 的自主播放组件。

## 分层

1. 作者层：Timeline 是正式节点模板，固定的时间输入和 Float 输出不随关键帧变化，原 Pin 身份和连线保持不变。第一版沿用 NodeProperty 文本值通道，严格校验有界的版本化曲线格式。所有编辑仍经 Blueprint 属性命令、ProjectSession 和现有撤销／重做，不产生第二份可写曲线状态。
2. 编译与运行：编译阶段把作者文本解码成不可变数据；运行 VM 只读取数值时间并取样，不读 UI、不解析作者文本、不分配播放状态。运行包编码也需保留关键帧。
3. 编辑器：双击节点打开独立的画布内编辑面板；显示关键帧、时间刻度和预览位置，修改使用本地草稿，确认提交一次，取消不提交。
4. 后续独立扩展：多轨动态 Pin、插值切线、事件轨道，以及每实例拥有的 Play／Stop／Reverse 生命周期与 Update／Finished。不要用 Editor 帧循环假装这些行为已经实现。

## 验收

- 节点库搜 `Timeline` 或 `时间轴`，添加后接入数值时间，验证在起点、两帧中间、终点及越界的输出。
- 双击节点，编辑关键帧并检查预览；取消无历史，确认后保存、重开，撤销和重做保持 Pin／连线及曲线。
- 验证乱序、重复时间、超长和非有限数值会拒绝；作者格式和运行包各自往返。
- 在正放、倒放、重复定位到同一时间时，输出一致。运行包验证与 GUI 手工验证分别记录。
