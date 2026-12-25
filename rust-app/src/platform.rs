use std::path::Path;
use windows::{
    core::{BOOL, HSTRING, PWSTR},
    Globalization::Language,
    Graphics::Imaging::{BitmapAlphaMode, BitmapPixelFormat, SoftwareBitmap},
    Media::Ocr::OcrEngine,
    Storage::Streams::DataWriter,
    Win32::{
        Foundation::{CloseHandle, HWND, LPARAM, POINT, RECT},
        Graphics::Gdi::*,
        System::{
            Threading::*,
            WinRT::{RoInitialize, RO_INIT_MULTITHREADED},
        },
        UI::WindowsAndMessaging::*,
    },
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Rect {
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
}
#[derive(Clone)]
pub struct Frame {
    pub w: usize,
    pub h: usize,
    pub bgra: Vec<u8>,
}
impl Frame {
    pub fn rgba(&self) -> Vec<u8> {
        let mut data = self.bgra.clone();
        for p in data.chunks_exact_mut(4) {
            p.swap(0, 2);
            p[3] = 255;
        }
        data
    }
}
#[derive(Clone, Debug)]
pub struct Game {
    pub name: String,
    pub exe: String,
    pub pid: u32,
    pub source: String,
}

fn exe_for(hwnd: HWND) -> Option<(String, String, u32)> {
    unsafe {
        let mut pid = 0u32;
        GetWindowThreadProcessId(hwnd, Some(&mut pid));
        let p = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok()?;
        let mut buf = vec![0u16; 32768];
        let mut len = buf.len() as u32;
        let result =
            QueryFullProcessImageNameW(p, PROCESS_NAME_WIN32, PWSTR(buf.as_mut_ptr()), &mut len);
        let _ = CloseHandle(p);
        result.ok()?;
        let path = String::from_utf16_lossy(&buf[..len as usize]);
        let exe = Path::new(&path).file_name()?.to_string_lossy().to_string();
        Some((path, exe, pid))
    }
}
pub fn is_game(path: &str, exe: &str) -> bool {
    let p = path.to_lowercase().replace('/', "\\");
    let e = exe.to_lowercase();
    let roots = [
        "\\steamapps\\common\\",
        "\\xboxgames\\",
        "\\epic games\\",
        "\\gog games\\",
        "\\games\\",
    ];
    (roots.iter().any(|r| p.contains(r))
        || [
            "multi turret academy.exe",
            "crimsondesert.exe",
            "duckov.exe",
        ]
        .contains(&e.as_str()))
        && !["launcher", "crashhandler", "crashreport", "unins", "setup"]
            .iter()
            .any(|s| e.contains(s))
}
pub fn running_games() -> Vec<Game> {
    unsafe extern "system" fn visit(hwnd: HWND, l: LPARAM) -> BOOL {
        unsafe {
            if !IsWindowVisible(hwnd).as_bool() {
                return BOOL(1);
            }
            let Some((path, exe, pid)) = exe_for(hwnd) else {
                return BOOL(1);
            };
            if !is_game(&path, &exe) {
                return BOOL(1);
            }
            let n = GetWindowTextLengthW(hwnd);
            if n <= 0 {
                return BOOL(1);
            }
            let mut title = vec![0u16; n as usize + 1];
            let n = GetWindowTextW(hwnd, &mut title);
            let name = String::from_utf16_lossy(&title[..n.max(0) as usize]);
            let found = &mut *(l.0 as *mut Vec<Game>);
            if !found.iter().any(|g| g.exe.eq_ignore_ascii_case(&exe)) {
                found.push(Game {
                    name,
                    exe,
                    pid,
                    source: "Запущена".into(),
                })
            }
            BOOL(1)
        }
    }
    let mut list = Vec::new();
    unsafe {
        let _ = EnumWindows(Some(visit), LPARAM(&mut list as *mut Vec<Game> as isize));
    }
    list
}
pub fn foreground_game(exe: &str) -> Option<Rect> {
    unsafe {
        let hwnd = GetForegroundWindow();
        if hwnd.0.is_null() {
            return None;
        }
        let (_, name, _) = exe_for(hwnd)?;
        if !name.eq_ignore_ascii_case(exe) {
            return None;
        }
        let mut r = RECT::default();
        GetClientRect(hwnd, &mut r).ok()?;
        let mut a = POINT {
            x: r.left,
            y: r.top,
        };
        let mut b = POINT {
            x: r.right,
            y: r.bottom,
        };
        if !ClientToScreen(hwnd, &mut a).as_bool() || !ClientToScreen(hwnd, &mut b).as_bool() {
            return None;
        }
        if b.x - a.x < 100 || b.y - a.y < 100 {
            return None;
        }
        Some(Rect {
            x: a.x,
            y: a.y,
            w: b.x - a.x,
            h: b.y - a.y,
        })
    }
}
pub fn region_rect(r: Rect, roi: [f32; 4]) -> Result<Rect, String> {
    let [x, y, w, h] = roi;
    if [x, y, w, h].iter().any(|v| !v.is_finite())
        || x < 0.
        || y < 0.
        || w <= 0.
        || h <= 0.
        || x + w > 1.0001
        || y + h > 1.0001
    {
        return Err("Некорректная область".into());
    }
    Ok(Rect {
        x: r.x + (r.w as f32 * x).round() as i32,
        y: r.y + (r.h as f32 * y).round() as i32,
        w: (r.w as f32 * w).round() as i32,
        h: (r.h as f32 * h).round() as i32,
    })
}
pub fn capture_game(exe: &str, roi: [f32; 4]) -> Result<Frame, String> {
    let before = foreground_game(exe).ok_or("Игра не на переднем плане")?;
    let r = region_rect(before, roi)?;
    let frame = capture(r)?;
    if foreground_game(exe) != Some(before) {
        return Err("Фокус изменился, кадр отброшен".into());
    }
    Ok(frame)
}
fn capture(r: Rect) -> Result<Frame, String> {
    if r.w <= 0 || r.h <= 0 || r.w > 8192 || r.h > 8192 {
        return Err("Invalid frame size".into());
    }
    unsafe {
        let screen = GetDC(None);
        if screen.0.is_null() {
            return Err("GetDC failed".into());
        }
        let mem = CreateCompatibleDC(Some(screen));
        if mem.0.is_null() {
            ReleaseDC(None, screen);
            return Err("CreateCompatibleDC failed".into());
        }
        let bmp = CreateCompatibleBitmap(screen, r.w, r.h);
        if bmp.0.is_null() {
            let _ = DeleteDC(mem);
            ReleaseDC(None, screen);
            return Err("CreateCompatibleBitmap failed".into());
        }
        let old = SelectObject(mem, HGDIOBJ(bmp.0));
        let blt = BitBlt(mem, 0, 0, r.w, r.h, Some(screen), r.x, r.y, SRCCOPY);
        let _ = SelectObject(mem, old);
        let mut info = BITMAPINFO::default();
        info.bmiHeader.biSize = std::mem::size_of::<BITMAPINFOHEADER>() as u32;
        info.bmiHeader.biWidth = r.w;
        info.bmiHeader.biHeight = -r.h;
        info.bmiHeader.biPlanes = 1;
        info.bmiHeader.biBitCount = 32;
        info.bmiHeader.biCompression = BI_RGB.0;
        let mut data = vec![0u8; r.w as usize * r.h as usize * 4];
        let got = if blt.is_ok() {
            GetDIBits(
                mem,
                bmp,
                0,
                r.h as u32,
                Some(data.as_mut_ptr().cast()),
                &mut info,
                DIB_RGB_COLORS,
            )
        } else {
            0
        };
        let _ = DeleteObject(HGDIOBJ(bmp.0));
        let _ = DeleteDC(mem);
        ReleaseDC(None, screen);
        if got != r.h {
            return Err("Захват игрового окна не удался".into());
        }
        for p in data.chunks_exact_mut(4) {
            p[3] = 255;
        }
        Ok(Frame {
            w: r.w as usize,
            h: r.h as usize,
            bgra: data,
        })
    }
}
pub struct Ocr {
    engine: OcrEngine,
}
impl Ocr {
    pub fn new(lang: &str) -> Result<Self, String> {
        // Each capture worker owns its own WinRT apartment.
        unsafe {
            RoInitialize(RO_INIT_MULTITHREADED).map_err(|e| e.to_string())?;
        }
        let language = Language::CreateLanguage(&HSTRING::from(lang)).map_err(|e| e.to_string())?;
        let engine = OcrEngine::TryCreateFromLanguage(&language).map_err(|e| e.to_string())?;
        Ok(Self { engine })
    }
    pub fn read(&self, frame: &Frame) -> Result<String, String> {
        let writer = DataWriter::new().map_err(|e| e.to_string())?;
        writer.WriteBytes(&frame.bgra).map_err(|e| e.to_string())?;
        let buffer = writer.DetachBuffer().map_err(|e| e.to_string())?;
        let bitmap = SoftwareBitmap::CreateCopyWithAlphaFromBuffer(
            &buffer,
            BitmapPixelFormat::Bgra8,
            frame.w as i32,
            frame.h as i32,
            BitmapAlphaMode::Ignore,
        )
        .map_err(|e| e.to_string())?;
        let result = self
            .engine
            .RecognizeAsync(&bitmap)
            .map_err(|e| e.to_string())?
            .join()
            .map_err(|e| e.to_string())?;
        let lines = result.Lines().map_err(|e| e.to_string())?;
        let mut texts = vec![];
        for i in 0..lines.Size().map_err(|e| e.to_string())? {
            texts.push(
                lines
                    .GetAt(i)
                    .map_err(|e| e.to_string())?
                    .Text()
                    .map_err(|e| e.to_string())?
                    .to_string_lossy(),
            );
        }
        Ok(texts.join("\n"))
    }
}
impl Drop for Ocr {
    fn drop(&mut self) {
        unsafe {
            windows::Win32::System::WinRT::RoUninitialize();
        }
    }
}

#[link(name = "winmm")]
extern "system" {
    fn PlaySoundW(psz: *const u16, hmod: *mut std::ffi::c_void, flags: u32) -> i32;
}
pub fn stop_sound() {
    unsafe {
        PlaySoundW(std::ptr::null(), std::ptr::null_mut(), 0);
    }
}
pub fn play(path: &Path) -> Result<(), String> {
    use std::os::windows::ffi::OsStrExt;
    let str: Vec<u16> = path.as_os_str().encode_wide().chain([0]).collect();
    if unsafe { PlaySoundW(str.as_ptr(), std::ptr::null_mut(), 0x20000 | 1 | 2) } == 0 {
        Err("Не удалось воспроизвести WAV".into())
    } else {
        Ok(())
    }
}
