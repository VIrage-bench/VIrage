// SPDX-License-Identifier: GPL-3.0-or-later
//! Post-measurement proof pictures. Only capture our own foreground client
//! area, never a desktop surface. Both builds use the port's already loaded
//! Windows modules. Headless keeps its UI-free import table.

use std::path::Path;

use virage_model::report::{SnapshotEntry, sha256_hex};

/// A single attachment on a free Fluxer account (decimal MB).
pub const UPLOAD_LIMIT: usize = 25_000_000;

pub fn mark_first(items: &mut [SnapshotEntry]) {
    if let Some(item) = items
        .iter_mut()
        .filter(|item| item.bytes.is_some_and(|n| n <= UPLOAD_LIMIT as u64))
        .min_by_key(|item| item.bytes)
    {
        item.send_first = true;
    }
}

pub fn encode_rgb_png(width: u32, height: u32, rgb: &[u8]) -> Result<Vec<u8>, String> {
    if width == 0
        || height == 0
        || u64::from(width) * u64::from(height) > 4096 * 2160
        || rgb.len() != width as usize * height as usize * 3
    {
        return Err("unsupported snapshot dimensions or RGB length".into());
    }
    let encode = |compression| -> Result<Vec<u8>, png::EncodingError> {
        let mut bytes = Vec::new();
        let mut encoder = png::Encoder::new(&mut bytes, width, height);
        encoder.set_color(png::ColorType::Rgb);
        encoder.set_depth(png::BitDepth::Eight);
        encoder.set_compression(compression);
        let mut writer = encoder.write_header()?;
        writer.write_image_data(rgb)?;
        writer.finish()?;
        Ok(bytes)
    };
    let bytes = encode(png::Compression::Balanced).map_err(|e| e.to_string())?;
    // Incompressible pixels can expand with a streaming encoder. A stored
    // lossless 3840x2160 RGB frame including row and block overhead fits.
    if bytes.len() > UPLOAD_LIMIT && rgb.len() < UPLOAD_LIMIT {
        return encode(png::Compression::NoCompression).map_err(|e| e.to_string());
    }
    Ok(bytes)
}

fn bgra_to_rgb(bgra: &[u8]) -> Vec<u8> {
    let mut rgb = Vec::with_capacity(bgra.len() / 4 * 3);
    for px in bgra.as_chunks::<4>().0 {
        rgb.extend_from_slice(&[px[2], px[1], px[0]]);
    }
    rgb
}

/// Encodes `rgb` as PNG, writes `<dir>/<stem>_snap_<nn>.png` atomically, and
/// returns the sealed [`SnapshotEntry`].
pub fn write_rgb_snapshot(
    dir: &Path,
    stem: &str,
    pose_index: u32,
    t_s: f64,
    width: u32,
    height: u32,
    rgb: &[u8],
) -> Result<SnapshotEntry, String> {
    let png = encode_rgb_png(width, height, rgb)?;
    let sha256 = sha256_hex(&png);
    let file = format!("{stem}_snap_{:02}.png", pose_index + 1);
    crate::worker::write_atomic(&dir.join(&file), &png)
        .map_err(|e| format!("cannot write snapshot {file}: {e}"))?;
    Ok(SnapshotEntry {
        pose_index,
        t_s,
        file,
        sha256,
        width,
        height,
        bytes: Some(png.len() as u64),
        ..SnapshotEntry::default()
    })
}

/// Capture at the actual client size. Never stretch a smaller window into
/// a claimed 4K proof. Window capture failures do not change the FPS score.
pub fn capture_and_write(
    dir: &Path,
    stem: &str,
    pose_index: u32,
    t_s: f64,
    applied: Option<&virage_model::settings::Snapshot>,
) -> Result<SnapshotEntry, String> {
    write_client_capture(
        dir,
        stem,
        pose_index,
        t_s,
        applied,
        win::capture_own_window_bgra()?,
    )
}

/// Makes the port's process DPI-aware (per monitor, v2), for pictures at the
/// real size. Call it before the title makes its window. At 200% scaling,
/// Windows only has a 1920x1080 picture of a 3840x2160 window that is not
/// DPI-aware. `false` when the process already chose, or Windows is too old.
pub fn make_process_dpi_aware() -> bool {
    win::make_process_dpi_aware()
}

fn write_client_capture(
    dir: &Path,
    stem: &str,
    pose_index: u32,
    t_s: f64,
    applied: Option<&virage_model::settings::Snapshot>,
    (w, h, bgra): (u32, u32, Vec<u8>),
) -> Result<SnapshotEntry, String> {
    if let Some(s) = applied
        && s.output != [w, h]
    {
        crate::info!(
            "proof PNG keeps the {w}x{h} client pixels (game output {}x{})",
            s.output[0],
            s.output[1]
        );
    }
    let rgb = bgra_to_rgb(&bgra);
    if rgb.as_chunks::<3>().0.iter().all(|p| p[..] == rgb[..3]) {
        return Err("blank client image".into());
    }
    let mut entry = write_rgb_snapshot(dir, stem, pose_index, t_s, w, h, &rgb)?;
    entry.render = applied.map(|s| s.render);
    Ok(entry)
}

mod win {
    use std::ffi::c_void;
    use windows_sys::Win32::Foundation::{BOOL, HANDLE, HWND, RECT};
    use windows_sys::Win32::Graphics::Gdi::{
        BI_RGB, BITMAPINFO, BITMAPINFOHEADER, DIB_RGB_COLORS, HBITMAP, HDC, HGDIOBJ,
    };
    use windows_sys::Win32::System::LibraryLoader::{GetModuleHandleW, GetProcAddress};
    use windows_sys::Win32::System::Threading::GetCurrentProcessId;

    const PW_CLIENTONLY: u32 = 0x0000_0001;
    const PW_RENDERFULLCONTENT: u32 = 0x0000_0002;

    /// `DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2`.
    const PER_MONITOR_AWARE_V2: isize = -4;

    /// A user32 export that older Windows versions don't have.
    fn user32(name: &std::ffi::CStr) -> Option<unsafe extern "system" fn() -> isize> {
        // SAFETY: constant NUL-terminated names. Never loads a DLL.
        unsafe {
            let user = GetModuleHandleW(windows_sys::w!("user32.dll"));
            if user.is_null() { None } else { GetProcAddress(user, name.as_ptr().cast()) }
        }
    }

    pub(super) fn make_process_dpi_aware() -> bool {
        // Windows 10 1703.
        user32(c"SetProcessDpiAwarenessContext").is_some_and(|address| {
            // SAFETY: the Win32 ABI of this export, a context is pointer-sized.
            let set = unsafe {
                std::mem::transmute::<unsafe extern "system" fn() -> isize, unsafe extern "system" fn(isize) -> BOOL>(address)
            };
            // SAFETY: a documented constant. Refused once the process has chosen.
            unsafe { set(PER_MONITOR_AWARE_V2) != 0 }
        })
    }

    /// Gives this thread the DPI awareness of a window, and its own back on
    /// every way out. With another one, `GetClientRect` and `PrintWindow`
    /// disagree about the size, and the picture is cut off or partly black.
    pub(super) struct WindowDpiAwareness {
        set: unsafe extern "system" fn(isize) -> isize,
        previous: isize,
    }

    impl WindowDpiAwareness {
        /// `None` without these calls (before Windows 10 1607).
        fn enter(hwnd: HWND) -> Option<Self> {
            let of_window = user32(c"GetWindowDpiAwarenessContext")?;
            // SAFETY: the Win32 ABI of this export.
            let of_window = unsafe {
                std::mem::transmute::<unsafe extern "system" fn() -> isize, unsafe extern "system" fn(HWND) -> isize>(of_window)
            };
            // SAFETY: a plain query, zero for an invalid window.
            Self::set(unsafe { of_window(hwnd) })
        }

        pub(super) fn set(context: isize) -> Option<Self> {
            let set = user32(c"SetThreadDpiAwarenessContext")?;
            // SAFETY: the Win32 ABI of this export.
            let set = unsafe {
                std::mem::transmute::<unsafe extern "system" fn() -> isize, unsafe extern "system" fn(isize) -> isize>(set)
            };
            // SAFETY: changes this thread only. An invalid context changes nothing.
            Some(Self { set, previous: unsafe { set(context) } })
        }
    }

    impl Drop for WindowDpiAwareness {
        fn drop(&mut self) {
            if self.previous != 0 {
                // SAFETY: the value the same call returned on this thread.
                unsafe { (self.set)(self.previous) };
            }
        }
    }

    pub(super) fn capture_own_window_bgra() -> Result<(u32, u32, Vec<u8>), String> {
        // SAFETY: constant NUL-terminated module names. Never load a DLL to
        // take a picture. Missing desktop APIs simply disable this capture.
        let (user, gdi) = unsafe {
            (
                GetModuleHandleW(windows_sys::w!("user32.dll")),
                GetModuleHandleW(windows_sys::w!("gdi32.dll")),
            )
        };
        if user.is_null() || gdi.is_null() {
            return Err("no Windows graphics session available".into());
        }
        // Keep the audited signatures next to the exact names. Resolve all
        // calls before acquiring a DC so a missing export can't leak one.
        macro_rules! function {
            ($module:ident, $name:literal, ($($arg:ty),*) -> $out:ty) => {{
                // SAFETY: non-null handle above, static NUL-terminated name.
                let address = unsafe { GetProcAddress($module, $name.as_ptr().cast()) }
                    .ok_or_else(|| format!("{:?} unavailable", $name))?;
                // SAFETY: each signature below is the corresponding Win32 ABI.
                unsafe { std::mem::transmute::<unsafe extern "system" fn() -> isize,
                    unsafe extern "system" fn($($arg),*) -> $out>(address) }
            }};
        }
        let foreground = function!(user, c"GetForegroundWindow", () -> HWND);
        let window_pid = function!(user, c"GetWindowThreadProcessId", (HWND, *mut u32) -> u32);
        let minimized = function!(user, c"IsIconic", (HWND) -> BOOL);
        let client_rect = function!(user, c"GetClientRect", (HWND, *mut RECT) -> BOOL);
        let get_dc = function!(user, c"GetDC", (HWND) -> HDC);
        let release_dc = function!(user, c"ReleaseDC", (HWND, HDC) -> i32);
        let print = function!(user, c"PrintWindow", (HWND, HDC, u32) -> BOOL);
        let compatible = function!(gdi, c"CreateCompatibleDC", (HDC) -> HDC);
        let create_dib = function!(gdi, c"CreateDIBSection", (HDC, *const BITMAPINFO, u32, *mut *mut c_void, HANDLE, u32) -> HBITMAP);
        let delete_dc = function!(gdi, c"DeleteDC", (HDC) -> BOOL);
        let delete = function!(gdi, c"DeleteObject", (HGDIOBJ) -> BOOL);
        let select = function!(gdi, c"SelectObject", (HDC, HGDIOBJ) -> HGDIOBJ);
        let flush = function!(gdi, c"GdiFlush", () -> BOOL);
        // SAFETY: inspects only the foreground HWND's owning PID and client rect
        // (never enumerates windows or reads window titles).
        let hwnd = unsafe { foreground() };
        if hwnd.is_null() {
            return Err("no foreground window".into());
        }
        let mut pid = 0u32;
        // SAFETY: `hwnd` is non-null and `&mut pid` is a valid aligned out-pointer.
        unsafe { window_pid(hwnd, &mut pid) };
        // SAFETY: `GetCurrentProcessId` is always safe to call.
        if pid != unsafe { GetCurrentProcessId() } {
            return Err("title window is not in the foreground".into());
        }
        // SAFETY: `hwnd` belongs to this process.
        if unsafe { minimized(hwnd) } != 0 {
            return Err("title window is minimized".into());
        }
        let _awareness = WindowDpiAwareness::enter(hwnd);
        let mut rc = RECT {
            left: 0,
            top: 0,
            right: 0,
            bottom: 0,
        };
        // SAFETY: `hwnd` belongs to this process and `&mut rc` is a valid out-pointer.
        if unsafe { client_rect(hwnd, &mut rc) } == 0 {
            return Err("GetClientRect failed".into());
        }
        let w = (rc.right - rc.left).max(0) as u32;
        let h = (rc.bottom - rc.top).max(0) as u32;
        if w == 0 || h == 0 || u64::from(w) * u64::from(h) > 4096 * 2160 {
            return Err("unsupported title window client size".into());
        }
        let byte_len = (w as usize)
            .checked_mul(h as usize)
            .and_then(|n| n.checked_mul(4))
            .ok_or_else(|| "window capture buffer overflow".to_owned())?;

        // SAFETY: standard Win32 GDI DIB section lifecycle with guaranteed cleanup.
        unsafe {
            let win_dc = get_dc(hwnd);
            if win_dc.is_null() {
                return Err("GetDC failed".into());
            }
            let mem_dc = compatible(win_dc);
            if mem_dc.is_null() {
                release_dc(hwnd, win_dc);
                return Err("CreateCompatibleDC failed".into());
            }
            let bmi = BITMAPINFO {
                bmiHeader: BITMAPINFOHEADER {
                    biSize: size_of::<BITMAPINFOHEADER>() as u32,
                    biWidth: w as i32,
                    biHeight: -(h as i32), // top-down DIB
                    biPlanes: 1,
                    biBitCount: 32,
                    biCompression: BI_RGB,
                    biSizeImage: 0,
                    biXPelsPerMeter: 0,
                    biYPelsPerMeter: 0,
                    biClrUsed: 0,
                    biClrImportant: 0,
                },
                bmiColors: [std::mem::zeroed()],
            };
            let mut bits: *mut c_void = std::ptr::null_mut();
            let dib = create_dib(
                mem_dc,
                &bmi,
                DIB_RGB_COLORS,
                &mut bits,
                std::ptr::null_mut(),
                0,
            );
            if dib.is_null() || bits.is_null() {
                if !dib.is_null() {
                    delete(dib);
                }
                delete_dc(mem_dc);
                release_dc(hwnd, win_dc);
                return Err("CreateDIBSection failed".into());
            }
            let prev = select(mem_dc, dib);
            let hgdi_error = (-1isize) as *mut c_void;
            if prev.is_null() || prev == hgdi_error {
                delete(dib);
                delete_dc(mem_dc);
                release_dc(hwnd, win_dc);
                return Err("SelectObject failed".into());
            }
            // Strictly fail closed: use `PrintWindow(PW_CLIENTONLY | PW_RENDERFULLCONTENT)`
            // only so foreign overlapping (`WS_EX_TOPMOST`) or Alt-Tabbed windows can
            // never bleed into a shareable snapshot (never fall back to `BitBlt`).
            let mut owner = 0;
            let ok = foreground() == hwnd
                && window_pid(hwnd, &mut owner) != 0
                && owner == pid
                && print(hwnd, mem_dc, PW_CLIENTONLY | PW_RENDERFULLCONTENT) != 0
                && foreground() == hwnd
                && minimized(hwnd) == 0
                && window_pid(hwnd, &mut owner) != 0
                && owner == pid;
            // Synchronize batched GDI drawing and deselect the DIB before CPU reads of `bits`.
            let flushed = flush() != 0;
            select(mem_dc, prev);
            let out = if ok && flushed {
                let slice = std::slice::from_raw_parts(bits as *const u8, byte_len);
                Ok((w, h, slice.to_vec()))
            } else {
                Err("PrintWindow failed (refusing BitBlt fallback for privacy)".into())
            };
            delete(dib);
            delete_dc(mem_dc);
            release_dc(hwnd, win_dc);
            out
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn smaller_foreground_client_keeps_its_own_pixels_and_the_real_render_size() {
        use virage_model::settings::{Raw, Snapshot};
        let applied = Snapshot::decode(&Raw {
            block: crate::settings::tests::sample_block(crate::title::PREFERRED_BASE),
            output: [3840, 2160],
            render: [2560, 1440],
            scaling_applied: 0,
            pending_apply: false,
            restart_pending: false,
        })
        .unwrap();
        let dir = std::env::temp_dir().join(format!("virage-window-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        for (w, h) in [(1920u32, 1080u32), (2560, 1440)] {
            let mut bgra = vec![0x44; (w * h * 4) as usize];
            bgra[0] = 0xff;
            let item =
                write_client_capture(&dir, "run_01", 0, 0.0, Some(&applied), (w, h, bgra)).unwrap();
            assert_eq!(item.render, Some([2560, 1440]));
            assert_eq!([item.width, item.height], [w, h]);
            let reader = png::Decoder::new(std::io::BufReader::new(
                std::fs::File::open(dir.join(&item.file)).unwrap(),
            ))
            .read_info()
            .unwrap();
            assert_eq!(reader.info().size(), (w, h));
            drop(reader);
            std::fs::remove_file(dir.join(item.file)).unwrap();
        }
        let blank = write_client_capture(
            &dir,
            "run_01",
            0,
            0.0,
            Some(&applied),
            (10, 10, vec![0; 400]),
        );
        assert!(blank.unwrap_err().contains("blank"));
        std::fs::remove_dir(dir).unwrap();
    }

    #[test]
    fn the_thread_gets_its_own_dpi_awareness_back() {
        use windows_sys::Win32::UI::HiDpi::{GetAwarenessFromDpiAwarenessContext, GetThreadDpiAwarenessContext};
        // SAFETY: reads this thread's own setting.
        let now = || unsafe { GetAwarenessFromDpiAwarenessContext(GetThreadDpiAwarenessContext()) };
        let before = now();
        for (context, awareness) in [(-1, 0), (-4, 2)] {
            let inside = win::WindowDpiAwareness::set(context).unwrap();
            assert_eq!(now(), awareness);
            drop(inside);
            assert_eq!(now(), before);
        }
        // What an invalid window gives: nothing changes, nothing to restore.
        let inside = win::WindowDpiAwareness::set(0).unwrap();
        assert_eq!(now(), before);
        drop(inside);
        assert_eq!(now(), before);
    }

    #[test]
    fn one_smallest_attachment_is_marked() {
        let mut items = [25_000_001, 2_500_000, 1_300_000].map(|n| SnapshotEntry {
            bytes: Some(n),
            ..SnapshotEntry::default()
        });
        mark_first(&mut items);
        assert_eq!(items.map(|i| i.send_first), [false, false, true]);
    }

    #[test]
    fn both_portwatch_sizes_keep_every_pixel_and_fit_one_attachment() {
        assert_eq!(bgra_to_rgb(&[9, 8, 7, 0, 3, 2, 1, 0]), [7, 8, 9, 1, 2, 3]);
        assert!(encode_rgb_png(3840, 2160, &[1, 2, 3]).is_err());
        for (w, h) in [(1920, 1080), (3840, 2160)] {
            let mut rgb = vec![0; w * h * 3];
            let mut seed = 169u32;
            for pixel in rgb.as_chunks_mut::<3>().0 {
                // Incompressible 4K and a compressible 1080p gradient.
                seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
                let value = if w == 3840 { seed >> 8 } else { seed & 255 };
                pixel.copy_from_slice(&value.to_le_bytes()[..3]);
            }
            let bytes = encode_rgb_png(w as u32, h as u32, &rgb).unwrap();
            println!("{w}x{h}: {} bytes", bytes.len());
            assert!(bytes.len() <= UPLOAD_LIMIT, "{}", bytes.len());
            if w == 1920 {
                assert!(bytes.len() < rgb.len() / 2);
            }
            let mut reader = png::Decoder::new(std::io::Cursor::new(bytes))
                .read_info()
                .unwrap();
            let mut out = vec![0; reader.output_buffer_size().unwrap()];
            let info = reader.next_frame(&mut out).unwrap();
            assert_eq!((info.width, info.height), (w as u32, h as u32));
            assert_eq!(info.color_type, png::ColorType::Rgb);
            assert!(out == rgb);
        }
    }
}
