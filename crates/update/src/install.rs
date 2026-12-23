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

/// Copies the new app out of the disk image and swaps it in by renaming, so a failure leaves the old one.
#[cfg(target_os = "macos")]
pub fn install(installer: Installer, exe: &Path) -> Result<()> {
    use std::{fs, process::Command};
    const MOVE_FIRST: Error = Error::ByHand("Primero arrastra Checalisto a la carpeta Aplicaciones, ábrelo desde ahí y vuelve a intentarlo.");
    let app = exe.ancestors().nth(3).filter(|p| p.extension().is_some_and(|e| e == "app")).ok_or(MOVE_FIRST)?;
    // Opened from the disk image, or from the random read-only place macOS uses for apps never moved.
    if app.starts_with("/Volumes") || app.components().any(|c| c.as_os_str() == "AppTranslocation") {
        return Err(MOVE_FIRST);
    }
    let folder = app.parent().ok_or(MOVE_FIRST)?;
    let (new, old) = (folder.join(".Checalisto.nuevo.app"), folder.join(".Checalisto.viejo.app"));
    let run = |c: &mut Command| -> Result<()> {
        let s = c.output()?.status;
        if s.success() { Ok(()) } else { Err(Error::InstallerFailed(s.code().unwrap_or(-1) as u32)) }
    };
    let denied = |e: std::io::Error| if e.kind() == std::io::ErrorKind::PermissionDenied { Error::NotAllowed } else { e.into() };
    for leftover in [&new, &old] {
        if leftover.exists() {
            fs::remove_dir_all(leftover).map_err(denied)?;
        }
    }
    // Finds out now, and not halfway, whether this account may write here.
    fs::create_dir(&new).map_err(denied)?;
    let mount = installer._dir.path().join("dmg");
    fs::create_dir(&mount)?;
    run(Command::new("/usr/bin/hdiutil").args(["attach", "-quiet", "-nobrowse", "-readonly", "-mountpoint"]).arg(&mount).arg(&installer.path))?;
    let copied = run(Command::new("/usr/bin/ditto").arg(mount.join("Checalisto.app")).arg(&new));
    let _ = Command::new("/usr/bin/hdiutil").args(["detach", "-quiet", "-force"]).arg(&mount).status();
    let swapped = copied.and_then(|_| {
        fs::rename(app, &old).map_err(denied)?;
        fs::rename(&new, app).map_err(|e| {
            let _ = fs::rename(&old, app);
            denied(e)
        })
    });
    let _ = fs::remove_dir_all(if swapped.is_ok() { &old } else { &new });
    swapped
}

/// The system asks for an administrator's password; dpkg replaces the program while it runs.
#[cfg(all(unix, not(target_os = "macos")))]
pub fn install(installer: Installer, exe: &Path) -> Result<()> {
    if !exe.starts_with("/usr") {
        return Err(Error::ByHand("Esta copia no se instaló con el paquete .deb. Descarga la versión nueva desde GitHub."));
    }
    let done = std::process::Command::new("pkexec").args(["/usr/bin/dpkg", "-i"]).arg(&installer.path).output();
    match done {
        Ok(o) if o.status.success() => Ok(()),
        // What pkexec answers when the password window is closed or the account may not do this.
        Ok(o) if matches!(o.status.code(), Some(126 | 127)) => Err(Error::NotAllowed),
        Ok(o) => Err(Error::InstallerFailed(o.status.code().unwrap_or(-1) as u32)),
        Err(_) => Err(Error::ByHand("Esta computadora no puede pedir el permiso. Descarga el paquete .deb desde GitHub e instálalo.")),
    }
}

/// Blocks until the installer ends. `/UPDATE` lets it replace the program while it is open.
#[cfg(windows)]
pub fn install(installer: Installer, _exe: &Path) -> Result<()> {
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
