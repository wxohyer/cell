# RT2c 正式外部 HDR IBL 入口

基线 `ff083ca1`，Apple M4／Metal。此段只提供正式光栅能力，工作台接线仍在推进。

[命令和原始结果](environment-results.json) 包含 6 项 CPU 与 10 项实际 Metal 材质回归。
外部常量 HDR 测试检查不画背景仍照亮材质、相同内容跨 consumer 只上传一次、剩余额度
不足 defer、整帧不足拒绝、非法参数保留旧图、自定义→内置→另一环境→None 及缓存回收。
读回提交通过 renderer/view 的 FramePins；没有把仅创建 shader 当作像素验收。

CPU 覆盖完整 packed 长度、常量 HDR、内容 key、方向／接缝／极点、预算与取消；独立
审查发现低亮度值被旧 half 转换归零，修正后整套 mip/diffuse 保留 half 子正规数。
输入最高 60000，超出显式 Unsupported；不会隐式截断高亮。原内置转换保持原样。

第一次方向测试因 signed-zero 接缝的浮点差约 2e-6 失败，改用 1e-5 容差；第一次 GPU
清缓存断言失败，发现原回归 helper 用未跟踪提交、未消费 view.pending leases，按正式
renderer/view FramePins 路径提交后通过。没有删除这两条被验证的断言。

render Native check、wasm check 通过。wasm 是编译证据；没有浏览器运行，尚无 Native
分屏交互或实际 EXR 在光栅模式的验收。RT2b 的 EXR 证据属于路径追踪。固定 cube、有限
采样和 split-sum 用于实时近似，不宣称与路径追踪同像素。作者资源和来源文件均未修改。

## 保留规范导入与正式冷上传

基线 `6230ce09`。[命令／结果](canonical-results.json) 保存22项 Arena CPU、1项显式
Metal冷上传及Native／wasm编译。CPU断言Model借用／owner指针一致、geometry／UV／纹理
RGBA保真、材质所有binding均有mip proof（包括AO）和Existing重组Arc复用。GPU使用
带1像素PNG的自有GLB，通过正式begin_streamed_models、CPU预算、共享upload pump和
renderer/view FramePins提交，验证中心128/64/32/255、透明角0；未只检查管线创建。

[同版对照](canonical-equivalence.json) 记录三例同seed的完整命令、stdout/stderr和SHA。
12/12文件与RT2b当前输出逐字节相同；这是CPU数据接入等价，不是性能或画质结论。
原PNG／NPY仍在ignored captures，来源模型／HDR不分发。

payload_bytes只包含唯一canonical blocks＋verified allocations，上限384 MiB，解码
另限128 MiB。Trace Vec复制、PreparedScene、冻结输入、规范元数据和旧快照不在其中，
尚不能宣称统一峰值内存准入。舞台共同派生、灯光／相机一致及Native模式接线仍未验收。

## 共享灯组与相机

基线 `032ad927`。[命令／原始结果](lights-camera-results.json) 记录7项CPU、12项Metal
材质（含2项新回归）及6项Metal灯光／阴影回归；render wasm和Arena all-targets编译。
新灯组不创建作者身份，16个Spot的积分强度对应radiance×面积；反面不照亮模型，
五面light-box使用80槽。有效方向光使用原主方向阴影，矩形组无隐藏方向补光。退化
方向候选在prepare时失败，旧画面和灯组保留。

共享相机GPU测试使用同一大世界f64原点、source aspect和64²目标；两后端透视／正交
coverage对照允许边缘AA差异，near/far排除几何时均全透明。派生near/far明确返回并
同时传给两后端；原CLI尚未采用新policy。本轮不比较两后端RGB或帧率，不是Native
分屏交互验收。既有HDR／材质／阴影回归均通过；没有浏览器GPU运行或shader更改。

独立只读审查发现Punctual的有限零方向矩阵可被接受，已修正并补CPU/GPU回归。第一次
透明相机回读触发原thumbnail helper的不透明断言，改为对不透明clear仍严格检查；
没有放宽既有不透明缩略图用例。舞台共同派生、CPU峰值和工作台接线继续推进。

## 舞台分配估算入口

基线`4bb3cabf`。[命令／原始结果](stage-estimate-results.json)记录4项CPU配方、2项Arena
composition和cell_3d wasm编译。所有预设以及无直墙cyclorama、极小radius halo的
estimated counts与生成一致，retained字节覆盖实际Vec capacity。专用Builder提前
可失败预留；标准构件移出独占Arc，估算保守计入共享复制分支。

本段只对逻辑geometry heap数组和有限临时数组估算；不包含Host旧／新预览、来源、
canonical encoding/proof或RSS。尚未接入整作业CPU准入；没有重复GPU或GUI验收。

## 正式Pathtrace准备估算

基线`2e9e3d6c`。[命令／原始结果](memory-results.json)包含7项CPU准备、5项实际
Metal Job、1项shader回归及Native/wasm构建。[固定seed输出](memory-equivalence.json)
的三例12/12文件与上一RT2c capture逐字节一致；不是性能对照。

CPU断言覆盖共享mesh、发光实例（双面不重复计数）、sRGB/linear纹理去重、黑环境
存储、capacity、取消、坏引用和超预算。200k raw面中199999个零面积面过滤后，仍
能加入下一mesh；没有用sum(raw)改变旧准入。TLAS结果写入预留160B元素数组，
避免collect复用184B临时元素的分配。输出包括typed和packed双份、字符串余量。

独立审查读取锁定Rust1.99的BTree实现确认512B/node保守界，建议的诊断取消边界
已补齐。初次新增fixture误用了没有Default的Sampler/TextureTransform，编译失败；
按实际类型显式构造后全部通过。managed peak是保守逻辑layout，不包括allocator
bookkeeping、stack、源／旧／新Host快照、解码工作集、GPU或RSS；整作业账本尚未接线。

## Host账本与输入复制基础

基线`aae153f2`。[原始结果](budget-foundation-results.json)记录10项CPU回归、Arena
Native all-targets及wasm lib；wasm有11项既有dead-code警告，没有运行浏览器。

独立审查核对std Arc析构顺序，Weak归零不能证明释放完成，所以新实现用强keeper
和原子try_unwrap，并在锁外析构完成后退款。阻塞析构期间观察到Weak已归零，但
额度仍占满；新预留被拒绝。析构重入不死锁，连续两个panic被逐个捕获并停止新准入。
父容器／子Arc在同一次固定点collect回收，channel未消费与旧job别名仍保留一份收费。

输入copy包括全部属性及元数据，实际capacity与forecast相等；跳过HDR保留一个默认
像素，不修改原数据，attribute chunk可取消。目前API未进入生产loader，没有GPU／
GUI新证据，也没有RSS或整作业内存受限的结论。新代码无第三方依赖或作者格式变化。

## 生产派生输入与准备准入

基线`0742cd35`。[原始结果](loading-results.json)包含18项stage／CPU、3项loader CPU、
1项显式Metal冷资源回归以及Native／wasm／文档／格式命令；
[固定seed对照](loading-equivalence.json)的12/12 PNG／线性NPY与上一版逐字节相同。
单次warm耗时不是benchmark，未在本段运行Native GUI或浏览器。

舞台forecast覆盖全部132种选择组合，取消后退款、旧输入仍保持收费、新候选
超限保留旧结果。预留顶层追加容量避免copy后增长的旧／新buffer共存；clear灯组
仍计capacity。准备Arc交给真实consumer后仍由账本keeper追踪，不随消息／job外层提前退款。

初次stage回归将默认环境像素误断言为黑色，取消触发次数也未达到；修正断言和
按实际已准入状态触发取消后通过。新增loader回归误写Cornell为36面，改为正式
filtered forecast数量后通过。这些失败原文均保留在结果中。

当前接线仅包括派生输入、准备typed／packed输出，以及HDR的Host数组阶段。
原始模型／规范资源／来源元数据、图像副本尚未接线；解码器内部工作集、
allocator／stack、GPU与RSS均不属于managed layout计数。

## 冻结GLB来源阶段

基线`e17df706`。[原始结果](frozen-results.json)记录Native来源阶段与所有权回归，
[固定seed Rover输出](frozen-equivalence.json)四文件逐字节相同。没有新的GUI、
浏览器或RSS测量；Node、解码器内部工作集及尚未接线的canonical/base/image排除。

两份GLB最多128MiB，诊断输入／行String副本合计≤2MiB，追加槽精确预留。
源日志最多4096行（追加摘要后最多4097条）、每行4096字节，总文件≤1MiB。
key与读取数组精确预留；文件增长不触发容量翻倍。错误只转换末尾有界raw slice，
对1MiB非法UTF8日志及Unicode尾部回归保持最后6000个标量与原规则一致。

只读审查指出成功UTF8转换复用Vec、line总payload不能按每行上限相乘；
错误lossy字符串可能增长，已改为先截有界尾部。Frozen container与byte Arc
分别登记；buffer地址保持不变，容器释放后独立byte owner仍保持收费。

## 读回、降噪与输出数组

基线`639557be`。[图像预算原始结果](images-results.json)记录54项Arena CPU、2项正式
图像CPU、7项实际Metal Job和实际OIDN的正式／Host回归；Native／wasm编译及文档／格式门禁。
拒绝读回数组或登记新Arc时旧图像不变；拒绝降噪上传chunk后保留pending并可重试。
worker增长计旧／新全量，消息与独立consumer保留图像费；最后owner释放后才退款。

[三例固定seed对照](images-equivalence.json)的12份PNG／NPY与第十段逐字节相同。
[实际OIDN与导出](images-oidn.json)三例通过，9份降噪前NPY不变；没有旧版降噪PNG对比。
独立只读审查无P1/P2；没有新GUI／浏览器视觉验收或性能结论。计数排除allocator、
ledger、stack、SDK、PNG内部、NPY小IO缓冲和GPU／驱动／RSS；整体Host峰值仍在推进。

## 来源选项与raw JSON树

基线`c6d0649d`。[原始结果](choices-results.json)记录59项Arena CPU、10项loader CPU与
1项实际Metal冷规范上传；Native all-targets／两bin／wasm及文档／格式门禁。
[固定seed Rover](choices-equivalence.json)四份PNG／NPY与上一段逐字节相同。

词法布局扫描先准入raw Value的BTree／Vec／String及解析scratch；choices输出独立Arc
贯穿消息，Applied／回滚复用来源元数据owner。独立审查发现启用raw_value时内部键
可二次解析字符串；分配前拒绝保留键及Unicode转义后P1关闭，有零peak入口回归。

formal Meter只覆盖部分缓冲，不能据其256MiB声明真实峰值。typed glTF、ImportDraft、
序列化／验证／遍历／指纹scratch继续核算，Widget显示文本和第三方库内部排除。
没有新GUI／浏览器运行、allocator峰值或RSS结论；Rust／serde feature升级须复核公式。


## Native光栅与同镜头分屏

基线 `3fed7291`。Native 模式已接入正式 `StaticSceneRenderer`，共用 EUI DeviceResources，
不创建第二台设备。worker 的 RasterSource 使用真实临时 Model／Material／Blob、geometry
proof与实例world；来源规范 Model 与派生舞台独立，HDR／灯组payload共享，temporary material
variant只替换材质版本和draw引用，不复制geometry。相机由已发布Trace camera snapshot构造，
原点、裁剪、尺寸与背景保持相同；Raster单视图使用当前相机，Split使用已发布材料快照。

候选 targets 不改变注册表；两側完整encode成功后一次 `register_pair`。新增真实GPU回归
验证 detached candidate、joint grow/shrink、第二项容量失败和重复ID均不破坏旧pair；metadata
回归验证旧相机／host tag保留至新整帧发布。模式Select通过现有SelectionChanged动作接线，
新增CPU回归直接走该入口，另验证无Sphere的材质动作不递增generation。

[原始命令／结果](native-modes-results.json)记录66项CPU、8项external image、13项material
preview、7项Core Job、1项shader，以及实际无窗口RasterHost的16个组合案例。
[固定seed三例](native-modes-equivalence.json)的PNG／beauty／albedo／normal共12个文件
逐字节与上段结果相同。Native构建、default feature与两项wasm编译通过；单次耗时不作性能结论。

![Native无窗口RasterHost像素，原图64x64，最近邻放大](native-raster-contact.png)

图中每个舞台使用覆盖完整bounds的斜向镜头，8个灯组使用同一镜头和几何，像素均非空。
8灯组结果各不相同；舞台的几何正确性仍依据CPU实例／Model／Blob／proof验证，不能只由
不同镜头下的像素差证明。上述生成物不是工作台截图或用户默认近景的视觉验收。

本轮macOS锁屏阻止实际GUI操作，已请求手动解锁；未绕过锁屏。GUI／分屏交互仍待验收。
CPU keeper账本覆盖RasterSource子件与临时variant，但正式renderer packing／dynamic scratch
仍未接入Host CPU账本，不能宣称整作业内存受限。矩形灯光栅无面积阴影；自发光无间接照明。

第一次root GPU组合命令的两个套件通过，但job可执行文件被NoSpace后的rust-objcopy损坏，
运行返回Permission denied；只迁移本轮生成的测试产物，重链接后7项通过。初始GPU fixture
因API编译差异失败并修正；正面近景下arch/corner背景相同导致原过强断言失败，改为完整
舞台镜头，灯组保留同镜头且验证8个唯一输出。所有这些原始失败保留在结果JSON内。
