use std::hint::black_box;

use criterion::{BatchSize, BenchmarkId, Criterion, Throughput, criterion_group, criterion_main};
use eui::{StyleSheet, UiDocument, UiRuntime, UiScene, WidgetFactoryRegistry};
use math::Vec2;

const SIZES: [usize; 3] = [100, 1_000, 10_000];

fn ui_source(widget_count: usize) -> String {
    let mut source = String::with_capacity(widget_count * 70);
    source.push_str("<VBox id=\"root\" class=\"document\">");
    // The advertised widget count includes the root and stays within the node budget.
    for index in 0..widget_count.saturating_sub(1) {
        source.push_str("<Label class=\"row\">Row ");
        source.push_str(&index.to_string());
        source.push_str("</Label>");
    }
    source.push_str("</VBox>");
    source
}

fn style_source(rule_count: usize) -> String {
    let mut source = String::from("VBox.document { padding: 4; spacing: 2; }");
    for index in 0..rule_count {
        source.push_str(".class-");
        source.push_str(&index.to_string());
        source.push_str(" { width: 120; height: 24; }");
    }
    source.push_str("Label.row { font-size: 14; color: #e8edf5; }");
    source
}

fn bench_xml_parse(criterion: &mut Criterion) {
    let mut group = criterion.benchmark_group("eui/xml_parse");
    group.sample_size(30);
    for widget_count in SIZES {
        let source = ui_source(widget_count);
        group.throughput(Throughput::Elements(widget_count as u64));
        group.bench_with_input(
            BenchmarkId::from_parameter(widget_count),
            &source,
            |bencher, source| {
                bencher.iter(|| UiDocument::parse(black_box(source)).unwrap());
            },
        );
    }
    group.finish();
}

fn bench_css_parse(criterion: &mut Criterion) {
    let mut group = criterion.benchmark_group("eui/css_parse");
    group.sample_size(30);
    for rule_count in SIZES {
        let source = style_source(rule_count);
        group.throughput(Throughput::Elements(rule_count as u64));
        group.bench_with_input(
            BenchmarkId::from_parameter(rule_count),
            &source,
            |bencher, source| {
                bencher.iter(|| StyleSheet::parse(black_box(source)).unwrap());
            },
        );
    }
    group.finish();
}

fn bench_widget_build(criterion: &mut Criterion) {
    let mut group = criterion.benchmark_group("eui/widget_build");
    group.sample_size(20);
    let styles = StyleSheet::parse("VBox { spacing: 2; } Label { font-size: 14; }").unwrap();
    let factories = WidgetFactoryRegistry::new();
    for widget_count in SIZES {
        let document = UiDocument::parse(&ui_source(widget_count)).unwrap();
        group.throughput(Throughput::Elements(widget_count as u64));
        group.bench_with_input(
            BenchmarkId::from_parameter(widget_count),
            &document,
            |bencher, document| {
                bencher.iter(|| {
                    document
                        .build(black_box(&styles), black_box(&factories))
                        .unwrap()
                });
            },
        );
    }
    group.finish();
}

fn bench_layout_and_mesh(criterion: &mut Criterion) {
    let mut group = criterion.benchmark_group("eui/layout_mesh_first_frame");
    group.sample_size(20);
    let styles = StyleSheet::parse("VBox { spacing: 2; } Label { font-size: 14; }").unwrap();
    for widget_count in SIZES {
        let document = UiDocument::parse(&ui_source(widget_count)).unwrap();
        group.throughput(Throughput::Elements(widget_count as u64));
        group.bench_function(BenchmarkId::from_parameter(widget_count), |bencher| {
            bencher.iter_batched(
                || {
                    let mut output = document
                        .build(&styles, &WidgetFactoryRegistry::new())
                        .unwrap();
                    UiRuntime::new(UiScene::from_boxed(output.take_root()))
                },
                |mut runtime| runtime.update(black_box(Vec2::new(1440.0, 860.0))),
                BatchSize::SmallInput,
            );
        });
    }
    group.finish();
}

criterion_group!(
    declarative_ui,
    bench_xml_parse,
    bench_css_parse,
    bench_widget_build,
    bench_layout_and_mesh
);
criterion_main!(declarative_ui);
