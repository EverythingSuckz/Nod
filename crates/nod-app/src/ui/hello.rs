use gpui_kit::Window;
use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use std::time::{Duration, Instant};
use windows::core::{factory, w, HSTRING};
use windows::Security::Credentials::UI::{UserConsentVerificationResult, UserConsentVerifier};
use windows::Win32::Foundation::{CloseHandle, HWND, RECT};
use windows::Win32::Graphics::Dwm::{DwmSetWindowAttribute, DWMWA_USE_IMMERSIVE_DARK_MODE};
use windows::Win32::Graphics::Gdi::{GetMonitorInfoW, MonitorFromWindow, MONITORINFO, MONITOR_DEFAULTTONEAREST};
use windows::Win32::System::Threading::{
    OpenProcess, QueryFullProcessImageNameW, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION,
};
use windows::Win32::System::WinRT::IUserConsentVerifierInterop;
use windows::Win32::UI::WindowsAndMessaging::{
    FindWindowW, GetClassNameW, GetClientRect, GetForegroundWindow, GetWindowRect, GetWindowThreadProcessId,
    IsWindowVisible, SetWindowPos, SWP_NOACTIVATE, SWP_NOSIZE, SWP_NOZORDER,
};
use windows_future::IAsyncOperation;

pub fn hwnd_of(window: &Window) -> Option<HWND> {
    match HasWindowHandle::window_handle(window).ok()?.as_raw() {
        RawWindowHandle::Win32(handle) => Some(HWND(handle.hwnd.get() as *mut _)),
        _ => None,
    }
}

pub fn request_hello(
    hwnd: HWND,
    message: &str,
) -> windows::core::Result<IAsyncOperation<UserConsentVerificationResult>> {
    let interop = factory::<UserConsentVerifier, IUserConsentVerifierInterop>()?;
    unsafe { interop.RequestVerificationForWindowAsync(hwnd, &HSTRING::from(message)) }
}

pub fn set_dark_title_bar(hwnd: HWND, dark: bool) {
    let value = i32::from(dark);
    unsafe {
        let _ = DwmSetWindowAttribute(
            hwnd,
            DWMWA_USE_IMMERSIVE_DARK_MODE,
            &value as *const _ as *const _,
            std::mem::size_of_val(&value) as u32,
        );
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Rect {
    pub left: i32,
    pub top: i32,
    pub right: i32,
    pub bottom: i32,
}

const GAP: i32 = 12;
const POLL_MS: u64 = 50;
const WATCH_MS: u64 = 10_000;
const UP_LIMIT_MS: u64 = 180_000;
const MAX_MOVES: u32 = 3;
const GLIDE_MS: u64 = 220;
const GLIDE_STEPS: usize = 22;

pub fn clear_of(ours: Rect, sheet: Rect, area: Rect) -> Option<(i32, i32)> {
    let overlap =
        ours.left < sheet.right && sheet.left < ours.right && ours.top < sheet.bottom && sheet.top < ours.bottom;
    if !overlap {
        return None;
    }
    let (width, height) = (ours.right - ours.left, ours.bottom - ours.top);
    let within = |want: i32, low: i32, high: i32| want.min(high).max(low);
    let x = within((sheet.left + sheet.right - width) / 2, area.left, area.right - width);
    let y = within((sheet.top + sheet.bottom - height) / 2, area.top, area.bottom - height);
    if sheet.top - GAP - height >= area.top {
        Some((x, sheet.top - GAP - height))
    } else if sheet.bottom + GAP + height <= area.bottom {
        Some((x, sheet.bottom + GAP))
    } else if sheet.left - GAP - width >= area.left {
        Some((sheet.left - GAP - width, y))
    } else if sheet.right + GAP + width <= area.right {
        Some((sheet.right + GAP, y))
    } else {
        None
    }
}

fn rect_of(hwnd: HWND) -> Option<Rect> {
    let mut r = RECT::default();
    unsafe { GetWindowRect(hwnd, &mut r).ok()? };
    Some(Rect { left: r.left, top: r.top, right: r.right, bottom: r.bottom })
}

fn work_area(hwnd: HWND) -> Option<Rect> {
    let mut info = MONITORINFO { cbSize: std::mem::size_of::<MONITORINFO>() as u32, ..Default::default() };
    unsafe {
        let monitor = MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST);
        GetMonitorInfoW(monitor, &mut info).ok().ok()?;
    }
    let r = info.rcWork;
    Some(Rect { left: r.left, top: r.top, right: r.right, bottom: r.bottom })
}

pub fn position_of(hwnd: HWND) -> Option<(i32, i32)> {
    rect_of(hwnd).map(|r| (r.left, r.top))
}

fn grown(ours: Rect, by: (i32, i32), area: Rect) -> Rect {
    let along = |low: i32, high: i32, by: i32, from: i32, to: i32| {
        let length = (high - low + by).clamp(1, to - from);
        let start = (low - by / 2).clamp(from, to - length);
        (start, start + length)
    };
    let (left, right) = along(ours.left, ours.right, by.0, area.left, area.right);
    let (top, bottom) = along(ours.top, ours.bottom, by.1, area.top, area.bottom);
    Rect { left, top, right, bottom }
}

// From another thread: gpui misses a new size that comes while it is busy with the window.
pub fn resize_inside(hwnd: HWND, (wide, tall): (i32, i32)) {
    let raw = hwnd.0 as isize;
    std::thread::spawn(move || {
        let hwnd = HWND(raw as *mut _);
        let mut inside = RECT::default();
        let known = unsafe { GetClientRect(hwnd, &mut inside) };
        let (Ok(()), Some(ours), Some(area)) = (known, rect_of(hwnd), work_area(hwnd)) else { return };
        let to = grown(ours, (wide - inside.right, tall - inside.bottom), area);
        let (wide, tall) = (to.right - to.left, to.bottom - to.top);
        unsafe {
            let _ = SetWindowPos(hwnd, None, to.left, to.top, wide, tall, SWP_NOZORDER | SWP_NOACTIVATE);
        }
    });
}

pub fn move_to(hwnd: HWND, (x, y): (i32, i32)) {
    unsafe {
        let _ = SetWindowPos(hwnd, None, x, y, 0, 0, SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE);
    }
}

#[derive(Debug, PartialEq)]
enum Step {
    Wait,
    Move((i32, i32)),
    Stay,
}

// Acted on only once it rests, so a place is never worked out from a half-open sheet.
fn next_step(mine: Rect, sheet: Rect, last: Option<Rect>, area: Rect) -> Step {
    if last != Some(sheet) {
        return Step::Wait;
    }
    clear_of(mine, sheet, area).map_or(Step::Stay, Step::Move)
}

fn hello_sheet(ours: HWND) -> Option<HWND> {
    unsafe {
        if let Ok(sheet) = FindWindowW(w!("Credential Dialog Xaml Host"), None) {
            if !sheet.is_invalid() && IsWindowVisible(sheet).as_bool() {
                return Some(sheet);
            }
        }
        let front = GetForegroundWindow();
        (!front.is_invalid() && front != ours && is_hello(&class_of(front), &program_of(front))).then_some(front)
    }
}

// Windows lays its Hello sheet over the window that asked, so the window glides clear of it.
pub fn step_clear_of_hello(hwnd: HWND) {
    let ours = hwnd.0 as isize;
    std::thread::spawn(move || {
        let hwnd = HWND(ours as *mut _);
        let started = Instant::now();
        let (mut seen, mut last, mut moves) = (false, None, 0);
        loop {
            std::thread::sleep(Duration::from_millis(POLL_MS));
            let waited = started.elapsed().as_millis() as u64;
            let Some(sheet) = hello_sheet(hwnd) else {
                if seen || waited > WATCH_MS {
                    return;
                }
                continue;
            };
            seen = true;
            if waited > UP_LIMIT_MS {
                return;
            }
            let (Some(mine), Some(rect), Some(area)) = (rect_of(hwnd), rect_of(sheet), work_area(hwnd)) else {
                continue;
            };
            if let Step::Move(place) = next_step(mine, rect, last, area) {
                glide(hwnd, place);
                moves += 1;
                if moves >= MAX_MOVES {
                    return;
                }
            }
            last = Some(rect);
        }
    });
}

// Found by window class or program, because its title depends on the display language.
fn is_hello(class: &str, exe: &str) -> bool {
    let file = exe.rsplit(['\\', '/']).next().unwrap_or("");
    class == "Credential Dialog Xaml Host" || file.eq_ignore_ascii_case("CredentialUIBroker.exe")
}

fn glide_steps(from: (i32, i32), to: (i32, i32), count: usize) -> Vec<(i32, i32)> {
    if from == to || count == 0 {
        return vec![to];
    }
    (1..=count)
        .map(|step| {
            let eased = 1. - (1. - step as f32 / count as f32).powi(3);
            let along = |a: i32, b: i32| a + ((b - a) as f32 * eased).round() as i32;
            (along(from.0, to.0), along(from.1, to.1))
        })
        .collect()
}

fn class_of(hwnd: HWND) -> String {
    let mut name = [0u16; 128];
    let length = unsafe { GetClassNameW(hwnd, &mut name) };
    String::from_utf16_lossy(&name[..length.max(0) as usize])
}

fn program_of(hwnd: HWND) -> String {
    let mut pid = 0u32;
    let mut path = [0u16; 512];
    let mut length = path.len() as u32;
    unsafe {
        GetWindowThreadProcessId(hwnd, Some(&mut pid));
        let Ok(process) = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) else {
            return String::new();
        };
        let named = QueryFullProcessImageNameW(
            process,
            PROCESS_NAME_WIN32,
            windows::core::PWSTR(path.as_mut_ptr()),
            &mut length,
        );
        let _ = CloseHandle(process);
        if named.is_err() {
            return String::new();
        }
    }
    String::from_utf16_lossy(&path[..length as usize])
}

fn glide(hwnd: HWND, to: (i32, i32)) {
    let Some(from) = position_of(hwnd) else { return };
    for place in glide_steps(from, to, GLIDE_STEPS) {
        move_to(hwnd, place);
        std::thread::sleep(Duration::from_millis(GLIDE_MS / GLIDE_STEPS as u64));
    }
}

pub fn glide_to(hwnd: HWND, to: (i32, i32)) {
    let raw = hwnd.0 as isize;
    std::thread::spawn(move || glide(HWND(raw as *mut _), to));
}

#[cfg(test)]
mod tests {
    use super::*;

    const SCREEN: Rect = Rect { left: 0, top: 0, right: 1920, bottom: 1040 };

    fn at(left: i32, top: i32, width: i32, height: i32) -> Rect {
        Rect { left, top, right: left + width, bottom: top + height }
    }

    #[test]
    fn the_prompt_goes_above_the_sheet_when_there_is_room() {
        let ours = at(700, 380, 520, 300);
        let sheet = at(732, 330, 456, 400);
        assert_eq!(clear_of(ours, sheet, SCREEN), Some((700, 330 - 12 - 300)));
    }

    #[test]
    fn with_no_room_above_it_goes_below_then_beside() {
        let ours = at(700, 100, 520, 300);
        let high = at(732, 50, 456, 400);
        assert_eq!(clear_of(ours, high, SCREEN), Some((700, 450 + 12)));
        let tall = at(732, 100, 456, 800);
        assert_eq!(clear_of(ours, tall, SCREEN), Some((732 - 12 - 520, 350)));
        let tall_at_the_left = at(100, 100, 456, 800);
        let over_it = at(68, 350, 520, 300);
        assert_eq!(clear_of(over_it, tall_at_the_left, SCREEN), Some((556 + 12, 350)));
    }

    #[test]
    fn it_stays_put_when_nothing_fits_or_nothing_overlaps() {
        let ours = at(700, 380, 520, 300);
        let everywhere = at(300, 100, 1400, 800);
        assert_eq!(clear_of(ours, everywhere, SCREEN), None);
        let elsewhere = at(0, 0, 400, 300);
        assert_eq!(clear_of(ours, elsewhere, SCREEN), None);
    }

    #[test]
    fn a_window_grows_about_its_centre_and_stays_on_the_screen() {
        assert_eq!(grown(at(700, 380, 520, 300), (200, 100), SCREEN), at(600, 330, 720, 400));
        assert_eq!(grown(at(600, 330, 720, 400), (-200, -100), SCREEN), at(700, 380, 520, 300));
        assert_eq!(grown(at(0, 700, 520, 300), (200, 100), SCREEN), at(0, 640, 720, 400));
        assert_eq!(grown(at(700, 380, 520, 300), (0, 5000), SCREEN), at(700, 0, 520, 1040));
    }

    #[test]
    fn only_the_windows_security_sheet_counts_as_hello() {
        assert!(is_hello("Credential Dialog Xaml Host", r"C:\Windows\System32\CredentialUIBroker.exe"));
        assert!(is_hello("Credential Dialog Xaml Host", ""));
        assert!(is_hello("SomethingNew", r"C:\Windows\System32\credentialuibroker.EXE"));
        assert!(!is_hello("Chrome_WidgetWin_1", r"C:\Program Files\Google\chrome.exe"));
        assert!(!is_hello("", ""));
        assert!(!is_hello("X", r"C:\evil\NotCredentialUIBroker.exe.txt"));
    }

    #[test]
    fn a_glide_starts_where_it_is_and_ends_exactly_on_the_target() {
        let steps = glide_steps((100, 400), (100, 40), 10);
        assert_eq!(steps.len(), 10);
        assert_eq!(*steps.last().unwrap(), (100, 40));
        assert!(steps.windows(2).all(|pair| pair[1].1 <= pair[0].1), "{steps:?}");
        assert!(400 - steps[4].1 > steps[4].1 - 40, "{steps:?}");
        assert_eq!(glide_steps((5, 5), (5, 5), 10), vec![(5, 5)]);
    }

    #[test]
    fn the_prompt_moves_only_once_the_sheet_has_stopped_moving() {
        let ours = at(700, 380, 520, 300);
        let opening = at(900, 500, 100, 60);
        let open = at(732, 330, 456, 400);
        assert_eq!(next_step(ours, opening, None, SCREEN), Step::Wait);
        assert_eq!(next_step(ours, open, Some(opening), SCREEN), Step::Wait);
        assert_eq!(next_step(ours, open, Some(open), SCREEN), Step::Move((700, 330 - 12 - 300)));
        let clear = at(700, 18, 520, 300);
        assert_eq!(next_step(clear, open, Some(open), SCREEN), Step::Stay);
        let followed = at(732, 60, 456, 400);
        assert_eq!(next_step(clear, followed, Some(open), SCREEN), Step::Wait);
        assert!(matches!(next_step(clear, followed, Some(followed), SCREEN), Step::Move(_)));
    }

    #[test]
    fn it_never_leaves_the_screen() {
        let ours = at(-100, 500, 520, 300);
        let sheet = at(-60, 450, 300, 400);
        let (x, y) = clear_of(ours, sheet, SCREEN).unwrap();
        assert!(x >= 0 && x + 520 <= 1920 && y >= 0 && y + 300 <= 1040, "{x},{y}");
    }
}
