use windows::core::PWSTR;
use windows::Win32::System::RemoteDesktop::{
    WTSFreeMemory, WTSQuerySessionInformationW, WTSSessionInfoEx, WTSINFOEXW, WTS_CURRENT_SERVER_HANDLE,
    WTS_CURRENT_SESSION,
};
use windows::Win32::System::SystemInformation::GetTickCount;
use windows::Win32::UI::Input::KeyboardAndMouse::{GetLastInputInfo, LASTINPUTINFO};

const SESSION_LOCKED: i32 = 0;

pub fn idle_secs() -> u64 {
    let mut info = LASTINPUTINFO { cbSize: std::mem::size_of::<LASTINPUTINFO>() as u32, dwTime: 0 };
    unsafe {
        if !GetLastInputInfo(&mut info).as_bool() {
            return u64::MAX;
        }
        u64::from(GetTickCount().wrapping_sub(info.dwTime)) / 1000
    }
}

pub fn session_locked() -> bool {
    let mut buffer = PWSTR::null();
    let mut len = 0u32;
    unsafe {
        let queried = WTSQuerySessionInformationW(
            Some(WTS_CURRENT_SERVER_HANDLE),
            WTS_CURRENT_SESSION,
            WTSSessionInfoEx,
            &mut buffer,
            &mut len,
        );
        if queried.is_err() || buffer.is_null() {
            return false;
        }
        let info = &*(buffer.0 as *const WTSINFOEXW);
        let locked = info.Data.WTSInfoExLevel1.SessionFlags == SESSION_LOCKED;
        WTSFreeMemory(buffer.0 as *mut _);
        locked
    }
}

pub fn is_away(limit_secs: u64) -> bool {
    session_locked() || idle_secs() >= limit_secs
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nobody_is_present_with_no_time_allowed() {
        assert!(is_away(0));
        assert!(idle_secs() < 60 * 60 * 24 * 50);
    }
}
