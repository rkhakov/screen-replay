//! Top-level window enumeration and per-window state queries.
use sr_core::platform::{MonitorInfo, WindowId, WindowInfo, WindowSystem};
use std::ffi::c_void;
use windows::core::{BOOL, PWSTR};
use windows::Win32::Foundation::{CloseHandle, HWND, LPARAM};
use windows::Win32::Graphics::Dwm::{DwmGetWindowAttribute, DWMWA_CLOAKED};
use windows::Win32::System::Threading::{
    GetCurrentProcessId, OpenProcess, QueryFullProcessImageNameW, PROCESS_NAME_WIN32,
    PROCESS_QUERY_LIMITED_INFORMATION,
};
use windows::Win32::UI::WindowsAndMessaging::{
    EnumWindows, GetWindow, GetWindowLongW, GetWindowTextW, GetWindowThreadProcessId, IsIconic,
    IsWindow, IsWindowVisible, GWL_EXSTYLE, GW_OWNER, WS_EX_TOOLWINDOW,
};

/// [`WindowSystem`] backed by the Win32 API.
#[derive(Debug, Clone, Copy, Default)]
pub struct WinWindowSystem;

impl WindowSystem for WinWindowSystem {
    /// Visible, uncloaked, unowned, non-tool windows with a title, of other
    /// processes whose exe name can be read (others are skipped).
    fn list_windows(&self) -> Vec<WindowInfo> {
        let own_pid = unsafe { GetCurrentProcessId() };
        top_level_windows()
            .into_iter()
            .filter_map(|hwnd| window_info(hwnd, own_pid))
            .collect()
    }

    fn is_alive(&self, id: WindowId) -> bool {
        unsafe { IsWindow(Some(to_hwnd(id))) }.as_bool()
    }

    fn is_minimized(&self, id: WindowId) -> bool {
        unsafe { IsIconic(to_hwnd(id)) }.as_bool()
    }

    fn monitors(&self) -> Vec<MonitorInfo> {
        crate::monitors::monitors()
    }
}

fn to_hwnd(id: WindowId) -> HWND {
    HWND(id.0 as *mut c_void)
}

fn top_level_windows() -> Vec<HWND> {
    unsafe extern "system" fn collect(hwnd: HWND, lparam: LPARAM) -> BOOL {
        let out = unsafe { &mut *(lparam.0 as *mut Vec<HWND>) };
        out.push(hwnd);
        true.into()
    }
    let mut out: Vec<HWND> = Vec::new();
    // A failure leaves whatever was collected so far.
    let _ = unsafe { EnumWindows(Some(collect), LPARAM(&mut out as *mut _ as isize)) };
    out
}

fn window_info(hwnd: HWND, own_pid: u32) -> Option<WindowInfo> {
    unsafe {
        if !IsWindowVisible(hwnd).as_bool() || is_cloaked(hwnd) {
            return None;
        }
        let ex_style = GetWindowLongW(hwnd, GWL_EXSTYLE) as u32;
        if ex_style & WS_EX_TOOLWINDOW.0 != 0 {
            return None;
        }
        if GetWindow(hwnd, GW_OWNER).is_ok_and(|owner| !owner.is_invalid()) {
            return None;
        }
        let title = window_title(hwnd);
        if title.is_empty() {
            return None;
        }
        let mut pid = 0u32;
        GetWindowThreadProcessId(hwnd, Some(&mut pid));
        if pid == 0 || pid == own_pid {
            return None;
        }
        let exe_name = process_exe_name(pid)?;
        Some(WindowInfo {
            id: WindowId(hwnd.0 as isize),
            exe_name,
            title,
        })
    }
}

fn is_cloaked(hwnd: HWND) -> bool {
    let mut cloaked = 0u32;
    let ok = unsafe {
        DwmGetWindowAttribute(
            hwnd,
            DWMWA_CLOAKED,
            &mut cloaked as *mut u32 as *mut c_void,
            size_of::<u32>() as u32,
        )
    };
    ok.is_ok() && cloaked != 0
}

fn window_title(hwnd: HWND) -> String {
    let mut buf = [0u16; 512];
    let len = unsafe { GetWindowTextW(hwnd, &mut buf) };
    String::from_utf16_lossy(&buf[..len.max(0) as usize])
}

/// File name of the process image (e.g. `chrome.exe`, original case), or
/// `None` when the process cannot be queried.
fn process_exe_name(pid: u32) -> Option<String> {
    unsafe {
        let process = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok()?;
        let mut buf = [0u16; 1024];
        let mut len = buf.len() as u32;
        let res = QueryFullProcessImageNameW(
            process,
            PROCESS_NAME_WIN32,
            PWSTR(buf.as_mut_ptr()),
            &mut len,
        );
        let _ = CloseHandle(process);
        res.ok()?;
        let path = String::from_utf16_lossy(&buf[..len as usize]);
        let name = path.rsplit('\\').next().unwrap_or_default();
        (!name.is_empty()).then(|| name.to_string())
    }
}
