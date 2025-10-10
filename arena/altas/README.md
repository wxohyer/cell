# Altas 素材生成

`altas` 是一个用于批量生成 UI 素材的实用工具，当前包含两类输出：

- 渐变纹理（保存在 `assets/gradients`）
- SDF（Signed Distance Field）纹理（保存在 `assets/sdfs`）

运行命令：

```bash
cargo run -p altas
```

> 优先使用 GPU 计算。若当前环境无法找到可用适配器，程序会自动切换到 CPU 路径（速度较慢，但能保证生成结果）。

## SDF 纹理说明

SDF 纹理一共包含四个通道，可直接作为素材导入美术或着色器系统。

| 通道 | 含义 | 典型用途 |
| ---- | ---- | -------- |
| R    | 填充（Fill mask） | 直接渲染实体形状或用作不透明度遮罩 |
| G    | 描边（Stroke mask） | 与描边颜色搭配绘制内部描边；支持绝对/相对宽度 |
| B    | Glow / 外发光 | 通过 `Glow Min/Max` 控制衰减范围，可在 UI 中添加光晕效果 |
| A    | 归一化 SDF 值 | 保留 signed distance，便于在着色器中做更多自定义效果（模糊、缩放等） |

### 生成的变体

对于 Box、Circle、Triangle、Hexagon 每种形状都会生成三种 PNG：

1. `*_fill`：只有填充信息；描边宽度为 0。
2. `*_stroke_relative`：描边宽度按纹理尺寸缩放，用于适配不同分辨率。
3. `*_stroke_absolute`：描边宽度为固定像素值，适合在 UI 中保持描边粗细一致。

全套 PNG 位于 `assets/sdfs` 目录，可直接复制到项目中使用。

## 渐变纹理说明

渐变纹理全部为 RGBA 格式，不同的配置包含水平、垂直、径向等多种渐变方案。可在 `gradient.rs` 中自行添加或修改渐变规格。

- 每个渐变通过一组颜色停靠点（color stops）描述，`t` 表示位于 0~1 范围的插值位置。
- 至少需要两个停靠点，最多支持 8 个；生成时会自动在段内进行线性插值。
- 例如以下伪代码会构造一个多色“日落”渐变：

```rust
GradientSpec {
    name: "gradient_sunset",
    kind: GradientKind::Horizontal,
    size: (1024, 256),
    stops: &[
        GradientStopSpec { t: 0.0,  color: [0.05, 0.09, 0.28, 1.0] },
        GradientStopSpec { t: 0.35, color: [0.27, 0.10, 0.43, 1.0] },
        GradientStopSpec { t: 0.65, color: [0.94, 0.35, 0.25, 1.0] },
        GradientStopSpec { t: 1.0,  color: [0.99, 0.84, 0.56, 1.0] },
    ],
}
```

生成后的 PNG 会放在 `assets/gradients`，可直接用于 UI 或材质贴图。
