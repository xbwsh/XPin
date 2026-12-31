use super::{Action, Outcome, Service, Status, mobile_usb};
use anyhow::{Context, Result, bail, ensure};
use std::{
    ffi::{OsStr, OsString},
    fs,
    os::windows::{
        ffi::{OsStrExt, OsStringExt},
        process::CommandExt,
    },
    path::{Path, PathBuf},
    process::{Command, Stdio},
    ptr::{null, null_mut},
    time::{Duration, Instant},
};
use windows_sys::{
    Win32::{
        Devices::DeviceAndDriverInstallation::*,
        Foundation::*,
        Storage::Packaging::Appx::{GetPackagePathByFullName, GetPackagesByPackageFamily},
        System::{
            Com::{
                COINIT_APARTMENTTHREADED, COINIT_DISABLE_OLE1DDE, CoInitializeEx, CoUninitialize,
            },
            Services::*,
            SystemInformation::GetSystemDirectoryW,
            Threading::{CREATE_NO_WINDOW, GetExitCodeProcess, WaitForSingleObject},
        },
        UI::{
            Shell::*,
            WindowsAndMessaging::{SW_HIDE, SW_SHOWNORMAL},
        },
    },
    core::w,
};

const PRODUCT: &str = "9NP83LWLPZ9K";

pub fn inspect() -> Status {
    let mut state = Status {
        service: service(),
        ..Default::default()
    };
    if let Some((nodes, problem)) = mobile_nodes() {
        state.usb = Some(nodes);
        state.problem = problem;
    }
    state
}

fn service() -> Service {
    // Only query status. In particular access denied does not mean absent.
    unsafe {
        let scm = OpenSCManagerW(null(), null(), SC_MANAGER_CONNECT);
        if scm.is_null() {
            return Service::Unknown;
        }
        let svc = OpenServiceW(scm, w!("Apple Mobile Device Service"), SERVICE_QUERY_STATUS);
        let error = GetLastError();
        CloseServiceHandle(scm);
        if svc.is_null() {
            return if error == ERROR_SERVICE_DOES_NOT_EXIST {
                Service::Missing
            } else {
                Service::Unknown
            };
        }
        let mut status = SERVICE_STATUS::default();
        let ok = QueryServiceStatus(svc, &mut status);
        CloseServiceHandle(svc);
        if ok == 0 {
            return Service::Unknown;
        }
        match status.dwCurrentState {
            SERVICE_RUNNING => Service::Running,
            SERVICE_STOPPED => Service::Stopped,
            SERVICE_START_PENDING | SERVICE_STOP_PENDING => Service::Pending,
            _ => Service::Unknown,
        }
    }
}

fn mobile_nodes() -> Option<(usize, u32)> {
    const FLAGS: u32 = CM_GETIDLIST_FILTER_ENUMERATOR | CM_GETIDLIST_FILTER_PRESENT;
    // Configuration Manager returns a UTF-16 MULTI_SZ. No device identifiers
    // leave this function. The list may grow between the two calls.
    for _ in 0..3 {
        let mut len = 0;
        if unsafe { CM_Get_Device_ID_List_SizeW(&mut len, w!("USB"), FLAGS) } != CR_SUCCESS
            || !(1..=4_194_304).contains(&len)
        {
            return None;
        }
        let mut ids = vec![0u16; len as usize];
        match unsafe { CM_Get_Device_ID_ListW(w!("USB"), ids.as_mut_ptr(), len, FLAGS) } {
            CR_BUFFER_SMALL => continue,
            CR_SUCCESS => {}
            _ => return None,
        }
        let (mut nodes, mut problem) = (0, 0);
        for id in ids.split(|c| *c == 0).take_while(|s| !s.is_empty()) {
            if !mobile_usb(&String::from_utf16_lossy(id)) {
                continue;
            }
            let (mut node, mut flags, mut code) = (0, 0, 0);
            // The terminator following this slice is still in the MULTI_SZ.
            if unsafe { CM_Locate_DevNodeW(&mut node, id.as_ptr(), CM_LOCATE_DEVNODE_NORMAL) }
                != CR_SUCCESS
                || unsafe { CM_Get_DevNode_Status(&mut flags, &mut code, node, 0) } != CR_SUCCESS
            {
                return None;
            }
            nodes += 1;
            if flags & DN_HAS_PROBLEM != 0 && (problem == 0 || matches!(code, 18 | 28)) {
                problem = code;
            }
        }
        return Some((nodes, problem));
    }
    None
}

fn wide(s: impl AsRef<OsStr>) -> Vec<u16> {
    s.as_ref().encode_wide().chain([0]).collect()
}

fn system_dir() -> Result<PathBuf> {
    let mut path = [0u16; 1024];
    let n = unsafe { GetSystemDirectoryW(path.as_mut_ptr(), path.len() as u32) } as usize;
    ensure!(n > 0 && n < path.len(), "未能定位 Windows 系统目录。");
    Ok(OsString::from_wide(&path[..n]).into())
}

// Resolve the registered Microsoft App Installer package. Never run a
// winget.exe found via PATH, the current directory, or a user tools folder.
fn winget() -> Option<PathBuf> {
    let mut names = [null_mut(); 16];
    let mut count = names.len() as u32;
    let mut buffer = [0u16; 4096];
    let mut len = buffer.len() as u32;
    let rc = unsafe {
        GetPackagesByPackageFamily(
            w!("Microsoft.DesktopAppInstaller_8wekyb3d8bbwe"),
            &mut count,
            names.as_mut_ptr(),
            &mut len,
            buffer.as_mut_ptr(),
        )
    };
    if rc != ERROR_SUCCESS {
        return None;
    }
    for &name in &names[..count as usize] {
        let mut path = [0u16; 4096];
        let mut size = path.len() as u32;
        if unsafe { GetPackagePathByFullName(name, &mut size, path.as_mut_ptr()) } == ERROR_SUCCESS
            && size > 1
        {
            let exe =
                PathBuf::from(OsString::from_wide(&path[..size as usize - 1])).join("winget.exe");
            if exe.is_file() {
                return Some(exe);
            }
        }
    }
    None
}

fn install_package() -> Result<Outcome> {
    let exe = winget().context("没有可用的 WinGet")?;
    // Do not accept any licenses on the user's behalf. A fresh Store or a
    // required sign-in will fall back to the official product page.
    let mut child = Command::new(&exe)
        .current_dir(exe.parent().unwrap())
        .args([
            "install",
            "--id",
            PRODUCT,
            "--exact",
            "--source",
            "msstore",
            "--no-upgrade",
            "--disable-interactivity",
        ])
        .creation_flags(CREATE_NO_WINDOW)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()?;
    let start = Instant::now();
    loop {
        if let Some(status) = child.try_wait()? {
            ensure!(status.success(), "WinGet 未完成安装。");
            return Ok(Outcome::Verify);
        }
        // A Store deployment may continue outside the XPin process.
        ensure!(
            start.elapsed() < Duration::from_secs(300),
            "安装仍未完成，请在 Microsoft Store 查看进度。"
        );
        std::thread::sleep(Duration::from_millis(250));
    }
}

fn local_driver(system: &Path) -> Option<PathBuf> {
    let store = system.join(r"DriverStore\FileRepository");
    let folders: Vec<_> = fs::read_dir(store)
        .ok()?
        .flatten()
        .filter(|e| e.file_type().is_ok_and(|t| t.is_dir()))
        .collect();
    // Restrict elevated installs to already staged Apple mobile packages.
    // Windows still validates and ranks matching signed drivers.
    for name in ["appleusb.inf", "usbaapl64.inf"] {
        let prefix = format!("{name}_amd64_");
        let candidate = folders
            .iter()
            .filter_map(|dir| {
                let folder = dir.file_name().to_str()?.to_ascii_lowercase();
                let hash = folder.strip_prefix(&prefix)?;
                if hash.len() != 16 || !hash.bytes().all(|b| b.is_ascii_hexdigit()) {
                    return None;
                }
                let inf = dir.path().join(name);
                let metadata = fs::symlink_metadata(&inf).ok()?;
                metadata.is_file().then(|| (metadata.modified().ok(), inf))
            })
            .max();
        if let Some((_, inf)) = candidate {
            return Some(inf);
        }
    }
    None
}

fn open(uri: &str) -> bool {
    unsafe {
        ShellExecuteW(
            null_mut(),
            w!("open"),
            wide(uri).as_ptr(),
            null(),
            null(),
            SW_SHOWNORMAL,
        ) as isize
            > 32
    }
}

fn store(open: impl Fn(&str) -> bool) -> Result<Outcome> {
    ensure!(
        open(&format!("ms-windows-store://pdp/?ProductId={PRODUCT}"))
            || open(&format!("https://apps.microsoft.com/detail/{PRODUCT}")),
        "无法打开 Microsoft Store，请在商店搜索 Apple 设备。"
    );
    Ok(Outcome::Store)
}

fn update(open: impl Fn(&str) -> bool) -> Result<Outcome> {
    ensure!(
        open("ms-settings:windowsupdate-optionalupdates") || open("ms-settings:windowsupdate"),
        "请在 Windows 更新的可选更新中查看 Apple USB 驱动。"
    );
    Ok(Outcome::Update)
}

fn elevate(system: &Path, file: &str, args: &str) -> Result<u32> {
    let exe = wide(system.join(file));
    let params = wide(args);
    let cwd = wide(system);
    let mut info = SHELLEXECUTEINFOW {
        cbSize: size_of::<SHELLEXECUTEINFOW>() as u32,
        fMask: SEE_MASK_NOASYNC | SEE_MASK_NOCLOSEPROCESS | SEE_MASK_FLAG_NO_UI,
        lpVerb: w!("runas"),
        lpFile: exe.as_ptr(),
        lpParameters: params.as_ptr(),
        lpDirectory: cwd.as_ptr(),
        nShow: SW_HIDE,
        ..Default::default()
    };
    // Only the fixed System32 utility runs elevated. No shell, scripts, user
    // input, USB serials or arbitrary user-selected paths are involved.
    unsafe {
        if ShellExecuteExW(&mut info) == 0 {
            if GetLastError() == ERROR_CANCELLED {
                return Ok(ERROR_CANCELLED);
            }
            bail!("Windows 未能启动设备设置，请检查管理员权限。");
        }
        ensure!(!info.hProcess.is_null(), "未能确认 Windows 操作结果。");
        let mut code = 0;
        let done = WaitForSingleObject(info.hProcess, 90_000) == WAIT_OBJECT_0
            && GetExitCodeProcess(info.hProcess, &mut code) != 0;
        CloseHandle(info.hProcess);
        ensure!(done, "尚未确认操作结果，请稍后重新查找。");
        Ok(code)
    }
}

fn system_result(action: Action, code: u32, open: impl Fn(&str) -> bool) -> Result<Outcome> {
    match code {
        ERROR_SUCCESS => Ok(Outcome::Verify),
        ERROR_SUCCESS_REBOOT_REQUIRED => Ok(Outcome::Reboot),
        ERROR_CANCELLED => Ok(Outcome::Cancelled),
        _ if action == Action::Driver => update(open),
        ERROR_SERVICE_ALREADY_RUNNING => Ok(Outcome::Verify),
        ERROR_SERVICE_DISABLED => {
            bail!("Apple 移动设备服务已禁用，请在 Windows 服务中启用后重试。")
        }
        _ => bail!("服务启动失败（Windows 错误 {code}），请在 Apple 设备中检查连接。"),
    }
}

fn driver() -> Result<Outcome> {
    let dir = system_dir()?;
    let Some(inf) = local_driver(&dir) else {
        return update(open);
    };
    let code = elevate(
        &dir,
        "pnputil.exe",
        &format!(r#"/add-driver "{}" /install"#, inf.display()),
    )?;
    let outcome = system_result(Action::Driver, code, open)?;
    if outcome == Outcome::Verify {
        // PnPUtil can stage a package successfully without binding it. Do
        // not claim the phone is ready if Windows still reports code 18/28.
        for _ in 0..6 {
            std::thread::sleep(Duration::from_secs(1));
            if inspect().action(false, false) != Some(Action::Driver) {
                return Ok(outcome);
            }
        }
        return update(open);
    }
    Ok(outcome)
}

pub(super) fn execute(action: Action) -> Result<Outcome> {
    // Called on its own worker thread, never on the GPUI/collector thread.
    let hr = unsafe {
        CoInitializeEx(
            null(),
            (COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE) as u32,
        )
    };
    ensure!(hr >= 0, "Windows 安装环境初始化失败。");
    let result = match action {
        Action::Install => install_package().or_else(|_| {
            if service() == Service::Missing {
                store(open)
            } else {
                Ok(Outcome::Verify)
            }
        }),
        Action::Start => system_dir()
            .and_then(|dir| elevate(&dir, "sc.exe", r#"start "Apple Mobile Device Service""#))
            .and_then(|code| system_result(action, code, open)),
        Action::Driver => driver(),
        Action::WindowsUpdate => update(open),
    };
    unsafe { CoUninitialize() };
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fallback_targets_are_the_official_product_and_optional_drivers() {
        use std::cell::RefCell;
        let seen = RefCell::new(vec![]);
        assert_eq!(
            store(|uri| {
                seen.borrow_mut().push(uri.to_string());
                uri.starts_with("https:")
            })
            .unwrap(),
            Outcome::Store
        );
        assert_eq!(
            *seen.borrow(),
            [
                "ms-windows-store://pdp/?ProductId=9NP83LWLPZ9K",
                "https://apps.microsoft.com/detail/9NP83LWLPZ9K"
            ]
        );
        assert!(store(|_| false).is_err());
        assert_eq!(
            system_result(Action::Driver, 259, |uri| {
                uri == "ms-settings:windowsupdate-optionalupdates"
            })
            .unwrap(),
            Outcome::Update
        );
        assert!(update(|_| false).is_err());
    }

    #[test]
    fn cancellation_reboot_and_service_failures_never_launch_an_installer() {
        let never = |_: &str| -> bool { panic!("unexpected fallback") };
        for action in [Action::Start, Action::Driver] {
            for (code, outcome) in [
                (0, Outcome::Verify),
                (1223, Outcome::Cancelled),
                (3010, Outcome::Reboot),
            ] {
                assert_eq!(system_result(action, code, never).unwrap(), outcome);
            }
        }
        assert_eq!(
            system_result(Action::Start, 1056, never).unwrap(),
            Outcome::Verify
        );
        assert!(system_result(Action::Start, 1058, never).is_err());
        assert!(system_result(Action::Start, 5, never).is_err());
    }

    #[test]
    fn read_only_probe() {
        let s = inspect();
        let system = system_dir().unwrap();
        println!(
            "Apple {s:?}, WinGet present={}, Apple INF staged={}",
            winget().is_some(),
            local_driver(&system).is_some()
        );
        assert!(system.is_absolute());
        assert!(s.usb.is_some());
    }
}
