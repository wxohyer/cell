# Image 图集绘制与平铺预算

`Image` 显示宿主提供的图集 `ImageSource`，不拥有平台纹理或项目资源发布。
显示方式由 `ImageStyle`、`ImageDrawType` 和宿主布局决定。

## Tiled 的有限工作量

平铺使用整数格子索引，f64 计算中间坐标，提交前检查最终 f32 矩形的正面积。
`Image::MAX_TILED_QUADS` 为 **16,384** 个候选格子；两轴数量及乘积在分配和绘制前校验。
这避免了极小正 tile 在较大坐标上无法推进 f32 累加循环的问题。

- bounds、tile、spacing、offset 必须有限，tile 尺寸和 `tile + spacing` 步距必须为正。
- 非法、超预算或坐标精度退化时，本次整幅图片平铺不提交图片 quad。
  背景仍按原独立样式绘制，源数据和图集不变，不留下半幅图片。
- 正常负 spacing 仍表示重叠；offset 仍按步距周期归一化。
- 部分 tile 的 UV 翻转围绕完整 atlas 子图区间反射，再取可见 fraction；
  不只是交换已裁剪子区间的端点。Renderer clip、透明 tint 和双轴翻转共同保持。

超预算不是项目写入或新格式转换；宿主可以给出合法参数并在后续绘制中恢复。

## 验证

`conformance_image` 包含真实图集、原极小 tile 反例、预算边界、原子拒绝、非有限值、
负 spacing、周期 offset、裁剪、Alpha 与 UV 镜像对照。原卡死输入只在有超时回收的
独立子进程运行；ignored 子入口由父测试实际调用，不单独计为已执行通过。

```bash
cargo test --locked -p eui --test conformance_image
```

构建、自动回归和实际窗口/浏览器验收分别记录，见
[公共契约](component-contract.md)与[验证入口](verification.md)。
