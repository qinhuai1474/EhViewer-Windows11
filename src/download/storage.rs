use std::{io, path::Path};
const RESERVE: u64 = 128 * 1024 * 1024;

fn check(available: u64, needed: u64) -> io::Result<()> {
    if available < RESERVE.saturating_add(needed) {
        Err(io::ErrorKind::StorageFull.into())
    } else {
        Ok(())
    }
}

#[cfg(windows)]
pub fn ensure(dir: &Path, needed: u64) -> io::Result<()> {
    use std::os::windows::ffi::OsStrExt;
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GetDiskFreeSpaceExW(
            path: *const u16,
            available: *mut u64,
            total: *mut u64,
            free: *mut u64,
        ) -> i32;
    }
    let path: Vec<_> = dir.as_os_str().encode_wide().chain([0]).collect();
    let mut available = 0;
    // The UTF-16 directory is terminated and valid for this synchronous call.
    if unsafe {
        GetDiskFreeSpaceExW(
            path.as_ptr(),
            &mut available,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
        )
    } == 0
    {
        return Err(io::Error::last_os_error());
    }
    check(available, needed)
}
#[cfg(not(windows))]
pub fn ensure(_: &Path, _: u64) -> io::Result<()> {
    Ok(())
}

pub fn full(error: &io::Error) -> bool {
    error.kind() == io::ErrorKind::StorageFull
        || cfg!(windows) && matches!(error.raw_os_error(), Some(39 | 112 | 1816))
}
#[test]
fn reserves_space_before_writing() {
    assert!(check(RESERVE + 42, 42).is_ok());
    assert!(full(&check(RESERVE + 41, 42).unwrap_err()));
}
