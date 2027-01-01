//! Closing what a stranger sent. That can take as long as he likes: a socket may linger, and a file system may not answer. So it is
//! done where nobody waits.

use std::os::fd::OwnedFd;
use std::thread;

/// Closes them on a thread of its own.
pub(crate) fn close(strange: Vec<OwnedFd>) {
    if !strange.is_empty() {
        // Without a thread to be had they are closed here, by dropping the closure.
        let closing = thread::Builder::new().name("closing".into());
        drop(closing.spawn(move || drop(strange)));
    }
}
