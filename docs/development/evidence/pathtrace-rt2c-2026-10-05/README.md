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
