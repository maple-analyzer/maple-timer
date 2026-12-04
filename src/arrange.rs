//! 창 배열: 메이플을 화면 왼쪽 아래로, 크롬·파이어폭스를 그 오른쪽에 꽉 차게, PIP(작은 영상 창)를 오른쪽 아래에 둔다.
//! 트레이 메뉴 "창 배열 ▸"에서 부른다. 끝나면 메이플에 포커스를 준다.
//!
//! - 기준은 메이플이 있는 가상 데스크톱과 모니터다. 다른 데스크톱·모니터의 창은 건드리지 않는다.
//!   창을 데스크톱 사이로 옮기지 않고, 어느 데스크톱에 있는지 읽기만 한다.
//! - 창 관리 기능만 쓴다 (찾기, 옮기기, 크기 바꾸기, 포커스 주기).
//!   키보드·마우스 입력을 흉내 내지 않고, 메이플 프로그램(프로세스)을 열어 보지 않는다.
//!   프로그램 이름은 창 종류가 크롬·파이어폭스일 때만 확인하므로 메이플은 열 일이 없다.
//! - 메이플이 관리자 권한이라 이 앱도 관리자 권한이어야 옮길 수 있다 (build.rs, release 빌드만).
//!
//! 위쪽은 Win32와 무관한 자리 계산, 아래쪽(`win`)은 실제 창을 다루는 부분이다.

use crate::layout::Rect;

/// 트레이 메뉴의 "창 배열" 항목
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Target {
    Chrome,
    Firefox,
    ChromePip,
    FirefoxPip,
}

impl Target {
    pub const ALL: [Target; 4] = [Target::Chrome, Target::Firefox, Target::ChromePip, Target::FirefoxPip];

    pub fn label(self) -> &'static str {
        match self {
            Target::Chrome => "크롬",
            Target::Firefox => "파이어폭스",
            Target::ChromePip => "크롬 PIP",
            Target::FirefoxPip => "파이어폭스 PIP",
        }
    }
}

/// 크롬은 PIP 창을 작업 영역의 80%까지만 키워 준다 (더 크게 주면 크롬이 잘라 버린다). 파이어폭스 PIP도 같은 한도를 쓴다.
const PIP_MAX_RATIO: f64 = 0.8;
/// PIP 창 비율을 믿을 수 없을 때(세로가 더 긴 경우) 쓰는 영상 비율
const FALLBACK_ASPECT: f64 = 16.0 / 9.0;

/// 메이플의 보이는 영역(그림자 제외)이 갈 자리: 작업 영역 왼쪽 아래, 크기는 그대로.
/// 작업 영역보다 크면 위를 맞춘다 (제목줄이 화면 밖으로 나가지 않게).
fn maple_rect(work: Rect, size: (i32, i32)) -> Rect {
    let (w, h) = size;
    let top = (work.bottom - h).max(work.top);
    Rect { left: work.left, top, right: work.left + w, bottom: top + h }
}

/// 브라우저의 보이는 영역이 갈 자리: 메이플 오른쪽 끝부터 작업 영역 오른쪽 끝까지, 세로는 작업 영역 전체.
/// 남는 폭이 없으면 None.
fn browser_rect(work: Rect, maple_right: i32) -> Option<Rect> {
    (maple_right < work.right).then_some(Rect {
        left: maple_right,
        top: work.top,
        right: work.right,
        bottom: work.bottom,
    })
}

/// PIP 창의 보이는 영역이 갈 자리: 메이플 오른쪽 남는 폭에 맞추고, 지금 비율 그대로 오른쪽 아래에 붙인다.
/// 사용자가 PIP 창 크기를 바꿀 때 브라우저가 영상 비율을 지켜 주므로 지금 비율을 믿는다.
/// 가로로 긴 영상만 생각하므로, 세로가 더 길면 16:9로 본다. 남는 폭이 없으면 None.
fn pip_rect(work: Rect, maple_right: i32, current: (i32, i32)) -> Option<Rect> {
    let (cw, ch) = current;
    let aspect = if cw > 0 && ch > 0 && cw >= ch { f64::from(cw) / f64::from(ch) } else { FALLBACK_ASPECT };
    let max_w = (f64::from(work.width()) * PIP_MAX_RATIO) as i32;
    let max_h = (f64::from(work.height()) * PIP_MAX_RATIO) as i32;
    let mut w = (work.right - maple_right).min(max_w);
    if w <= 0 {
        return None;
    }
    let mut h = (f64::from(w) / aspect).round() as i32;
    if h > max_h {
        h = max_h;
        w = (f64::from(h) * aspect).round() as i32;
    }
    Some(Rect { left: work.right - w, top: work.bottom - h, right: work.right, bottom: work.bottom })
}

/// 배열을 시작한다. 창이 최소화에서 풀리기를 기다리는 동안 앱이 멈추지 않게 따로 스레드에서 한다.
/// 이미 배열 중이면 무시한다.
pub fn start(target: Target) {
    use std::sync::atomic::{AtomicBool, Ordering};
    static BUSY: AtomicBool = AtomicBool::new(false);
    if BUSY.swap(true, Ordering::AcqRel) {
        return;
    }
    let spawned = std::thread::Builder::new().name("arrange".into()).spawn(move || {
        win::run(target);
        BUSY.store(false, Ordering::Release);
    });
    if spawned.is_err() {
        BUSY.store(false, Ordering::Release);
    }
}

mod win {
    use std::ffi::c_void;
    use std::thread::sleep;
    use std::time::Duration;

    use windows_sys::Win32::Foundation::{CloseHandle, HWND, LPARAM, RECT};
    use windows_sys::Win32::Graphics::Dwm::{DWMWA_CLOAKED, DWMWA_EXTENDED_FRAME_BOUNDS, DwmGetWindowAttribute};
    use windows_sys::Win32::Graphics::Gdi::{
        GetMonitorInfoW, HMONITOR, MONITOR_DEFAULTTONEAREST, MONITORINFO, MonitorFromWindow,
    };
    use windows_sys::Win32::System::Com::{
        CLSCTX_ALL, COINIT_APARTMENTTHREADED, CoCreateInstance, CoInitializeEx, CoUninitialize,
    };
    use windows_sys::Win32::System::Threading::{
        OpenProcess, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION, QueryFullProcessImageNameW,
    };
    use windows_sys::Win32::UI::Shell::VirtualDesktopManager;
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        EnumWindows, GW_OWNER, GWL_EXSTYLE, GetClassNameW, GetWindow, GetWindowLongW, GetWindowRect, GetWindowTextW,
        GetWindowThreadProcessId, HWND_TOP, IsIconic, IsWindowVisible, IsZoomed, SW_RESTORE, SWP_NOACTIVATE,
        SWP_NOMOVE, SWP_NOSIZE, SWP_NOZORDER, SetForegroundWindow, SetWindowPos, ShowWindow, WS_EX_TOOLWINDOW,
        WS_EX_TOPMOST,
    };
    use windows_sys::core::{GUID, HRESULT};

    use super::{Target, browser_rect, maple_rect, pip_rect};
    use crate::layout::Rect;

    /// 메이플 창 제목. 정확히 같아야 한다 (브라우저 탭 제목 "MapleStory - Chrome" 같은 것에 걸리지 않게).
    const MAPLE_TITLE: &str = "MapleStory";
    const CHROME_CLASS: &str = "Chrome_WidgetWin_1";
    const FIREFOX_CLASS: &str = "MozillaWindowClass";
    /// 파이어폭스 PIP 창의 종류. 파이어폭스의 다른 작은 창들도 같은 종류라서 "항상 위"인 것만 PIP로 본다.
    const FIREFOX_PIP_CLASS: &str = "MozillaDialogClass";

    pub fn run(target: Target) {
        let Some(maple) = find_maple() else { return };
        let desktops = Desktops::new();
        let maple_desktop = desktops.id_of(maple);
        let monitor = unsafe { MonitorFromWindow(maple, MONITOR_DEFAULTTONEAREST) };
        // 메이플과 같은 데스크톱·모니터의 대상 창, 앞에 있는 창부터
        let found: Vec<HWND> = top_level_windows()
            .into_iter()
            .filter(|&hwnd| hwnd != maple && is_target(hwnd, target))
            .filter(|&hwnd| desktops.same(maple_desktop, hwnd))
            .filter(|&hwnd| unsafe { MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST) } == monitor)
            .collect();

        let Some(work) = work_area(monitor) else { return };
        restore(maple);
        let size = visible_rect(maple);
        let maple_to = maple_rect(work, (size.width(), size.height()));
        move_visible(maple, maple_to);

        match target {
            Target::Chrome | Target::Firefox => {
                if let Some(to) = browser_rect(work, maple_to.right) {
                    // 뒤에 있는 창부터 맨 앞으로 올리면, 끝났을 때 원래 앞뒤 순서 그대로 다른 창들 위에 놓인다
                    // (가장 최근에 쓰던 창이 맨 앞).
                    for &hwnd in found.iter().rev() {
                        if covers_monitor(hwnd, monitor) {
                            continue; // 전체화면(F11): 옮겨도 크롬이 되돌리므로 건너뛴다
                        }
                        restore(hwnd);
                        move_visible(hwnd, to);
                        unsafe { SetWindowPos(hwnd, HWND_TOP, 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE) };
                    }
                }
            }
            Target::ChromePip | Target::FirefoxPip => {
                // PIP는 하나만 뜨는 창이라 맨 앞 하나만
                if let Some(&pip) = found.first() {
                    let now = visible_rect(pip);
                    if let Some(to) = pip_rect(work, maple_to.right, (now.width(), now.height())) {
                        move_visible(pip, to);
                    }
                }
            }
        }

        // 트레이 메뉴를 막 누른 참이라 이 앱이 포커스를 넘겨줄 수 있다.
        // 메이플이 다른 가상 데스크톱에 있으면 Windows가 그 데스크톱으로 화면을 넘긴다.
        unsafe { SetForegroundWindow(maple) };
    }

    fn is_target(hwnd: HWND, target: Target) -> bool {
        if unsafe { IsWindowVisible(hwnd) } == 0 || title(hwnd).is_empty() {
            return false;
        }
        let ex = unsafe { GetWindowLongW(hwnd, GWL_EXSTYLE) } as u32;
        let topmost = ex & WS_EX_TOPMOST != 0;
        // 메뉴·말풍선 같은 딸린 창은 빼고 진짜 브라우저 창만
        let main_window = ex & WS_EX_TOOLWINDOW == 0 && unsafe { GetWindow(hwnd, GW_OWNER) }.is_null();
        let (class, exe) = match target {
            // PIP는 "항상 위" 브라우저 창이다. 제목은 언어 설정마다 달라서 쓸 수 없다 (파이어폭스 한국어: "화면 속 화면").
            Target::ChromePip if topmost && unsafe { IsIconic(hwnd) } == 0 => (CHROME_CLASS, "chrome.exe"),
            Target::FirefoxPip if topmost && unsafe { IsIconic(hwnd) } == 0 => (FIREFOX_PIP_CLASS, "firefox.exe"),
            Target::Chrome if !topmost && main_window => (CHROME_CLASS, "chrome.exe"),
            Target::Firefox if !topmost && main_window => (FIREFOX_CLASS, "firefox.exe"),
            _ => return false,
        };
        // 창 종류를 먼저 보고, 맞을 때만 프로그램 이름을 본다 (크롬과 같은 창 종류를 쓰는 엣지·디스코드 등을 거르려고).
        class_name(hwnd) == class && exe_name(hwnd).is_some_and(|name| name.eq_ignore_ascii_case(exe))
    }

    /// 맨 앞 창부터 (EnumWindows는 앞뒤 순서대로 돈다)
    fn top_level_windows() -> Vec<HWND> {
        unsafe extern "system" fn push(hwnd: HWND, list: LPARAM) -> i32 {
            unsafe { (*(list as *mut Vec<HWND>)).push(hwnd) };
            1
        }
        let mut list: Vec<HWND> = Vec::new();
        unsafe { EnumWindows(Some(push), &mut list as *mut Vec<HWND> as LPARAM) };
        list
    }

    fn find_maple() -> Option<HWND> {
        top_level_windows()
            .into_iter()
            .find(|&hwnd| unsafe { IsWindowVisible(hwnd) } != 0 && title(hwnd) == MAPLE_TITLE)
    }

    /// 다른 프로세스의 창이면 그 창에 메시지를 보내지 않고 시스템이 기억해 둔 제목을 읽는다 (응답 없는 창에도 멈추지 않음).
    fn title(hwnd: HWND) -> String {
        let mut buf = [0u16; 256];
        let n = unsafe { GetWindowTextW(hwnd, buf.as_mut_ptr(), buf.len() as i32) };
        String::from_utf16_lossy(&buf[..n.max(0) as usize])
    }

    fn class_name(hwnd: HWND) -> String {
        let mut buf = [0u16; 64];
        let n = unsafe { GetClassNameW(hwnd, buf.as_mut_ptr(), buf.len() as i32) };
        String::from_utf16_lossy(&buf[..n.max(0) as usize])
    }

    /// 창을 띄운 프로그램의 파일 이름 (예: chrome.exe). 이름만 읽는 최소 권한으로 연다.
    fn exe_name(hwnd: HWND) -> Option<String> {
        let mut pid = 0;
        unsafe { GetWindowThreadProcessId(hwnd, &mut pid) };
        let process = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid) };
        if process.is_null() {
            return None;
        }
        let mut buf = [0u16; 512];
        let mut len = buf.len() as u32;
        let ok = unsafe { QueryFullProcessImageNameW(process, PROCESS_NAME_WIN32, buf.as_mut_ptr(), &mut len) };
        unsafe { CloseHandle(process) };
        if ok == 0 {
            return None;
        }
        let path = String::from_utf16_lossy(&buf[..len as usize]);
        path.rsplit('\\').next().map(str::to_owned)
    }

    fn rect_of(r: RECT) -> Rect {
        Rect { left: r.left, top: r.top, right: r.right, bottom: r.bottom }
    }

    fn monitor_info(monitor: HMONITOR) -> Option<MONITORINFO> {
        let mut info: MONITORINFO = unsafe { std::mem::zeroed() };
        info.cbSize = size_of::<MONITORINFO>() as u32;
        (unsafe { GetMonitorInfoW(monitor, &mut info) } != 0).then_some(info)
    }

    fn work_area(monitor: HMONITOR) -> Option<Rect> {
        monitor_info(monitor).map(|info| rect_of(info.rcWork))
    }

    /// 작업표시줄까지 덮어 모니터 전체를 정확히 차지하는지 = 전체화면(F11).
    /// 보통 최대화 창은 작업표시줄을 덮지 않아서 여기 걸리지 않는다.
    fn covers_monitor(hwnd: HWND, monitor: HMONITOR) -> bool {
        monitor_info(monitor).is_some_and(|info| window_rect(hwnd) == rect_of(info.rcMonitor))
    }

    fn window_rect(hwnd: HWND) -> Rect {
        let mut r = RECT { left: 0, top: 0, right: 0, bottom: 0 };
        unsafe { GetWindowRect(hwnd, &mut r) };
        rect_of(r)
    }

    /// 눈에 보이는 창 영역 (Windows 10 이후 창 둘레의 투명한 그림자를 뺀 것)
    fn visible_rect(hwnd: HWND) -> Rect {
        let mut r = RECT { left: 0, top: 0, right: 0, bottom: 0 };
        let size = size_of::<RECT>() as u32;
        let hr = unsafe {
            DwmGetWindowAttribute(hwnd, DWMWA_EXTENDED_FRAME_BOUNDS as u32, &mut r as *mut RECT as *mut c_void, size)
        };
        if hr != 0 { window_rect(hwnd) } else { rect_of(r) }
    }

    /// 보이는 영역이 정확히 `to`가 되도록 옮기고 크기를 바꾼다 (그림자 두께만큼 보정).
    /// 크기가 같으면 옮기기만 한다.
    fn move_visible(hwnd: HWND, to: Rect) {
        let (raw, vis) = (window_rect(hwnd), visible_rect(hwnd));
        let (left, top) = (to.left - (vis.left - raw.left), to.top - (vis.top - raw.top));
        let width = to.width() + (vis.left - raw.left) + (raw.right - vis.right);
        let height = to.height() + (vis.top - raw.top) + (raw.bottom - vis.bottom);
        let keep_size = if (to.width(), to.height()) == (vis.width(), vis.height()) { SWP_NOSIZE } else { 0 };
        unsafe {
            SetWindowPos(
                hwnd,
                std::ptr::null_mut(),
                left,
                top,
                width,
                height,
                SWP_NOZORDER | SWP_NOACTIVATE | keep_size,
            )
        };
    }

    /// 최소화·최대화를 풀고, 풀리는 동작(애니메이션)이 끝날 때까지 기다린다.
    /// 최대화한 채 최소화했던 창은 한 번 풀면 최대화로 돌아가므로 한 번 더 푼다.
    fn restore(hwnd: HWND) {
        for _ in 0..2 {
            if unsafe { IsIconic(hwnd) == 0 && IsZoomed(hwnd) == 0 } {
                return;
            }
            unsafe { ShowWindow(hwnd, SW_RESTORE) };
            wait_until_still(hwnd);
        }
    }

    /// 창 위치가 30ms 간격으로 두 번 연속 같으면 멈춘 것으로 본다. 최대 0.5초.
    /// 아직 최소화 상태면 멈춘 것으로 치지 않는다 (풀리기 시작하기 전 자리가 우연히 같게 읽힐 수 있어서).
    fn wait_until_still(hwnd: HWND) {
        const STEP: Duration = Duration::from_millis(30);
        let mut prev = window_rect(hwnd);
        let mut still = 0;
        for _ in 0..(500 / 30) {
            sleep(STEP);
            let now = window_rect(hwnd);
            if now == prev && unsafe { IsIconic(hwnd) } == 0 {
                still += 1;
                if still >= 2 {
                    return;
                }
            } else {
                still = 0;
            }
            prev = now;
        }
    }

    fn is_cloaked(hwnd: HWND) -> bool {
        let mut cloaked: u32 = 0;
        let size = size_of::<u32>() as u32;
        let hr =
            unsafe { DwmGetWindowAttribute(hwnd, DWMWA_CLOAKED as u32, &mut cloaked as *mut u32 as *mut c_void, size) };
        hr == 0 && cloaked != 0
    }

    /// 창이 어느 가상 데스크톱에 있는지 읽는 Windows 기능 (IVirtualDesktopManager, Windows 10 이후 공개 기능).
    /// windows-sys에는 이 COM 인터페이스의 함수 목록이 없어서 직접 적는다 (순서가 shobjidl.h와 같아야 한다).
    #[repr(C)]
    struct VdmVtbl {
        query_interface: usize,
        add_ref: usize,
        release: unsafe extern "system" fn(*mut c_void) -> u32,
        is_window_on_current_virtual_desktop: usize,
        get_window_desktop_id: unsafe extern "system" fn(*mut c_void, HWND, *mut GUID) -> HRESULT,
        move_window_to_desktop: usize,
    }

    const IID_VIRTUAL_DESKTOP_MANAGER: GUID = GUID::from_u128(0xa5cd92ff_29be_454c_8d04_d82879fb3f1b);

    /// 이 스레드에서 COM을 켜고, 다 쓰면(drop) 끈다.
    struct Desktops {
        vdm: *mut c_void,
        com: bool,
    }

    impl Desktops {
        fn new() -> Self {
            let com = unsafe { CoInitializeEx(std::ptr::null(), COINIT_APARTMENTTHREADED as u32) } >= 0;
            let mut vdm = std::ptr::null_mut();
            if com {
                let hr = unsafe {
                    CoCreateInstance(
                        &VirtualDesktopManager,
                        std::ptr::null_mut(),
                        CLSCTX_ALL,
                        &IID_VIRTUAL_DESKTOP_MANAGER,
                        &mut vdm,
                    )
                };
                if hr < 0 {
                    vdm = std::ptr::null_mut();
                }
            }
            Desktops { vdm, com }
        }

        fn id_of(&self, hwnd: HWND) -> Option<GUID> {
            if self.vdm.is_null() {
                return None;
            }
            let mut id: GUID = unsafe { std::mem::zeroed() };
            let vtbl = unsafe { &**(self.vdm as *const *const VdmVtbl) };
            (unsafe { (vtbl.get_window_desktop_id)(self.vdm, hwnd, &mut id) } >= 0).then_some(id)
        }

        /// 메이플과 같은 데스크톱인지. 데스크톱을 읽을 수 없으면, 지금 화면에 보이는(숨겨지지 않은) 창이면 같다고 본다.
        fn same(&self, maple: Option<GUID>, hwnd: HWND) -> bool {
            match (maple, self.id_of(hwnd)) {
                (Some(a), Some(b)) => (a.data1, a.data2, a.data3, a.data4) == (b.data1, b.data2, b.data3, b.data4),
                _ => !is_cloaked(hwnd),
            }
        }
    }

    impl Drop for Desktops {
        fn drop(&mut self) {
            if !self.vdm.is_null() {
                unsafe {
                    let vtbl = &**(self.vdm as *const *const VdmVtbl);
                    (vtbl.release)(self.vdm);
                }
            }
            if self.com {
                unsafe { CoUninitialize() };
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// QHD 화면, 작업표시줄 48px
    const WORK: Rect = Rect { left: 0, top: 0, right: 2560, bottom: 1392 };
    const MAPLE: (i32, i32) = (1366, 768);

    #[test]
    fn maple_goes_bottom_left_keeping_size() {
        assert_eq!(maple_rect(WORK, MAPLE), Rect { left: 0, top: 624, right: 1366, bottom: 1392 });
        // 작업 영역보다 크면 위를 맞춘다
        let tall = maple_rect(WORK, (1366, 1500));
        assert_eq!((tall.top, tall.height()), (0, 1500));
    }

    #[test]
    fn browser_fills_the_rest() {
        assert_eq!(browser_rect(WORK, 1366), Some(Rect { left: 1366, top: 0, right: 2560, bottom: 1392 }));
        assert_eq!(browser_rect(WORK, 2560), None);
    }

    #[test]
    fn pip_takes_the_rest_width_and_keeps_ratio() {
        let pip = pip_rect(WORK, 1366, (480, 270)).unwrap();
        assert_eq!(pip, Rect { left: 1366, top: 1392 - 672, right: 2560, bottom: 1392 });
        // 세로가 더 길면 16:9로 본다
        assert_eq!(pip_rect(WORK, 1366, (300, 600)), Some(pip));
        assert_eq!(pip_rect(WORK, 2560, (480, 270)), None);
    }

    #[test]
    fn pip_stays_within_80_percent() {
        // 메이플이 좁으면 폭이 작업 영역의 80%에서 멈춘다 (21:9 영상)
        let wide = pip_rect(WORK, 100, (2100, 900)).unwrap();
        assert_eq!((wide.width(), wide.height()), (2048, 878));
        // 세로로도 80%를 넘지 않는다 (높이를 맞추고 폭을 비율대로 줄임)
        let square = pip_rect(WORK, 100, (1000, 1000)).unwrap();
        assert_eq!((square.width(), square.height()), (1113, 1113));
        assert_eq!(square.right, WORK.right);
    }
}
