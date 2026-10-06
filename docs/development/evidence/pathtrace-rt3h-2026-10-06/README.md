# RT3h 显示合同与带元数据的数值捕获

2026-10-06，基线`4b05a380`，Apple M4／Metal。此段改变显示与Host QA输出，积分、BSDF、
采样地址、作者材质和源文件未修改。RT3其它验收及RT4–RT9继续。

## 实现

CPU PNG、光追resolve、光栅HDR显示共用`render::display`的CPU／WGSL实现。
严格`RecipeOutput.display_profile`必填，提供`narkowicz-fit-srgb-v1`和`linear-clamp-srgb-v1`；
GUI显示“高光压缩／线性检查”，CLI使用`--display-profile`。默认普通值保持原拟合运算顺序。
极大HDR改用等价倒数表达式，避免二次多项式溢出后`inf/inf`变黑。

EV统一[-20,20]，光栅gain上限相应为1048576；输出变化复用Raw及已过滤前景。
GPU输出显示线性预乘RGB，sRGB目标编码一次；CPU PNG为直alpha，receiver独立合成。
原始非有限像素／EV先拒绝，helper的NaN防御不是合法输入策略。诊断图绕过辐射曲线与曝光。
当前RGB按linear sRGB解释，未进行ICC／OCIO适配；不是完整ACES配置，也不宣称匹配DropMesh。
DisplayUniform复用reserved分量，无新增GPU大数组或binding；Renderer／resolve摘要更新，旧快照拒绝。

NPY包含beauty、原始guide、可选receiver及`<u4`实际样本计数。Host附完整有内容限定的配方与
逐payload SHA，最后发布metadata；失败目录没有完成manifest，不能混代或复用目录。
64KiB固定工作预留、16KiB manifest上限、流式SHA／NPY，无整图编码副本。
Raw／OIDN／诊断含义、实际min/max/mean SPP、显示参数和处理顺序明确；SDK版本没有runtime
attestation，存null。meta中的display／EV不应用到NPY。

## 自动验证与回放

- 参数6项；render默认feature-off库144项通过，15项GPU用例仍ignored，不计入通过。
- 共享曲线2项，其中288组RGB／profile／9档EV的真实Metal与CPU对照；CPU普通区间逐bit保持旧公式。
- TraceImage4项、真实resolve合成新1项及完整Job17项通过；五种背景、透明receiver、极大有限HDR、
  EV边界、两曲线覆盖。重新resolve不重启采样、不退休当前过滤前景。
- 实际光栅emissive Blend回读1项通过，两曲线×EV -20/0/20；alpha保留，源block不重新读取。
- 生产shader验证1项包含新增的共享光栅tonemap装配；Arena普通97项、显式Native GPU5项通过。
- 共用GLB512²260SPP四次运行：两曲线的HDR／guides／samples逐字节相同，严格回放PNG及配方相同。
  OIDN开启的Raw也完全相同，过滤改变beauty、保持alpha与原始guides／samples。
- 实际GUI导出Rover256²64SPP、独立随机、线性检查、OIDN关闭；CLI回放PNG与重导出JSON逐字节相同。
  见[回放摘要](native-replay-parity.json)及[实际导出](native-linear-export.png)。
- Native构建、Arena wasm编译、核心wasm lib及受影响shader／material测试目标编译通过；没有Cell浏览器运行。

保留原始失败：首次访问CameraUniform私有字段、两次panic闭包泛型未限定、光栅fixture作者f64
未cast为f32；修正后通过。GUI Select初版空Option加默认value导致23项构造失败，正式选项补齐后97项通过。
广域`render --target wasm32 --tests`被既有atlas.rs／vector.rs两处Native pollster测试阻断；
未更改这两个模块，改用受影响生产lib／integration目标的[明确检查](core-wasm-scoped.txt)，保留
[广域原始错误](core-wasm.txt)。窄范围通过不表示广域通过。

## DropMesh 实际对照

共用输入及相机／三个标准glTF发光面沿用[RT3e配方](../pathtrace-rt3e-2026-10-06/common-fixture.json)。
Chrome用户已拖入的模型无需重新导入。本轮重新应用源相机，再明确恢复512²，5次反弹，
ThreePoint灯与无缝背景隐藏，解析灯模式下HDR照明关闭，gain／contrast／saturation=1，DOF关闭，Bloom=0。
选择Linear，OIDN关闭后用新的270SPP目标增加实际样本；然后开启WGSL（自动）Clean Aux Large导出派生图。
Cell使用同GLB／camera node7／黑HDR／无额外灯／无stage／seed81／counter／270SPP。

| Linear显示 | DropMesh | Cell |
| --- | --- | --- |
| OIDN关闭 | ![DropMesh](source-camera-common-270-raw-linear.png) | ![Cell](linear-270.png) |
| OIDN开启 | ![DropMesh filtered](source-camera-common-270-denoised-linear.png) | ![Cell filtered](linear-270-oidn.png) |

原始PNG未移位、重采样或改颜色。[统计](aligned-comparison-observations.json)：raw coverage面积
53003.435／53004.310，质心DropMesh(256.003,272.666)／Cell(255.501,273.172)，mask IoU .99016。
约半像素偏移仍未归因。coverage加权PNG code luma为.16779／.22529；这是显示观测，**不是HDR
能量比、BSDF偏差或画质评分**。Cell在这组显示中更亮、颗粒更明显，两边过滤均降低颗粒。
DropMesh尚无线性HDR导出／当前transfer源码证据，Linear名称不足以证明与Cell curve完全相同。
降噪模式也不同：DropMesh WGSL Clean Aux Large，Cell官方Native OIDN CPU High、aux关闭。
DropMesh滤后38390个RGB像素变化，297个alpha像素变化、最大4/255；Cell alpha逐字节不变。
此512²单seed对照不证明细纹理、运动闪烁、物理偏差或普遍降噪优劣。

本轮排除两类错误对照：最初相机名称保留，但实际轮廓面积55634、重心(252.117,286.959)，
明显不同；重新选源相机后才回到固定构图。一次260SPP、OIDN开关关闭的导出SHA又与首轮
已过滤PNG完全相同，不能称为新的Raw；不据此猜测缓存实现。新270SPP的Off／On像素实际不同。
[排除记录](aligned-comparison-observations.json)保留理由。只看选项标签／已完成状态不足以验收。

DropMesh 260→270时UI时间.9s只对应续采样，开启OIDN后的2:36还含空闲；Cell GUI导出后
时间也由初次4.2s增至161.2s。均不作GPU耗时或性能倍率。CLI是CPU+GPU+readback总wall，
其它进程负载未隔离，RT4需要独立计时与重复测量。
测试结束恢复DropMesh额外灯／无缝背景、ACES、260SPP、OIDN，源相机保持重新应用的固定姿态。
[页面完成证据](source-camera-linear-270-ui.png)及[恢复状态](final-restored-ui.png)分别保留。

## 窗口与其它限制

Native实际选择／导出／CLI回放已验证。导出后尝试分屏，AX状态更新，但截图仍是旧单窗；
随后检测到用户正在改分辨率／SPP／OIDN与视图，保留用户设置，没有继续操控或关闭该窗口。
因此本轮不把该次分屏／重新切曲线计为视觉通过。Host UI准备重试与occluded/suspended均是
待日志确认的候选，未按猜测修改eui_winit。CPU状态、GPU测试、PNG回放、当前屏幕呈现分开报告。

[capture记录](capture-records/local-origins.json)只归档manifest；完整NPY留在列出的本机QA目录。
它们是有界派生QA数据，不是Cell作者文档。Cell Web、Windows／Linux、正式Scene编辑与项目
保存重开仍未由本轮证明；Mask coverage／normal方差、secondary footprint及RT4–RT9继续。
