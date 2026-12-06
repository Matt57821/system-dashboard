//! Native Windows integration.
//!
//! * HUD: real whole-window opacity (layered window) + Windows 11 rounded corners.
//! * Main window: dark title bar that matches the theme.
//! * System tray: when the dashboard window is closed it hides here and the
//!   app (and the HUD) keep running in the background.
//!
//! Windows are located by title with `FindWindowW`, which works for every
//! eframe viewport. On other platforms these functions do nothing.

#[cfg(windows)]
mod imp {
    use crate::data::{hud_id, lock};
    use crate::hud::Config;
    use core::ffi::c_void;
    use eframe::egui;
    use std::sync::atomic::{AtomicU32, AtomicUsize, Ordering::Relaxed};
    use std::sync::{Arc, Mutex, OnceLock};
    use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, WPARAM};
    use windows_sys::Win32::Graphics::Dwm::DwmSetWindowAttribute;
    use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
    use windows_sys::Win32::UI::Shell::{Shell_NotifyIconW, NOTIFYICONDATAW};
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        AppendMenuW, CreateIcon, CreatePopupMenu, CreateWindowExW, DefWindowProcW, DestroyMenu,
        FindWindowW, GetCursorPos, GetWindowLongPtrW, LoadIconW, PostMessageW, RegisterClassW,
        SetForegroundWindow, SetLayeredWindowAttributes, SetWindowLongPtrW, ShowWindow,
        TrackPopupMenu, GWL_EXSTYLE, LWA_ALPHA, WNDCLASSW, WS_EX_LAYERED,
    };

    const MAIN_TITLE: &str = "System Dashboard";

    static HUD_HWND: AtomicUsize = AtomicUsize::new(0);
    static HUD_SIG: AtomicU32 = AtomicU32::new(u32::MAX);
    static MAIN_DONE: AtomicUsize = AtomicUsize::new(0);

    // DWM attribute ids
    const DWMWA_USE_IMMERSIVE_DARK_MODE: u32 = 20;
    const DWMWA_WINDOW_CORNER_PREFERENCE: u32 = 33;
    const DWMWA_BORDER_COLOR: u32 = 34;
    const DWMWA_CAPTION_COLOR: u32 = 35;
    const DWMWA_TEXT_COLOR: u32 = 36;
    const DWMWCP_ROUND: i32 = 2;

    fn wide(s: &str) -> Vec<u16> {
        s.encode_utf16().chain(std::iter::once(0)).collect()
    }

    fn find(title: &str) -> usize {
        let w = wide(title);
        unsafe { FindWindowW(std::ptr::null(), w.as_ptr()) as usize }
    }

    unsafe fn dwm<T>(hwnd: usize, attr: u32, value: &T) {
        DwmSetWindowAttribute(
            hwnd as HWND,
            attr,
            value as *const T as *const c_void,
            std::mem::size_of::<T>() as u32,
        );
    }

    /// Apply opacity + rounded corners to the HUD window.
    pub fn style_hud(title: &str, opacity: f32, click_through: bool) {
        let h = find(title);
        if h == 0 {
            HUD_HWND.store(0, Relaxed);
            return;
        }
        let alpha = (opacity.clamp(0.3, 1.0) * 255.0).round() as u32;
        let sig = alpha | ((click_through as u32) << 16);
        let new_window = HUD_HWND.swap(h, Relaxed) != h;

        unsafe {
            let ex = GetWindowLongPtrW(h as HWND, GWL_EXSTYLE);
            let has_layered = ex & (WS_EX_LAYERED as isize) != 0;
            // WS_EX_TOOLWINDOW (0x80) keeps the HUD off the taskbar and out of Alt+Tab.
            let has_tool = ex & 0x80 != 0;
            if new_window || !has_layered || !has_tool || HUD_SIG.load(Relaxed) != sig {
                let mut new_ex = ex | (WS_EX_LAYERED as isize) | 0x80;
                new_ex &= !0x0004_0000; // clear WS_EX_APPWINDOW
                SetWindowLongPtrW(h as HWND, GWL_EXSTYLE, new_ex);
                SetLayeredWindowAttributes(h as HWND, 0, alpha as u8, LWA_ALPHA);
                HUD_SIG.store(sig, Relaxed);
                if !has_tool {
                    // The taskbar only re-reads the style when the window is re-shown.
                    ShowWindow(h as HWND, 0); // SW_HIDE
                    ShowWindow(h as HWND, 8); // SW_SHOWNA (show without stealing focus)
                }
            }
            if new_window {
                dwm(h, DWMWA_WINDOW_CORNER_PREFERENCE, &DWMWCP_ROUND);
                dwm(h, DWMWA_BORDER_COLOR, &0x0041_3E33u32); // #333E41
            }
        }
    }

    /// Dark, theme-colored title bar for the main window (Windows 11).
    pub fn style_main(title: &str) {
        let h = find(title);
        if h == 0 || MAIN_DONE.load(Relaxed) == h {
            return;
        }
        MAIN_DONE.store(h, Relaxed);
        unsafe {
            dwm(h, DWMWA_USE_IMMERSIVE_DARK_MODE, &1i32);
            dwm(h, DWMWA_CAPTION_COLOR, &0x0017_1612u32); // #121617
            dwm(h, DWMWA_TEXT_COLOR, &0x00E5_E4DDu32); // #DDE4E5
            dwm(h, DWMWA_BORDER_COLOR, &0x0041_3E33u32); // #333E41
        }
    }

    struct Shared {
        ctx: egui::Context,
        cfg: Arc<Mutex<Config>>,
    }

    static SHARED: OnceLock<Shared> = OnceLock::new();
    static TRAY_HWND: AtomicUsize = AtomicUsize::new(0);
    static TRAY_ICON: AtomicUsize = AtomicUsize::new(0);
    static TRAY_VISIBLE: AtomicU32 = AtomicU32::new(0);

    const WM_TRAY: u32 = 0x8000 + 1; // WM_APP + 1

    /// 32x32 teal disc with three bars.
    fn make_icon(hinst: *mut c_void) -> usize {
        let n = 32usize;
        let mut xor = vec![0u8; n * n * 4];
        let bars: [(usize, usize, usize); 3] = [(9, 13, 8), (14, 18, 14), (19, 23, 11)];
        for y in 0..n {
            for x in 0..n {
                let dx = x as f32 - 15.5;
                let dy = y as f32 - 15.5;
                let d = (dx * dx + dy * dy).sqrt();
                let a = (16.0 - d).clamp(0.0, 1.0);
                let (mut r, mut g, mut b) = (61.0_f32, 185.0_f32, 166.0_f32);
                for (x0, x1, h) in bars {
                    if x >= x0 && x <= x1 && y <= 24 && y + h >= 24 {
                        r = 18.0;
                        g = 22.0;
                        b = 23.0;
                    }
                }
                let i = (y * n + x) * 4;
                xor[i] = b as u8;
                xor[i + 1] = g as u8;
                xor[i + 2] = r as u8;
                xor[i + 3] = (a * 255.0) as u8;
            }
        }
        let and_mask = vec![0u8; n * n / 8];
        unsafe {
            let icon = CreateIcon(hinst, n as i32, n as i32, 1, 32, and_mask.as_ptr(), xor.as_ptr());
            if icon as usize != 0 {
                icon as usize
            } else {
                LoadIconW(std::ptr::null_mut(), 32512usize as *const u16) as usize // IDI_APPLICATION
            }
        }
    }

    unsafe extern "system" fn wndproc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
        if msg == WM_TRAY {
            match (lparam as u32) & 0xFFFF {
                0x0202 | 0x0203 => open_dashboard(), // left button up / double-click
                0x0205 => show_menu(hwnd),           // right button up
                _ => {}
            }
            return 0;
        }
        DefWindowProcW(hwnd, msg, wparam, lparam)
    }

    unsafe fn show_menu(hwnd: HWND) {
        let hud_on = SHARED.get().map(|s| lock(&s.cfg).enabled).unwrap_or(false);
        let menu = CreatePopupMenu();
        AppendMenuW(menu, 0, 1, wide("Open dashboard").as_ptr());
        if hud_on {
            AppendMenuW(menu, 0, 2, wide("Hide HUD").as_ptr());
        }
        AppendMenuW(menu, 0x0800, 0, std::ptr::null()); // separator
        AppendMenuW(menu, 0, 3, wide("Quit").as_ptr());

        let mut pt = POINT { x: 0, y: 0 };
        GetCursorPos(&mut pt);
        SetForegroundWindow(hwnd);
        // TPM_RIGHTBUTTON | TPM_RETURNCMD
        let cmd = TrackPopupMenu(menu, 0x0002 | 0x0100, pt.x, pt.y, 0, hwnd, std::ptr::null());
        PostMessageW(hwnd, 0, 0, 0);
        DestroyMenu(menu);

        match cmd {
            1 => open_dashboard(),
            2 => hide_hud(),
            3 => quit_app(),
            _ => {}
        }
    }

    fn nid() -> NOTIFYICONDATAW {
        unsafe {
            let mut n: NOTIFYICONDATAW = std::mem::zeroed();
            n.cbSize = std::mem::size_of::<NOTIFYICONDATAW>() as u32;
            n.hWnd = TRAY_HWND.load(Relaxed) as HWND;
            n.uID = 1;
            n
        }
    }

    /// Create the hidden tray window (call once, on the UI thread).
    pub fn tray_init(ctx: egui::Context, cfg: Arc<Mutex<Config>>) {
        let _ = SHARED.set(Shared { ctx, cfg });
        unsafe {
            let hinst = GetModuleHandleW(std::ptr::null());
            let class = wide("SystemDashboardTrayWindow");
            let mut wc: WNDCLASSW = std::mem::zeroed();
            wc.lpfnWndProc = Some(wndproc);
            wc.hInstance = hinst;
            wc.lpszClassName = class.as_ptr();
            RegisterClassW(&wc);
            let hwnd = CreateWindowExW(
                0,
                class.as_ptr(),
                class.as_ptr(),
                0,
                0,
                0,
                0,
                0,
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                hinst,
                std::ptr::null(),
            );
            TRAY_HWND.store(hwnd as usize, Relaxed);
            TRAY_ICON.store(make_icon(hinst), Relaxed);
        }
    }

    /// Show the tray icon (called when the dashboard hides itself).
    pub fn tray_add() {
        if TRAY_HWND.load(Relaxed) == 0 || TRAY_VISIBLE.swap(1, Relaxed) == 1 {
            return;
        }
        unsafe {
            let mut n = nid();
            n.uFlags = 1 | 2 | 4; // NIF_MESSAGE | NIF_ICON | NIF_TIP
            n.uCallbackMessage = WM_TRAY;
            n.hIcon = TRAY_ICON.load(Relaxed) as _;
            for (i, c) in "System Dashboard - running in background".encode_utf16().take(127).enumerate() {
                n.szTip[i] = c;
            }
            Shell_NotifyIconW(0, &n); // NIM_ADD
        }
    }

    pub fn tray_remove() {
        if TRAY_HWND.load(Relaxed) == 0 || TRAY_VISIBLE.swap(0, Relaxed) == 0 {
            return;
        }
        unsafe {
            let n = nid();
            Shell_NotifyIconW(2, &n); // NIM_DELETE
        }
    }

    /// Bring the dashboard window back (from the tray or the HUD menu).
    pub fn open_dashboard() {
        tray_remove();
        let h = find(MAIN_TITLE);
        if h != 0 {
            unsafe {
                ShowWindow(h as HWND, 9); // SW_RESTORE
                SetForegroundWindow(h as HWND);
            }
        }
        if let Some(s) = SHARED.get() {
            s.ctx.request_repaint();
        }
    }

    fn hide_hud() {
        if let Some(s) = SHARED.get() {
            {
                let mut g = lock(&s.cfg);
                g.enabled = false;
                g.save();
            }
            s.ctx.send_viewport_cmd_to(hud_id(), egui::ViewportCommand::Close);
            s.ctx.request_repaint_of(hud_id());
            s.ctx.request_repaint();
        }
    }

    /// Exit the whole app (settings are saved as they change).
    pub fn quit_app() {
        tray_remove();
        std::process::exit(0);
    }
}

#[cfg(windows)]
pub use imp::{open_dashboard, quit_app, style_hud, style_main, tray_add, tray_init};

#[cfg(not(windows))]
mod stub {
    use crate::hud::Config;
    use eframe::egui;
    use std::sync::{Arc, Mutex};

    pub fn style_hud(_title: &str, _opacity: f32, _click_through: bool) {}
    pub fn style_main(_title: &str) {}
    pub fn tray_init(_ctx: egui::Context, _cfg: Arc<Mutex<Config>>) {}
    pub fn tray_add() {}
    pub fn open_dashboard() {}
    pub fn quit_app() {
        std::process::exit(0);
    }
}
#[cfg(not(windows))]
pub use stub::*;
