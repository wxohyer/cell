//! Trusted nominal annotation constructors. Geometry and lifecycle remain in Plot Host.
use cell_blueprint_function::{typed::*, *};
use std::sync::OnceLock;

#[derive(BlueprintData, Debug, PartialEq)]
#[blueprint(tag_enum, key = "annotation_kind", name = "标记类型")]
pub enum AnnotationKind {
    #[blueprint(key = "point")]
    Point,
    #[blueprint(key = "vertical")]
    Vertical,
    #[blueprint(key = "horizontal")]
    Horizontal,
}
#[derive(BlueprintData, Debug, PartialEq)]
#[blueprint(record, key = "annotation", name = "曲线标记")]
pub struct Annotation {
    #[blueprint(key = "kind")]
    pub kind: AnnotationKind,
    #[blueprint(key = "x")]
    pub x: f64,
    #[blueprint(key = "y")]
    pub y: f64,
    #[blueprint(key = "label")]
    pub label: String,
    #[blueprint(key = "color")]
    pub color: Color,
}
#[derive(BlueprintData, Debug, PartialEq)]
#[blueprint(list, key = "annotations", name = "标记快照", max_items = 128)]
pub struct Annotations(pub Vec<Annotation>);

fn annotation(
    kind: AnnotationKind,
    x: f64,
    y: f64,
    label: String,
    color: Color,
) -> NodeResult<Annotation> {
    if label.len() > 256 {
        return Err(NodeError::invalid_input("标记文字最多256字节"));
    }
    Ok(Annotation {
        kind,
        x,
        y,
        label,
        color,
    })
}
#[blueprint_function(
    id = "point",
    version = "1.0.0",
    name = "点标记",
    category = "绘图/标记",
    pure,
    call = "function",
    deterministic,
    typed = true,
    inputs(
        x(id = "x", default = 0.0),
        y(id = "y", default = 0.0),
        label(id = "label", default = ""),
        color(id = "color")
    ),
    outputs(result(id = "result"))
)]
fn point(x: f64, y: f64, label: String, color: Color) -> NodeResult<Annotation> {
    annotation(AnnotationKind::Point, x, y, label, color)
}
#[blueprint_function(
    id = "vertical",
    version = "1.0.0",
    name = "竖直辅助线",
    category = "绘图/标记",
    pure,
    call = "function",
    deterministic,
    typed = true,
    inputs(
        x(id = "x", default = 0.0),
        label(id = "label", default = ""),
        color(id = "color")
    ),
    outputs(result(id = "result"))
)]
fn vertical(x: f64, label: String, color: Color) -> NodeResult<Annotation> {
    annotation(AnnotationKind::Vertical, x, 0., label, color)
}
#[blueprint_function(
    id = "horizontal",
    version = "1.0.0",
    name = "水平辅助线",
    category = "绘图/标记",
    pure,
    call = "function",
    deterministic,
    typed = true,
    inputs(
        y(id = "y", default = 0.0),
        label(id = "label", default = ""),
        color(id = "color")
    ),
    outputs(result(id = "result"))
)]
fn horizontal(y: f64, label: String, color: Color) -> NodeResult<Annotation> {
    annotation(AnnotationKind::Horizontal, 0., y, label, color)
}
#[blueprint_function(
    id = "empty",
    version = "1.0.0",
    name = "空标记快照",
    category = "绘图/标记",
    pure,
    call = "function",
    deterministic,
    typed = true,
    outputs(result(id = "result"))
)]
fn empty() -> Annotations {
    Annotations(vec![])
}
#[blueprint_function(
    id = "append",
    version = "1.0.0",
    name = "追加标记",
    category = "绘图/标记",
    pure,
    call = "function",
    deterministic,
    typed = true,
    inputs(items(id = "items"), item(id = "item")),
    outputs(result(id = "result"))
)]
fn append(mut items: Annotations, item: Annotation) -> NodeResult<Annotations> {
    if items.0.len() >= 128 {
        return Err(NodeError::invalid_input("最多128个标记"));
    }
    items.0.push(item);
    Ok(items)
}
blueprint_library! { id:"org.cell.plot", namespace:"ad346901-dc96-4ca8-9bc5-80ef0701f458", version:"1.0.0", name:"Cell 绘图标记",
profile:"cell.typed.v1", types:[AnnotationKind,Annotation,Annotations], functions:[point,vertical,horizontal,empty,append] }
pub fn registered() -> &'static NativeLibrary {
    static LIBRARY: OnceLock<NativeLibrary> = OnceLock::new();
    LIBRARY.get_or_init(|| {
        blueprint_library(
            "cell-plot-1",
            vec![LibraryTarget::Native, LibraryTarget::Web],
        )
        .expect("trusted Plot annotation contract")
    })
}
