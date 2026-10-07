# RT4h：原生四／八槽切换与实际回放

日期2026-10-07，源码基线`c4a09af2`加本段工作台改动。设备Apple M4／Metal。
本段只改变Arena临时预览，不改变Project作者数据或正式材质格式。

## 实现与回滚范围

输出页新增Compact4／Extended8选择。当前Device不足8槽时禁用Extended8；语义处理入口也
拒绝伪造选择。来源／材质尚待应用时拒绝切换。候选共享现有PreparedScene及DeviceResources，
不重新导入、转换或构建BVH；旧作业与候选同时占用预算，候选准入、构造或材质配置失败时
保持旧作业、accepted ABI、图像、采样时钟、代际和导出状态。全部Result成功才替换作业。
新作业沿用采样、暂停、batch、材质代际与覆盖，重置SPP／采样计时、退休旧降噪与待导出请求。

新首张完整图注册前保留旧外部图像；状态分别说明作业ABI与仍显示的ABI。
实际外部图像Arc变化后才标记新ABI已显示，避免Split等待光栅时提前换标签。
未来异步GPU验证／device loss继续采用原失败路径，不属于此次Result事务回滚。
配方在UI线程捕获实际作业ABI，worker冻结该值，不受稍后控件变化影响。

## 测试与编译

- [controller CPU](controller-cpu.log)：2项通过；actualDevice资格、缺少设备／非法请求／同值
  选择不改变已接受状态。2项硬件用例按默认门禁忽略。
- [controller actual GPU](controller-gpu.log)：2项通过。exact4设备拒8；exact8但consumer
  预算已满时保留旧作业并退回选择；非法材质覆盖使候选失败并退还预算；成功8共享准备来源／
  设备；冻结8配方后往返4仍得到8配方。手动模拟已注册画面，完成tracer不提前标记外部图像。
- [Arena回归](arena-final.log)：114通过、7项硬件用例忽略；其中上述2项已另行实际运行。
- [原生构建](native-build.log)、[Arena wasm](wasm-final.log)、[格式与文档检查](checks.log)
  分别记录。编译不等于浏览器GPU运行。

## 实际窗口与GUI→CLI

实际应用包身份见[native identity](native-identity.json)，生成物路径
`/Volumes/App/codex/Cell-raytrace-qa/rt4h/Cell-Raytrace-ABI.app`。
通过Computer Use操作真实原生窗口，材质球、768²、64SPP、Counter、6反弹、Raw。

1. 初始Compact4，选择Extended8后重置SPP并完成；[Trace画面](native-extended-complete.png)
   与[可访问性状态](native-extended-complete.txt)记录实际作业8、64/64、原生窗口。
2. 通过SavePanel保存[实际PNG](native-extended8.png)及[实际作业快照](native-extended8-recipe.json)。
3. 冻结的M39 headless用该配方严格回放：[日志](cli-replay.log)、[性能及实际布局](cli-extended8-performance.json)。
   [逐字节证明](gui-replay-proof.json)确认PNG和[回放配方](cli-extended8-recipe.json)相同；
   输出768²／64SPP，request_source=strict-recipe、resolved=extended8。不是屏幕截取与PNG比较。
4. 改同镜头Split，8→4→8；[四槽分屏](native-compact-split.png)及[八槽分屏](native-extended-split.png)
   均完成64SPP，左光栅近似／右光追。对应[四槽状态](native-compact-split.txt)、
   [八槽状态](native-extended-split.txt)记录实际ABI。两模式复用已发布来源与镜头。

截图的64SPP Raw仍有采样噪声，不是最终降噪画质验收。真实窗口的首帧等待瞬态未被捕获，
由controller断言覆盖；没有输入p95、纯GPU时间或跨设备性能结论。
GUI采样计时受工作台、分屏和Host调度影响，不能直接与M39固定CLI性能矩阵比较。

导出第一次短暂无法获得AX窗口；进程采样显示SavePanel初始化、OIDN动态库探测及文件系统
操作等待。之后窗口自行恢复，PNG／配方均保存成功。原始`export-sample.txt`、
`export-system.log`保留在生成目录；没有确认崩溃或永久死锁，不据此改可疑源码。

## 继续范围

没有变更积分／滤波／canonical payload或默认Compact4。未实现时域复用、ReSTIR或实例refit。
RT3剩余、RT4属性压缩／refit／调度、RT5–RT9及真实Cell WebGPU仍继续。
