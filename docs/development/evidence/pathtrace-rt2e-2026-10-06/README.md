# RT2e 接地投影与透明阴影

基线 `1aaa6c11`。当前先完成接地天空盒；透明shadow catcher继续实施，不能据此标记RT2完成。

## 接地天空盒

共享纯参数 `GroundedBackground` 使用明确的 `dome-plane-v1`：单位半径空间求球出口，
与水平地面取最近命中，再将命中点转为环境方向。捕获高度必须正且小于半径；参数有限、
半径≥1e-12、各坐标绝对值≤1e18。相机在穹顶外或地面下时回退原方向。它不生成真实地面，
没有碰撞／遮挡，也不提供阴影。穹顶与平面交接处是明确的折面，不采用DropMesh圆滑过渡。

正式光栅背景pass与Trace primary miss共用一份WGSL；secondary ray和NEE保留原HDR方向。
两侧使用相同near-plane射线起点，含正交偏移。参数随当前camera rebase frame保存；回放用
f64原点差重定位，CLI重导出保留实际帧。Split只使用已发布帧的settings。

Native环境页增加开关及5项数字参数；新模型按bounds拟合初值，同来源舞台／灯组重载保持
自定义参数并在必要时rebase。关闭后保留本次会话的参数。它是临时预览，未写Project作品。
CLI新增 `--grounded height,radius,ground_y,center_x,center_z`，所有坐标为准备后的相对世界坐标；
也可直接从完整快照回放。背景选为环境时才可见，纯色／透明／diagnostic保留原输出含义。

### 编译、回归与实际运行

[命令与原始结果](grounded-results.json)包含7项共享参数、72项Arena CPU（4项硬件用例ignored）、22项正式GPU及后续两种投影／光栅追加回归、Native/default all-targets及两项wasm编译门禁。
实际Trace回归分别运行透视／正交：背景隐藏时全部beauty／coverage、albedo、normal相同；
可见渐变环境改变beauty，guides及samples不变；旧帧metadata保持原settings直至新帧发布。
光栅实际回归验证可见背景改变、opaque模型反射不变、隐藏背景全图相同，GPU scope为空。

[禁用后的固定seed](grounded-equivalence.json)三组12份PNG／NPY与RT2d逐字节一致，3份新快照
重导出一致。[启用Rover/HDR](grounded-enabled.json)四份图像和配方重放一致；源模型与HDR只读。
该图为16SPP、未降噪的固定seed运行，不是RT3画质验收或工作台截图。

![实际Metal Rover，16SPP，启用接地环境背景](grounded-rover-16spp.png)

初次参数测试宏内负号缺空格导致编译失败；新控制的bounds API及借用错误已修正。
初次光栅fixture把球投影到与原方向相同的内置环境常量区域，像素差断言失败；改为天空区域
后通过。生产算法没有为通过该断言更改。原始失败全部保留，不当作成功证据。默认all-targets与Arena wasm曾因NoSpace失败；仅迁移本轮4个测试可执行文件（校验摘要）后仍不足，随后将新检查target放到/private/tmp并复用已由本任务创建的Native debug，重跑通过，未迁移用户源码或既有缓存。

Native GUI仍受桌面锁屏限制；没有浏览器运行验收。单位球计算避免radius²溢出，极端坐标与
几乎退化的高度比仍仅有有限性与回退合同，未量化极端视觉精度。当前新增两vec4 uniform，
继续使用4 storage ABI；尺寸由正式layout计费，不增Pixel或readback数组。
