# Boolean2d 使用手册

## 模块概览
`boolean2d` 模块提供二维多边形的偏移（Offset）与布尔运算（Union/Intersection/Difference）等核心能力，所有函数均基于 `Polygon2d` 数据结构。

- `offset_polygon` / `offset_polygons`：对单个或多个多边形执行外扩/内缩操作。
- `inset_polygon`：对多边形执行等距内缩操作，语义上等价于负向偏移。
- `union_polygons`、`intersect_polygons`、`difference_polygons`：对多边形集合执行布尔交、并、差。
- `clip_polygon_to_box` / `clip_polygons_to_box`：将多边形裁剪在指定的包围盒范围内。

所有函数都接受引用，不会在原始输入上就地修改，返回的新多边形集合顶点顺序保持逆时针为正、顺时针为负的约定。

## 快速上手
```rust
use math::core::Point2;
use math::geometry::curve::Polygon2d;
use math::algorithm::boolean2d::{offset_polygon, union_polygons};

let square = Polygon2d::from_slice(&[
    Point2::new(0.0, 0.0),
    Point2::new(1.0, 0.0),
    Point2::new(1.0, 1.0),
    Point2::new(0.0, 1.0),
]);

let expanded = offset_polygon(&square, 0.2);
let merged = union_polygons(&[square.clone()], &[expanded.clone()]);
```

# 测试案例与可视化
下面的案例同时给出测试数据、期望结果与 SVG 可视化，便于调试与回归验证。

## 1. Offset：正方形外扩 0.2
- **输入数据**：单位正方形 `[(0,0),(1,0),(1,1),(0,1)]`，偏移距离 `0.2`。
- **期望结果**：外扩后的正方形 `[(−0.2,−0.2),(1.2,−0.2),(1.2,1.2),(−0.2,1.2)]`。

```rust
use math::core::Point2;
use math::geometry::curve::Polygon2d;
use math::algorithm::boolean2d::offset_polygon;

let square = Polygon2d::from_slice(&[
    Point2::new(0.0, 0.0),
    Point2::new(1.0, 0.0),
    Point2::new(1.0, 1.0),
    Point2::new(0.0, 1.0),
]);
let offset = offset_polygon(&square, 0.2);
assert_eq!(offset.vertices(), &[
    Point2::new(-0.2, -0.2),
    Point2::new(1.2, -0.2),
    Point2::new(1.2, 1.2),
    Point2::new(-0.2, 1.2),
]);
```

<svg viewBox="-0.5 -0.5 2.0 2.0" xmlns="http://www.w3.org/2000/svg" width="320" height="320">
  <rect x="-0.5" y="-0.5" width="2.0" height="2.0" fill="#f8f9fa" stroke="#ced4da" stroke-width="0.01" />
  <polygon points="0,0 1,0 1,1 0,1" fill="rgba(66, 135, 245, 0.35)" stroke="#4287f5" stroke-width="0.03" />
  <polygon points="-0.2,-0.2 1.2,-0.2 1.2,1.2 -0.2,1.2" fill="rgba(220, 53, 69, 0.25)" stroke="#dc3545" stroke-width="0.03" />
  <text x="0.05" y="-0.25" font-size="0.12" fill="#212529">原始多边形</text>
  <text x="-0.35" y="1.35" font-size="0.12" fill="#dc3545">偏移结果</text>
</svg>

## 2. 布尔计算：交、并、差
以下案例使用两个矩形：
- **Subject**：`[(0,0),(0,2),(2,2),(2,0)]`
- **Clip**：`[(1,0),(1,2),(3,2),(3,0)]`

### 2.1 交集（Intersection）
- **期望结果**：`[(1,0),(1,2),(2,2),(2,0)]`
```rust
use math::algorithm::boolean2d::{difference_polygons, intersect_polygons, union_polygons};
use math::core::Point2;
use math::geometry::curve::Polygon2d;

let subject = Polygon2d::from_slice(&[
    Point2::new(0.0, 0.0),
    Point2::new(0.0, 2.0),
    Point2::new(2.0, 2.0),
    Point2::new(2.0, 0.0),
]);
let clip = Polygon2d::from_slice(&[
    Point2::new(1.0, 0.0),
    Point2::new(1.0, 2.0),
    Point2::new(3.0, 2.0),
    Point2::new(3.0, 0.0),
]);
let result = intersect_polygons(&[subject.clone()], &[clip.clone()]);
assert_eq!(result[0].vertices(), &[
    Point2::new(1.0, 0.0),
    Point2::new(1.0, 2.0),
    Point2::new(2.0, 2.0),
    Point2::new(2.0, 0.0),
]);
```

### 2.2 并集（Union）
- **期望结果**：`[(0,0),(0,2),(3,2),(3,0)]`
```rust
let result = union_polygons(&[subject.clone()], &[clip.clone()]);
assert_eq!(result[0].vertices(), &[
    Point2::new(0.0, 0.0),
    Point2::new(0.0, 2.0),
    Point2::new(3.0, 2.0),
    Point2::new(3.0, 0.0),
]);
```

### 2.3 差集（Difference，Subject - Clip）
- **期望结果**：`[(0,0),(0,2),(1,2),(1,0)]`
```rust
let result = difference_polygons(&[subject.clone()], &[clip.clone()]);
assert_eq!(result[0].vertices(), &[
    Point2::new(0.0, 0.0),
    Point2::new(0.0, 2.0),
    Point2::new(1.0, 2.0),
    Point2::new(1.0, 0.0),
]);
```

<svg viewBox="-0.2 -0.2 3.4 2.4" xmlns="http://www.w3.org/2000/svg" width="420" height="320">
  <rect x="-0.2" y="-0.2" width="3.4" height="2.4" fill="#ffffff" stroke="#adb5bd" stroke-width="0.02" />
  <polygon points="0,0 0,2 2,2 2,0" fill="rgba(66, 135, 245, 0.3)" stroke="#4287f5" stroke-width="0.04" />
  <polygon points="1,0 1,2 3,2 3,0" fill="rgba(40, 167, 69, 0.3)" stroke="#28a745" stroke-width="0.04" />
  <polygon points="1,0 1,2 2,2 2,0" fill="rgba(255, 193, 7, 0.55)" stroke="#ffc107" stroke-width="0.04" />
  <polygon points="0,0 0,2 3,2 3,0" fill="none" stroke="#6f42c1" stroke-width="0.04" stroke-dasharray="0.1 0.08" />
  <polygon points="0,0 0,2 1,2 1,0" fill="none" stroke="#dc3545" stroke-width="0.04" stroke-dasharray="0.12 0.08" />
  <text x="0.1" y="-0.05" font-size="0.14" fill="#212529">Subject</text>
  <text x="1.1" y="-0.05" font-size="0.14" fill="#212529">Clip</text>
  <text x="1.15" y="1.95" font-size="0.14" fill="#ffc107">交集</text>
  <text x="0.15" y="2.15" font-size="0.14" fill="#6f42c1">并集轮廓</text>
  <text x="0.1" y="1.1" font-size="0.14" fill="#dc3545">差集</text>
</svg>

## 3. 其他：包围盒裁剪 + 偏移混合验证
- **步骤**：先对星形多边形执行 `offset_polygon`（距离 0.1），再用 `clip_polygon_to_box` 裁剪在 `[-0.5, 0.5] × [-0.4, 0.6]` 的包围盒内。
- **期望结果**：裁剪后保留位于包围盒内部的凸多边形，其顶点约为 `[(−0.5,0.3),(−0.1,0.6),(0.4,0.6),(0.5,0.2),(0.2,−0.4)]`。

```rust
use math::algorithm::boolean2d::{clip_polygon_to_box, offset_polygon};
use math::core::{Box2d, Point2};
use math::geometry::curve::Polygon2d;

let star = Polygon2d::from_slice(&[
    Point2::new(0.0, 0.0),
    Point2::new(0.2, 0.4),
    Point2::new(0.5, 0.0),
    Point2::new(0.1, -0.3),
    Point2::new(-0.3, -0.1),
]);
let expanded = offset_polygon(&star, 0.1);
let bbox = Box2d::from_min_max(Point2::new(-0.5, -0.4), Point2::new(0.5, 0.6));
let clipped = clip_polygon_to_box(&expanded, &bbox);
assert!(clipped.len() >= 3);
```

<svg viewBox="-0.6 -0.5 1.3 1.2" xmlns="http://www.w3.org/2000/svg" width="360" height="320">
  <rect x="-0.6" y="-0.5" width="1.3" height="1.2" fill="#ffffff" stroke="#adb5bd" stroke-width="0.015" />
  <polygon points="0,0 0.2,0.4 0.5,0 0.1,-0.3 -0.3,-0.1" fill="rgba(66, 135, 245, 0.25)" stroke="#4287f5" stroke-width="0.03" />
  <polygon points="-0.1,0.1 0.2,0.5 0.6,0.1 0.2,-0.4 -0.4,-0.2" fill="rgba(220, 53, 69, 0.25)" stroke="#dc3545" stroke-width="0.03" />
  <rect x="-0.5" y="-0.4" width="1.0" height="1.0" fill="none" stroke="#20c997" stroke-width="0.03" stroke-dasharray="0.08 0.05" />
  <polygon points="-0.5,0.3 -0.1,0.6 0.4,0.6 0.5,0.2 0.2,-0.4" fill="rgba(255, 193, 7, 0.45)" stroke="#ffc107" stroke-width="0.03" />
  <text x="-0.45" y="-0.32" font-size="0.11" fill="#20c997">裁剪盒</text>
  <text x="-0.3" y="0.05" font-size="0.11" fill="#4287f5">原始</text>
  <text x="0.25" y="0.45" font-size="0.11" fill="#dc3545">偏移</text>
  <text x="-0.45" y="0.55" font-size="0.11" fill="#ffc107">裁剪后</text>
</svg>

> 提示：SVG 仅用于可视化验证，精确的数值断言请以单元测试为准。
