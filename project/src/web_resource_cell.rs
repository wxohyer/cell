//! Browser operation ownership: no RefCell guard lives across await.
use crate::{ProjectResourceSession, WebProjectError};
use cell_storage::WebHybridStorage;
use std::cell::{Ref, RefCell, RefMut};
type Resource = ProjectResourceSession<WebHybridStorage>;
pub(crate) struct WebResourceCell(RefCell<Option<Resource>>);
impl WebResourceCell {
    pub fn new(resource: Resource) -> Self {
        Self(RefCell::new(Some(resource)))
    }
    pub fn try_borrow(&self) -> Result<Ref<'_, Resource>, ()> {
        Ref::filter_map(self.0.try_borrow().map_err(|_| ())?, Option::as_ref).map_err(|_| ())
    }
    pub fn try_borrow_mut(&self) -> Result<RefMut<'_, Resource>, ()> {
        RefMut::filter_map(self.0.try_borrow_mut().map_err(|_| ())?, Option::as_mut).map_err(|_| ())
    }
    pub fn take(&self) -> Result<WebResourceOperation<'_>, WebProjectError> {
        let resource = self
            .0
            .try_borrow_mut()
            .map_err(|_| WebProjectError::SessionBusy)?
            .take()
            .ok_or(WebProjectError::SessionBusy)?;
        Ok(WebResourceOperation {
            cell: self,
            resource: Some(resource),
            uncertain_write: false,
        })
    }
}
pub(crate) struct WebResourceOperation<'a> {
    cell: &'a WebResourceCell,
    resource: Option<Resource>,
    uncertain_write: bool,
}
impl WebResourceOperation<'_> {
    pub fn begin_write(&mut self) {
        self.uncertain_write = true;
    }
    pub fn finish(&mut self) {
        self.uncertain_write = false;
    }
}
impl std::ops::Deref for WebResourceOperation<'_> {
    type Target = Resource;
    fn deref(&self) -> &Self::Target {
        self.resource.as_ref().expect("operation owns resource")
    }
}
impl std::ops::DerefMut for WebResourceOperation<'_> {
    fn deref_mut(&mut self) -> &mut Self::Target {
        self.resource.as_mut().expect("operation owns resource")
    }
}
impl Drop for WebResourceOperation<'_> {
    fn drop(&mut self) {
        let mut resource = self.resource.take().expect("operation owns resource");
        if self.uncertain_write {
            resource.mark_interrupted_publication();
        }
        // No callers can acquire a mapped borrow while the slot is None.
        *self.cell.0.borrow_mut() = Some(resource);
    }
}
