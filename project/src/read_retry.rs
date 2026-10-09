//! Bounded retries for a single immutable session read, never for accepting writes.
use crate::{ProjectSessionErrorCode as Code, ProjectSessionPortError as Error};
use cell_storage::OperationContext;

pub async fn retry_immutable_session_read<T, F, Fut>(
    context: &OperationContext,
    operation: &'static str,
    mut read: F,
) -> Result<T, Error>
where
    F: FnMut() -> Fut,
    Fut: std::future::Future<Output = Result<T, Error>>,
{
    for attempt in 0..=8 {
        context
            .check(0)
            .map_err(|e| Error::new(Code::Cancelled, operation, e.to_string()))?;
        match read().await {
            Err(cause) if cause.code() == Code::Busy && attempt < 8 => {
                let milliseconds = 16u32 << attempt.min(3);
                #[cfg(not(target_arch = "wasm32"))]
                std::thread::sleep(std::time::Duration::from_millis(milliseconds as u64));
                #[cfg(target_arch = "wasm32")]
                {
                    let promise = js_sys::Promise::new(&mut |resolve, reject| {
                        if let Some(window) = web_sys::window() {
                            if let Err(cause) = window
                                .set_timeout_with_callback_and_timeout_and_arguments_0(
                                    &resolve,
                                    milliseconds as i32,
                                )
                            {
                                let _ = reject.call1(&wasm_bindgen::JsValue::UNDEFINED, &cause);
                            }
                        } else {
                            let _ = reject.call1(
                                &wasm_bindgen::JsValue::UNDEFINED,
                                &wasm_bindgen::JsValue::from_str(
                                    "immutable read retry requires a browser window",
                                ),
                            );
                        }
                    });
                    wasm_bindgen_futures::JsFuture::from(promise)
                        .await
                        .map_err(|_| {
                            Error::new(
                                Code::Unsupported,
                                operation,
                                "immutable read retry timer unavailable",
                            )
                        })?;
                }
            }
            result => return result,
        }
    }
    unreachable!("bounded immutable read returns on its last attempt")
}

#[cfg(all(test, not(target_arch = "wasm32")))]
mod tests {
    use super::*;
    #[test]
    fn busy_is_bounded_and_permission_failures_are_not_replayed() {
        let mut calls = 0;
        let result: Result<(), _> = pollster::block_on(retry_immutable_session_read(
            &OperationContext::default(),
            "test bounded read",
            || {
                calls += 1;
                async { Err(Error::new(Code::Busy, "test bounded read", "busy")) }
            },
        ));
        assert_eq!(calls, 9);
        assert_eq!(result.unwrap_err().code(), Code::Busy);
        let mut denied = 0;
        let result: Result<(), _> = pollster::block_on(retry_immutable_session_read(
            &OperationContext::default(),
            "test denied read",
            || {
                denied += 1;
                async {
                    Err(Error::new(
                        Code::PermissionDenied,
                        "test denied read",
                        "denied",
                    ))
                }
            },
        ));
        assert_eq!(denied, 1);
        assert_eq!(result.unwrap_err().code(), Code::PermissionDenied);
    }
    #[test]
    fn retries_only_busy_and_keeps_the_captured_read_input() {
        let mut calls = 0;
        let result = pollster::block_on(retry_immutable_session_read(
            &OperationContext::default(),
            "test read",
            || {
                calls += 1;
                let result = if calls < 3 {
                    Err(Error::new(Code::Busy, "test read", "busy"))
                } else {
                    Ok(42)
                };
                async move { result }
            },
        ))
        .unwrap();
        assert_eq!((result, calls), (42, 3));
        let mut rejected = 0;
        let result: Result<(), _> = pollster::block_on(retry_immutable_session_read(
            &OperationContext::default(),
            "test read",
            || {
                rejected += 1;
                async { Err(Error::new(Code::RevisionConflict, "test read", "changed")) }
            },
        ));
        assert_eq!(rejected, 1);
        assert_eq!(result.unwrap_err().code(), Code::RevisionConflict);
    }
}
