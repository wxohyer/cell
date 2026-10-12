# C3 独立只读核验

Root 实际四项与补充 PNG 执行记录核验通过；本代理只读解码，没有执行 GPU、Cargo 或 UI。

- C1 封存 OIDN 二进制及10项源码摘要精确匹配。原项目 284 文件 before/after/current SHA 全相同。
- Off/OIDN EXR 和 Off PNG 均原512² / 260SPP、compact4，completed/min/max/mean=260，invalid=0、pending=0、三类GPU scopes verified。未替换作者配置。
- 两EXR实际RGBA32f均有限，场景线性/associated输出；全部262144像素alpha float32字节相同，透明像素RGB归零。OIDN实际RGB发生变化，但未由此授噪声/偏差质量门。
- Off EXR实际RGB最大值 1.0035330057144165；OIDN最大值 1.1909220218658447。
- PNG实际CRC/zlib/512²RGBA8/filter0有效。独立从Off EXR按生产f32曲线、sRGB及透明unassociation复算：最大channel差 0 byte，0 channels不同。该数值是观察结果，未建立新容差门。
- OIDN请求/应用均oidn，backend oidn-cpu，实际库2.5.1的SHA精确一致；SDK内部内存仍unknown。
- 缺selector、坏路径实际exit1、原错误文字、输出目录均不存在。

## 未直接输出的证据

本轮没有raw albedo/normal/sample数组或epoch文件，不能宣称它们直接逐字节相同。原shader/source相同、聚合SPP完成及生产worker clone保留路径作为源码支持单列；不凭report替代raw guide比较。完整CPU512Mi/RSS、11项Missing、Web OIDN、prefiltered或硬件失效不由本核验关闭。
