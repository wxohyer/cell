# Plot交互连续性、采样质量与刻度位置

2026-10-21，基线`2d930dc8`，分支`codex/eui-plot`。测试/Computer Use使用GPT-6.1 sol / low。
生成物统一在`/Volumes/App/codex/cell-plot/interaction-fix/`，本记录区分源码、无窗口和实际显示证据。

## 根因与修复边界

Player原来在任何ordinary task或queued event尚未静止时，取消数值任务、清空全部几何；
视图/参数/像素变化时又清空。独立Plot的restart也先清空。持续输入因此反复出现空白。
修订后将上一份完整几何作为明确标注“更新中（上次结果）”的展示缓存；
新代只有完整且仍属最新参数/视图时才原子替换。缓存不是参数/视图或作品权威。
普通handler期间收取已有可靠结果而不取消所有工作，也不冻结半写参数；无关handler结束恢复
原状态，参数确实改变时再淘汰旧代。错误、明确空定义域、删除和停止不展示已失效的缓存。
注解在刷新期间与旧完整曲线一起保留，不能让新顶点标记抢先覆盖上次图像。

第二个原因是Host128次采样里，旧seed最多占64次，细分又深度优先消耗左侧预算。
基线回归用x[-40,40]/y[-8,8]的x²，全部已确认段只在约[-40,-34.76]，可见段为0。
即使数学曲线在视口内，也因预算没有到达中间区间而全空。
本次保持128次/100000步/12MiB和Run原有准入限制，改为小预算预留细分、按层覆盖区间、
同侧视口外三点曲率估计，防止把预算全耗在不可见一侧，同时保护窄顶点转折。
已经求值的中点作为真实几何保留；默认误差从独立0.75/Host1.5提高到0.3逻辑像素弦法向误差。
极陡但无中点残差的直线不误判为跳变；子像素区间仍有持续纵向残差时继续断段，
倒数、对数和step不靠样条跨间断插值。有限黑盒采样仍不能证明任意高频函数无遗漏。

已有绘制路径采用与连线同类的draw_polyline_aa；本轮提高真实几何质量，并对裁剪相接点使用
0.01逻辑像素容差，避免微小浮点差将连续笔画拆成重复AA端帽。没有引入第三方绘图库。

## 刻度属性

Plot新增`tick-placement="frame|axes"`，默认frame兼容旧作品。
公共Rust接口为`PlotTickPlacement`和`set_tick_placement`；只使绘制失效，不改配置或重采样。
axes沿x/y轴，原点在视口外时锚在最近绘图区边缘，内部原点只标一次0。
属性进入同一注册表、作者验证、发行属性、Inspector“刻度位置”下拉框与正式Project Command，
非法枚举整次拒绝。Showcase两个按钮可对照；没有新增Plot对Player/Blueprint/Project的依赖。

## 源码与自动化

冻结tree`52a6db6d0d1d8b832f60a02f6474c4e66e406eb6`，精确源码`source-final`，
15项初始修改源码与9项LFS实体hash见`candidate-source.json`。
最终r3生产/测试补充见`candidate-source-r3.json`：空定义域清旧缓存、视口外跳变保留fit点但不连边、
零长度边不绘制及原点刻度避开纵轴；之后文档补充不改变生产输入。
原始失败日志保留：`math-baseline.log`复现可见段0，`widget-baseline.log`复现导航先清空。
旧256wave测试的二次函数因新视口外优化更早完成，测试改用视口内高频sin，继续保留256/1024
预算断言；没有放宽上限。steep affine测试首写误把clip归一化结果当世界坐标，原失败保留后修正。

当前源码回归已通过：math完整首轮122，最终采样定向14、Widget全333及最终Plot9/retain/tick/domain3、
Player库32/Host3/采样7、
Editor正式属性Command/codec冷重建1、正式r11 Native教案12。
新增覆盖宽平移可见段、窄顶点两分支、exp弦误差、极陡仿射线、连续导航缓存/最新原子替换、
普通handler不清图、4个旧结果取消后资源返还并准入4个最新job，以及tick合法/非法和不触发求值。

CPU测量在同Debug无窗口范围有波动：首轮P95=49.075458ms，复验58.2345ms；
最终r3无构建并发一轮P50=56.135708ms、P95=61.674625ms，GUI/CUA仍活动，不声称机器独占。
单次drive最多924步、87/95/97次求值；见native-benchmark*.json与logs/r3-benchmark-no-build.json。
构建并发时另有P95约282ms，原日志保留，不混为独占性能。
不能用一轮较快结果宣称稳定达到50ms建议，也没有GPU呈现或RSS结论。

## 精确构建与实际验收

r3精确源码已完成官方Native Runtime/Editor和独立Showcase构建、Web两个dist构建；
四产品check与shared wasm通过，三Native严格签名验证通过。
最终hash见`logs/final-r3-artifact-hashes.json`，签名日志`logs/final-r3-signatures.log`。
实际Native/Web及Inspector保存验收已完成，详情见下文；编译与实际显示分别记账。
构建完成后的最终rustfmt只改变math/src/plot.rs和Plot paint.rs的空白换行；
实际构建快照保留不动，双SHA及去空白逐字节一致校验见logs/final-rustfmt-supplement.json。
主代理已审阅该差异，仅3处语句展开为标准多行格式，无逻辑/字符串/预算变化。


## 实际运行与视觉结果

两名GPT-6.1 sol / low代理先后验收，主代理复核了原始截图。旧r11基线可见顶点折线较粗，
工具drag只在动作结束后截图，未抓到中间空帧；不会用这一限制否定用户反馈。
闪烁的清图路径与可见段0已由源码和失败回归直接证明；修订后逐帧逻辑断言保留上一完整几何。

最终r3 Native冷开后连续多次拖动a、滚轮放大/缩小和平移，终态曲线可见、顶点较旧基线圆滑。
实际输入x[-40,40]/y[-8,8]，可见区中间曲线完整，未再得到基线的全空结果。
Native Showcase“刻度在坐标轴/刻度在边框”两按钮实切；两张同视图截图里，
数字分别沿内部坐标轴/绘图区左下边，曲线与视口不改变。原点出视口时还有可读刻度的截图。
主代理已查看宽视口曲线、axes/frame对照。

最终Web运行器8782加载同源Parabola-r11.cellapp并开始运行（发行数据相同，运行器已重建）。
实际把a从1拖至2.2，滚轮缩放并平移，终态曲线和范围更新。
切通用函数画廊并在前台等待15秒，五曲线均有线：ln只绘正域，倒数零点处缺口、step无竖线。
ln/倒数/step保持真实“采样受限”标记；等待15秒是验收窗口，不是响应耗时测量。
主代理已查看最终Web五图，未将工具多次往返16–24秒的耗时当作应用性能。

正式Editor独立副本为lesson/Plot-options.cell，原r11作品未修改。
启动初期官方pending=true，worker采样停在系统open，主线程仍正常事件loop；随后同进程恢复
pending=false/write=true，没有看到权限sheet或锁屏证据，未修改权限/源码猜测原因。
残留文件菜单曾使截图unavailable；用该菜单明确公开的Cancel accessibility action回到主窗口。
这段诊断与失败工具调用保留，不能算成作品修改成功或断言产品死锁。
随后在Main选函数曲线→控件配置与外观→刻度位置，枚举实有“Plot边框/坐标轴”。
选择坐标轴，等待正式命令完成，点击保存界面，关闭Main，从Project重开并重选Plot，
AX仍为坐标轴且x-min保持-6。未通过shell改作者数据。主代理已查看该实际截图。

本轮两段原始CUA操作/AX与25张截图归档于logs/computer-use.json和screenshots/computer-use，
包含基线、r2探索、最终r3、工具诊断和失败调用；不把67次操作全部写成成功用例。
实际操作截图证明终态，逐帧无清图/过时结果不覆盖由自动化断言证明；没有GPU逐帧录像结论。

最终Native包：native/Cell Plot Interaction Lesson.app、native/Cell Plot Interaction Editor.app、
native/Cell Plot Interaction Showcase.app；Web运行器8782、Web Showcase8783。
代码保持Plot独立，新增属性只为展示，不引入业务状态读取或第三方依赖。


正式Saved来源只读CLI document query已通过schema/adapter验证，dirty=false、project revision5。
对原r11完整Main文件递归比较，唯一正文变化为
`/nodes/45/content/attributes/tick-placement = axes`；x-min仍-6，其余边界/函数绑定未变。
保存Main的SHA-256为`ef25b769b4347067ba80ccb2e13711bf493135d10b90575f2f6c3e86c25ff2bd`。
证据见logs/editor-saved-domain-query.json、logs/editor-saved-semantic-diff.json。
最初只读query包含大量蓝图分页，未把截断输出当权威完整Diff；完整文件比较给出上述唯一变化。
旧example inspect的p5路径保护失败原文保留，本轮没有放宽保护，改用正式CLI只读入口。

本轮三项需求的源码回归、实际Native/Web和属性保存验证已完成，最终文档/格式/依赖/diff门禁
通过后同一提交交付。采样预算与明确Limited仍保留；错误或无定义域不伪造曲线。
