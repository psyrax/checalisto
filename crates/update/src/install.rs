//! Runs the installer with administrator rights and waits for it.

use crate::{Error, Installer, Result};
use std::{fs::File, path::Path};

/// Others may read the file, nobody may change, replace or delete it while this handle lives.
#[cfg(windows)]
pub(crate) fn open_locked(path: &Path) -> std::io::Result<File> {
    use std::os::windows::fs::OpenOptionsExt;
    const FILE_SHARE_READ: u32 = 1;
    std::fs::OpenOptions::new().read(true).share_mode(FILE_SHARE_READ).open(path)
}

#[cfg(not(windows))]
pub(crate) fn open_locked(path: &Path) -> std::io::Result<File> {
    File::open(path)
}

#[cfg(not(windows))]
pub fn install(_: Installer) -> Result<()> {
    Err(Error::Unsupported)
}

/// Blocks until the installer ends. `/UPDATE` lets it replace the program while it is open.
#[cfg(windows)]
pub fn install(installer: Installer) -> Result<()> {
    use std::{mem::size_of, os::windows::ffi::OsStrExt, ptr::null_mut};
    use windows_sys::Win32::{
        Foundation::{CloseHandle, ERROR_CANCELLED, GetLastError, WAIT_OBJECT_0},
        System::{
            Com::{COINIT_APARTMENTTHREADED, CoInitializeEx, CoUninitialize},
            Threading::{GetExitCodeProcess, INFINITE, WaitForSingleObject},
        },
        UI::{
            Shell::{SEE_MASK_NOASYNC, SEE_MASK_NOCLOSEPROCESS, SHELLEXECUTEINFOW, ShellExecuteExW},
            WindowsAndMessaging::SW_SHOWNORMAL,
        },
    };
    let wide = |s: &std::ffi::OsStr| s.encode_wide().chain([0]).collect::<Vec<u16>>();
    let (verb, file, args) = (wide("runas".as_ref()), wide(installer.path.as_os_str()), wide("/S /UPDATE".as_ref()));
    // SAFETY: the strings and the struct outlive the call, and the process handle is ours to close.
    unsafe {
        let com = CoInitializeEx(null_mut(), COINIT_APARTMENTTHREADED as u32) >= 0;
        let mut info = SHELLEXECUTEINFOW {
            cbSize: size_of::<SHELLEXECUTEINFOW>() as u32,
            fMask: SEE_MASK_NOCLOSEPROCESS | SEE_MASK_NOASYNC,
            lpVerb: verb.as_ptr(),
            lpFile: file.as_ptr(),
            lpParameters: args.as_ptr(),
            nShow: SW_SHOWNORMAL,
            ..Default::default()
        };
        let started = ShellExecuteExW(&mut info) != 0;
        let why = GetLastError();
        let mut code = u32::MAX;
        if started && !info.hProcess.is_null() {
            if WaitForSingleObject(info.hProcess, INFINITE) == WAIT_OBJECT_0 {
                GetExitCodeProcess(info.hProcess, &mut code);
            }
            CloseHandle(info.hProcess);
        }
        if com {
            CoUninitialize();
        }
        match (started, why, code) {
            (true, _, 0) => Ok(()),
            (true, _, c) => Err(Error::InstallerFailed(c)),
            (false, ERROR_CANCELLED, _) => Err(Error::NotAllowed),
            (false, e, _) => Err(Error::Io(std::io::Error::from_raw_os_error(e as i32))),
        }
    }
}
