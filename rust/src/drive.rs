//! Read-only access to physical drives.
//!
//! Everything goes through `std::fs::File` opened without write access, so the
//! disk tests cannot modify a drive. Unbuffered reads need sector-aligned
//! offsets, sizes and buffers; `ALIGN` satisfies all common sector sizes.

use std::alloc::{Layout, alloc_zeroed, dealloc, handle_alloc_error};
use std::fs::{File, OpenOptions};
use std::io;
use std::ops::{Deref, DerefMut};
use std::os::windows::fs::{FileExt, OpenOptionsExt};
use windows_sys::Win32::Storage::FileSystem::FILE_FLAG_NO_BUFFERING;

pub const ALIGN: usize = 4096;

/// Why a drive cannot be tested.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Problem {
    Open,
    Geometry,
    TooSmall,
    Read,
}

#[derive(Clone, Copy, Debug)]
pub struct Geometry {
    pub bytes: u64,
    pub track_bytes: u64, // logical; 0 if the drive reports none
    pub cylinders: i64,
}

fn path(index: u32) -> String {
    #[cfg(feature = "fake-disk")]
    {
        let fake = std::env::var("WINSPEED_FAKE_DISK").unwrap_or_default();
        if index == 0 { fake } else { String::new() }
    }
    #[cfg(not(feature = "fake-disk"))]
    format!(r"\\.\PhysicalDrive{index}")
}

/// Opens a drive for unbuffered reading. Needs administrator rights.
pub fn open(index: u32, extra_flags: u32) -> io::Result<File> {
    OpenOptions::new().read(true).custom_flags(FILE_FLAG_NO_BUFFERING | extra_flags).open(path(index))
}

/// Opens a drive just for queries (model, size); works without elevation.
pub fn open_query(index: u32) -> io::Result<File> {
    OpenOptions::new().access_mode(0).open(path(index))
}

#[cfg(feature = "fake-disk")]
pub fn geometry(file: &File) -> io::Result<Geometry> {
    Ok(Geometry { bytes: file.metadata()?.len(), track_bytes: 63 * 512, cylinders: 60000 })
}

#[cfg(not(feature = "fake-disk"))]
pub fn geometry(file: &File) -> io::Result<Geometry> {
    use std::os::windows::io::AsRawHandle;
    use windows_sys::Win32::System::IO::DeviceIoControl;
    use windows_sys::Win32::System::Ioctl::{DISK_GEOMETRY_EX, IOCTL_DISK_GET_DRIVE_GEOMETRY_EX};
    // SAFETY: the output buffer is a plain C struct of the size passed in.
    let geo = unsafe {
        let mut geo: DISK_GEOMETRY_EX = std::mem::zeroed();
        let mut got = 0;
        let ok = DeviceIoControl(
            file.as_raw_handle(),
            IOCTL_DISK_GET_DRIVE_GEOMETRY_EX,
            std::ptr::null(),
            0,
            (&raw mut geo).cast(),
            size_of::<DISK_GEOMETRY_EX>() as u32,
            &mut got,
            std::ptr::null_mut(),
        );
        if ok == 0 {
            return Err(io::Error::last_os_error());
        }
        geo
    };
    Ok(Geometry {
        bytes: geo.DiskSize as u64,
        track_bytes: geo.Geometry.SectorsPerTrack as u64 * geo.Geometry.BytesPerSector as u64,
        cylinders: geo.Geometry.Cylinders,
    })
}

/// Fills the whole buffer from `offset`; false on error or short read.
pub fn read_at(file: &File, offset: u64, buf: &mut [u8]) -> bool {
    matches!(file.seek_read(buf, offset), Ok(n) if n == buf.len())
}

/// Heap buffer aligned for unbuffered I/O.
pub struct AlignedBuf {
    ptr: *mut u8,
    layout: Layout,
}

impl AlignedBuf {
    pub fn new(size: usize) -> Self {
        assert!(size > 0);
        let layout = Layout::from_size_align(size, ALIGN).expect("valid layout");
        // SAFETY: the size is non-zero.
        let ptr = unsafe { alloc_zeroed(layout) };
        if ptr.is_null() {
            handle_alloc_error(layout);
        }
        Self { ptr, layout }
    }
}

impl Deref for AlignedBuf {
    type Target = [u8];
    fn deref(&self) -> &[u8] {
        // SAFETY: ptr is valid for layout.size() initialized bytes.
        unsafe { std::slice::from_raw_parts(self.ptr, self.layout.size()) }
    }
}

impl DerefMut for AlignedBuf {
    fn deref_mut(&mut self) -> &mut [u8] {
        // SAFETY: as above, and self is borrowed mutably.
        unsafe { std::slice::from_raw_parts_mut(self.ptr, self.layout.size()) }
    }
}

impl Drop for AlignedBuf {
    fn drop(&mut self) {
        // SAFETY: allocated in `new` with the same layout.
        unsafe { dealloc(self.ptr, self.layout) }
    }
}
