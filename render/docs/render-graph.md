# 可验证渲染图

`render::graph` 是不创建 GPU 对象的编译器。它输出正式执行顺序和临时资源计划；
调用方负责按该顺序编码并把实际分配接入设备预算和 FramePins。
渲染图不加载作品、不推进逻辑时间、不接受项目提供的任意 shader。

## 构建与身份

`GraphBuilder::new(GraphLimits)` 限制资源、pass 和访问声明数量；默认分别为
4096、4096、65536。`texture` / `buffer` 返回不同类型的句柄；句柄携带本次构图身份、
资源槽和写版本。其它图的句柄稳定返回 `ForeignHandle`，调用方不能手工构造句柄。
`PassId::index()` 是本图内注册执行函数的索引，不是跨图持久 ID。

纹理描述包含格式、尺寸、层数、mip 数、sample count 和允许用途；缓冲描述包含字节数和用途。
读取/写入绑定还声明具体使用时期待的格式、尺寸、采样数或缓冲范围。
描述不匹配、非法用途、同一 pass 附件尺寸/采样数不一致会在 GPU 分配前拒绝。
平台额外格式特性、最大尺寸及采样支持仍由设备能力解析检查；CPU 图校验不冒充后端能力检测。

`Transient` 总从未初始化开始。`External`、`Persistent`、`History` 显式导入并声明
内容是否已初始化；编译器从不把这些对象放进临时池，也不拥有它们的销毁权。
跨帧 history 应将上一帧输入和本帧输出作为不同导入对象，避免把它们声明为同帧循环。

## 版本和依赖

`write_texture` / `write_buffer` 消费一个现有版本并返回下一版本。这是同一个物理资源
的原位更新，不会为每个版本另外分配纹理。一个版本只能有一个后续写者，否则返回
`ConflictingWrite`。同一 pass 对同资源的反馈读取/重复写入不支持，返回 `SamePassHazard`。

- `WriteMode::Discard` 代表本 pass 完整定义资源内容，旧内容无需保留。
- `WriteMode::Preserve` 代表附件 Load、混合叠加或缓冲局部更新，要求旧内容已初始化。
- 纹理绑定当前覆盖整个描述符，不支持部分 mip/层初始化；Discard 的执行函数必须写完声明的全部子资源。
- 缓冲 Discard 必须覆盖完整字节范围；局部写入必须 Preserve 已初始化版本。
- `read_texture` / `read_buffer` 要求初始化并建立 producer → consumer 数据依赖。
- 后续写入等待前一版本的生产和全部读取，即使读取声明晚于写声明，也会补齐依赖。
- `depends_on` 声明显式控制依赖；不得用它掩盖未声明的资源访问。

编译器区分内容依赖和覆盖顺序依赖。从 `present`、`export_texture`、`export_buffer`
或 `pass(..., true)` 显式副作用反向追踪内容依赖，只留下有用 pass。
完整覆盖之前的无用绘制和无用读取不会阻止剔除。
拓扑校验覆盖全部声明，包括死分支；环稳定报告相关 pass 索引。
拓扑排序使用注册索引作确定性平局规则，不依赖 hash map 迭代顺序。

`present` 只接受带 Present 用途的已初始化导入纹理。
输出必须引用最终版本；输出声明后再次覆盖该资源也会在 compile 时拒绝。
没有任何输出/副作用根的图返回 `NoRoots`。

## 编译产物与执行接入

`CompiledGraph` 给出：

- `passes`：真正应执行的 `CompiledPass { id, name }`，按拓扑排序。
- `culled`：被剔除的 PassId。
- `resources`：活跃资源完整描述、所有权类别、首末使用位置和可选临时槽。
- `transient_slots`：描述符完全一致且生命区间不相交的资源共用一个槽。
- `signature`：带版本标记的确定性结构签名；排除本次构图身份、相机和时间参数。

生命区间为闭区间，读写发生于同一 pass 的两个资源不能共槽。输出资源保持到图末尾。
复用采用完整描述符匹配，包括 usage/mip/sample/layers，避免把不兼容视图当作同一资源。
这里是同一帧的逻辑纹理对象复用计划，不实现 heap alias、手工 barrier 或多队列。

R16 接线时，Feature 注册一个 pass，并在相同索引保存可信执行分支：

```rust,ignore
let mesh = graph.pass("mesh", false)?;
let hdr_after_mesh = graph.write_texture(mesh, hdr, hdr_desc.binding(TextureUsage::ColorAttachment), WriteMode::Discard)?;
let depth_after_mesh = graph.write_texture(mesh, depth, depth_desc.binding(TextureUsage::DepthAttachment), WriteMode::Discard)?;
let fx = graph.pass("fx", false)?;
graph.read_texture(fx, depth_after_mesh, depth_desc.binding(TextureUsage::DepthAttachment))?;
let hdr_after_fx = graph.write_texture(fx, hdr_after_mesh, hdr_desc.binding(TextureUsage::ColorAttachment), WriteMode::Preserve)?;
let display = graph.pass("display", false)?;
graph.read_texture(display, hdr_after_fx, hdr_desc.binding(TextureUsage::Sampled))?;
let output = graph.write_texture(display, imported_output, output_desc.binding(TextureUsage::ColorAttachment), WriteMode::Discard)?;
graph.present(output)?;
let compiled = graph.compile()?;
// 按 compiled.transient_slots 准入/获取实际目标并建立 resource_index → target 映射。
for pass in &compiled.passes {
    // execute[pass.id.index()].encode(...);
}
// 所有临时槽、导入目标和其它 GPU 资源均由本次提交的 FramePins 保活。
```

Feature 禁用时不注册其 pass/资源。若保留了无用声明，编译器仍会剔除它们；
分配必须只遍历编译结果，不能先按声明全量创建 GPU 目标再剔除。
Gaussian 可声明自己的颜色转换/合成 pass，FX 可 Preserve HDR，编辑叠层可 Preserve
显示目标。是否存在这些 pass 由显示策略决定；执行时间不是编译图的输入。
原有透明类别之间的排序限制仍由 Feature 诊断，图排序不等于每像素透明正确性。

图签名用于缓存候选键，不是密码学身份或授权依据。命中时还应比较编译描述/执行绑定，
不得仅凭短签名复用不相容目标。签名编码变更需要递增模块内 `cell.render-graph.v1` 标记。

## 验证

CPU 测试在 `src/graph/tests.rs`，覆盖错误图、覆盖/保留语义、外部所有权、
活跃版本依赖、剔除、确定性签名、安全池复用和 Mesh/FX/显示/编辑完整声明链。
无 GPU 编译通过只证明计划正确；R16 必须通过实际 pass 执行、关闭 Feature 后无分配、
颜色/深度像素对照以及提交期间资源保活验收。

相关：[实施计划](https://github.com/wxohyer/cell/blob/92fdd4a8417a2a6cf4fa816f6df1a68f6a500772/docs/development/render-pipeline-integration-plan.md)、
[设备资源预算](device-resources.md)、[显示策略](view-policies.md)。
