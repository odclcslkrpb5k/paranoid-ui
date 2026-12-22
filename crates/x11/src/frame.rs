//! The memory file a frame is shared through.

use std::fs::File;
use std::os::unix::fs::FileExt;

use rustix::fs::{MemfdFlags, SealFlags, fcntl_add_seals, ftruncate, memfd_create};
use x11rb::connection::Connection;
use x11rb::protocol::shm::{ConnectionExt, Seg};
use x11rb::rust_connection::RustConnection;

/// A segment the X server has attached.
#[derive(Debug)]
pub(crate) struct SharedFrame {
    file: File,
    pub(crate) segment: Seg,
    len: usize,
}

impl SharedFrame {
    /// `None` when this system or server cannot share memory: the caller sends pixels instead.
    pub(crate) fn new(connection: &RustConnection, len: usize) -> Option<Self> {
        let flags = MemfdFlags::CLOEXEC | MemfdFlags::ALLOW_SEALING;
        let fd = memfd_create("paranoid-ui frame", flags).ok()?;
        ftruncate(&fd, u64::try_from(len).ok()?).ok()?;
        // Its size can never change, so the server cannot be made to read past its end.
        fcntl_add_seals(&fd, SealFlags::SHRINK | SealFlags::GROW | SealFlags::SEAL).ok()?;
        let file = File::from(fd);
        let segment = connection.generate_id().ok()?;
        let server_copy = file.try_clone().ok()?;
        connection.shm_attach_fd(segment, server_copy, true).ok()?.check().ok()?;
        Some(Self { file, segment, len })
    }

    pub(crate) const fn holds(&self, len: usize) -> bool {
        len <= self.len
    }

    /// Writes `bytes` at the start of the segment.
    pub(crate) fn write(&self, bytes: &[u8]) -> std::io::Result<()> {
        self.file.write_all_at(bytes, 0)
    }

    /// Lets the server forget the segment once it has drawn what it was told to.
    pub(crate) fn release(self, connection: &RustConnection) -> Result<(), crate::Error> {
        connection.shm_detach(self.segment)?;
        Ok(())
    }
}
