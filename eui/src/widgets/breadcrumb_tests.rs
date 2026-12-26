use crate::widgets::widget::BoundedSemanticsWidget;
use super::*;

fn item(label: impl Into<String>) -> BreadcrumbItem {
    BreadcrumbItem::new(UiSelectionKey::Text("full-navigation-key".into()), label)
}

#[test]
fn labels_up_to_eighteen_characters_are_not_shortened() {
    for unit in ["a", "W", "界"] {
        for count in [0, 1, 17, 18] {
            let label = unit.repeat(count);
            assert_eq!(ellipsize(&label), label);
            assert!(matches!(ellipsize(&label), Cow::Borrowed(_)));
        }
    }
}

#[test]
fn nineteenth_character_adds_three_dots_after_the_first_eighteen() {
    for unit in ["i", "W", "中"] {
        let prefix = unit.repeat(18);
        for count in [19, 40, 100] {
            assert_eq!(ellipsize(&unit.repeat(count)), format!("{prefix}..."));
        }
    }
}

#[test]
fn mixed_labels_count_characters_not_utf8_bytes() {
    let prefix = format!("{}模型", "a".repeat(16));
    assert_eq!(ellipsize(&prefix), prefix);
    assert_eq!(ellipsize(&format!("{prefix}库")), format!("{prefix}..."));
}

#[test]
fn combined_characters_and_emoji_are_never_split() {
    for unit in ["e\u{301}", "👩🏽‍💻", "🇨🇳"] {
        let prefix = unit.repeat(18);
        assert_eq!(ellipsize(&prefix), prefix);
        assert_eq!(ellipsize(&format!("{prefix}x")), format!("{prefix}..."));
    }
}

#[test]
fn pixel_cap_and_font_size_cannot_shorten_the_display_label() {
    for label in ["界".repeat(18), "W".repeat(19), "i".repeat(40)] {
        let mut breadcrumb = Breadcrumb::new(vec![item(label.clone())]);
        for font_size in [10.5, 24.0, 36.0] {
            let style = breadcrumb.style_mut();
            style.font_size = font_size;
            style.min_item_width = 0.0;
            style.max_item_width = 1.0;
            let expected = estimate_text_size(&ellipsize(&label), font_size).x
                + breadcrumb.style().padding * 2.0;
            assert!(breadcrumb.preferred_size().x >= expected);
            breadcrumb.layout(Vec2::ZERO, Vec2::new(2000.0, 40.0));
            assert!(breadcrumb.item_bounds(0).unwrap().width() >= expected);
        }
    }
}

#[test]
fn narrow_path_clips_without_changing_labels_or_overlapping_items() {
    let labels = ["界".repeat(18), "W".repeat(30)];
    let mut breadcrumb = Breadcrumb::new(vec![
        BreadcrumbItem::new(UiSelectionKey::Text("a".into()), labels[0].clone()),
        BreadcrumbItem::new(UiSelectionKey::Text("b".into()), labels[1].clone()),
    ]);
    let width = breadcrumb.preferred_size().x;
    for available in [80.0, 600.0, 120.0, 2000.0] {
        breadcrumb.layout(Vec2::ZERO, Vec2::new(available, 26.0));
        assert_eq!(breadcrumb.preferred_size().x, width);
        assert!(breadcrumb.item_rects[1].min.x >= breadcrumb.item_rects[0].max.x);
        for (index, label) in labels.iter().enumerate() {
            assert_eq!(&breadcrumb.items()[index].label, label);
        }
    }
}

#[test]
fn colliding_short_labels_keep_full_accessible_names_and_navigation_keys() {
    let prefix = "a".repeat(18);
    let first = format!("{prefix}-first");
    let second = format!("{prefix}-second");
    assert_eq!(ellipsize(&first), ellipsize(&second));
    let mut breadcrumb = Breadcrumb::new(vec![
        BreadcrumbItem::new(UiSelectionKey::Text("first".into()), first.clone()),
        BreadcrumbItem::new(UiSelectionKey::Text("second".into()), second.clone()),
    ]);
    breadcrumb.layout(Vec2::ZERO, Vec2::new(2000.0, 26.0));
    let accessible = breadcrumb.semantics_children();
    assert_eq!(
        accessible[0].semantics.label.as_deref(),
        Some(first.as_str())
    );
    assert_eq!(
        accessible[1].semantics.label.as_deref(),
        Some(second.as_str())
    );
    for (index, key) in ["first", "second"].into_iter().enumerate() {
        assert!(matches!(breadcrumb.action(index).value,
            UiActionValue::Selection { key: Some(UiSelectionKey::Text(value)), .. }
                if value == key));
        let bounds = breadcrumb.item_bounds(index).unwrap();
        assert_eq!(breadcrumb.hit((bounds.min + bounds.max) * 0.5), Some(index));
    }
}

#[test]
fn default_style_is_legible_at_page_header_scale() {
    let style = BreadcrumbStyle::from_theme(&Theme::light());
    assert_eq!(style.font_size, 13.5);
    assert_eq!(style.height, 30.0);
    assert_eq!(style.accent, Theme::light().palette.accent);
}
