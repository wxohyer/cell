# 固定配方的 Trace 参数转换

`pathtrace::recipe_input` 提供纯 CPU 相机与追踪参数转换。输入是已冻结的
`RenderRecipeParameters`；本模块不读取项目、来源文件或 Widget，不改变作者定义、
权限、Revision、历史或配方中的输出参数。

## 坐标框架

`camera_at` 和 `trace_settings_at` 同时接受两个原点：

- `source_origin`：ModelTrace 桥在实例／灯光转换时已经减去的 f64 原点。
- `prepared_origin`：正式 prepare 在这个相对场景内计算的局部原点。

两者使用同一个 f64 位移：

```text
delta = (recipe.camera.origin - source_origin) - prepared_origin
gpu_coordinate = f32(f64(recipe_relative_coordinate) + delta)
```

先相减再加配方相对位置，避免构造大绝对 f32 坐标；最后只窄化一次。位移为零时
保留原始 f32 位，包括负零。来源／准备原点非有限、位移溢出、相机位置与目标窄化后
重合或方向与 up 平行时明确拒绝，不自动改变位置、视角、裁剪或构图。

阴影接收面高度与背景穹顶的高度／中心调用 Domain 的规范 `rebase`，使用同一位移。
它们仍是独立背景／接收面参数，转换不生成舞台几何或改变照明。

## 参数与能力

相机保留透视／正交、FOV、正交半高、固定宽高比、near 和可选 far，不套预览相机的
自动裁剪策略。`map_trace_settings` 是 `RecipeTrace` 的直接字段映射，覆盖采样器、
法线／Mask 过滤、种子、各反弹预算、Russian roulette、环境强度／旋转、诊断和背景。
它不执行校验；已有冻结请求调用方负责完整校验。需要准备坐标转换时使用
`trace_settings_at`，该入口先校验完整 `RenderRecipeParameters`。

输出分辨率、SPP、batch、曝光、显示档案及降噪由 Host／Job 的现有独立入口消费。
本模块不执行这些字段，也不为 Stage、Studio、玻璃、骨骼或材质覆盖提供新支持。
正式能力门、来源授权与完整作业身份继续由 ModelTrace 桥和 Host 保证。

Core 的 `prepare` 默认相机与实际编码共用 `camera::frame` 校验，按透视/正交分别判断；
正交不使用FOV，aspect、near/far和投影范围在准备阶段明确拒绝非法输入。此处不扩大
Recipe作者格式的参数范围，不派生或覆盖原裁剪值。原始Trace输入中的大有限法线和灯光
方向在f32平方长度溢出时使用f64归一化，普通向量继续原计算顺序与浮点位。
本轮原失败、CPU与两ABI实际画面见[审查修复记录](https://github.com/wxohyer/cell/blob/92fdd4a8417a2a6cf4fa816f6df1a68f6a500772/docs/development/path-tracing-audit-fixes-2026-10-18.md)。

## 迁移与验证

Arena 的配方回放相机／参数入口应窄委托此模块，来源文件、配方封套、预算和自动
构图策略仍归 Arena Host；正式消费者不得反向依赖 Arena 的函数。
回归覆盖原点组合、1e12 局部精度、负零、固定光学、全部追踪字段与枚举、接收面／
背景一致性、无效原点和窄化后的相机退化。

这些纯转换不代表正式 Recipe 光追生产器、窗口或浏览器已接通。源码与 CPU 测试
必须分别登记实际运行结果，不能因测试文件存在就称验证通过。
