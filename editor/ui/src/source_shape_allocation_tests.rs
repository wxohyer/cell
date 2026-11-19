//! SourceShape预算primitive；完整UI作者/冷恢复仍由原oracle和正式长流程分别验证。
use super::*;
use source_shape_allocation::{PRECISE, Tokens};

#[derive(Default)]
struct Budget {
    calls: Vec<(u64, u64, u64)>,
    left: Option<[u64; 3]>,
    cancel_at: Option<usize>,
}
impl cell_project::ProjectDomainPreparationBudget for Budget {
    fn reserve(&mut self, work: u64, stage: u64, resident: u64) -> Result<(), ProjectCommandError> {
        self.calls.push((work, stage, resident));
        if self.cancel_at == Some(self.calls.len()) {
            return Err(ProjectCommandError::new(
                ProjectErrorCode::Cancelled,
                "source test cancelled",
            ));
        }
        if let Some(left) = self.left.as_mut() {
            let need = [work, stage, resident];
            if (0..3).any(|i| left[i] < need[i]) {
                return Err(ProjectCommandError::new(
                    ProjectErrorCode::BudgetExceeded,
                    "source test exhausted",
                ));
            }
            for i in 0..3 {
                left[i] -= need[i];
            }
        }
        Ok(())
    }
}
fn bytes(text_token: &str) -> Vec<u8> {
    format!(r#"{{"nodes":[{{"content":{{"kind":"builtin","text":{text_token},"attributes":{{}}}},"children":[]}}],"stylesheet":""}}"#).into_bytes()
}
fn scanner(raw: &[u8]) -> Budget {
    let mut budget = Budget::default();
    prepaid_source_shape(raw, &mut budget).unwrap();
    budget
}
fn shape(raw: &[u8]) -> (u64, bool, u64, u64, u64) {
    let s = count_source_shape(raw).unwrap();
    (
        s.nodes,
        s.builtin_profile,
        s.style.retained,
        s.class_bytes,
        s.class_items,
    )
}
fn resident(b: &Budget) -> u64 {
    b.calls.iter().map(|v| v.2).sum()
}
fn parses() -> u64 {
    SOURCE_SHAPE_PARSES.with(std::cell::Cell::get)
}

#[test]
fn plain_and_escaped_large_ignored_text_keep_numeric_scanner_shape_and_native_fee() {
    let small = bytes(r#""small""#);
    let plain = bytes(&serde_json::to_string(&"x".repeat(65 * 1024)).unwrap());
    let escaped = bytes(&format!("\"{}\"", "\\u0078".repeat(65 * 1024)));
    let small_budget = scanner(&small);
    for raw in [&plain, &escaped] {
        assert_eq!(shape(raw), (1, true, 0, 0, 0));
        let b = scanner(raw);
        let n = raw.len() as u64;
        assert_eq!(b.calls[0].0, 8 * n + 256);
        let cache = property_scope::opening_upper(1, n).unwrap();
        let cache_fee = (cache.work_units, cache.staged_bytes, cache.resident_bytes);
        assert_eq!(b.calls.last().copied(), Some(cache_fee));
        if PRECISE {
            assert_eq!(
                resident(&b),
                resident(&small_budget),
                "ignore_str must not decode/copy even escaped text"
            );
            assert_eq!(b.calls.len(), 3);
        } else {
            assert_eq!(
                b.calls,
                vec![(8 * n + 256, 4 * n + 256, 4 * n + 256), cache_fee]
            );
        }
    }
}

#[test]
fn inactive_literal_key_ignores_its_whole_nested_value_but_active_and_escaped_keys_do_not() {
    let ignored = format!(
        r#"{{"nodes":[{{"content":{{"kind":"builtin","attributes":{{}},"text":{{"nodes":"{}","kind":1.234567890123456789012345678901,"class":"{}"}}}},"children":[{{"slot":{{"nodes":1.234567890123456789012345678901,"stylesheet":"{}"}}}}]}}],"stylesheet":""}}"#,
        "x".repeat(65 * 1024),
        "\\u0078".repeat(1024),
        "x".repeat(65 * 1024)
    );
    let tokens = source_shape_allocation::scan(ignored.as_bytes()).unwrap();
    assert!(
        !tokens.numeric_slow,
        "all nested tokens are consumed by original IgnoredAny"
    );
    assert!(tokens.string_bytes < 1024 && tokens.escaped_max == 0);
    assert_eq!(shape(ignored.as_bytes()), (1, true, 0, 0, 0));
    let ordinary = bytes(&serde_json::to_string(&"x".repeat(65 * 1024)).unwrap());
    let escaped = String::from_utf8(ordinary.clone())
        .unwrap()
        .replace("\"text\"", "\"te\\u0078t\"");
    assert_eq!(shape(&ordinary), shape(escaped.as_bytes()));
    if PRECISE {
        assert!(resident(&scanner(escaped.as_bytes())) > resident(&scanner(&ordinary)));
    }
    let active = br#"{"nodes":"a structurally wrong string"}"#;
    assert!(source_shape_allocation::scan(active).unwrap().string_bytes > 20);
    assert!(count_source_shape(active).is_err());
}

#[test]
fn owned_long_keys_kind_and_escaped_string_scratch_are_charged_before_some_or_none() {
    let baseline = bytes(r#""""#);
    let plain = scanner(&baseline);
    for escaped in [false, true] {
        let key = if escaped {
            "\\u006b".repeat(1024)
        } else {
            "k".repeat(1024)
        };
        let raw = format!(
            r#"{{"nodes":[{{"content":{{"kind":"bu\u0069ltin","attributes":{{"{key}":"ignored"}}}},"children":[]}}],"stylesheet":""}}"#
        );
        assert_eq!(shape(raw.as_bytes()), (1, true, 0, 0, 0));
        let b = scanner(raw.as_bytes());
        if PRECISE {
            assert!(resident(&b) > resident(&plain) + 1024);
        }
    }
    let raw = format!(
        r#"{{"nodes":[{{"content":{{"kind":"{}"}}}}]}}"#,
        "k".repeat(65 * 1024)
    );
    let mut budget = Budget::default();
    assert!(
        !prepaid_source_shape(raw.as_bytes(), &mut budget)
            .unwrap()
            .builtin_profile
    );
    assert_eq!(shape(raw.as_bytes()), (1, false, 0, 0, 0));
    assert!(
        resident(&budget) > 65 * 1024,
        "owned kind was really allocated even on the wide/None path"
    );
}

#[test]
fn class_stylesheet_escaping_and_lowercase_preserve_the_original_shape_projection() {
    let plain=br#"{"nodes":[{"content":{"kind":"builtin","attributes":{"class":"hot cold"}}}],"stylesheet":".hot { color: #ffffff; }"}"#;
    let escaped=br#"{"nodes":[{"content":{"kind":"builtin","attributes":{"class":"hot \u0063old"}}}],"stylesheet":".hot \u007b color: #ffffff; \u007d"}"#;
    assert_eq!(shape(plain), shape(escaped));
    assert_eq!((shape(plain).3, shape(plain).4), (8, 2));
    assert!(shape(plain).2 > 0);
    let first = source_shape_allocation::scan(plain)
        .unwrap()
        .allocation()
        .unwrap();
    let second = source_shape_allocation::scan(escaped)
        .unwrap()
        .allocation()
        .unwrap();
    assert!(
        second.bytes > first.bytes,
        "decoded scratch and stylesheet lowercase are not free"
    );
    assert_eq!(first.bytes, first.work);
    // 4097跨过4096容量边界：累计growth上界数据16404，再加单个Vec头/对齐。
    let scratch = Tokens {
        escaped_max: 4097,
        ..Default::default()
    }
    .allocation()
    .unwrap();
    assert_eq!(
        scratch.bytes,
        16404 + std::mem::size_of::<Vec<u8>>() as u64 + 32
    );
    let numeric = Tokens {
        escaped_max: 4097,
        numeric_max: 8193,
        ..Default::default()
    }
    .allocation()
    .unwrap();
    assert_eq!(
        numeric.bytes,
        32788 + std::mem::size_of::<Vec<u8>>() as u64 + 32
    );
}

#[test]
fn bounded_wrong_string_diagnostics_reject_without_echoing_author_payload() {
    let token = serde_json::to_string(&"private_payload_".repeat(8192)).unwrap();
    let cases = [
        token.clone(),
        format!(r#"{{"nodes":{token}}}"#),
        format!(r#"{{"nodes":[{token}]}}"#),
        format!(r#"{{"nodes":[{{"content":{token}}}]}}"#),
        format!(r#"{{"nodes":[{{"content":{{"kind":"builtin","attributes":{token}}}}}]}}"#),
        format!(r#"{{"nodes":[{{"content":{{"kind":"builtin"}},"children":{token}}}]}}"#),
        format!(r#"{{"nodes":[{{"content":{{"kind":"builtin"}},"children":[{token}]}}]}}"#),
        format!(r#"{{"nodes":[{{"content":{{"kind":"builtin"}}}}],"public_slots":{token}}}"#),
    ];
    for raw in cases {
        let mut budget = Budget::default();
        let error = working_open_upper(raw.as_bytes(), &mut budget).unwrap_err();
        assert_eq!(error.code, ProjectErrorCode::AdapterFailure);
        assert!(error.message.len() < 256 && !error.message.contains("private_payload_"));
        assert!(count_source_shape(raw.as_bytes()).is_err());
    }
}

#[test]
fn depth_malformed_unknown_and_escaped_duplicate_fields_keep_the_original_reject_set() {
    let base = String::from_utf8(bytes(r#""ok""#)).unwrap();
    let nested = format!(
        r#"{{"nodes":[{{"content":{{"kind":"builtin"}}}}],"attachment":{}0{}}}"#,
        "[".repeat(120),
        "]".repeat(120)
    );
    assert_eq!(shape(nested.as_bytes()).1, false);
    let wrong = [
        format!(r#"{{"nodes":[],{}}}"#, &base[1..base.len() - 1]),
        format!(r#"{{"n\u006fdes":[],{}}}"#, &base[1..base.len() - 1]),
        format!(r#"{{"unknown_root":null,{}}}"#, &base[1..base.len() - 1]),
        format!(
            r#"{{"nodes":[{{}}],"attachment":{}0{}}}"#,
            "[".repeat(130),
            "]".repeat(130)
        ),
        format!("{base} {{}}"),
        "{\"nodes\":[".into(),
    ];
    for raw in wrong {
        assert!(count_source_shape(raw.as_bytes()).is_err());
    }
    let mut value: serde_json::Value = serde_json::from_str(&base).unwrap();
    value["nodes"] = serde_json::json!({});
    assert!(count_source_shape(&serde_json::to_vec(&value).unwrap()).is_err());
}

#[test]
fn wrong_numeric_roundtrip_allocations_are_one_bounded_error_branch_not_ignored_slot_cost() {
    let integer = source_shape_allocation::scan(b"-9999999999999999999").unwrap();
    assert!(!integer.numeric_slow);
    for number in [
        "1.000000000000000000000000000000000000000000000000000000000001",
        "2.2250738585072014e-308",
        "1e999999999999999999999999999",
    ] {
        let tokens = source_shape_allocation::scan(number.as_bytes()).unwrap();
        assert!(tokens.numeric_slow);
        let plain = Tokens {
            numeric_slow: false,
            ..tokens
        }
        .allocation()
        .unwrap();
        let slow = tokens.allocation().unwrap();
        assert!(slow.bytes > plain.bytes && slow.work > slow.bytes);
        let mut budget = Budget::default();
        assert!(working_open_upper(number.as_bytes(), &mut budget).is_err());
    }
    let ignored=br#"{"nodes":[{"content":{"kind":"builtin"},"children":[{"slot":{"weight":1.234567890123456789012345678901}}]}]}"#;
    assert!(!source_shape_allocation::scan(ignored).unwrap().numeric_slow);
    assert_eq!(shape(ignored), (1, true, 0, 0, 0));
}

#[test]
fn every_funding_axis_and_cancellation_fail_before_serde_and_overflow_never_wraps() {
    let raw = bytes(r#""funding""#);
    for axis in 0..3 {
        let mut left = [u64::MAX; 3];
        left[axis] = 0;
        let mut budget = Budget {
            left: Some(left),
            ..Default::default()
        };
        let before = parses();
        assert_eq!(
            working_open_upper(&raw, &mut budget).unwrap_err().code,
            ProjectErrorCode::BudgetExceeded
        );
        assert_eq!(parses(), before);
    }
    let phases = if PRECISE { 2 } else { 1 };
    for phase in 1..=phases {
        let mut budget = Budget {
            cancel_at: Some(phase),
            ..Default::default()
        };
        let before = parses();
        assert_eq!(
            working_open_upper(&raw, &mut budget).unwrap_err().code,
            ProjectErrorCode::Cancelled
        );
        assert_eq!(parses(), before);
    }
    let mut cache_cancel = Budget {
        cancel_at: Some(phases + 1),
        ..Default::default()
    };
    let before_cache = parses();
    assert_eq!(
        working_open_upper(&raw, &mut cache_cancel)
            .unwrap_err()
            .code,
        ProjectErrorCode::Cancelled
    );
    assert_eq!(
        parses(),
        before_cache + 1,
        "numeric cache reserve follows the prepaid source-shape visitor"
    );
    assert_eq!(cache_cancel.calls.len(), phases + 1);
    if PRECISE {
        let mut budget = Budget {
            left: Some([
                u64::MAX,
                u64::MAX,
                source_shape_allocation::diagnostic_bytes(),
            ]),
            ..Default::default()
        };
        let before = parses();
        assert_eq!(
            working_open_upper(&raw, &mut budget).unwrap_err().code,
            ProjectErrorCode::BudgetExceeded
        );
        assert_eq!(parses(), before);
        assert_eq!(budget.calls.len(), 2);
    }
    assert!(
        Tokens {
            strings: u64::MAX,
            ..Default::default()
        }
        .allocation()
        .is_err()
    );
    assert!(
        Tokens {
            escaped_max: u64::MAX,
            ..Default::default()
        }
        .allocation()
        .is_err()
    );
}
