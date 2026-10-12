use super::*;
use sha2::Digest;
#[test]
fn stored_png_cross_decodes_multiple_blocks_and_exact_forecast() {
    for (w, h) in [
        (1, 1),
        (31, 7),
        (256, 257),
        (64, 255),
        (64, 256),
        (64, 510),
        (255, 64),
        (255, 65),
    ] {
        let rgba: Vec<u8> = (0..w * h * 4).map(|n| (n % 251) as u8).collect();
        let forecast = estimate(w, h).unwrap();
        let mut bytes = Vec::new();
        let receipt = write_rgba8(&mut bytes, &rgba, w, h, &|| false, |n| {
            assert_eq!(n, forecast.scratch_bytes);
            Ok(())
        })
        .unwrap();
        assert_eq!(bytes.len() as u64, forecast.output_bytes);
        assert_eq!(receipt.bytes, forecast.output_bytes);
        assert_eq!(
            image::load_from_memory(&bytes)
                .unwrap()
                .into_rgba8()
                .as_raw(),
            &rgba
        );
        assert_eq!(receipt.scratch_capacity_bytes, BLOCK);
        assert_eq!(
            <[u8; 32]>::from(sha2::Sha256::digest(&bytes)),
            receipt.sha256
        );
    }
}
#[test]
fn stored_png_cancel_admission_and_bad_layout_do_not_write() {
    let mut bytes = Vec::new();
    assert!(write_rgba8(&mut bytes, &[0; 4], 1, 1, &|| true, |_| Ok(())).is_err());
    assert!(bytes.is_empty());
    assert!(
        write_rgba8(&mut bytes, &[0; 4], 1, 1, &|| false, |_| Err::<(), String>(
            "budget".into()
        ))
        .is_err()
    );
    assert!(bytes.is_empty());
    assert!(write_rgba8(&mut bytes, &[0; 3], 1, 1, &|| false, |_| Ok(())).is_err());
    assert!(bytes.is_empty());
    assert!(estimate(0, 1).is_err());
    assert!(estimate(8193, 1).is_err());
}

#[test]
fn stored_png_partial_write_failure_and_midstream_cancel_retain_no_success() {
    use std::cell::Cell;
    use std::rc::Rc;
    struct Guard(Rc<Cell<usize>>);
    impl Drop for Guard {
        fn drop(&mut self) {
            self.0.set(self.0.get() + 1);
        }
    }
    struct Writer {
        bytes: Vec<u8>,
        writes: usize,
        fail: bool,
        dropped: Rc<Cell<usize>>,
    }
    impl std::io::Write for Writer {
        fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
            assert_eq!(self.dropped.get(), 0, "guard must outlive every write");
            self.writes += 1;
            if self.fail && self.writes == 4 {
                return Err(std::io::Error::other("injected writer error"));
            }
            let n = bytes.len().min(7);
            self.bytes.extend_from_slice(&bytes[..n]);
            Ok(n)
        }
        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }
    let dropped = Rc::new(Cell::new(0));
    let mut writer = Writer {
        bytes: vec![],
        writes: 0,
        fail: true,
        dropped: dropped.clone(),
    };
    assert!(
        write_rgba8(&mut writer, &[0; 4], 1, 1, &|| false, |_| Ok(Guard(
            dropped.clone()
        )))
        .is_err()
    );
    assert!(!writer.bytes.is_empty());
    assert_eq!(dropped.get(), 1);
    dropped.set(0);
    writer.bytes.clear();
    writer.writes = 0;
    writer.fail = false;
    let checks = Cell::new(0);
    assert!(
        write_rgba8(
            &mut writer,
            &[0; 8],
            1,
            2,
            &|| {
                checks.set(checks.get() + 1);
                checks.get() >= 3
            },
            |_| Ok(Guard(dropped.clone()))
        )
        .is_err()
    );
    assert!(!writer.bytes.is_empty());
    assert!(image::load_from_memory(&writer.bytes).is_err());
    assert_eq!(dropped.get(), 1);
}
