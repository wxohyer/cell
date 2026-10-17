//! Deliberately faulty test driver, built only by process-fault-peer. Not a helper.
#[cfg(all(unix, not(target_arch = "wasm32")))]
fn main() {
    use cell_blueprint_function_wasm::process_protocol as p;
    use sha2::{Digest, Sha256};
    use std::{
        io::{self, Write},
        thread,
        time::Duration,
    };
    let mode = std::env::args().nth(1).unwrap_or_else(|| "echo".into());
    let hang = || thread::sleep(Duration::from_secs(60));
    if mode == "no-hello" || mode == "blocked-input" {
        hang();
        return;
    }
    if mode == "crash" {
        std::process::exit(42)
    }
    if mode == "eof" {
        return;
    }
    let mut input = io::stdin().lock();
    let mut output = io::stdout().lock();
    let (kind, nonce, header) = p::read_frame(&mut input).unwrap();
    assert_eq!(kind, p::Kind::Job);
    let job = p::JobHeader::decode(&header).unwrap();
    if mode == "partial-header" {
        output.write_all(b"CEL").unwrap();
        return;
    }
    if mode == "partial-body" {
        output
            .write_all(&p::header(p::Kind::Ready, nonce, p::JOB_BYTES).unwrap())
            .unwrap();
        output.write_all(&[1]).unwrap();
        return;
    }
    if mode == "oversized" {
        let mut h = p::header(p::Kind::Candidate, nonce, 0).unwrap();
        h[28..].copy_from_slice(&u32::MAX.to_le_bytes());
        output.write_all(&h).unwrap();
        return;
    }
    if mode == "unknown-kind" {
        let mut h = p::header(p::Kind::Ready, nonce, 0).unwrap();
        h[10..12].copy_from_slice(&999u16.to_le_bytes());
        output.write_all(&h).unwrap();
        return;
    }
    if mode == "wrong-nonce" {
        let mut wrong = nonce;
        wrong[0] ^= 255;
        p::write_frame(&mut output, p::Kind::Ready, wrong, &header).unwrap();
        return;
    }
    if mode == "bad-version" || mode == "zero-nonce" {
        let mut h = p::header(p::Kind::Ready, nonce, p::JOB_BYTES).unwrap();
        if mode == "bad-version" {
            h[8..10].copy_from_slice(&99u16.to_le_bytes());
        } else {
            h[12..28].fill(0);
        }
        output.write_all(&h).unwrap();
        return;
    }
    if mode == "early-candidate" {
        p::write_frame(&mut output, p::Kind::Candidate, nonce, &[]).unwrap();
        return;
    }
    if mode == "wrong-digest" || mode == "wrong-policy" {
        let mut wrong = header.clone();
        wrong[if mode == "wrong-digest" { 13 } else { 141 }] ^= 1;
        p::write_frame(&mut output, p::Kind::Ready, nonce, &wrong).unwrap();
        return;
    }
    if mode == "wrong-profile" {
        let mut wrong = header.clone();
        wrong[0] = if wrong[0] == 1 { 2 } else { 1 };
        p::write_frame(&mut output, p::Kind::Ready, nonce, &wrong).unwrap();
        return;
    }
    if mode == "late-ready" {
        thread::sleep(Duration::from_millis(200));
    }
    p::write_frame(&mut output, p::Kind::Ready, nonce, &header).unwrap();
    if mode == "blocked-send" {
        hang();
        return;
    }
    let (k, n, module) = p::read_frame(&mut input).unwrap();
    assert_eq!((k, n), (p::Kind::Module, nonce));
    assert_eq!(module.len(), job.module_bytes as usize);
    assert_eq!(<[u8; 32]>::from(Sha256::digest(&module)), job.module_digest);
    let (k, n, control) = p::read_frame(&mut input).unwrap();
    assert_eq!((k, n), (p::Kind::Control, nonce));
    assert_eq!(control.len(), job.control_bytes as usize);
    let mut payloads = p::Payloads::default();
    loop {
        let (k, n, body) = p::read_frame(&mut input).unwrap();
        assert_eq!(n, nonce);
        if k == p::Kind::InputsEnd {
            assert!(body.is_empty());
            break;
        }
        assert_eq!(k, p::Kind::InputChunk);
        payloads
            .ingest(&body, job.input_bytes as usize, job.input_slots as usize)
            .unwrap();
    }
    assert!(payloads.complete());
    assert_eq!(payloads.values().len(), job.input_slots as usize);
    if mode == "hang-prepare" {
        hang();
        return;
    }
    p::write_frame(&mut output, p::Kind::Prepared, nonce, &[]).unwrap();
    if mode == "hang-read" {
        output
            .write_all(&p::header(p::Kind::Candidate, nonce, 5).unwrap())
            .unwrap();
        output.write_all(&[1]).unwrap();
        output.flush().unwrap();
        hang();
        return;
    }
    if mode == "hang-execute" {
        hang();
        return;
    }
    if mode == "stderr-flood" {
        let mut err = io::stderr().lock();
        for _ in 0..8 {
            err.write_all(&[7; 8192]).unwrap();
        }
        hang();
        return;
    }
    if mode == "child-failure" {
        p::write_frame(&mut output, p::Kind::Failed, nonce, &[3, 0]).unwrap();
        return;
    }
    if mode == "output-over-budget" {
        let body = p::chunk_body(1, 0, 1024, &[1]).unwrap();
        p::write_frame(&mut output, p::Kind::OutputChunk, nonce, &body).unwrap();
        return;
    }
    if mode == "status1" {
        p::write_frame(
            &mut output,
            p::Kind::CandidateStatus1,
            nonce,
            &vec![1; p::MAX_CONTROL],
        )
        .unwrap();
        return;
    }
    for (slot, data) in payloads.values() {
        if data.is_empty() {
            p::write_frame(
                &mut output,
                p::Kind::OutputChunk,
                nonce,
                &p::chunk_body(*slot, 0, 0, &[]).unwrap(),
            )
            .unwrap();
        } else {
            for (offset, chunk) in data.chunks(p::MAX_CONTROL - 12).enumerate() {
                let body = p::chunk_body(
                    *slot,
                    (offset * (p::MAX_CONTROL - 12)) as u32,
                    data.len() as u32,
                    chunk,
                )
                .unwrap();
                p::write_frame(&mut output, p::Kind::OutputChunk, nonce, &body).unwrap();
            }
        }
    }
    p::write_frame(&mut output, p::Kind::Candidate, nonce, &control).unwrap();
    if mode == "double-terminal" {
        p::write_frame(&mut output, p::Kind::Candidate, nonce, &control).unwrap();
    }
    if mode == "partial-result" {
        output.write_all(b"CELL").unwrap();
        return;
    }
    if mode == "fake-success" {
        hang();
    }
}
#[cfg(any(not(unix), target_arch = "wasm32"))]
fn main() {
    eprintln!("process fault peer is Unix-only");
    std::process::exit(2);
}
