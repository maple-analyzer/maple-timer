//! Win32 전용 처리: 포커스를 뺏지 않는 항상-위 창, 직접 구현한 이동/크기 조절, 단일 인스턴스.
//!
//! 이 프로그램은 자기 창의 스타일만 바꾼다. 다른 프로세스(게임)에는 어떤 접근도 하지 않는다.

use std::cell::{Cell, RefCell};
use std::ffi::c_void;
use std::rc::Rc;

use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use windows_sys::Win32::Foundation::{ERROR_ALREADY_EXISTS, GetLastError, HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows_sys::Win32::Graphics::Gdi::{
    GetMonitorInfoW, HMONITOR, MONITOR_DEFAULTTONEAREST, MONITORINFO, MonitorFromPoint, MonitorFromRect,
};
use windows_sys::Win32::System::Threading::CreateMutexW;
use windows_sys::Win32::UI::HiDpi::{GetDpiForSystem, GetDpiForWindow};
use windows_sys::Win32::UI::Shell::{DefSubclassProc, SetWindowSubclass};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    GWL_EXSTYLE, GetCursorPos, GetWindowLongPtrW, GetWindowRect, HTBOTTOMRIGHT, HTCLIENT, HTLEFT, HWND_TOPMOST,
    MA_NOACTIVATE, SPI_GETWORKAREA, STYLESTRUCT, SWP_FRAMECHANGED, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE,
    SWP_NOZORDER, SetWindowLongPtrW, SetWindowPos, SystemParametersInfoW, WM_CAPTURECHANGED, WM_LBUTTONUP,
    WM_MOUSEACTIVATE, WM_MOUSEMOVE, WM_NCHITTEST, WM_STYLECHANGING, WS_EX_APPWINDOW, WS_EX_NOACTIVATE,
    WS_EX_TOOLWINDOW,
};
use windows_sys::w;

use crate::DragKind;
use crate::layout::{Anchor, Corner, Rect};

/// 항상 유지해야 하는 확장 스타일:
/// - NOACTIVATE: 클릭해도 활성화(포커스 이동)되지 않음
/// - TOOLWINDOW: 작업표시줄·Alt+Tab에 나오지 않음
const FORCED_EX_STYLE: u32 = WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW;
/// 화면 가장자리와의 여백 (96 DPI 기준 px)
const SCREEN_MARGIN: i32 = 8;
const SUBCLASS_ID: usize = 1;
/// WM_MOUSEMOVE의 wParam에 들어오는 "Shift 누름" 표시.
/// 키보드를 따로 읽지 않고 마우스 메시지에 딸려 오는 값만 쓴다.
const MK_SHIFT: usize = 0x0004;

pub fn hwnd_of(window: &slint::Window) -> Option<HWND> {
    let handle = window.window_handle();
    match handle.window_handle().ok()?.as_raw() {
        RawWindowHandle::Win32(h) => Some(h.hwnd.get() as HWND),
        _ => None,
    }
}

/// 창을 '포커스 안 뺏는 항상-위 오버레이'로 만들고 고정 꼭짓점 기준 자리에 둔다.
/// 저장된 꼭짓점이 없으면 화면 우하단(작업 영역 기준).
pub fn make_overlay(hwnd: HWND, anchor: Option<Anchor>) {
    unsafe {
        // winit은 창 상태가 바뀔 때 확장 스타일을 통째로 다시 쓴다.
        // 서브클래스에서 그 변경을 가로채 필요한 비트를 항상 유지한다.
        SetWindowSubclass(hwnd, Some(subclass_proc), SUBCLASS_ID, 0);

        let ex = GetWindowLongPtrW(hwnd, GWL_EXSTYLE) as u32;
        SetWindowLongPtrW(hwnd, GWL_EXSTYLE, with_forced_bits(ex) as isize);

        let r = rect_of(window_rect(hwnd));
        let target = placed(hwnd, (r.width(), r.height()), anchor);
        SetWindowPos(hwnd, HWND_TOPMOST, target.left, target.top, 0, 0, SWP_NOSIZE | SWP_NOACTIVATE | SWP_FRAMECHANGED);
    }
}

/// 다른 창에 가려졌을 때 다시 맨 위로 (트레이 메뉴). 위치·크기·포커스는 그대로 둔다.
/// 무엇이 이 창을 밀어내는지 모르므로, 항상-위가 풀렸어도 다시 걸리게 HWND_TOPMOST로 올린다.
pub fn bring_to_top(hwnd: HWND) {
    unsafe {
        SetWindowPos(hwnd, HWND_TOPMOST, 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE);
    }
}

/// 카드를 켜고 끈 뒤: 창 크기를 `logical`(논리 px)로 바꾸고, 고정 꼭짓점은 제자리에 둔다.
pub fn resize_around_anchor(hwnd: HWND, logical: (f32, f32), anchor: Option<Anchor>) {
    let size = (scaled_f(hwnd, logical.0), scaled_f(hwnd, logical.1));
    let r = placed(hwnd, size, anchor);
    unsafe {
        SetWindowPos(hwnd, std::ptr::null_mut(), r.left, r.top, r.width(), r.height(), SWP_NOZORDER | SWP_NOACTIVATE);
    }
}

/// 지금 창 자리에서 고를 고정 꼭짓점 (창이 있는 모니터의 작업 영역 기준)
pub fn anchor_of(hwnd: HWND) -> Anchor {
    let r = rect_of(window_rect(hwnd));
    Anchor::of(r, monitor_work_area(r))
}

/// 고정 꼭짓점 기준으로 `size`(물리 px) 크기 창이 놓일 자리.
/// 그 자리에서 가장 가까운 모니터의 작업 영역 밖으로 나가면 안으로 끌어온다
/// (모니터를 빼거나 해상도를 바꿨을 때, 또는 창이 넓어져 화면 끝을 넘을 때). 저장된 꼭짓점은 바꾸지 않는다.
fn placed(hwnd: HWND, size: (i32, i32), anchor: Option<Anchor>) -> Rect {
    let anchor = anchor.unwrap_or_else(|| default_anchor(scaled(hwnd, SCREEN_MARGIN)));
    let want = anchor.rect(size);
    want.clamped_into(monitor_work_area(want))
}

/// 저장된 꼭짓점이 없을 때: 주 모니터 작업 영역의 오른쪽 아래에서 여백만큼 안쪽
fn default_anchor(margin: i32) -> Anchor {
    let area = work_area();
    Anchor { corner: Corner::BottomRight, x: area.right - margin, y: area.bottom - margin }
}

/// `r`과 가장 많이 겹치는(없으면 가장 가까운) 모니터의 작업 영역
fn monitor_work_area(r: Rect) -> Rect {
    let target = RECT { left: r.left, top: r.top, right: r.right, bottom: r.bottom };
    work_area_of(unsafe { MonitorFromRect(&target, MONITOR_DEFAULTTONEAREST) })
}

/// 점 `p`가 있는(없으면 가장 가까운) 모니터의 작업 영역
fn monitor_work_area_at(p: POINT) -> Rect {
    work_area_of(unsafe { MonitorFromPoint(p, MONITOR_DEFAULTTONEAREST) })
}

fn work_area_of(monitor: HMONITOR) -> Rect {
    let mut info: MONITORINFO = unsafe { std::mem::zeroed() };
    info.cbSize = std::mem::size_of::<MONITORINFO>() as u32;
    rect_of(if unsafe { GetMonitorInfoW(monitor, &mut info) } != 0 { info.rcWork } else { work_area() })
}

/// 창이 있는 모니터의 작업 영역 크기 (논리 px). 카드 최대 크기의 기준.
pub fn work_area_logical_of(hwnd: HWND) -> (f32, f32) {
    let area = monitor_work_area(rect_of(window_rect(hwnd)));
    let dpi = unsafe { GetDpiForWindow(hwnd) };
    let scale = if dpi == 0 { 1.0 } else { dpi as f32 / 96.0 };
    (area.width() as f32 / scale, area.height() as f32 / scale)
}

/// 창이 만들어지기 전에 쓸 대략적인 위치 (첫 화면이 엉뚱한 곳에 깜빡이지 않게).
/// 정확한 위치는 창이 생긴 뒤 `make_overlay`가 다시 맞춘다.
pub fn initial_position(logical_w: f32, logical_h: f32, anchor: Option<Anchor>) -> (i32, i32) {
    let scale = unsafe { GetDpiForSystem() } as f32 / 96.0;
    let size = ((logical_w * scale).round() as i32, (logical_h * scale).round() as i32);
    let anchor = anchor.unwrap_or_else(|| default_anchor((SCREEN_MARGIN as f32 * scale).round() as i32));
    let r = anchor.rect(size);
    (r.left, r.top)
}

/// 주 모니터 작업 영역(작업표시줄 제외) 크기 (논리 px). 창이 생기기 전, 시작 크기의 상한 기준.
pub fn work_area_logical() -> (f32, f32) {
    let scale = unsafe { GetDpiForSystem() } as f32 / 96.0;
    let area = rect_of(work_area());
    (area.width() as f32 / scale, area.height() as f32 / scale)
}

fn with_forced_bits(ex: u32) -> u32 {
    (ex | FORCED_EX_STYLE) & !WS_EX_APPWINDOW
}

unsafe extern "system" fn subclass_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
    _id: usize,
    _data: usize,
) -> LRESULT {
    match msg {
        WM_MOUSEACTIVATE => return MA_NOACTIVATE as LRESULT,
        // 테두리 없는 창이라도 Windows는 창 가장자리 몇 px를 "크기 조절 테두리"로 판정한다.
        // 그러면 가장자리에서 커서가 ↔/↕로 바뀌고, 그대로 끌면 Windows 기본 크기 조절이 시작된다
        // (Shift 비율 유지가 안 되고 창이 활성화될 수 있음). 크기 조절은 모서리 손잡이로만 하므로 전부 창 안쪽으로 취급한다.
        WM_NCHITTEST => {
            let hit = unsafe { DefSubclassProc(hwnd, msg, wparam, lparam) };
            let border = (HTLEFT as LRESULT)..=(HTBOTTOMRIGHT as LRESULT);
            return if border.contains(&hit) { HTCLIENT as LRESULT } else { hit };
        }
        WM_STYLECHANGING if wparam as i32 == GWL_EXSTYLE => {
            let ss = unsafe { &mut *(lparam as *mut STYLESTRUCT) };
            ss.styleNew = with_forced_bits(ss.styleNew);
        }
        // winit이 버튼을 누를 때 마우스를 캡처하므로, 커서가 창 밖으로 나가도 이 메시지는 계속 온다.
        WM_MOUSEMOVE => {
            if let Some(drag) = ACTIVE_DRAG.get() {
                drag.update(hwnd, wparam & MK_SHIFT != 0);
            }
        }
        WM_LBUTTONUP | WM_CAPTURECHANGED if ACTIVE_DRAG.take().is_some() => {
            // 창 메시지 처리 중에 앱 상태를 건드리지 않도록 이벤트 루프의 다음 차례로 미룬다.
            if let Some(handler) = DRAG_FINISHED.with_borrow(Clone::clone) {
                slint::Timer::single_shot(std::time::Duration::ZERO, move || handler());
            }
        }
        _ => {}
    }
    unsafe { DefSubclassProc(hwnd, msg, wparam, lparam) }
}

thread_local! {
    static ACTIVE_DRAG: Cell<Option<WindowDrag>> = const { Cell::new(None) };
    /// 이동/크기 조절 드래그가 끝나면(버튼을 놓으면) 부를 함수 (창 위치·크기 저장)
    static DRAG_FINISHED: RefCell<Option<Rc<dyn Fn()>>> = const { RefCell::new(None) };
}

/// 이동/크기 조절이 끝날 때마다 `handler`를 부른다 (UI 스레드, 이벤트 루프에서).
pub fn on_drag_finished(handler: impl Fn() + 'static) {
    DRAG_FINISHED.set(Some(Rc::new(handler)));
}

/// 왼쪽 버튼을 누른 순간 호출. 버튼을 놓을 때까지 서브클래스가 창을 움직인다.
/// `min_logical`/`max_logical`: 최소·최대 크기 (논리 px)
pub fn begin_drag(hwnd: HWND, kind: DragKind, min_logical: (f32, f32), max_logical: (f32, f32)) {
    let start_rect = window_rect(hwnd);
    ACTIVE_DRAG.set(Some(WindowDrag {
        kind,
        start_cursor: cursor_pos(),
        start_rect,
        min_size: (scaled_f(hwnd, min_logical.0), scaled_f(hwnd, min_logical.1)),
        max_size: (scaled_f(hwnd, max_logical.0), scaled_f(hwnd, max_logical.1)),
        area: monitor_work_area(rect_of(start_rect)),
    }));
}

/// 마우스로 창 이동/크기 조절. Windows 기본 이동 루프는 창을 활성화할 수 있어서 직접 계산한다.
/// 창은 항상 한 모니터의 작업 영역 안에 있게 한다 (작업표시줄 위나 화면 밖으로 못 나감).
#[derive(Clone, Copy)]
struct WindowDrag {
    kind: DragKind,
    start_cursor: POINT,
    start_rect: RECT,
    /// 최소·최대 크기 (물리 px)
    min_size: (i32, i32),
    max_size: (i32, i32),
    /// 크기 조절을 시작한 모니터의 작업 영역 (크기 조절은 이 안에서만)
    area: Rect,
}

impl WindowDrag {
    /// `keep_ratio`: Shift를 누르고 있으면 드래그 시작 때의 가로:세로 비율 유지
    fn update(&self, hwnd: HWND, keep_ratio: bool) {
        let c = cursor_pos();
        let (dx, dy) = (c.x - self.start_cursor.x, c.y - self.start_cursor.y);
        let r = self.start_rect;

        let (grow_left, grow_up) = match self.kind {
            DragKind::Move => {
                // 커서가 있는 모니터 안으로. 모니터 경계에서는 커서가 넘어가는 순간 창도 그 모니터로 넘어간다
                // (창이 큰 쪽 모니터를 따라가게 하면, 커서는 이미 옆 모니터인데 창이 안 따라오는 구간이 생긴다).
                let want = rect_of(r);
                let want =
                    Rect { left: want.left + dx, top: want.top + dy, right: want.right + dx, bottom: want.bottom + dy };
                let to = want.clamped_into(monitor_work_area_at(c));
                unsafe {
                    SetWindowPos(
                        hwnd,
                        std::ptr::null_mut(),
                        to.left,
                        to.top,
                        0,
                        0,
                        SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE,
                    );
                }
                return;
            }
            DragKind::ResizeNw => (true, true),
            DragKind::ResizeNe => (false, true),
            DragKind::ResizeSw => (true, false),
            DragKind::ResizeSe => (false, false),
        };

        // 잡은 모서리 쪽으로 끌면 커지게 부호를 맞춘다
        let start = (r.right - r.left, r.bottom - r.top);
        let want = (start.0 + if grow_left { -dx } else { dx }, start.1 + if grow_up { -dy } else { dy });
        // 반대편 모서리는 고정이니, 잡은 쪽으로 화면 끝까지만 커질 수 있다
        let a = self.area;
        let room = (
            if grow_left { r.right - a.left } else { a.right - r.left },
            if grow_up { r.bottom - a.top } else { a.bottom - r.top },
        );
        let max = (self.max_size.0.min(room.0), self.max_size.1.min(room.1));
        let (w, h) = resized(start, want, self.min_size, max, keep_ratio);

        // 잡은 모서리만 움직이고 반대편 모서리는 고정
        let left = if grow_left { r.right - w } else { r.left };
        let top = if grow_up { r.bottom - h } else { r.top };
        unsafe {
            SetWindowPos(hwnd, std::ptr::null_mut(), left, top, w, h, SWP_NOZORDER | SWP_NOACTIVATE);
        }
    }
}

/// 새 창 크기 계산 (물리 px). 비율 유지 시 더 많이 끈 쪽을 따라간다.
/// 최소·최대 크기를 지키고, 둘이 부딪히면(화면 끝에 붙어 공간이 모자랄 때) 최대 쪽을 따른다.
fn resized(start: (i32, i32), want: (i32, i32), min: (i32, i32), max: (i32, i32), keep_ratio: bool) -> (i32, i32) {
    if !keep_ratio || start.0 <= 0 || start.1 <= 0 {
        return (want.0.max(min.0).min(max.0), want.1.max(min.1).min(max.1));
    }
    let (sw, sh) = (start.0 as f64, start.1 as f64);
    let scale = (want.0 as f64 / sw).max(want.1 as f64 / sh).max(min.0 as f64 / sw).max(min.1 as f64 / sh);
    let scale = scale.min(max.0 as f64 / sw).min(max.1 as f64 / sh);
    ((sw * scale).round() as i32, (sh * scale).round() as i32)
}

/// 이미 실행 중이면 false. 뮤텍스 핸들은 프로세스가 끝날 때까지 일부러 닫지 않는다.
pub fn acquire_single_instance() -> bool {
    unsafe {
        let handle = CreateMutexW(std::ptr::null(), 1, w!("Local\\MapleComplexAlarm_SingleInstance_v1"));
        if handle.is_null() {
            return true; // 확인할 수 없으면 실행은 허용
        }
        GetLastError() != ERROR_ALREADY_EXISTS
    }
}

fn scaled(hwnd: HWND, px: i32) -> i32 {
    let dpi = unsafe { GetDpiForWindow(hwnd) };
    let dpi = if dpi == 0 { 96 } else { dpi as i32 };
    px * dpi / 96
}

/// 논리 px → 이 창의 DPI 기준 물리 px
fn scaled_f(hwnd: HWND, logical: f32) -> i32 {
    let dpi = unsafe { GetDpiForWindow(hwnd) };
    let dpi = if dpi == 0 { 96.0 } else { dpi as f32 };
    (logical * dpi / 96.0).round() as i32
}

fn rect_of(r: RECT) -> Rect {
    Rect { left: r.left, top: r.top, right: r.right, bottom: r.bottom }
}

fn cursor_pos() -> POINT {
    let mut p = POINT { x: 0, y: 0 };
    unsafe { GetCursorPos(&mut p) };
    p
}

fn window_rect(hwnd: HWND) -> RECT {
    let mut r = RECT { left: 0, top: 0, right: 0, bottom: 0 };
    unsafe { GetWindowRect(hwnd, &mut r) };
    r
}

fn work_area() -> RECT {
    let mut r = RECT { left: 0, top: 0, right: 0, bottom: 0 };
    unsafe { SystemParametersInfoW(SPI_GETWORKAREA, 0, &mut r as *mut RECT as *mut c_void, 0) };
    r
}

#[cfg(test)]
mod tests {
    use super::resized;

    const NO_MAX: (i32, i32) = (10_000, 10_000);

    #[test]
    fn free_resize_respects_minimum_and_maximum() {
        assert_eq!(resized((260, 180), (300, 100), (180, 125), NO_MAX, false), (300, 125));
        assert_eq!(resized((260, 180), (900, 900), (180, 125), (600, 400), false), (600, 400));
    }

    #[test]
    fn ratio_resize_stops_at_maximum_and_keeps_ratio() {
        // 가로가 먼저 한계(390)에 닿으면 세로도 같은 비율에서 멈춘다
        assert_eq!(resized((260, 180), (1000, 1000), (180, 125), (390, 1000), true), (390, 270));
    }

    #[test]
    fn ratio_resize_follows_larger_pull_and_keeps_ratio() {
        assert_eq!(resized((260, 180), (520, 200), (180, 125), NO_MAX, true), (520, 360));
        assert_eq!(resized((260, 180), (270, 360), (180, 125), NO_MAX, true), (520, 360));
        // 줄일 때도 최소 크기 밑으로는 안 내려가고 비율은 유지
        assert_eq!(resized((260, 180), (10, 10), (180, 125), NO_MAX, true), (181, 125));
    }
}
