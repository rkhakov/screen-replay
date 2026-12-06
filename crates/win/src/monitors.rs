//! Display monitor enumeration.
use sr_core::platform::MonitorInfo;
use windows::core::BOOL;
use windows::Win32::Foundation::{LPARAM, RECT};
use windows::Win32::Graphics::Gdi::{
    EnumDisplayMonitors, GetMonitorInfoW, HDC, HMONITOR, MONITORINFO, MONITORINFOEXW,
};

/// All monitors with their GDI device names (`\\.\DISPLAY1`) and bounds in
/// virtual-screen coordinates. Physical pixels when the process is
/// Per-Monitor-V2 DPI aware.
pub(crate) fn monitors() -> Vec<MonitorInfo> {
    handles().into_iter().filter_map(monitor_info).collect()
}

/// The monitor handle whose GDI device name is `device_name`.
pub(crate) fn handle_of_device(device_name: &str) -> Option<HMONITOR> {
    handles()
        .into_iter()
        .find(|&m| monitor_info_ex(m).is_some_and(|i| device_name_of(&i) == device_name))
}

fn handles() -> Vec<HMONITOR> {
    unsafe extern "system" fn collect(m: HMONITOR, _: HDC, _: *mut RECT, lparam: LPARAM) -> BOOL {
        let out = unsafe { &mut *(lparam.0 as *mut Vec<HMONITOR>) };
        out.push(m);
        true.into()
    }
    let mut handles: Vec<HMONITOR> = Vec::new();
    let _ = unsafe {
        EnumDisplayMonitors(
            None,
            None,
            Some(collect),
            LPARAM(&mut handles as *mut _ as isize),
        )
    };
    handles
}

/// `GetMonitorInfoW` with the extended struct (bounds, work area, device name).
pub(crate) fn monitor_info_ex(m: HMONITOR) -> Option<MONITORINFOEXW> {
    let mut info = MONITORINFOEXW::default();
    info.monitorInfo.cbSize = size_of::<MONITORINFOEXW>() as u32;
    let ok = unsafe { GetMonitorInfoW(m, &mut info as *mut MONITORINFOEXW as *mut MONITORINFO) };
    ok.as_bool().then_some(info)
}

/// The GDI device name (`\\.\DISPLAY1`) of a monitor.
pub(crate) fn device_name_of(info: &MONITORINFOEXW) -> String {
    let name_len = info
        .szDevice
        .iter()
        .position(|&c| c == 0)
        .unwrap_or(info.szDevice.len());
    String::from_utf16_lossy(&info.szDevice[..name_len])
}

fn monitor_info(m: HMONITOR) -> Option<MonitorInfo> {
    let info = monitor_info_ex(m)?;
    let r = info.monitorInfo.rcMonitor;
    Some(MonitorInfo {
        device_name: device_name_of(&info),
        width: (r.right - r.left).max(0) as u32,
        height: (r.bottom - r.top).max(0) as u32,
        x: r.left,
        y: r.top,
    })
}
