# cell_graphics

CPU 二维绘制数据与构建算法；不拥有 Widget、GPU、图标注册和项目事务。
依赖 math 的向量、颜色、形状、路径与几何。三维 Mesh 不属于本包。

## 当前入口

- `paint`：UiMesh、UiMeshBuilder、紧邻的几何构建、GlyphQuad、TextureMapping 和保序绘制区段。
- `legacy::svg_icon`：从 math 迁入的旧 path SVG 兼容实现，能力保持原样。
- `export`：UiMesh 的 OBJ 调试输出，随类型迁移固有实现。

源代码从 math 机械迁移；类型布局、checkpoint 回滚、glyph/geometry 顺序不变。
旧 SVG 兼容接口只支持受限 path，不能据此宣称一般 SVG 的凹形、孔洞、变换支持。
通用 SVG 新后端的实施边界见[计划](../docs/development/canvas-svg-implementation-plan.md)。

```rust
use cell_graphics::UiMeshBuilder;
use math::{Color32, Rect, Vec2};
let mut builder = UiMeshBuilder::new();
builder.add_rect(Rect::from_min_max(Vec2::ZERO, Vec2::new(16.0, 16.0)), Some(Color32::white()), None);
let mesh = builder.finish();
assert_eq!(mesh.indices.len(), 6);
```

## 验证

`cargo test --locked -p cell_graphics`；共享路径另执行 wasm32 检查。
迁移保留所有原有单元测试，公共 SVG/UiMesh 集成测试从 math 随入口一起迁入。
