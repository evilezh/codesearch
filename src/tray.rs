#[cfg(target_os = "windows")]
mod imp {
    use std::ffi::OsStr;
    use std::iter::once;
    use std::os::windows::ffi::OsStrExt;
    use std::path::PathBuf;
    use std::ptr;
    use std::sync::OnceLock;
    use std::thread;

    use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM, POINT};
    use windows_sys::Win32::System::Console::GetConsoleWindow;
    use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
    use windows_sys::Win32::UI::Shell::{ShellExecuteW, Shell_NotifyIconW, NIM_ADD, NIM_DELETE, NIF_ICON, NIF_MESSAGE, NIF_TIP, NOTIFYICONDATAW};
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        AppendMenuW, CreatePopupMenu, CreateWindowExW, DefWindowProcW, DestroyIcon, DestroyMenu, DispatchMessageW,
        GetCursorPos, GetMessageW, LoadIconW, LoadImageW, PostQuitMessage, RegisterClassW, SetForegroundWindow,
        TranslateMessage, TrackPopupMenu, CS_HREDRAW, CS_VREDRAW, CW_USEDEFAULT, IDI_APPLICATION, IMAGE_ICON,
        LR_DEFAULTSIZE, LR_LOADFROMFILE, MF_STRING, MSG, TPM_NONOTIFY, TPM_RETURNCMD, TPM_RIGHTBUTTON, WM_APP,
        WM_LBUTTONUP, WM_RBUTTONUP, WM_DESTROY, WNDCLASSW, HICON,
    };

    const TRAY_UID: u32 = 1;
    const MENU_ID_OPEN: usize = 1001;
    const MENU_ID_QUIT: usize = 1002;
    const WM_TRAYICON: u32 = WM_APP + 1;

    static OPEN_URL: OnceLock<String> = OnceLock::new();

    fn to_wide(value: &str) -> Vec<u16> {
        OsStr::new(value).encode_wide().chain(once(0)).collect()
    }

    fn make_int_resource(id: u16) -> *const u16 {
        id as usize as *const u16
    }

    fn find_tray_icon_path() -> Option<PathBuf> {
        const ICON_NAME: &str = "codesearch_tray.ico";
        if let Ok(exe) = std::env::current_exe() {
            let mut dir = exe.parent().map(|p| p.to_path_buf());
            for _ in 0..3 {
                if let Some(current) = dir.take() {
                    let candidate = current.join(ICON_NAME);
                    if candidate.is_file() {
                        return Some(candidate);
                    }
                    dir = current.parent().map(|p| p.to_path_buf());
                } else {
                    break;
                }
            }
        }
        if let Ok(cwd) = std::env::current_dir() {
            let candidate = cwd.join(ICON_NAME);
            if candidate.is_file() {
                return Some(candidate);
            }
        }
        None
    }

    fn load_tray_icon(hinstance: isize) -> (HICON, bool) {
        let icon = unsafe { LoadIconW(hinstance, make_int_resource(1)) };
        if icon != 0 {
            return (icon, false);
        }
        if let Some(path) = find_tray_icon_path() {
            let wide = to_wide(&path.to_string_lossy());
            let icon = unsafe {
                LoadImageW(
                    0,
                    wide.as_ptr(),
                    IMAGE_ICON,
                    0,
                    0,
                    LR_LOADFROMFILE | LR_DEFAULTSIZE,
                ) as HICON
            };
            if icon != 0 {
                return (icon, true);
            }
        }
        (unsafe { LoadIconW(0, IDI_APPLICATION) }, false)
    }

    unsafe extern "system" fn wnd_proc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
        if msg == WM_TRAYICON {
            let lparam = lparam as u32;
            if lparam == WM_LBUTTONUP {
                open_url();
            } else if lparam == WM_RBUTTONUP {
                show_menu(hwnd);
            }
            return 0;
        }
        if msg == WM_DESTROY {
            unsafe {
                PostQuitMessage(0);
            }
            return 0;
        }
        unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
    }

    fn open_url() {
        let Some(url) = OPEN_URL.get() else { return };
        let url = to_wide(url);
        unsafe {
            ShellExecuteW(0, ptr::null(), url.as_ptr(), ptr::null(), ptr::null(), 1);
        }
    }

    fn show_menu(hwnd: HWND) {
        unsafe {
            let menu = CreatePopupMenu();
            if menu == 0 {
                return;
            }
            let open_label = to_wide("Open UI");
            let quit_label = to_wide("Quit");
            AppendMenuW(menu, MF_STRING, MENU_ID_OPEN, open_label.as_ptr());
            AppendMenuW(menu, MF_STRING, MENU_ID_QUIT, quit_label.as_ptr());

            let mut pt = POINT { x: 0, y: 0 };
            if GetCursorPos(&mut pt) != 0 {
                SetForegroundWindow(hwnd);
                let cmd = TrackPopupMenu(
                    menu,
                    TPM_RIGHTBUTTON | TPM_RETURNCMD | TPM_NONOTIFY,
                    pt.x,
                    pt.y,
                    0,
                    hwnd,
                    ptr::null(),
                );
                if cmd as usize == MENU_ID_OPEN {
                    open_url();
                } else if cmd as usize == MENU_ID_QUIT {
                    PostQuitMessage(0);
                }
            }
            DestroyMenu(menu);
        }
    }

    pub fn hide_console_window() {
        unsafe {
            let hwnd = GetConsoleWindow();
            if hwnd != 0 {
                use windows_sys::Win32::UI::WindowsAndMessaging::{ShowWindow, SW_HIDE};
                ShowWindow(hwnd, SW_HIDE);
            }
        }
    }

    pub fn spawn_tray(open_url: String) {
        let _ = OPEN_URL.set(open_url);
        thread::spawn(move || unsafe {
            let class_name = to_wide("CodesearchTrayWindow");
            let hinstance = GetModuleHandleW(ptr::null());
            let wnd_class = WNDCLASSW {
                style: CS_HREDRAW | CS_VREDRAW,
                lpfnWndProc: Some(wnd_proc),
                hInstance: hinstance,
                lpszClassName: class_name.as_ptr(),
                ..std::mem::zeroed()
            };
            RegisterClassW(&wnd_class);

            let hwnd = CreateWindowExW(
                0,
                class_name.as_ptr(),
                class_name.as_ptr(),
                0,
                CW_USEDEFAULT,
                CW_USEDEFAULT,
                CW_USEDEFAULT,
                CW_USEDEFAULT,
                0,
                0,
                hinstance,
                ptr::null_mut(),
            );
            if hwnd == 0 {
                return;
            }

            let (icon, destroy_icon) = load_tray_icon(hinstance);
            let mut nid: NOTIFYICONDATAW = std::mem::zeroed();
            nid.cbSize = std::mem::size_of::<NOTIFYICONDATAW>() as u32;
            nid.hWnd = hwnd;
            nid.uID = TRAY_UID;
            nid.uFlags = NIF_MESSAGE | NIF_ICON | NIF_TIP;
            nid.uCallbackMessage = WM_TRAYICON;
            nid.hIcon = icon;
            let tip = to_wide("Codesearch");
            for (i, ch) in tip.iter().enumerate().take(nid.szTip.len()) {
                nid.szTip[i] = *ch;
            }
            Shell_NotifyIconW(NIM_ADD, &mut nid);

            let mut msg: MSG = std::mem::zeroed();
            while GetMessageW(&mut msg, 0, 0, 0) > 0 {
                TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }

            Shell_NotifyIconW(NIM_DELETE, &mut nid);
            if destroy_icon {
                DestroyIcon(icon);
            }
        });
    }
}

#[cfg(not(target_os = "windows"))]
mod imp {
    pub fn hide_console_window() {}
    pub fn spawn_tray(_: String) {}
}

pub use imp::{hide_console_window, spawn_tray};
