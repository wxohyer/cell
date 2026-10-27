use std::cell::RefCell;
use std::collections::BTreeMap;
use std::rc::Rc;

use db::ProjectId;
use js_sys::{Function, Object, Promise, Reflect};
use wasm_bindgen::closure::Closure;
use wasm_bindgen::{JsCast, JsValue};
use wasm_bindgen_futures::{JsFuture, spawn_local};

/// 只保留本 realm 已最终 Drop、尚未收到浏览器释放回执的原请求。
/// 它不是租约或授锁证明；每次写入仍必须取得真实 ifAvailable grant。
struct LocalReleaseCompletion {
    request: Promise,
}

thread_local! {
    static LOCAL_RELEASE_COMPLETIONS: RefCell<BTreeMap<String, Rc<LocalReleaseCompletion>>> =
        RefCell::new(BTreeMap::new());
}

fn clear_local_release(name: &str, completed: &Rc<LocalReleaseCompletion>) {
    LOCAL_RELEASE_COMPLETIONS.with(|pending| {
        let mut pending = pending.borrow_mut();
        if pending
            .get(name)
            .is_some_and(|current| Rc::ptr_eq(current, completed))
        {
            pending.remove(name);
        }
    });
}

fn remember_local_release(name: String, request: Promise) {
    let completion = Rc::new(LocalReleaseCompletion { request });
    LOCAL_RELEASE_COMPLETIONS.with(|pending| {
        pending
            .borrow_mut()
            .insert(name.clone(), completion.clone());
    });
    // 仅等待原 navigator.locks.request 的一次真实完成；完成即自动清理，
    // 即使此名字不再申请，也不积累历史记录。未来申请者共享同一 Promise。
    spawn_local(async move {
        let _ = JsFuture::from(completion.request.clone()).await;
        clear_local_release(&name, &completion);
    });
}

async fn await_local_release(project: ProjectId, name: &str) -> Result<(), WebProjectLeaseError> {
    let completion = LOCAL_RELEASE_COMPLETIONS.with(|pending| pending.borrow().get(name).cloned());
    if let Some(completion) = completion {
        let result = JsFuture::from(completion.request.clone()).await;
        clear_local_release(name, &completion);
        result.map_err(js_error)?;
        // 并发申请若产生了另一代本地释放，不追随无界交接队列；保持 Busy，
        // 也不能让旧回执清掉新条目或绕过下一次真实授锁。
        if LOCAL_RELEASE_COMPLETIONS.with(|pending| pending.borrow().contains_key(name)) {
            return Err(WebProjectLeaseError::Busy(project));
        }
    }
    Ok(())
}

pub struct WebProjectWriteLease {
    project: ProjectId,
    name: String,
    release: Option<Function>,
    _callback: Closure<dyn FnMut(JsValue) -> Promise>,
    request: Promise,
}

impl WebProjectWriteLease {
    pub fn project(&self) -> ProjectId {
        self.project
    }
    pub(crate) fn check_held(&self) -> Result<(), WebProjectLeaseError> {
        if self.release.is_some() {
            Ok(())
        } else {
            Err(WebProjectLeaseError::AcquireProtocol)
        }
    }

    pub async fn acquire(project: ProjectId) -> Result<Self, WebProjectLeaseError> {
        Self::acquire_named(project, &format!("cell-baseline-1-project-write:{project}")).await
    }

    pub(crate) async fn acquire_index(project: ProjectId) -> Result<Self, WebProjectLeaseError> {
        Self::acquire_named(project, "cell-baseline-1-project-index-write").await
    }

    async fn acquire_named(project: ProjectId, name: &str) -> Result<Self, WebProjectLeaseError> {
        await_local_release(project, name).await?;
        let navigator = web_sys::window()
            .ok_or(WebProjectLeaseError::WindowUnavailable)?
            .navigator();
        let locks =
            Reflect::get(navigator.as_ref(), &JsValue::from_str("locks")).map_err(js_error)?;
        if locks.is_null() || locks.is_undefined() {
            return Err(WebProjectLeaseError::Unsupported);
        }
        let request = Reflect::get(&locks, &JsValue::from_str("request"))
            .map_err(js_error)?
            .dyn_into::<Function>()
            .map_err(js_error)?;

        let release_slot = Rc::new(RefCell::new(None::<Function>));
        let release_target = Rc::clone(&release_slot);
        let hold = Promise::new(&mut move |resolve, _reject| {
            *release_target.borrow_mut() = Some(resolve);
        });

        let acquired_slot = Rc::new(RefCell::new(None::<Function>));
        let acquired_target = Rc::clone(&acquired_slot);
        let acquired = Promise::new(&mut move |resolve, _reject| {
            *acquired_target.borrow_mut() = Some(resolve);
        });
        let acquired_resolver = Rc::clone(&acquired_slot);
        let hold_for_callback = hold.clone();
        let callback = Closure::<dyn FnMut(JsValue) -> Promise>::new(move |lock: JsValue| {
            let available = !lock.is_null() && !lock.is_undefined();
            if let Some(resolve) = acquired_resolver.borrow_mut().take() {
                let _ = resolve.call1(&JsValue::UNDEFINED, &JsValue::from_bool(available));
            }
            if available {
                hold_for_callback.clone()
            } else {
                Promise::resolve(&JsValue::UNDEFINED)
            }
        });

        let options = Object::new();
        Reflect::set(
            options.as_ref(),
            &JsValue::from_str("ifAvailable"),
            &JsValue::TRUE,
        )
        .map_err(js_error)?;
        let request_promise = request
            .call3(
                &locks,
                &JsValue::from_str(name),
                options.as_ref(),
                callback.as_ref().unchecked_ref(),
            )
            .map_err(js_error)?
            .dyn_into::<Promise>()
            .map_err(js_error)?;

        let available = JsFuture::from(acquired)
            .await
            .map_err(js_error)?
            .as_bool()
            .unwrap_or(false);
        if !available {
            return Err(WebProjectLeaseError::Busy(project));
        }
        let release = release_slot
            .borrow_mut()
            .take()
            .ok_or(WebProjectLeaseError::AcquireProtocol)?;
        Ok(Self {
            project,
            name: name.into(),
            release: Some(release),
            _callback: callback,
            request: request_promise,
        })
    }
}

impl Drop for WebProjectWriteLease {
    fn drop(&mut self) {
        if let Some(release) = self.release.take() {
            if release
                .call1(&JsValue::UNDEFINED, &JsValue::UNDEFINED)
                .is_ok()
            {
                // resolve hold 只发起释放；原 request Promise 完成才证明浏览器
                // 已释放。登记发生在当前同步栈，不会先发出下一次同名申请。
                remember_local_release(self.name.clone(), self.request.clone());
            }
        }
    }
}

fn js_error(value: JsValue) -> WebProjectLeaseError {
    WebProjectLeaseError::Browser(value.as_string().unwrap_or_else(|| format!("{value:?}")))
}

#[derive(Debug, thiserror::Error)]
pub enum WebProjectLeaseError {
    #[error("browser Window is unavailable")]
    WindowUnavailable,
    #[error("browser Web Locks API is unavailable")]
    Unsupported,
    #[error("project {0} is already open for writing in another browser tab")]
    Busy(ProjectId),
    #[error("browser Web Locks callback did not provide a release handle")]
    AcquireProtocol,
    #[error("browser Web Locks request failed: {0}")]
    Browser(String),
}
