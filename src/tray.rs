#[cfg(target_os = "windows")]
pub use imp::claim_instance;

#[cfg(windows)]
mod imp {
    const TRAY_CLASS: &str = "MVTMusicStationTrayClass";
    const WM_REOPEN: u32 = WM_APP + 43;

    // Keep the mutex alive until main returns, including while hidden in the tray.
    pub fn claim_instance() -> Option<std::os::windows::io::OwnedHandle> {
        use std::os::windows::io::{FromRawHandle, OwnedHandle};
        let name = to_wide(r"Local\MVTMusicStation.Instance");
        unsafe {
            let handle = CreateMutexW(null(), 0, name.as_ptr());
            if handle.is_null() {
                let err = std::io::Error::last_os_error();
                crate::logger::log_error("APP", &err.to_string());
                return None;
            }
            let exists = GetLastError() == 183; // ERROR_ALREADY_EXISTS
            let guard = OwnedHandle::from_raw_handle(handle);
            if !exists {
                return Some(guard);
            }
            drop(guard);
            // The first launch may still be initializing GPUI and its tray.
            let class = to_wide(TRAY_CLASS);
            for _ in 0..100 {
                let hwnd = FindWindowW(class.as_ptr(), class.as_ptr());
                if hwnd != 0 {
                    let mut pid = 0;
                    GetWindowThreadProcessId(hwnd, &mut pid);
                    AllowSetForegroundWindow(pid);
                    if PostMessageW(hwnd, WM_REOPEN, 0, 0) != 0 {
                        break;
                    }
                }
                std::thread::sleep(std::time::Duration::from_millis(50));
            }
            None
        }
    }

    use crate::audio::{AudioEngine, SPECTRUM_BANDS};
    use std::ffi::c_void;
    use std::mem::size_of;
    use std::ptr::{null, null_mut};
    use std::sync::atomic::{AtomicBool, AtomicIsize, AtomicU32, AtomicU64, Ordering};
    use std::sync::{Arc, OnceLock};

    const WM_NULL: u32 = 0x0000;
    const WM_DESTROY: u32 = 0x0002;
    const WM_SIZE: u32 = 0x0005;
    const WM_CLOSE: u32 = 0x0010;
    const WM_COMMAND: u32 = 0x0111;
    const WM_TIMER: u32 = 0x0113;
    const WM_EXITSIZEMOVE: u32 = 0x0232;
    const SIZE_RESTORED: usize = 0;
    const SIZE_MAXIMIZED: usize = 2;
    const WM_LBUTTONUP: u32 = 0x0202;
    const WM_LBUTTONDBLCLK: u32 = 0x0203;
    const WM_RBUTTONUP: u32 = 0x0205;
    const WM_APP: u32 = 0x8000;
    const WM_TRAYICON: u32 = WM_APP + 42;

    const SW_HIDE: i32 = 0;
    const SW_MAXIMIZE: i32 = 3;
    const SW_RESTORE: i32 = 9;
    const WS_POPUP: u32 = 0x8000_0000;
    const SWP_NOSIZE: u32 = 0x0001;
    const SWP_NOMOVE: u32 = 0x0002;
    const SWP_NOZORDER: u32 = 0x0004;
    const SWP_FRAMECHANGED: u32 = 0x0020;
    const RDW_INVALIDATE: u32 = 0x0001;
    const RDW_ALLCHILDREN: u32 = 0x0080;
    const RDW_UPDATENOW: u32 = 0x0100;
    const RDW_FRAME: u32 = 0x0400;

    const NIM_ADD: u32 = 0x0000_0000;
    const NIM_MODIFY: u32 = 0x0000_0001;
    const NIM_DELETE: u32 = 0x0000_0002;

    const NIF_MESSAGE: u32 = 0x0000_0001;
    const NIF_ICON: u32 = 0x0000_0002;
    const NIF_TIP: u32 = 0x0000_0004;

    const MF_STRING: u32 = 0x0000_0000;
    const MF_SEPARATOR: u32 = 0x0000_0800;
    const TPM_BOTTOMALIGN: u32 = 0x0020;
    const TPM_LEFTALIGN: u32 = 0x0000;
    const TPM_RIGHTBUTTON: u32 = 0x0002;

    const BI_RGB: u32 = 0;
    const DIB_RGB_COLORS: u32 = 0;

    const IDM_SHOW: usize = 1001;
    const IDM_PLAY_PAUSE: usize = 1002;
    const IDM_NEXT: usize = 1003;
    const IDM_EXIT: usize = 1004;

    const TRAY_TIMER_ID: usize = 1;
    const TRAY_ICON_UID: u32 = 1;
    const ICON_SIZE: i32 = 32;

    type WndProc = unsafe extern "system" fn(isize, u32, usize, isize) -> isize;
    type EnumWindowsProc = unsafe extern "system" fn(isize, isize) -> i32;

    #[repr(C)]
    #[derive(Clone, Copy, Default)]
    struct GUID {
        data1: u32,
        data2: u16,
        data3: u16,
        data4: [u8; 8],
    }

    #[repr(C)]
    struct WNDCLASSW {
        style: u32,
        lpfn_wnd_proc: Option<WndProc>,
        cb_cls_extra: i32,
        cb_wnd_extra: i32,
        h_instance: isize,
        h_icon: isize,
        h_cursor: isize,
        hbr_background: isize,
        lpsz_menu_name: *const u16,
        lpsz_class_name: *const u16,
    }

    #[repr(C)]
    #[derive(Default)]
    struct POINT {
        x: i32,
        y: i32,
    }

    #[repr(C)]
    #[derive(Default)]
    struct RECT {
        left: i32,
        top: i32,
        right: i32,
        bottom: i32,
    }

    #[repr(C)]
    #[derive(Default)]
    struct MSG {
        hwnd: isize,
        message: u32,
        w_param: usize,
        l_param: isize,
        time: u32,
        pt: POINT,
    }

    #[repr(C)]
    struct BITMAPINFOHEADER {
        bi_size: u32,
        bi_width: i32,
        bi_height: i32,
        bi_planes: u16,
        bi_bit_count: u16,
        bi_compression: u32,
        bi_size_image: u32,
        bi_x_pels_per_meter: i32,
        bi_y_pels_per_meter: i32,
        bi_clr_used: u32,
        bi_clr_important: u32,
    }

    #[repr(C)]
    struct BITMAPINFO {
        bmi_header: BITMAPINFOHEADER,
        bmi_colors: [u32; 1],
    }

    #[repr(C)]
    struct ICONINFO {
        f_icon: i32,
        x_hotspot: u32,
        y_hotspot: u32,
        hbm_mask: isize,
        hbm_color: isize,
    }

    #[repr(C)]
    struct NOTIFYICONDATAW {
        cb_size: u32,
        h_wnd: isize,
        u_id: u32,
        u_flags: u32,
        u_callback_message: u32,
        h_icon: isize,
        sz_tip: [u16; 128],
        dw_state: u32,
        dw_state_mask: u32,
        sz_info: [u16; 256],
        u_timeout_or_version: u32,
        sz_info_title: [u16; 64],
        dw_info_flags: u32,
        guid_item: GUID,
        h_balloon_icon: isize,
    }

    #[link(name = "user32")]
    extern "system" {
        fn FindWindowW(class: *const u16, title: *const u16) -> isize;
        fn AllowSetForegroundWindow(pid: u32) -> i32;
        fn RegisterClassW(lp_wnd_class: *const WNDCLASSW) -> u16;
        fn CreateWindowExW(
            dw_ex_style: u32,
            lp_class_name: *const u16,
            lp_window_name: *const u16,
            dw_style: u32,
            x: i32,
            y: i32,
            n_width: i32,
            n_height: i32,
            h_wnd_parent: isize,
            h_menu: isize,
            h_instance: isize,
            lp_param: *mut c_void,
        ) -> isize;
        fn DefWindowProcW(hwnd: isize, msg: u32, w_param: usize, l_param: isize) -> isize;
        fn GetMessageW(
            lp_msg: *mut MSG,
            h_wnd: isize,
            w_msg_filter_min: u32,
            w_msg_filter_max: u32,
        ) -> i32;
        fn TranslateMessage(lp_msg: *const MSG) -> i32;
        fn DispatchMessageW(lp_msg: *const MSG) -> isize;
        fn PostMessageW(hwnd: isize, msg: u32, w_param: usize, l_param: isize) -> i32;
        fn PostQuitMessage(n_exit_code: i32);
        fn ShowWindow(hwnd: isize, n_cmd_show: i32) -> i32;
        fn SetForegroundWindow(hwnd: isize) -> i32;
        fn IsIconic(hwnd: isize) -> i32;
        fn IsZoomed(hwnd: isize) -> i32;
        fn GetClientRect(hwnd: isize, lp_rect: *mut RECT) -> i32;
        fn SetWindowPos(
            hwnd: isize,
            hwnd_insert_after: isize,
            x: i32,
            y: i32,
            cx: i32,
            cy: i32,
            u_flags: u32,
        ) -> i32;
        fn InvalidateRect(hwnd: isize, lp_rect: *const c_void, b_erase: i32) -> i32;
        fn UpdateWindow(hwnd: isize) -> i32;
        fn RedrawWindow(
            hwnd: isize,
            lprc_update: *const c_void,
            hrgn_update: isize,
            flags: u32,
        ) -> i32;
        fn IsWindowVisible(hwnd: isize) -> i32;
        fn IsWindow(hwnd: isize) -> i32;
        fn GetCursorPos(lp_point: *mut POINT) -> i32;
        fn CreatePopupMenu() -> isize;
        fn AppendMenuW(
            h_menu: isize,
            u_flags: u32,
            u_id_new_item: usize,
            lp_new_item: *const u16,
        ) -> i32;
        fn TrackPopupMenu(
            h_menu: isize,
            u_flags: u32,
            x: i32,
            y: i32,
            n_reserved: i32,
            h_wnd: isize,
            prc_rect: *const c_void,
        ) -> i32;
        fn DestroyMenu(h_menu: isize) -> i32;
        fn SetTimer(hwnd: isize, n_id_event: usize, u_elapse: u32, lp_timer_func: *const c_void) -> usize;
        fn KillTimer(hwnd: isize, u_id_event: usize) -> i32;
        fn CreateIconIndirect(piconinfo: *const ICONINFO) -> isize;
        fn DestroyIcon(h_icon: isize) -> i32;
        fn EnumWindows(lp_enum_func: EnumWindowsProc, l_param: isize) -> i32;
        fn GetWindowThreadProcessId(hwnd: isize, lpdw_process_id: *mut u32) -> u32;
        fn GetWindowTextW(hwnd: isize, lp_string: *mut u16, n_max_count: i32) -> i32;
    }

    #[link(name = "shell32")]
    extern "system" {
        fn Shell_NotifyIconW(dw_message: u32, lp_data: *mut NOTIFYICONDATAW) -> i32;
    }

    #[link(name = "gdi32")]
    extern "system" {
        fn CreateDIBSection(
            hdc: isize,
            pbmi: *const BITMAPINFO,
            usage: u32,
            ppv_bits: *mut *mut c_void,
            h_section: isize,
            offset: u32,
        ) -> isize;
        fn CreateBitmap(
            n_width: i32,
            n_height: i32,
            n_planes: u32,
            n_bit_count: u32,
            lp_bits: *const c_void,
        ) -> isize;
        fn DeleteObject(ho: isize) -> i32;
    }

    #[link(name = "kernel32")]
    extern "system" {
        fn CreateMutexW(attrs: *const c_void, owner: i32, name: *const u16) -> *mut c_void;
        fn GetLastError() -> u32;
        fn GetModuleHandleW(lp_module_name: *const u16) -> isize;
        fn GetCurrentProcessId() -> u32;
    }

    struct TrayState {
        audio: Arc<AudioEngine>,
        on_toggle_play: Arc<dyn Fn() + Send + Sync>,
        on_next_track: Arc<dyn Fn() + Send + Sync>,
        on_quit: Arc<dyn Fn() + Send + Sync>,
        started: AtomicBool,
    }

    static TRAY_STATE: OnceLock<TrayState> = OnceLock::new();
    static MAIN_HWND: AtomicIsize = AtomicIsize::new(0);
    static TRAY_HWND: AtomicIsize = AtomicIsize::new(0);
    static CURRENT_HICON: AtomicIsize = AtomicIsize::new(0);
    static ALLOW_EXIT: AtomicBool = AtomicBool::new(false);
    static LAST_BARS_KEY: AtomicU64 = AtomicU64::new(u64::MAX);
    static BAR_COLORS: [AtomicU32; 5] = [
        AtomicU32::new(0xf03098),
        AtomicU32::new(0xd038b0),
        AtomicU32::new(0x9040c0),
        AtomicU32::new(0x5090d8),
        AtomicU32::new(0x30c0e0),
    ];

    pub fn set_bar_colors(colors: [u32; 5]) {
        for (i, c) in colors.into_iter().enumerate() {
            BAR_COLORS[i].store(c & 0x00ff_ffff, Ordering::Relaxed);
        }
        LAST_BARS_KEY.store(u64::MAX, Ordering::Relaxed);
    }

    fn to_wide(s: &str) -> Vec<u16> {
        s.encode_utf16().chain(std::iter::once(0)).collect()
    }

    fn copy_wide_tip(dst: &mut [u16; 128], s: &str) {
        for slot in dst.iter_mut() {
            *slot = 0;
        }
        for (i, ch) in s.encode_utf16().take(127).enumerate() {
            dst[i] = ch;
        }
    }

    /// Membuat HICON 32x32 ARGB yang menampilkan 5 bar visualizer mini
    /// persis seperti di pojok kiri bawah playerbar MVT Music Station.
    unsafe fn create_visualizer_hicon(heights: [u8; 5], active: bool) -> isize {
        let colors: [(u8, u8, u8); 5] = std::array::from_fn(|i| {
            let c = BAR_COLORS[i].load(Ordering::Relaxed);
            (((c >> 16) & 0xff) as u8, ((c >> 8) & 0xff) as u8, (c & 0xff) as u8)
        });

        let mut bmi = BITMAPINFO {
            bmi_header: BITMAPINFOHEADER {
                bi_size: size_of::<BITMAPINFOHEADER>() as u32,
                bi_width: ICON_SIZE,
                bi_height: -ICON_SIZE, // top-down
                bi_planes: 1,
                bi_bit_count: 32,
                bi_compression: BI_RGB,
                bi_size_image: 0,
                bi_x_pels_per_meter: 0,
                bi_y_pels_per_meter: 0,
                bi_clr_used: 0,
                bi_clr_important: 0,
            },
            bmi_colors: [0],
        };

        let mut bits: *mut c_void = null_mut();
        let hbm_color = CreateDIBSection(0, &bmi, DIB_RGB_COLORS, &mut bits, 0, 0);
        if hbm_color == 0 || bits.is_null() {
            return 0;
        }

        let pixels = std::slice::from_raw_parts_mut(bits as *mut u32, (ICON_SIZE * ICON_SIZE) as usize);
        pixels.fill(0);

        let bar_w = 4.0_f32;
        let gap = 2.0_f32;
        let start_x = 2.0_f32;
        let bottom_y = 29.0_f32;
        let radius = 2.0_f32;
        let base_alpha = if active { 255.0_f32 } else { 185.0_f32 };

        for i in 0..5 {
            let h = (heights[i] as f32).clamp(4.0, 26.0);
            let x0 = start_x + i as f32 * (bar_w + gap);
            let cx = x0 + bar_w * 0.5;
            let y1 = bottom_y;
            let y0 = bottom_y - h;
            let (r, g, b) = colors[i];

            let min_x = (x0.floor() as i32 - 1).max(0);
            let max_x = ((x0 + bar_w).ceil() as i32 + 1).min(ICON_SIZE - 1);
            let min_y = (y0.floor() as i32 - 1).max(0);
            let max_y = (y1.ceil() as i32 + 1).min(ICON_SIZE - 1);

            for py in min_y..=max_y {
                let fy = py as f32 + 0.5;
                for px in min_x..=max_x {
                    let fx = px as f32 + 0.5;
                    let cy_cap = fy.clamp(y0 + radius, y1 - radius);
                    let dx = fx - cx;
                    let dy = fy - cy_cap;
                    let dist = (dx * dx + dy * dy).sqrt();
                    let cov = (radius + 0.5 - dist).clamp(0.0, 1.0);
                    if cov > 0.01 {
                        let a = (cov * base_alpha).round() as u32;
                        let pr = ((r as f32) * (a as f32 / 255.0)).round() as u32;
                        let pg = ((g as f32) * (a as f32 / 255.0)).round() as u32;
                        let pb = ((b as f32) * (a as f32 / 255.0)).round() as u32;
                        pixels[(py * ICON_SIZE + px) as usize] = (a << 24) | (pr << 16) | (pg << 8) | pb;
                    }
                }
            }
        }

        let mask_bytes = vec![0u8; ((ICON_SIZE * ICON_SIZE) / 8) as usize];
        let hbm_mask = CreateBitmap(ICON_SIZE, ICON_SIZE, 1, 1, mask_bytes.as_ptr() as *const c_void);

        let info = ICONINFO {
            f_icon: 1,
            x_hotspot: 0,
            y_hotspot: 0,
            hbm_mask,
            hbm_color,
        };
        let hicon = CreateIconIndirect(&info);

        if hbm_mask != 0 {
            DeleteObject(hbm_mask);
        }
        DeleteObject(hbm_color);
        hicon
    }

    fn sample_bar_heights(audio: &AudioEngine, tick: u64) -> ([u8; 5], bool) {
        let snap = audio.snapshot();
        let active = snap.is_playing && !snap.pending_start;
        if !active {
            return ([5, 8, 12, 8, 5], false);
        }

        let spec = audio.spectrum(true);
        let max_band = (SPECTRUM_BANDS - 1) as f32;
        let sample_points = [0.06_f32, 0.22, 0.42, 0.65, 0.85];
        let mut out = [5u8; 5];
        let t = tick as f32 * 0.35;

        for i in 0..5 {
            let center = (sample_points[i] * max_band).round() as usize;
            let lo = center.saturating_sub(2);
            let hi = (center + 2).min(SPECTRUM_BANDS - 1);
            let mut sum = 0.0_f32;
            let mut cnt = 0.0_f32;
            for b in lo..=hi {
                sum += spec[b];
                cnt += 1.0;
            }
            let raw = (sum / cnt.max(1.0)).clamp(0.0, 1.0);
            let wave = ((t + i as f32 * 1.15).sin() * 0.5 + 0.5) * 0.22;
            let level = (raw * 0.95 + wave).clamp(0.0, 1.0);
            out[i] = (5.0 + level * 21.0).round().clamp(5.0, 26.0) as u8;
        }
        (out, true)
    }

    unsafe extern "system" fn enum_find_main_window(hwnd: isize, l_param: isize) -> i32 {
        let target_pid = l_param as u32;
        if hwnd == TRAY_HWND.load(Ordering::SeqCst) {
            return 1;
        }
        let mut pid = 0u32;
        GetWindowThreadProcessId(hwnd, &mut pid);
        if pid != target_pid {
            return 1;
        }
        let mut buf = [0u16; 128];
        let len = GetWindowTextW(hwnd, buf.as_mut_ptr(), buf.len() as i32);
        if len > 0 {
            let title = String::from_utf16_lossy(&buf[..len as usize]);
            if title.contains("MVT Music Station") {
                MAIN_HWND.store(hwnd, Ordering::SeqCst);
                return 0;
            }
        }
        1
    }

    #[link(name = "user32")]
    extern "system" {
        fn GetForegroundWindow() -> isize;
    }

    fn log_tray(msg: &str) {
        use std::io::Write;
        let path = std::env::temp_dir().join("mvt-tray.log");
        if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(path) {
            let _ = writeln!(f, "{}", msg);
        }
    }

    unsafe fn find_main_hwnd() -> isize {
        let cached = MAIN_HWND.load(Ordering::SeqCst);
        if cached != 0 && IsWindow(cached) != 0 {
            return cached;
        }
        MAIN_HWND.store(0, Ordering::SeqCst);
        let pid = GetCurrentProcessId();
        EnumWindows(enum_find_main_window, pid as isize);
        let mut found = MAIN_HWND.load(Ordering::SeqCst);
        if found == 0 {
            let fg = GetForegroundWindow();
            if fg != 0 && fg != TRAY_HWND.load(Ordering::SeqCst) {
                let mut fg_pid = 0u32;
                GetWindowThreadProcessId(fg, &mut fg_pid);
                if fg_pid == pid {
                    MAIN_HWND.store(fg, Ordering::SeqCst);
                    found = fg;
                }
            }
        }
        found
    }

    pub fn hide_main_window() {
        unsafe {
            let hwnd = find_main_hwnd();
            if hwnd != 0 {
                ShowWindow(hwnd, SW_HIDE);
            }
        }
    }

    unsafe fn force_redraw(hwnd: isize) {
        SetWindowPos(
            hwnd,
            0,
            0,
            0,
            0,
            0,
            SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_FRAMECHANGED,
        );
        let mut rc = RECT::default();
        if GetClientRect(hwnd, &mut rc) != 0 {
            let w = (rc.right - rc.left).max(1) as isize;
            let h = (rc.bottom - rc.top).max(1) as isize;
            let lparam = (h << 16) | (w & 0xFFFF);
            let flag = if IsZoomed(hwnd) != 0 {
                SIZE_MAXIMIZED
            } else {
                SIZE_RESTORED
            };
            PostMessageW(hwnd, WM_SIZE, flag, lparam);
            PostMessageW(hwnd, WM_EXITSIZEMOVE, 0, 0);
        }
        InvalidateRect(hwnd, null(), 1);
        UpdateWindow(hwnd);
        RedrawWindow(
            hwnd,
            null(),
            0,
            RDW_INVALIDATE | RDW_UPDATENOW | RDW_ALLCHILDREN | RDW_FRAME,
        );
    }

    pub fn toggle_maximize_main_window() {
        unsafe {
            let hwnd = find_main_hwnd();
            if hwnd != 0 {
                if IsZoomed(hwnd) != 0 {
                    ShowWindow(hwnd, SW_RESTORE);
                } else {
                    ShowWindow(hwnd, SW_MAXIMIZE);
                }
                force_redraw(hwnd);
            }
        }
    }

    pub fn is_main_window_active() -> bool {
        unsafe {
            let hwnd = find_main_hwnd();
            hwnd != 0
                && IsWindowVisible(hwnd) != 0
                && IsIconic(hwnd) == 0
                && GetForegroundWindow() == hwnd
        }
    }

    pub fn should_allow_exit() -> bool {
        ALLOW_EXIT.load(Ordering::SeqCst)
    }

    unsafe fn restore_main_window() {
        let hwnd = find_main_hwnd();
        if hwnd != 0 {
            if IsIconic(hwnd) != 0 || IsWindowVisible(hwnd) == 0 {
                ShowWindow(hwnd, SW_RESTORE);
            }
            SetForegroundWindow(hwnd);
            force_redraw(hwnd);
        }
    }

    unsafe fn make_nid(hwnd: isize, hicon: isize) -> NOTIFYICONDATAW {
        let mut nid = NOTIFYICONDATAW {
            cb_size: size_of::<NOTIFYICONDATAW>() as u32,
            h_wnd: hwnd,
            u_id: TRAY_ICON_UID,
            u_flags: NIF_MESSAGE | NIF_ICON | NIF_TIP,
            u_callback_message: WM_TRAYICON,
            h_icon: hicon,
            sz_tip: [0; 128],
            dw_state: 0,
            dw_state_mask: 0,
            sz_info: [0; 256],
            u_timeout_or_version: 0,
            sz_info_title: [0; 64],
            dw_info_flags: 0,
            guid_item: GUID::default(),
            h_balloon_icon: 0,
        };
        copy_wide_tip(&mut nid.sz_tip, "MVT Music Station");
        nid
    }

    unsafe fn remove_tray_icon() {
        let hwnd = TRAY_HWND.load(Ordering::SeqCst);
        if hwnd != 0 {
            let mut nid = make_nid(hwnd, 0);
            Shell_NotifyIconW(NIM_DELETE, &mut nid);
        }
        let old = CURRENT_HICON.swap(0, Ordering::SeqCst);
        if old != 0 {
            DestroyIcon(old);
        }
    }

    unsafe fn show_context_menu(hwnd: isize) {
        let menu = CreatePopupMenu();
        if menu == 0 {
            return;
        }
        let s_show = to_wide("Buka MVT Music Station");
        let s_toggle = to_wide("Putar / Jeda");
        let s_next = to_wide("Lagu Berikutnya");
        let s_exit = to_wide("Keluar");

        AppendMenuW(menu, MF_STRING, IDM_SHOW, s_show.as_ptr());
        AppendMenuW(menu, MF_STRING, IDM_PLAY_PAUSE, s_toggle.as_ptr());
        AppendMenuW(menu, MF_STRING, IDM_NEXT, s_next.as_ptr());
        AppendMenuW(menu, MF_SEPARATOR, 0, null());
        AppendMenuW(menu, MF_STRING, IDM_EXIT, s_exit.as_ptr());

        let mut pt = POINT::default();
        GetCursorPos(&mut pt);
        SetForegroundWindow(hwnd);
        TrackPopupMenu(
            menu,
            TPM_BOTTOMALIGN | TPM_LEFTALIGN | TPM_RIGHTBUTTON,
            pt.x,
            pt.y,
            0,
            hwnd,
            null(),
        );
        PostMessageW(hwnd, WM_NULL, 0, 0);
        DestroyMenu(menu);
    }

    unsafe extern "system" fn tray_wndproc(
        hwnd: isize,
        msg: u32,
        w_param: usize,
        l_param: isize,
    ) -> isize {
        match msg {
            WM_REOPEN => {
                restore_main_window();
                0
            }
            WM_TRAYICON => {
                let ev = (l_param & 0xFFFF) as u32;
                if ev == WM_LBUTTONUP || ev == WM_LBUTTONDBLCLK {
                    restore_main_window();
                } else if ev == WM_RBUTTONUP {
                    show_context_menu(hwnd);
                }
                0
            }
            WM_COMMAND => {
                let cmd = w_param & 0xFFFF;
                match cmd {
                    IDM_SHOW => restore_main_window(),
                    IDM_PLAY_PAUSE => {
                        if let Some(st) = TRAY_STATE.get() {
                            (st.on_toggle_play)();
                        }
                    }
                    IDM_NEXT => {
                        if let Some(st) = TRAY_STATE.get() {
                            (st.on_next_track)();
                        }
                    }
                    IDM_EXIT => {
                        ALLOW_EXIT.store(true, Ordering::SeqCst);
                        KillTimer(hwnd, TRAY_TIMER_ID);
                        remove_tray_icon();
                        if let Some(st) = TRAY_STATE.get() {
                            st.audio.stop();
                            (st.on_quit)();
                        }
                        let main_hwnd = find_main_hwnd();
                        if main_hwnd != 0 {
                            PostMessageW(main_hwnd, WM_CLOSE, 0, 0);
                        }
                        // Pastikan proses tidak nyantol di Task Manager saat QuitMode::Explicit
                        std::thread::spawn(|| {
                            std::thread::sleep(std::time::Duration::from_millis(450));
                            crate::ytdlp::clear_runtime_cache();
                            crate::images::clear_thumb_cache();
                            let _ = std::fs::remove_file(std::env::temp_dir().join("mvt-audio.log"));
                            std::process::exit(0);
                        });
                        PostQuitMessage(0);
                    }
                    _ => {}
                }
                0
            }
            WM_TIMER => {
                if !crate::app::UI_VISIBLE.load(Ordering::Relaxed) {return 0;}
                static TICK: AtomicU64 = AtomicU64::new(0);
                let tick = TICK.fetch_add(1, Ordering::Relaxed);
                if let Some(st) = TRAY_STATE.get() {
                    let (heights, active) = sample_bar_heights(&st.audio, tick);
                    let key = (active as u64)
                        | ((heights[0] as u64) << 8)
                        | ((heights[1] as u64) << 16)
                        | ((heights[2] as u64) << 24)
                        | ((heights[3] as u64) << 32)
                        | ((heights[4] as u64) << 40);
                    if key != LAST_BARS_KEY.swap(key, Ordering::Relaxed) {
                        let new_icon = create_visualizer_hicon(heights, active);
                        if new_icon != 0 {
                            let mut nid = make_nid(hwnd, new_icon);
                            Shell_NotifyIconW(NIM_MODIFY, &mut nid);
                            let old = CURRENT_HICON.swap(new_icon, Ordering::SeqCst);
                            if old != 0 {
                                DestroyIcon(old);
                            }
                        }
                    }
                }
                0
            }
            WM_DESTROY => {
                KillTimer(hwnd, TRAY_TIMER_ID);
                remove_tray_icon();
                PostQuitMessage(0);
                0
            }
            _ => DefWindowProcW(hwnd, msg, w_param, l_param),
        }
    }

    pub fn init(
        audio: Arc<AudioEngine>,
        on_toggle_play: Arc<dyn Fn() + Send + Sync>,
        on_next_track: Arc<dyn Fn() + Send + Sync>,
        on_quit: Arc<dyn Fn() + Send + Sync>,
    ) {
        let state = TRAY_STATE.get_or_init(|| TrayState {
            audio,
            on_toggle_play,
            on_next_track,
            on_quit,
            started: AtomicBool::new(false),
        });
        if state.started.swap(true, Ordering::SeqCst) {
            return;
        }

        std::thread::spawn(|| unsafe {
            let hinst = GetModuleHandleW(null());
            let class_name = to_wide(TRAY_CLASS);
            let wc = WNDCLASSW {
                style: 0,
                lpfn_wnd_proc: Some(tray_wndproc),
                cb_cls_extra: 0,
                cb_wnd_extra: 0,
                h_instance: hinst,
                h_icon: 0,
                h_cursor: 0,
                hbr_background: 0,
                lpsz_menu_name: null(),
                lpsz_class_name: class_name.as_ptr(),
            };
            RegisterClassW(&wc);

            let hwnd = CreateWindowExW(
                0,
                class_name.as_ptr(),
                class_name.as_ptr(),
                WS_POPUP,
                0,
                0,
                0,
                0,
                0,
                0,
                hinst,
                null_mut(),
            );
            if hwnd == 0 {
                return;
            }
            TRAY_HWND.store(hwnd, Ordering::SeqCst);

            let initial_icon = create_visualizer_hicon([5, 8, 12, 8, 5], false);
            CURRENT_HICON.store(initial_icon, Ordering::SeqCst);
            let mut nid = make_nid(hwnd, initial_icon);
            Shell_NotifyIconW(NIM_ADD, &mut nid);

            SetTimer(hwnd, TRAY_TIMER_ID, 90, null());

            let mut msg = MSG::default();
            while GetMessageW(&mut msg, 0, 0, 0) > 0 {
                TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
        });
    }

    pub fn shutdown() {
        ALLOW_EXIT.store(true, Ordering::SeqCst);
        unsafe {
            remove_tray_icon();
        }
    }
}

#[cfg(target_os = "windows")]
pub fn init(
    audio: std::sync::Arc<crate::audio::AudioEngine>,
    on_toggle_play: std::sync::Arc<dyn Fn() + Send + Sync>,
    on_next_track: std::sync::Arc<dyn Fn() + Send + Sync>,
    on_quit: std::sync::Arc<dyn Fn() + Send + Sync>,
) {
    imp::init(audio, on_toggle_play, on_next_track, on_quit);
}

#[cfg(target_os = "windows")]
pub fn hide_main_window() {
    imp::hide_main_window();
}

#[cfg(target_os = "windows")]
pub fn toggle_maximize_main_window() {
    imp::toggle_maximize_main_window();
}

#[cfg(target_os = "windows")]
pub fn is_main_window_active() -> bool {
    imp::is_main_window_active()
}

#[cfg(target_os = "windows")]
pub fn should_allow_exit() -> bool {
    imp::should_allow_exit()
}

#[cfg(target_os = "windows")]
pub fn shutdown() {
    imp::shutdown();
}

#[cfg(target_os = "windows")]
pub fn set_bar_colors(colors: [u32; 5]) {
    imp::set_bar_colors(colors);
}

#[cfg(not(target_os = "windows"))]
pub fn init(
    _audio: std::sync::Arc<crate::audio::AudioEngine>,
    _on_toggle_play: std::sync::Arc<dyn Fn() + Send + Sync>,
    _on_next_track: std::sync::Arc<dyn Fn() + Send + Sync>,
    _on_quit: std::sync::Arc<dyn Fn() + Send + Sync>,
) {
    #[cfg(target_os = "linux")]
    crate::linux::init_tray(_on_toggle_play, _on_next_track, _on_quit);
}

#[cfg(not(target_os = "windows"))]
pub fn hide_main_window() {}

#[cfg(not(target_os = "windows"))]
pub fn toggle_maximize_main_window() {}

#[cfg(target_os = "linux")]
pub fn is_main_window_active() -> bool {
    crate::linux::visible()
}

#[cfg(not(any(target_os = "windows", target_os = "linux")))]
pub fn is_main_window_active() -> bool {
    true
}

#[cfg(not(target_os = "windows"))]
pub fn should_allow_exit() -> bool {
    true
}

#[cfg(not(target_os = "windows"))]
pub fn shutdown() {}

#[cfg(not(target_os = "windows"))]
pub fn set_bar_colors(_colors: [u32; 5]) {}
