//! Allocation oracle runs as its own test binary, independently of implementation.
use eui::{StyleSheet, UiDocument};
use std::{
    alloc::{GlobalAlloc, Layout, System},
    cell::Cell,
};

struct Counter;
thread_local! { static COUNT:Cell<Option<usize>>=const{Cell::new(None)}; }
thread_local! { static BYTES:Cell<Option<usize>>=const{Cell::new(None)}; }
fn allocated(bytes: usize) {
    let _ = COUNT.try_with(|count| {
        if let Some(n) = count.get() {
            count.set(Some(n + 1));
        }
    });
    let _ = BYTES.try_with(|count| {
        if let Some(n) = count.get() {
            count.set(Some(n + bytes));
        }
    });
}
unsafe impl GlobalAlloc for Counter {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        allocated(layout.size());
        unsafe { System.alloc(layout) }
    }
    unsafe fn alloc_zeroed(&self, layout: Layout) -> *mut u8 {
        allocated(layout.size());
        unsafe { System.alloc_zeroed(layout) }
    }
    unsafe fn realloc(&self, ptr: *mut u8, old: Layout, new: usize) -> *mut u8 {
        allocated(new);
        unsafe { System.realloc(ptr, old, new) }
    }
    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        unsafe { System.dealloc(ptr, layout) }
    }
}

#[test]
fn declaration_clone_native_bound_covers_independent_real_map_clones() {
    use std::collections::BTreeMap;
    for entries in [0, 1, 5, 6, 11, 12, 31, 128] {
        let map: BTreeMap<String, String> = (0..entries)
            .map(|n| {
                (
                    format!("key-{n:04}"),
                    format!("value-{n}-{}", "x".repeat(n % 23)),
                )
            })
            .collect();
        let css = format!(
            "Label {{ {} }}",
            map.iter()
                .map(|(k, v)| format!("{k}:{v}"))
                .collect::<Vec<_>>()
                .join(";")
        );
        let sheet = StyleSheet::parse(&css).unwrap();
        let doc = UiDocument::parse("<Label />").unwrap();
        let shape = sheet.authoring_resolve_shape(&doc.root).unwrap();
        BYTES.with(|count| count.set(Some(0)));
        let copied = std::hint::black_box(map.clone());
        let bytes = BYTES.with(|count| count.replace(None).unwrap());
        assert_eq!(map, copied);
        assert!(
            bytes as u64 <= shape.declaration_clones.clone_staged_bytes_upper().unwrap(),
            "{entries} entries allocated {bytes}"
        );
    }
}
#[global_allocator]
static ALLOCATOR: Counter = Counter;

#[test]
fn successful_parse_sheet_and_resolve_shapes_allocate_nothing() {
    let css = "/* joins */L/*x*/abel.a.a,#selected.b { COLOR: red; color:token(color.text); width:12; } .absent{padding:1;}";
    let sheet = StyleSheet::parse(css).unwrap();
    let doc = UiDocument::parse(
        "<Label id='selected' class=' a\tb a ' style='x:1;x:2;y:token(color.accent)' />",
    )
    .unwrap();
    COUNT.with(|count| count.set(Some(0)));
    for _ in 0..8 {
        std::hint::black_box(StyleSheet::authoring_parse_shape(css).unwrap());
        std::hint::black_box(sheet.authoring_shape().unwrap());
        std::hint::black_box(sheet.authoring_resolve_shape(&doc.root).unwrap());
    }
    let count = COUNT.with(|count| count.replace(None).unwrap());
    assert_eq!(count, 0, "count-only successful shapes allocated");
}
