use super::*;

#[test]
fn report_counter_accepts_exact_bound_and_rejects_next_write_without_growth() {
    use std::io::Write;
    let mut count = ReportByteCount(MAX_REPORT_BYTES - 3);
    count.write_all(b"end").unwrap();
    assert_eq!(count.0, MAX_REPORT_BYTES);
    assert!(count.write_all(b"!").is_err());
    assert_eq!(count.0, MAX_REPORT_BYTES);
    assert!(ReportByteCount(usize::MAX).write_all(b"!").is_err());
}
