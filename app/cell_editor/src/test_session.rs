//! Shared test authority with an owned checkout for asynchronous operations.
use std::{
    cell::{Ref, RefCell, RefMut},
    ops::{Deref, DerefMut},
};

pub(crate) struct TestSessionCell<T> {
    session: RefCell<Option<T>>,
}

impl<T> TestSessionCell<T> {
    pub(crate) fn new(session: T) -> Self {
        Self {
            session: RefCell::new(Some(session)),
        }
    }

    pub(crate) fn borrow(&self) -> Ref<'_, T> {
        Ref::map(self.session.borrow(), |session| {
            session.as_ref().expect("test session is checked out")
        })
    }

    pub(crate) fn borrow_mut(&self) -> RefMut<'_, T> {
        RefMut::map(self.session.borrow_mut(), |session| {
            session.as_mut().expect("test session is checked out")
        })
    }

    /// Moves the sole authority into the operation until its guard is dropped.
    /// Callbacks through this fixture must run after the checkout is returned.
    pub(crate) fn checkout(&self) -> TestSessionGuard<'_, T> {
        let session = self
            .session
            .borrow_mut()
            .take()
            .expect("test session is already checked out");
        TestSessionGuard {
            owner: self,
            session: Some(session),
        }
    }
}

pub(crate) struct TestSessionGuard<'a, T> {
    owner: &'a TestSessionCell<T>,
    session: Option<T>,
}

impl<T> Deref for TestSessionGuard<'_, T> {
    type Target = T;

    fn deref(&self) -> &T {
        self.session.as_ref().expect("owned test session")
    }
}

impl<T> DerefMut for TestSessionGuard<'_, T> {
    fn deref_mut(&mut self) -> &mut T {
        self.session.as_mut().expect("owned test session")
    }
}

impl<T> Drop for TestSessionGuard<'_, T> {
    fn drop(&mut self) {
        let mut slot = self.owner.session.borrow_mut();
        assert!(slot.is_none(), "test session slot is already occupied");
        *slot = self.session.take();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{
        future::{Future, pending},
        task::{Context, Poll, Waker},
    };

    #[test]
    fn cancelling_pending_operation_returns_the_same_authority_and_its_changes() {
        let authority = Box::new(1);
        let identity = std::ptr::from_ref(authority.as_ref());
        let shared = TestSessionCell::new(authority);
        let mut operation = Box::pin(async {
            let mut session = shared.checkout();
            **session = 7;
            pending::<()>().await;
        });
        let mut context = Context::from_waker(Waker::noop());
        assert_eq!(operation.as_mut().poll(&mut context), Poll::Pending);
        // The pending operation owns the value and holds no RefCell borrow.
        assert!(shared.session.try_borrow_mut().unwrap().is_none());
        drop(operation);
        let returned = shared.borrow();
        assert_eq!(std::ptr::from_ref(returned.as_ref()), identity);
        assert_eq!(**returned, 7);
    }
}
