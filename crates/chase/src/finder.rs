//! Finds what formes want: pictures beside the file, and fonts. One thread does it, one after the other, and never reads more
//! than may still be granted. So a forme that wants a thousand files cannot fill this program's memory with them.

use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::mpsc::{Sender, channel};
use std::sync::{Arc, OnceLock};
use std::thread;

/// How many bytes may still be granted. Its clones are the same.
#[derive(Clone, Debug)]
pub(crate) struct Allowance(Arc<AtomicUsize>);

impl Allowance {
    pub(crate) fn new(bytes: usize) -> Self {
        Self(Arc::new(AtomicUsize::new(bytes)))
    }

    fn left(&self) -> usize {
        self.0.load(Ordering::Acquire)
    }

    /// `false`, and nothing taken, if there is not so much left.
    pub(crate) fn take(&self, bytes: usize) -> bool {
        let take = |left: usize| left.checked_sub(bytes);
        self.0.try_update(Ordering::AcqRel, Ordering::Acquire, take).is_ok()
    }
}

/// Something to find: for which forme, within which allowance, and how, given the most bytes it may have.
struct Job {
    forme: u64,
    allowance: Allowance,
    find: Box<dyn FnOnce(usize) -> Option<Vec<u8>> + Send>,
    tell: Box<dyn FnOnce(Option<Vec<u8>>) + Send>,
}

/// The thread, which begins with the first job and ends with this.
#[derive(Default)]
pub(crate) struct Finder {
    jobs: OnceLock<Sender<Job>>,
    /// The forme that there is now. For others nothing is read any more.
    current: Arc<AtomicU64>,
}

impl Finder {
    pub(crate) fn set_current(&self, forme: u64) {
        self.current.store(forme, Ordering::Release);
    }

    /// Finds it, and tells of that from the thread.
    pub(crate) fn find(
        &self,
        forme: u64,
        allowance: Allowance,
        find: impl FnOnce(usize) -> Option<Vec<u8>> + Send + 'static,
        tell: impl FnOnce(Option<Vec<u8>>) + Send + 'static,
    ) {
        let jobs = self.jobs.get_or_init(|| {
            let (jobs, taken) = channel::<Job>();
            let current = Arc::clone(&self.current);
            let work = move || {
                for Job { forme, allowance, find, tell } in taken {
                    if current.load(Ordering::Acquire) != forme {
                        continue;
                    }
                    let found = find(allowance.left());
                    tell(found.filter(|bytes| allowance.take(bytes.len())));
                }
            };
            // Without a thread there is no answer. A forme can live with that.
            drop(thread::Builder::new().name("found".to_owned()).spawn(work));
            jobs
        });
        drop(jobs.send(Job { forme, allowance, find: Box::new(find), tell: Box::new(tell) }));
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::*;

    #[test]
    fn no_more_is_read_than_may_be_granted_and_nothing_for_one_that_ended() {
        let finder = Finder::default();
        let (sender, answers) = channel();
        let ask = |forme, allowance: &Allowance, size: usize| {
            let (found, told) = (sender.clone(), sender.clone());
            let find = move |most: usize| {
                found.send(Err(most)).unwrap();
                (size <= most).then(|| vec![0; size])
            };
            let tell = move |bytes: Option<Vec<u8>>| {
                told.send(Ok(bytes.map(|bytes| bytes.len()))).unwrap();
            };
            finder.find(forme, allowance.clone(), find, tell);
        };
        let allowance = Allowance::new(100);
        for size in [60, 60, 40, 1] {
            ask(0, &allowance, size);
        }
        let next = || answers.recv_timeout(Duration::from_secs(20)).unwrap();
        // Each is told what is left, one after the other.
        for (left, given) in [(100, Some(60)), (40, None), (40, Some(40)), (0, None)] {
            assert_eq!((next(), next()), (Err(left), Ok(given)));
        }
        // Another text of the file has an allowance of its own, and a forme that has gone has none.
        finder.set_current(1);
        ask(0, &Allowance::new(100), 5);
        ask(1, &Allowance::new(100), 7);
        assert_eq!((next(), next()), (Err(100), Ok(Some(7))));
    }
}
