# Cell 对 read-fonts 0.41.0 的窄补丁

## 上游与许可

- 固定版本：[read-fonts 0.41.0](https://crates.io/crates/read-fonts/0.41.0)。
- 上游：[googlefonts/fontations](https://github.com/googlefonts/fontations)。
- 原 `.crate` SHA-256：`046a7d674daf459825b32f5062056d6882db0d2f5a479fbd76ccfc870ac18709`。
- 保留 [MIT](LICENSE-MIT)／[Apache-2.0](LICENSE-APACHE) 双许可证、原 Cargo manifest 与锁文件。
- 原件与逐文件摘要保留在本轮生成物的 `f2/skrifa-compatibility/read-fonts/`。

## 两处窄源码修改

`generated/generated_glyf.rs` 中的 `SimpleGlyph::MIN_SIZE` 仅包含固定 header 的五个
`i16`（10 字节），不再把零 contour 时可选的 `instructionLength` 计入最小长度；
旁边增加两行规范说明。未重排／格式化整个 generated 文件，没有修改坐标、变换、
字体程序解释器或其它表读取算法。

[官方 glyf 规范](https://learn.microsoft.com/en-us/typography/opentype/spec/glyf#simple-glyph-description)
明确允许零 contour 字形只有 header；它也可以另带操作 phantom points 的指令。
原来的 12 字节门槛会误拒合法 10 字节空字形，包含复合 glyph 中的同类子节点。
修正共同 Reader 门槛后，EUI 无需复制字体数据或伪造空 outline，顶层与子节点均走原
Skrifa 流程。

`src/tables/glyf.rs` 的 `SimpleGlyph::read_points_fast` 保留原有 points／flags
长度校验，随后在 `n_points == 0` 时直接返回 `Ok(())`。零点轮廓没有要解码的
flags／坐标，尾部合法填充不能被当成第一个 flag 写入空切片。原始顶层及复合
子节点 14／16 字节用例均已由独立代理复现 `flags[0]` 越界，修前日志保留。
本项仅停止零点数据的空解码，不绕过错误 buffer 长度，不改变非零点解析，
也不跳过 Skrifa 随后处理的 phantom-point 指令。

## 安全边界与实际使用

少于 10 字节仍由 Reader 拒绝，固定 header getter 的最后字段位于 `8..10`。
变量长度数组的这个 Reader 本来就是惰性读取，方法返回对象不代表完整 glyph 合法。
EUI 在 Skrifa 的递归轮廓准备之前，对本次请求及其子节点执行有预算的 contour／指令／
点数据／组件资格检查；正 contour 的截断记录不能被当成合法空轮廓。

本补丁不构成完整 OpenType 验证器。当前活动消费者为 HarfRust 和 Skrifa，均使用受保护
的 header／glyph 路径。`MinByteRange` 的 header-only 辅助行为及上游 compound 指令
flag 执行策略没有在此修改，不能把本补丁描述为这些独立接口的修复。

## 验证与移除

当前候选的 9／10 字节边界、合法 space／零 contour／phantom 指令、真实 10 字节复合
子节点、坏 contour／坏子节点、截断数据、循环／深度／工作预算门由 EUI 回归验证。
另有零 contour 的 14／16 字节尾填充、header10 + instructionLength2 +
一字节 phantom 指令 + short-loca 偶数字节尾填充形式的顶层／真实复合子节点回归；
Reader 快速读取与迭代器都返回零点，错误的非空 buffer 仍须 `InvalidArrayLen`。
这里不把 table 的四字节对齐误称为每个 glyph 的对齐要求。
实际执行及平台门见[字体重构实施记录](https://github.com/wxohyer/cell/blob/92fdd4a8417a2a6cf4fa816f6df1a68f6a500772/docs/development/font-memory-refactor-progress.md)。

上游固定头门槛、生成来源及零点快速读取修正发布后，评估相同版本组并移除 path patch；须重新运行同一
Reader／Skrifa／HarfRust 真实路径、坏数据和预算回归，不顺带升级无关依赖。后续重新生成
该文件时必须保留或重新核验此补丁，不能只修改生成结果后宣称上游生成器已修复。
