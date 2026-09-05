use eui::Button;

#[test]
fn enabled_property_is_reversible_and_idempotent() {
    let mut button = Button::new("Acceptance");
    assert!(button.is_enabled());
    button.set_enabled(false);
    assert!(!button.is_enabled());
    button.set_enabled(false);
    assert!(!button.is_enabled());
    button.set_enabled(true);
    assert!(button.is_enabled());
}
