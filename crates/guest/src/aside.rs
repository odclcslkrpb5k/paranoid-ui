//! Closing what a stranger sent. That can take as long as he likes: a socket may linger, a file system may not answer, and whoever closes
//! a large memory last gives all of it back to the system. So it is done where nobody waits.

use std::io;
use std::mem::ManuallyDrop;
use std::os::fd::{AsFd as _, BorrowedFd, OwnedFd};
use std::thread;

/// Closes them on a thread of its own.
pub(crate) fn close(strange: Vec<OwnedFd>) {
    if !strange.is_empty() {
        // Without a thread to be had they stay open: a program in that state has other troubles than a few descriptors.
        let strange = ManuallyDrop::new(strange);
        let closing = thread::Builder::new().name("closing".into());
        let begun = closing.spawn(move || drop(ManuallyDrop::into_inner(strange)));
        drop(begun);
    }
}

/// A descriptor of a stranger's, or one in which something of his may lie. It is closed aside.
#[derive(Debug)]
pub(crate) struct Strange(Option<OwnedFd>);

impl Strange {
    pub(crate) const fn new(strange: OwnedFd) -> Self {
        Self(Some(strange))
    }

    /// What it is, for who knows what to do with it.
    pub(crate) fn into_inner(mut self) -> Option<OwnedFd> {
        self.0.take()
    }

    /// An error never comes: it is only gone while this is dropped.
    pub(crate) fn get(&self) -> io::Result<BorrowedFd<'_>> {
        self.0.as_ref().map(OwnedFd::as_fd).ok_or_else(|| io::ErrorKind::NotConnected.into())
    }
}

impl Drop for Strange {
    fn drop(&mut self) {
        close(self.0.take().into_iter().collect());
    }
}
