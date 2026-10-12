# 规范 HDR 环境输入与独立 Texture 读取

基线 `0a859e9d`；分别提交渲染输入桥 `a3a60c1d` 和授权 Texture 根 `5cc13f09`。

## 渲染输入

封闭 `VerifiedTextureMips` 的 RGBA16F 基础层直接转换到现有线性 `TraceEnvironment`，
保留有限 half、负零、次正规和大于 1 的辐射值，拒绝负 RGB；有限 alpha 明确忽略。
不做曝光、gamma、tone map 或夹取。沿现有 prepare 上限准入完整 proof、Host 同时驻留和
12N 输出，分配后复核真实 capacity，取消逐 1024 像素检查；场景全量准备仍另行准入。

Native CPU 8 项通过，GPU 项正常批次忽略；显式 Apple M4／Metal 对照 1 项通过：
两张 16²／4 SPP／seed31 图，Raw1024＋Albedo768＋Normal768＋sample256，共 2816 个数值
逐 bit 相同，invalid 为 0，HDR>1 保留。这证明转换与同 f32 输入的计算一致，不是独立物理 oracle。
Chrome 实际 wasm 8 项通过；feature-off、wasm 编译和静态门禁通过，未宣称 WebGPU／Extended8。

## 授权资源

`AssetResourceSnapshot::load_texture` 使用同一 Catalog、精确 pin、块校验和末尾根复核。
Metadata 不读取任何像素；Pixels 完整读取。共享 cache 为 Some 时准备 sealed mips；
None 时只有已验证 blocks，不能把 Pixels 枚举当成 mip 或权限证明。
缓存复用仍授权描述符；环境 mapping 和非负 radiance 属于消费方角色验证。

真实 Project 定向 2 项通过：Metadata 零像素、FULL16B、warm零新载荷并共享 proof、
历史版本身份、错误 kind／pin、预算／取消、只读重开和零作者修改；scene feature-off wasm通过。
既有 Model／Material 19 项在 PBR 阶段复跑通过。最初测试协议字段编译错误与错误kind断言失败
保留，没有为满足断言改生产错误分类。

生成物分别位于 `/Volumes/App/codex/Cell-raytrace-qa/rt5/hdr-environment` 与
`/Volumes/App/codex/Cell-raytrace-qa/rt5/texture-root`；日志、源码/wasm摘要、设备和对照统计
见 `summary.json`、`review.md`、`tests-final-02.log`、`wasm.log`。
正式 Recipe／环境引用、静态 IBL 消费、GUI／作业冻结仍在接线，不能由这两段宣布完成。
