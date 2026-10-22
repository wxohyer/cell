# 体积零贡献计算优化的原始 shader 参考

`reference.wgsl` 是优化前的正式 shader 原字节，来自提交
`123ae8b47af3e1711fa1dc6ac07a33610fb2e963` 的
`render/src/effects/volume.wgsl`。
SHA-256 为 `5034595f52406399c26d88e8615d6061bbeb851e6502d90bb9fa422210007eee`。

此参考保留原屏幕矩形、AABB/深度截断、72步用例、128步循环上限、`.004` free-space
阈值、`.0003` density阈值、`.985` alpha终止条件及原噪声/光学/soot算法。不可把候选
shader覆盖到此文件后声称通过回归。

原生GPU回归为
`effects::volume::optimization_tests::volume_empty_work_matches_original_shader_actual_hdr_pixels`。
它使用正式受预算Effect准备、同一uniform/texture/depth、同一pipeline构造与编码路径，
仅将WGSL替换为本参考，并比较真实RGBA16Float回读原字节。覆盖chamber、flow、
远场soot、零intensity黑烟、三种零光学量、遮挡、mask截止邻域、重叠43点occluder、
多个相位与背景；同时要求有效用例实际改变背景，不把两张空图视为完整验收。

实际运行使用完整模块名，避免`--exact`短名筛到0条：

```bash
cargo test --locked -p render --lib effects::volume::optimization_tests::volume_empty_work_matches_original_shader_actual_hdr_pixels -- --ignored --exact --nocapture --test-threads=1
```

必须确认实际执行1条GPU测试。编译、忽略或0条测试都不等于GPU通过；测试本身不是
实际课件帧率或全部原平台视觉验收。
