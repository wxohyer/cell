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
