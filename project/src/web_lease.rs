use std::cell::RefCell;
use std::rc::Rc;

use db::ProjectId;
use js_sys::{Function, Object, Promise, Reflect};
use wasm_bindgen::closure::Closure;
use wasm_bindgen::{JsCast, JsValue};
use wasm_bindgen_futures::JsFuture;

pub struct WebProjectWriteLease {
    project: ProjectId,
    release: Option<Function>,
    _callback: Closure<dyn FnMut(JsValue) -> Promise>,
    _request: Promise,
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
            release: Some(release),
            _callback: callback,
            _request: request_promise,
        })
    }
}

impl Drop for WebProjectWriteLease {
    fn drop(&mut self) {
        if let Some(release) = self.release.take() {
            let _ = release.call1(&JsValue::UNDEFINED, &JsValue::UNDEFINED);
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
