//! Trusted SHA-256 fold, polled cooperatively with real work accounting.
//! Run with the default `macros` feature. No VM or host authorization is implied.
#[cfg(feature = "macros")]
mod demo {
    use cell_blueprint_function::*;
    use sha2::{Digest, Sha256};
    use std::collections::BTreeSet;
    #[blueprint_function(
        id = "sha256_chain",
        version = "1.0.0",
        pure,
        call = "task",
        observations = true,
        capabilities("cell.diagnostic.log", "cell.diagnostic.progress"),
        inputs(
            seed(id = "seed", default = "Cell", max_bytes = 4096),
            rounds(id = "rounds", default = 65536, min = 1, max = 1000000)
        ),
        outputs(digest(id = "digest", max_bytes = 64))
    )]
    fn sha256_chain(ctx: OwnedTaskContext, seed: String, rounds: i64) -> BlueprintTask<String> {
        let initial: [u8; 32] = Sha256::digest(seed.as_bytes()).into();
        let _ = ctx.log("SHA-256 chain started");
        let end = ctx.clone();
        ctx.finite_fold(
            rounds as u64,
            initial,
            |_, state, _| {
                *state = Sha256::digest(*state).into();
                Ok(())
            },
            move |state| {
                let _ = end.log("SHA-256 chain computation finished");
                state.iter().map(|byte| format!("{byte:02x}")).collect()
            },
        )
        .with_progress("iteration count")
    }
    blueprint_library! {id:"org.example.finite_task",namespace:"9ea3c519-79ca-4636-b0ad-289af666ea45",version:"1.0.0",functions:[sha256_chain]}
    pub fn run() {
        let lib = blueprint_library(
            "finite-task-example-1",
            vec![LibraryTarget::Native, LibraryTarget::Web],
        )
        .unwrap();
        let grants: BTreeSet<_> = [task::LOG_CAPABILITY, task::PROGRESS_CAPABILITY]
            .into_iter()
            .map(str::to_owned)
            .collect();
        let mut task = lib
            .start_task_exact(
                &lib.exact_ref("sha256_chain").unwrap(),
                Default::default(),
                &grants,
                Default::default(),
                TaskCancellation::new(),
            )
            .unwrap();
        let mut slices = 0;
        let mut work = 0;
        let mut candidates = 0;
        let output = loop {
            slices += 1;
            let result = task.poll(256);
            candidates += task.drain_observations().len();
            match result {
                NativeTaskPoll::Pending { work_units } => work += work_units,
                NativeTaskPoll::Ready { work_units, result } => {
                    work += work_units;
                    break result.unwrap();
                }
                NativeTaskPoll::Consumed => panic!("result was already consumed"),
            }
        };
        let mut reference: [u8; 32] = Sha256::digest(b"Cell").into();
        for _ in 0..65536 {
            reference = Sha256::digest(reference).into();
        }
        let hex: String = reference.iter().map(|byte| format!("{byte:02x}")).collect();
        assert_eq!(output.values()["digest"], ScalarValue::String(hex.clone()));
        assert_eq!(work, 65536);
        assert_eq!(slices, 256);
        assert_eq!(candidates, 35);
        assert!(matches!(task.poll(256), NativeTaskPoll::Consumed));
        println!("digest={hex}; actual_work={work}; slices={slices}; observations={candidates}");
    }
}
fn main() {
    #[cfg(feature = "macros")]
    demo::run();
    #[cfg(not(feature = "macros"))]
    panic!("finite_task example requires the macros feature");
}
