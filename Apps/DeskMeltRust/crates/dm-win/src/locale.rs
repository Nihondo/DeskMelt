//! The user's UI languages (Settings › Time & language › Language), most preferred first, and moments as the user's
//! region writes them.

use windows::Win32::Foundation::{FILETIME, SYSTEMTIME};
use windows::Win32::Globalization::{
    DATE_SHORTDATE, GetDateFormatEx, GetTimeFormatEx, GetUserPreferredUILanguages, MUI_LANGUAGE_NAME, TIME_NOSECONDS,
};
use windows::Win32::System::Time::{FileTimeToSystemTime, SystemTimeToTzSpecificLocalTime};
use windows::core::{PCWSTR, PWSTR};

/// Language tags such as `ja-JP`, `en-US`; empty when Windows does not say.
pub fn preferred_ui_languages() -> Vec<String> {
    let mut count = 0;
    let mut length = 0;
    unsafe {
        if GetUserPreferredUILanguages(MUI_LANGUAGE_NAME, &mut count, None, &mut length).is_err() || length == 0 {
            return Vec::new();
        }
        let mut buffer = vec![0u16; length as usize];
        if GetUserPreferredUILanguages(MUI_LANGUAGE_NAME, &mut count, Some(PWSTR(buffer.as_mut_ptr())), &mut length).is_err() {
            return Vec::new();
        }
        buffer.split(|unit| *unit == 0).filter(|tag| !tag.is_empty()).map(String::from_utf16_lossy).collect()
    }
}

/// `seconds` since 1970 as a short date and a time of day without seconds, in the user's time zone.
pub fn date_and_time(seconds: u64) -> String {
    // A FILETIME counts 100 ns from 1601.
    let ticks = (seconds + 11_644_473_600).saturating_mul(10_000_000);
    let file_time = FILETIME { dwLowDateTime: ticks as u32, dwHighDateTime: (ticks >> 32) as u32 };
    let mut utc = SYSTEMTIME::default();
    let mut local = SYSTEMTIME::default();
    let mut date = [0u16; 64];
    let mut time = [0u16; 64];
    unsafe {
        if FileTimeToSystemTime(&file_time, &mut utc).is_err() {
            return String::new();
        }
        if SystemTimeToTzSpecificLocalTime(None, &utc, &mut local).is_err() {
            local = utc;
        }
        let date_length = GetDateFormatEx(PCWSTR::null(), DATE_SHORTDATE, Some(&local), PCWSTR::null(), Some(&mut date), PCWSTR::null());
        let time_length = GetTimeFormatEx(PCWSTR::null(), TIME_NOSECONDS, Some(&local), PCWSTR::null(), Some(&mut time));
        let date = String::from_utf16_lossy(&date[..(date_length.max(1) - 1) as usize]);
        let time = String::from_utf16_lossy(&time[..(time_length.max(1) - 1) as usize]);
        format!("{date} {time}").trim().to_string()
    }
}
