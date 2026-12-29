//! The program around a stage: the lock, and the line to the host.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use paranoid_sandbox::confined::{self, Breach, Confined};
use paranoid_sandbox::{Arena, sys};
use paranoid_ui_forme::{HEAD, READY, Request, fonts_from_bytes};

use crate::stage::{Page, Stage};

/// Runs a page as a forme: call it first in `main`, with the program's own heap. It locks the program in before the host
/// has said anything, and never comes back.
pub fn start<P: Page>(arena: &'static Arena) -> ! {
    // A map asks the system for random keys, once for each thread. After the lock that would end the program, and crates that
    // a page needs have maps. That it is once is how the standard library is made, and no promise: the test of `plain` that
    // counts 60,000 words is what holds this.
    let keys: HashMap<u8, u8> = HashMap::new();
    drop(std::hint::black_box(keys));
    name_it();
    confined::start(arena, serve::<P>)
}

/// Takes the program's own name for lists of processes. An installed one is started by the number of a descriptor, and would be
/// called by that.
fn name_it() {
    let own = std::env::args_os().next().map(PathBuf::from);
    if let Some(name) = own.as_deref().and_then(Path::file_name) {
        // Without it nothing is wrong but the name.
        drop(std::fs::write("/proc/self/comm", name.as_encoded_bytes()));
    }
}

fn serve<P: Page>(confined: &mut Confined) -> Result<(), Breach> {
    let Confined { document, shared, .. } = confined;
    let fonts = fonts_from_bytes(document.bytes()).map_err(|_nonsense| Breach)?;
    let mut stage = Stage::<P>::new(&fonts, shared.len()).map_err(|_no_memory| Breach)?;
    confined::send_frame(&READY)?;
    while let Some(head) = confined::read_frame::<HEAD>() {
        let header = Request::header(head).map_err(|_nonsense| Breach)?;
        let mut body = vec![0; header.length()];
        read(&mut body)?;
        let (moment, request) = Request::read(header, &body).map_err(|_nonsense| Breach)?;
        drop(body);
        let answer = stage.answer(moment, request, shared.bytes_mut());
        for message in answer.map_err(|_stuck| Breach)? {
            confined::send_frame(&message)?;
        }
    }
    Ok(())
}

/// Fills all of it.
fn read(mut into: &mut [u8]) -> Result<(), Breach> {
    /// The host's line, both ways.
    const LINE: i32 = 1;
    while !into.is_empty() {
        let count = sys::read(LINE, into).map_err(|_hung_up| Breach)?;
        into = into.get_mut(count..).filter(|_| count > 0).ok_or(Breach)?;
    }
    Ok(())
}
