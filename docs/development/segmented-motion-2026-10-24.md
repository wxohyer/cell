# Segmented 选中块动画与 Light 轨道修正

用户要求切换选中高亮时具有与 Ant Design 一致的滑动过渡，Light 背景为 RGB245/245/245。
基线 `f1072b009f22086f86c981a63ea1f598251343e7`，分支 `codex/segmented-motion`，开始时干净。
实现与完整自动回归已完成，Native/Web 已检查实际切换与 Light 色值；公开快照晚于300ms，
未取得 Cell 运行中的中间像素，不将终态图冒充动态视觉验收。最终样式差量另记于下文。

## 官方事实与旧缺口

2026-10-24 官网 [Ant Design Segmented](https://ant.design/components/segmented-cn/) 显示6.6.7。
版本化 style 的 thumb transition 为 transform/width 300ms，ease为
`cubic-bezier(0.645,0.045,0.355,1)`；trackBg为#F5F5F5。独立角色在官网通过正常标签点击及
只读 DOM 实际取得水平0→2的中间thumb矩形、起终CSS变量及computed timing，纵向也有
translateY中间值。未将未测的快速反转或resize说成官网已验收。

旧 EUI 按 index 的floor/ceil跨中间项插值，无法保持起终尺寸的直接轨迹。Host setter后立即
render会清dirty，但needs_frame只看active，未观察目标差异，因此可能一直睡眠。
旧首update同时retarget与advance，长idle的旧delta可能直接耗尽动画；mid-flight reduced
motion又会遇到共享Transition同target的早返回。首个非零选中也没有明确mount对齐。

## 本轮修正

核心使用当前可见from／target矩形与单一0..1进度，起终位置／尺寸直接过渡；重定向连续，
新目标首帧不消费此前idle dt。pending几何目标也请求帧，Host render清dirty不吞唤醒。
motion关闭或reduced中途切换显式snap；mount／结构／真实几何变化对齐当前项，同几何
重排帧不重置正在滑动的选中面。逻辑选值和SelectionChanged仍即时且只发一次，动画不发动作。
不改所有控件的共享selection时长，Segmented局部采用Ant的300ms曲线并遵守全局启用／减弱。

默认Light轨道使用现有sRGB helper精确245；直接显式Rust/CSS自定义背景继续拥有所有权。
内置Showcase顶栏与Inspector过滤器移除轨道背景覆盖，沿基础控件默认色，其余字体／尺寸／
选中色等定制保留。滑动中不画非选中项hover背景覆盖thumb。

## 自动与运行证据

生成物统一位于 `/Volumes/App/codex/cell-segmented-motion-2026-10-24/`。
reference保存实际官网中间Rect与版本源，audit保存基线只读审计；测试和computer use使用
用户指定GPT-6.1 Sol低推理。Cargo只复用同bb2b专用target，Rust1.99与锁不变，JOBS2、
TMPDIR在本任务下，--locked --offline --release。

R1冻结5个Rust/CSS路径。新增6个核心回归覆盖水平／纵向直接Rect及300ms、当前可见帧
重定向、非零mount／真实resize／同几何layout、mid-flight reduced、真实Host setter→render
睡眠与paint-only中间mesh，以及Light245／显式样式保留；另有Inspector背景回归。
原motion测试明确先以0delta观察新目标，再推进0.08，保留原中间Rect／Paint／mesh断言；
Showcase原主题往返新增轨道245断言。当前首轮完整EUI／Showcase执行中，结果以原回执追加。

实际Native/Web需独立检查正常切换、主题与默认背景，尝试在公开接口取得实时中间像素；
若快照已经终态，必须保留这个限制，并使用独立UiRuntime时序／render证据，不能混称GUI
已看见动画。组件作者Data topology、值协议、作品保存和Blueprint不在本轮扩展。

## 首轮结果与颜色合同更新

R1 已完成两包编译／测试，原退出码101保留。新动画回归全部通过；三项旧测试仍要求
Light背景等于palette.field，和用户明确指定245冲突。失败位置为builder未样式化主题管理、
core managed主题、外部声明式Host配置换肤测试。R2只将这些默认Light期望改成精确245，
Dark仍检查原field，保留显式样式、身份、几何、动作的全部断言。生产源码与R1相同。

R2冻结9路径，包含7个源码／CSS／测试和2份模块文档；可变开发记录与正式JSON排除。
完整EUI／Showcase已退出0：EUI lib1001通过、7忽略，新增6个动画／颜色回归和1个Inspector
轨道回归均通过；声明式6项、Showcase79通过／1忽略。逐包总数与调用方、wasm、构建及实际
运行后态将以独立回执补齐。测试和帧渲染／GUI证据仍分开，不将自动帧几何当Native录像。

R2完整结果：EUI1226通过／0失败／9忽略，Showcase79通过／0失败／1忽略，
eui_components337与widgets8全部通过。四包wasm release check、fmt、Native release／签名
strict verify通过，9源与锁前后零差。Trunk先因继承NO_COLOR=1解析失败，再因离线找不到
wasm-bindgen0.2.128打包失败；两原始回执保留。仅补本机已有精确工具PATH并unset NO_COLOR
后离线发布成功，没有下载、升级或修改源码依赖。

## 实际运行、颜色与限制

准确R2包 Native 正常启动、Light切换、Medium Daily0→Monthly2成功。点击完成后两张
图返回于851／983ms，均为动画终态，**不计运行中间动画通过**。随后scroll被报告外部
状态变化，额外选值来源不确认，unknown区间排除且不归因人或产品；不重复该输入。
正常super+q后精确PID84515查询为空。Native原始JPEG的三个轨道采样均为245/245/245，
白色thumb采样255/255/255，来源图片和坐标保存在runtime JSON。

准确Web发布包以backend=webgpu成功绘制，Light、Medium0→2、纵向0→2和Host第3项镜像
Monthly／月／下标2且Change0均实际验证。快照在点击完成后321／629ms返回，亦仅终态。
轨道三个采样均245/245/245，thumb JPEG采样254灰并如实注明有损像素差，源码与自动断言
保持精确白色。自有tab1849948937正常关闭，server session86938经Ctrl+C退出0。

主代理复核Native终态与Web镜像原图。快速反向／中途重定向、resize、mid-flight reduced
和真实Host render睡眠通过自动时序／mesh回归验证，没有冒称在GUI逐项实拍；Native发生
unknown之后的纵向／Host镜像未验，Web具备对应后态。Canvas AX只有image，不扩称系统
VoiceOver、浏览器DOM radio、完整IME或其它组件的新验收。

## R3 内置旧示例收尾

复核Web原图发现旧混合导航 `.demo-segment` 也显式覆盖轨道为elevated。R3只移除该CSS
背景来源，保留其选中蓝色、边框与尺寸，令内置示例使用基础Light245；外部显式自定义
背景的API合同不变。其它8个冻结文件完整相同，核心动画与R2一致。
R3 Showcase完整79通过／1忽略；R2 EUI／调用方／wasm／fmt结果保留，最终Native／Trunk
发布及这处颜色差量将单独记录，不覆盖R2原始记录。

R3 Native release、签名strict verify与固定工具PATH的Trunk离线发布均退出0。准确最终包
`verification/Segmented Motion QA R3.app` 签名后二进制 SHA
`77f90cf5240f2b33f37d5e48b95a6b8475965f034d448b4d109778a504b94d60`，
主代理复算并核对实际Web三文件与9源，全部一致。
Native准确新PID86207的Light主轨道采样(1220,1640)为245/245/245、默认thumb
(1130,1630)为255白；未为旧示例追加不稳定滚动。正常Quit后精确PID为空。
Web以backend=webgpu成功绘制，主轨道(620,787)及旧混合轨道三个采样均为245/245/245，
实际Code→Events切换成功，自定义选中蓝保留。自有tab1849948941正常关闭，server49337
经Ctrl+C退出0。主代理复核最终原图后，接受R2时序／功能证据与R3仅CSS颜色差量；不声称
R3重跑了所有EUI测试或取得了实际动画中间帧。

源码、所有测试／构建门、环境原错、官网中间Rect、实际色值和GUI限制见
[机器可读回执](evidence/segmented-motion-2026-10-24.json)。测试与computer use均由
GPT-6.1 Sol低推理角色独立执行；全部可控生成物保存在本任务目录，旧包与原记录保留。
