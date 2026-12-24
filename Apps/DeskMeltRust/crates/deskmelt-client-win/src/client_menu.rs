//! Native rendering for the shared client command model. A window owns this bar until it is destroyed.
use dm_client_core::localized::Text;
use dm_client_core::client_menu::{self, Command, Entry, WindowState};
use dm_client_core::overlay::Language;
use std::collections::HashMap;
use windows::Win32::Foundation::HWND;
use windows::Win32::UI::WindowsAndMessaging::{
    AppendMenuW, CreateMenu, CreatePopupMenu, DeleteMenu, DestroyMenu, DrawMenuBar, HMENU, MF_BYPOSITION, MF_CHECKED,
    MF_GRAYED, MF_POPUP, MF_SEPARATOR, MF_STRING, SetMenu,
};
use windows::core::{HSTRING, PCWSTR, Result};

pub struct ClientMenu {
    pub bar: HMENU,
    popup: HMENU,
    commands: HashMap<u32, Command>,
    standalone: bool,
    theme: crate::menu_theme::MenuTheme,
}
impl ClientMenu {
    pub fn new(window: HWND, language: Language) -> Result<Self> {
        let bar = unsafe { CreateMenu()? };
        let popup = match unsafe { CreatePopupMenu() } {
            Ok(menu) => menu,
            Err(error) => {
                let _ = unsafe { DestroyMenu(bar) };
                return Err(error);
            }
        };
        let title = HSTRING::from("DeskMelt");
        unsafe {
            AppendMenuW(bar, MF_POPUP, popup.0 as usize, PCWSTR(title.as_ptr()))?;
            SetMenu(window, Some(bar))?;
            let _ = DrawMenuBar(window);
        }
        let mut menu = Self { bar, popup, commands: HashMap::new(), standalone: false, theme: Default::default() };
        // Viewer creation can run while App is mutably borrowed. Populate the static commands here;
        // WM_INITMENUPOPUP supplies a fresh server snapshot when the user opens the menu.
        menu.refresh(None, &[], language);
        Ok(menu)
    }
    pub fn popup(language: Language) -> Result<Self> {
        let popup = unsafe { CreatePopupMenu()? };
        let mut menu = Self { bar: HMENU::default(), popup, commands: HashMap::new(), standalone: true, theme: Default::default() };
        menu.refresh(None, &[], language);
        Ok(menu)
    }
    pub fn is_standalone(&self) -> bool { self.standalone }
    pub fn handle(&self) -> HMENU { self.popup }
    pub fn prepare_popup(&mut self, state: WindowState, servers: &[client_menu::Server], language: Language,
                         corner: dm_client_core::settings::OverlayCorner, dpi: u32) {
        self.refresh(Some(state), servers, language);
        let popup = unsafe { CreatePopupMenu() }.ok();
        if let Some(popup) = popup {
            let corners = [Text("Top Left"), Text("Top Right"), Text("Bottom Left"), Text("Bottom Right")];
            for (index, corner_text) in corners.iter().enumerate() {
                let value = [dm_client_core::settings::OverlayCorner::TopLeading, dm_client_core::settings::OverlayCorner::TopTrailing,
                    dm_client_core::settings::OverlayCorner::BottomLeading, dm_client_core::settings::OverlayCorner::BottomTrailing][index];
                let label = HSTRING::from(corner_text.get(language));
                let flags = MF_STRING | if corner == value { MF_CHECKED } else { MF_STRING };
                let _ = unsafe { AppendMenuW(popup, flags, 0xFFF0 + index, PCWSTR(label.as_ptr())) };
            }
            let label = HSTRING::from(dm_client_core::localized::tr(language, "Menu Button Position"));
            unsafe {
                let _ = AppendMenuW(self.popup, MF_SEPARATOR, 0, PCWSTR::null());
                let _ = AppendMenuW(self.popup, MF_POPUP, popup.0 as usize, PCWSTR(label.as_ptr()));
            }
        }
        self.theme.apply(self.popup, dpi);
    }
    pub fn is_popup(&self, menu: HMENU) -> bool {
        menu == self.popup
    }
    pub fn command(&self, id: u32) -> Option<Command> {
        self.commands.get(&id).cloned()
    }
    pub fn refresh(&mut self, state: Option<WindowState>, servers: &[client_menu::Server], language: Language) {
        let entries = client_menu::entries_with_profiles(state, servers, language, &crate::gamepad::profiles());
        unsafe { while DeleteMenu(self.popup, 0, MF_BYPOSITION).is_ok() {} }
        let native_background = windows::Win32::UI::WindowsAndMessaging::MENUINFO {
            cbSize: size_of::<windows::Win32::UI::WindowsAndMessaging::MENUINFO>() as u32,
            fMask: windows::Win32::UI::WindowsAndMessaging::MIM_BACKGROUND,
            hbrBack: unsafe { windows::Win32::Graphics::Gdi::GetSysColorBrush(windows::Win32::Graphics::Gdi::COLOR_MENU) }, ..Default::default()
        };
        let _ = unsafe { windows::Win32::UI::WindowsAndMessaging::SetMenuInfo(self.popup, &native_background) };
        self.theme.clear();
        self.commands.clear();
        let mut id = 0x8000;
        self.fill(self.popup, &entries, &mut id);
    }
    fn fill(&mut self, menu: HMENU, entries: &[Entry], next_id: &mut u32) {
        for entry in entries {
            match entry {
                Entry::Separator => {
                    let _ = unsafe { AppendMenuW(menu, MF_SEPARATOR, 0, PCWSTR::null()) };
                }
                Entry::Item { title, command, enabled, checked, children } => {
                    let mut label = title.replace('&', "&&");
                    if children.is_empty() && let Some(shortcut) = command.as_ref().and_then(Command::shortcut) {
                        label.push('\t');
                        label.push_str(shortcut);
                    }
                    let text = HSTRING::from(label);
                    let flags = if *enabled { MF_STRING } else { MF_STRING | MF_GRAYED }
                        | if *checked { MF_CHECKED } else { MF_STRING };
                    if !children.is_empty() {
                        let Ok(popup) = (unsafe { CreatePopupMenu() }) else { continue };
                        self.fill(popup, children, next_id);
                        let _ = unsafe { AppendMenuW(menu, flags | MF_POPUP, popup.0 as usize, PCWSTR(text.as_ptr())) };
                    } else {
                        if *next_id >= 0xFFF0 {
                            break;
                        }
                        let id = *next_id;
                        *next_id += 1;
                        if *enabled && let Some(command) = command {
                            self.commands.insert(id, command.clone());
                        }
                        let _ = unsafe { AppendMenuW(menu, flags, id as usize, PCWSTR(text.as_ptr())) };
                    }
                }
            }
        }
    }
}

impl Drop for ClientMenu {
    fn drop(&mut self) {
        // A bar attached to an HWND is owned by Windows. A standalone popup is always ours.
        if self.standalone { let _ = unsafe { DestroyMenu(self.popup) }; }
    }
}

/// Navigation has the same implementation from the main window and from every viewer.
pub fn perform_navigation(command: Command) -> bool {
    match command {
        Command::ShowServers => crate::app::show_servers(),
        Command::Settings => crate::settings_window::show(),
        Command::ShowTutorial => crate::onboarding::show_welcome(None),
        Command::Shortcuts => crate::onboarding::show_shortcuts(None),
        Command::Launch { connection, bundle_id } => crate::app::launch_app(connection, bundle_id),
        _ => return false,
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;
    use dm_client_core::keys::MacModifierMapping;
    use dm_protocol::RemoteMenuItem;
    use windows::Win32::UI::WindowsAndMessaging::{
        CreateWindowExW, DestroyWindow, GetMenuItemCount, GetMenuItemID, GetSubMenu, WS_OVERLAPPEDWINDOW,
    };
    use windows::core::w;

    struct Window(HWND);
    impl Drop for Window {
        fn drop(&mut self) {
            let _ = unsafe { DestroyWindow(self.0) };
        }
    }
    fn window() -> Window {
        Window(unsafe {
            CreateWindowExW(
                Default::default(),
                w!("STATIC"),
                w!("DeskMelt isolated menu test"),
                WS_OVERLAPPEDWINDOW,
                0,
                0,
                400,
                300,
                None,
                None,
                None,
                None,
            )
            .unwrap()
        })
    }
    fn item(title: &str, children: Option<Vec<RemoteMenuItem>>) -> RemoteMenuItem {
        RemoteMenuItem {
            index: 0,
            title: title.into(),
            is_enabled: true,
            is_separator: false,
            is_checked: false,
            key_equivalent: String::new(),
            key_modifiers: 0,
            children,
        }
    }

    #[test]
    fn standalone_popup_keeps_hwnd_menu_free_and_owns_commands_and_corner_checks() {
        use dm_client_core::settings::OverlayCorner;
        use windows::Win32::UI::WindowsAndMessaging::{GetMenu, GetMenuState};
        let window = window();
        let mut menu = crate::app::with_menu_creation_borrow(|| ClientMenu::popup(Language::English).unwrap());
        assert!(menu.bar.is_invalid());
        assert!(unsafe { GetMenu(window.0) }.is_invalid());
        menu.prepare_popup(WindowState::default(), &[], Language::Japanese, OverlayCorner::TopTrailing, 144);
        assert_eq!(menu.command(unsafe { GetMenuItemID(menu.handle(), 0) }), Some(Command::StopViewing));
        let count = unsafe { GetMenuItemCount(Some(menu.handle())) };
        let corners = unsafe { GetSubMenu(menu.handle(), count-1) };
        assert_eq!(unsafe { GetMenuState(corners, 1, MF_BYPOSITION) } & MF_CHECKED.0, MF_CHECKED.0);
        assert_eq!(unsafe { GetMenuState(corners, 0, MF_BYPOSITION) } & MF_CHECKED.0, 0);
        // Rebuilding changes state without attaching a bar or retaining the old theme allocations.
        menu.prepare_popup(WindowState::default(), &[], Language::English, OverlayCorner::BottomTrailing, 192);
        assert!(unsafe { GetMenu(window.0) }.is_invalid());
    }

    #[test]
    fn native_menu_creation_under_app_borrow_and_refresh_keep_actions_and_launches() {
        let window = window();
        let mut menu = crate::app::with_menu_creation_borrow(|| ClientMenu::new(window.0, Language::English).unwrap());
        let id = unsafe { GetMenuItemID(menu.popup, 0) };
        assert_eq!(menu.command(id), None);
        menu.refresh(Some(WindowState::default()), &[], Language::Japanese);
        let id = unsafe { GetMenuItemID(menu.popup, 0) };
        assert_eq!(menu.command(id), Some(Command::StopViewing));
        let mut label_buf = [0u16; 128];
        let len = unsafe { windows::Win32::UI::WindowsAndMessaging::GetMenuStringW(menu.popup, id, Some(&mut label_buf), windows::Win32::UI::WindowsAndMessaging::MF_BYCOMMAND) } as usize;
        assert!(String::from_utf16_lossy(&label_buf[..len]).ends_with("\tCtrl+Alt+Shift+W"));
        assert_eq!(unsafe { GetMenuItemCount(Some(menu.bar)) }, 1);
        let servers = [client_menu::Server {
            connection: 7,
            name: "Test server".into(),
            apps: vec![
                client_menu::App { name: "Ready".into(), bundle_id: "ready".into(), launching: false },
                client_menu::App { name: "Starting".into(), bundle_id: "starting".into(), launching: true },
            ],
        }];
        crate::app::with_menu_creation_borrow(|| menu.refresh(Some(WindowState::default()), &servers, Language::English));
        assert!(menu.commands.values().any(|command| *command == Command::Launch { connection: 7, bundle_id: "ready".into() }));
        assert!(!menu.commands.values().any(|command| *command == Command::Launch { connection: 7, bundle_id: "starting".into() }));
    }

    #[test]
    fn remote_menu_rebuilds_preserve_the_single_trailing_client_menu_and_command_routing() {
        let window = window();
        let menu = ClientMenu::new(window.0, Language::English).unwrap();
        let mut remote = crate::viewer::menu::RemoteMenu::new("Loading…");
        for title in ["File", "Edit", "File"] {
            remote.install(
                window.0,
                menu.bar,
                vec![item(title, Some(vec![item("Action", None)]))],
                MacModifierMapping::default(),
            );
            assert_eq!(unsafe { GetMenuItemCount(Some(menu.bar)) }, 2);
            assert_eq!(unsafe { GetSubMenu(menu.bar, 1) }, menu.popup);
            let popup = unsafe { GetSubMenu(menu.bar, 0) };
            let id = unsafe { GetMenuItemID(popup, 0) };
            assert!((0x2000..0x8000).contains(&id));
            assert!(remote.command_path(id).is_some());
            assert!(menu.command(id).is_none());
        }
        remote.remove(window.0);
        assert_eq!(unsafe { GetMenuItemCount(Some(menu.bar)) }, 1);
        assert_eq!(unsafe { GetSubMenu(menu.bar, 0) }, menu.popup);
    }
}
