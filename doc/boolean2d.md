# `math::algorithm::boolean2d` 使用说明

`math` 库中的 `algorithm::boolean2d` 模块提供二维多边形的布尔运算、
偏移与裁剪功能。所有算法均为自研实现，核心基于 Greiner-Hormann
多边形裁剪与 Sutherland-Hodgman 裁剪等经典方案。在单元测试阶段
会引用 `clipper2` 作为数值基准，运行时代码不依赖任何第三方库。

## 支持的能力

- **布尔运算**：支持并集（`union_polygons`）、交集
  （`intersect_polygons`）与差集（`difference_polygons`）。
- **偏移/内缩**：`offset_polygons_with_options`、
  `offset_polygons` 与 `inset_polygon`，通过 `OffsetOptions`
  控制连接类型（圆角/直角/斜接）、斜接限制与圆角采样密度。
- **裁剪**：`clip_polygons_to_box` / `clip_polygon_to_box` 可将多边形裁剪到
  指定的 `Box2d` 范围内。

所有接口都使用 `Polygon2d` 作为输入输出类型，返回的多边形序列既可
表示独立轮廓，也可以包含“洞”（以顺时针方向的环表示）。

## 示例

```rust
use math::algorithm::boolean2d::{
    OffsetJoin, OffsetOptions, clip_polygons_to_box, difference_polygons,
    offset_polygons_with_options,
};
use math::{Box2d, Point2, Polygon2d};

let subject = Polygon2d::from_slice(&[
    Point2::new(0.0, 0.0),
    Point2::new(4.0, 0.0),
    Point2::new(4.0, 4.0),
    Point2::new(0.0, 4.0),
]);
let hole = Polygon2d::from_slice(&[
    Point2::new(1.0, 1.0),
    Point2::new(3.0, 1.0),
    Point2::new(3.0, 3.0),
    Point2::new(1.0, 3.0),
]);

// 计算差集：主体减去中间的洞。
let carved = difference_polygons(&[subject.clone()], &[hole.clone()]);

// 对结果做 0.5 的外扩偏移并保持圆角。
let options = OffsetOptions { arc_segments: 12, join_type: OffsetJoin::Round, ..Default::default() };
let expanded = offset_polygons_with_options(&carved, 0.5, options);

// 最终将偏移后的多边形裁剪到一个包围盒内。
let bbox = Box2d::new(Point2::new(-1.0, -1.0), Point2::new(2.5, 2.5));
let clipped = clip_polygons_to_box(&expanded, &bbox);

assert!(!clipped.is_empty());
```

## 精度与注意事项

- `Polygon2d` 使用 `f32` 存储坐标，布尔运算与偏移均在单精度下完成。
- 圆角偏移会根据 `OffsetOptions::arc_segments` 插入额外采样点，
  若希望更平滑可增大该值。
- 输入多边形需避免自交与重复顶点，否则可能产生空集或退化结果。
- 若需与 `clipper2` 对比，可在运行单元测试时附带
  `--features clipper-calibration` 开启校准用例；默认测试不会编译该依赖。
