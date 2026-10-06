# RT3k 独立辐射校准与捕获单位更正

2026-10-06，基线 `4d56aa80`，Apple M4 / Metal。采用解析积分、已知自发光与精确像素覆盖
作为本段验收依据。DropMesh 提供材质表现、细节和交互的外部视觉参考；自身正确性与是否优于
参考应分别取得证据，本段不以两张 PNG 的亮度差决定缩放 Cell 光照。

## 三项实际 GPU 校准

[生产 Job 测试](../../../../render/tests/pathtrace_radiometry.rs)调用实际准备、积分、读回与CPU
显示转换；不读取外部参考图，不调用另一份生产 shader。运行日志见[辐射校准](radiometry.txt)。

1. 正交正面自发光面：0、1/1024、1/512、1/32、1/8、.5、1、2、16，RGB按1/.5/.25组成。
   两种采样档、16SPP，HDR与输入逐位一致；EV -1/0/+1 的 LinearClamp RGBA8 与独立f64
   sRGB oracle一致，包含非零线性趾段和转折两侧。这检查CPU显示转换，不单独证明屏幕／ICC。
2. 单位辐亮度矩形，半宽／半高／高度均1：独立积分
   `E = integral h²/(h²+x²+z²)² dx dz = 1.740839502734206`，白Lambert输出
   `E/π = 0.554126423979572`。16²、256SPP、8seed；解析灯和等价两发光三角形分别校准。
3. 64²正交相机中的像素对齐方片：两种采样档均逐像素落在 `[16,48)²`，面积1024、
   像素索引质心 `[31.5,31.5]`。这不能解释外部渲染器的半像素差，也不外推透视或任意边缘。

| 直接白Lambert响应 | 解析期望 | 8seed均值 | seed均值的SEM |
| --- | --- | --- | --- |
| 解析矩形灯 | .5541264240 | .5542589667 | .0005177295 |
| 两个发光三角形 | .5541264240 | .5538626422 | .0005549402 |

接收面足迹 Lipschitz 预算约 .0001137723，加浮点预算 .00005，再加6SEM作为有限样本验收阈值；
另外限制SEM<.002，避免高方差自行放宽容差。此阈值不代表严格概率保证。每seed观测保留在日志。
两类灯均通过；receiver D=0、C=1。尚未覆盖彩光、双面、D>0绝对积分、多次反弹/MIS或一般
平滑着色法线的输运。已有对齐白炉也不能替代 shading-normal 能量合同。

## 阴影捕获单位

U/D 的实际权重为 `Y(L)*cos/(π*pdf)`，因此是单位反照率 Lambert 出射辐亮度的
Rec.709加权标量 `Y(E)/π`，按全部primary样本平均，未除以receiver coverage。旧说明中的
irradiance误名已纠正，不能将它解释成lux或经过SI标定的数值。

新的 `cell.render_numeric_capture` metadata 使用 **schema version 2**：通道为
`unoccluded_lambert_luma_mean`、`blocked_lambert_luma_mean`、`receiver_coverage_mean`，
新增权重与归一化说明。NPY文件名、dtype、形状、计算数值、阴影合成及预算不变；不是作者格式迁移。
历史JSON保留，RT2f说明添加勘误。旧RT3h八份metadata均无receiver payload；RT3j夹具也未启用receiver。

[捕获CPU测试](capture.txt)10项通过，包含 present=true、精确版本／通道、全部UDC字节、SHA、
预算与非法数据拒绝。Native两个二进制[构建通过](build.txt)。修改WGSL单位注释会改变文本摘要，
旧严格快照因此可能拒绝；本段出图从明确参数重新创建快照，没有篡改旧摘要绕过验证。

## 当前版本共用材质球

与[先前实际 DropMesh 对照](../pathtrace-rt3h-2026-10-06/README.md)使用同一GLB、来源camera7、
512²、270SPP、黑HDR、三块模型发光面、5反弹、无额外舞台／灯。Cell保持counter seed81、
默认normal/mask过滤、LinearClamp和EV0。Raw与OIDN分别出图，NPY/配方/逐文件SHA另存本机
`target/qa/rt3k/`；本目录归档原始PNG、元数据、配方和[全部命令](output-runs.json)。
DropMesh图是前次实际导出，未再次操控用户浏览器；外部传递曲线与OIDN实现等价性尚未证实。

与M26同参数Cell输出比较：Raw PNG逐字节相同，HDR最大绝对差1.1921e-7；OIDN PNG仅3个
像素变化、最大1个码值，alpha逐位相同。因此这张无贴图Opaque材质球未取得可见画质提升，
本段保留它作为稳定基线。实际receiver另以64²16SPP出图，U/D/C均有非零值，v2通道和全部
payload SHA通过；其PNG、配方与所有NPY严格回放逐字节一致，见[最终检查](final-checks.json)。

| DropMesh先前270SPP导出 | 当前Cell 270SPP |
| --- | --- |
| ![DropMesh raw](../pathtrace-rt3h-2026-10-06/source-camera-common-270-raw-linear.png) | ![Cell raw](common-raw.png) |
| ![DropMesh filtered](../pathtrace-rt3h-2026-10-06/source-camera-common-270-denoised-linear.png) | ![Cell filtered](common-oidn.png) |

同场景亮度差仍不能单独归因BSDF错误或作为质量分数。UI累计时间和本机wall均非GPU时间，
未做速度排名。当前改进有明确遮罩正确性证据；真实模型细节／运动、一般平滑法线和收敛仍需验收。
RT3及RT4–RT9尚未全部完成，新过滤控件的实际Native视觉和Cell Web仍未验证。
