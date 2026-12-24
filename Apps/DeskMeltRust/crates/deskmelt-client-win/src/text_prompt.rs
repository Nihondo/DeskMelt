//! A small modal window that asks for one line of text (W-125: a game controller profile's name, the text a control
//! types). The settings window draws everything itself and has no text field, so this is a dialog built in memory: the
//! system gives it Tab, Enter, Esc, the input method and DPI scaling.

use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::WindowsAndMessaging::{
    DLGTEMPLATE, DS_CENTER, DS_MODALFRAME, DS_SETFONT, DialogBoxIndirectParamW, ES_AUTOHSCROLL, EndDialog,
    GWLP_USERDATA, GetDlgItem, GetWindowLongPtrW, GetWindowTextLengthW, GetWindowTextW, SendMessageW, SetWindowLongPtrW,
    SetWindowTextW, WM_COMMAND, WM_INITDIALOG, WS_BORDER, WS_CAPTION, WS_CHILD, WS_POPUP, WS_SYSMENU, WS_TABSTOP, WS_VISIBLE,
};
use windows::core::PCWSTR;

/// Selects text in an edit control (not in the `windows` crate's WindowsAndMessaging).
const EM_SETSEL: u32 = 0x00B1;
const ID_OK: u16 = 1;
const ID_CANCEL: u16 = 2;
const ID_LABEL: u16 = 100;
const ID_FIELD: u16 = 101;

/// What the dialog procedure reads and writes (its `GWLP_USERDATA`).
struct Prompt {
    initial: Vec<u16>,
    answer: Option<String>,
}

/// Asks for a line of text over `owner`; `None` when cancelled. `title` is the window's title and `label` the line above
/// the field (both already in the user's language).
pub fn ask(owner: HWND, title: &str, label: &str, initial: &str, ok: &str, cancel: &str) -> Option<String> {
    let words = template(title, label, ok, cancel);
    // A dialog template must start on a DWORD boundary.
    let mut template = vec![0u32; words.len().div_ceil(2)];
    unsafe { std::ptr::copy_nonoverlapping(words.as_ptr(), template.as_mut_ptr().cast::<u16>(), words.len()) };
    let mut prompt = Prompt { initial: wide(initial), answer: None };
    unsafe {
        let instance = GetModuleHandleW(None).ok()?;
        DialogBoxIndirectParamW(
            Some(instance.into()),
            template.as_ptr().cast::<DLGTEMPLATE>(),
            Some(owner),
            Some(procedure),
            LPARAM(std::ptr::from_mut(&mut prompt) as isize),
        );
    }
    prompt.answer
}

unsafe extern "system" fn procedure(dialog: HWND, message: u32, wparam: WPARAM, lparam: LPARAM) -> isize {
    unsafe {
        match message {
            WM_INITDIALOG => {
                SetWindowLongPtrW(dialog, GWLP_USERDATA, lparam.0);
                let prompt = &*(lparam.0 as *const Prompt);
                if let Ok(field) = GetDlgItem(Some(dialog), i32::from(ID_FIELD)) {
                    let _ = SetWindowTextW(field, PCWSTR(prompt.initial.as_ptr()));
                    SendMessageW(field, EM_SETSEL, Some(WPARAM(0)), Some(LPARAM(-1)));
                }
                // TRUE: the system puts the focus on the first tab stop, the field.
                1
            }
            WM_COMMAND => {
                let id = (wparam.0 & 0xFFFF) as u16;
                if id != ID_OK && id != ID_CANCEL {
                    return 0;
                }
                let prompt = GetWindowLongPtrW(dialog, GWLP_USERDATA) as *mut Prompt;
                if id == ID_OK && !prompt.is_null() && let Ok(field) = GetDlgItem(Some(dialog), i32::from(ID_FIELD)) {
                    let length = GetWindowTextLengthW(field).max(0) as usize;
                    let mut buffer = vec![0u16; length + 1];
                    let copied = GetWindowTextW(field, &mut buffer).max(0) as usize;
                    (*prompt).answer = Some(String::from_utf16_lossy(&buffer[..copied]));
                }
                let _ = EndDialog(dialog, isize::from(id == ID_OK));
                1
            }
            _ => 0,
        }
    }
}

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain(std::iter::once(0)).collect()
}

/// The dialog in dialog units: the label, the field, then OK and Cancel at the bottom right.
fn template(title: &str, label: &str, ok: &str, cancel: &str) -> Vec<u16> {
    const WIDTH: i16 = 232;
    const HEIGHT: i16 = 72;
    let mut words = Vec::new();
    let style = (DS_MODALFRAME | DS_CENTER | DS_SETFONT) as u32 | (WS_POPUP | WS_CAPTION | WS_SYSMENU).0;
    push_u32(&mut words, style);
    push_u32(&mut words, 0);
    words.push(4); // items
    words.extend([0, 0, WIDTH as u16, HEIGHT as u16]);
    words.push(0); // no menu
    words.push(0); // the standard dialog class
    words.extend(wide(title));
    words.push(9); // point size
    words.extend(wide("Segoe UI"));
    item(&mut words, WS_CHILD.0 | WS_VISIBLE.0, (7, 7, WIDTH - 14, 10), ID_LABEL, 0x0082, label);
    item(&mut words, WS_CHILD.0 | WS_VISIBLE.0 | WS_BORDER.0 | WS_TABSTOP.0 | ES_AUTOHSCROLL as u32, (7, 20, WIDTH - 14, 14), ID_FIELD, 0x0081, "");
    // BS_DEFPUSHBUTTON = 1: Enter presses OK.
    item(&mut words, WS_CHILD.0 | WS_VISIBLE.0 | WS_TABSTOP.0 | 1, (WIDTH - 118, HEIGHT - 21, 54, 14), ID_OK, 0x0080, ok);
    item(&mut words, WS_CHILD.0 | WS_VISIBLE.0 | WS_TABSTOP.0, (WIDTH - 61, HEIGHT - 21, 54, 14), ID_CANCEL, 0x0080, cancel);
    words
}

/// One control: `class` is the atom of a system class (0x0080 button, 0x0081 edit, 0x0082 static).
fn item(words: &mut Vec<u16>, style: u32, (x, y, width, height): (i16, i16, i16, i16), id: u16, class: u16, text: &str) {
    // Each item starts on a DWORD boundary.
    if words.len() % 2 == 1 {
        words.push(0);
    }
    push_u32(words, style);
    push_u32(words, 0);
    words.extend([x as u16, y as u16, width as u16, height as u16, id]);
    words.extend([0xFFFF, class]);
    words.extend(wide(text));
    words.push(0); // no creation data
}

fn push_u32(words: &mut Vec<u16>, value: u32) {
    words.push((value & 0xFFFF) as u16);
    words.push((value >> 16) as u16);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_item_starts_on_a_dword_and_the_header_counts_them() {
        let words = template("Name", "Name", "OK", "Cancel");
        assert_eq!(words[4], 4);
        // The first item follows the header, the title and the font, aligned to 4 bytes.
        let header = 2 + 2 + 1 + 4 + 1 + 1 + "Name".len() + 1 + 1 + "Segoe UI".len() + 1;
        let first = header + header % 2;
        let style = WS_CHILD.0 | WS_VISIBLE.0;
        assert_eq!((words[first], words[first + 1]), ((style & 0xFFFF) as u16, (style >> 16) as u16));
    }
}
