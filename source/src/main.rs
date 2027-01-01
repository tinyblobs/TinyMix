//! TinyMix: a tiny per-app volume mixer for 64-bit Windows.
//!
//! Plain Win32 + Core Audio + GDI+. No runtime, no standard library, no dependencies.
//! Lives in the tray: click the blob to open the mixer, right-click it for options.
//!
//! Efficiency notes:
//! * Nothing runs while the panel is hidden: no timers, no polling, no drawing.
//! * Audio objects and GDI+ are only set up the first time the panel opens.
//! * Drawing goes to a back buffer, and only the part that changed (one row, or the blob) is redrawn.
//!   One brush, pen and path do all of it, and they only exist while the panel is open.
//! * The blob is a spring simulation: it animates only while it is moving, then its timer stops.

#![no_std]
#![no_main]

use core::ffi::c_void;
use core::mem::{size_of, transmute, zeroed};
use core::ptr::{addr_of_mut, null, null_mut};
use core::sync::atomic::{AtomicPtr, Ordering};

type H = *mut c_void;
type F = f32;

// ---------------------------------------------------------------------------------------------
// Win32 bindings (only what we use)
// ---------------------------------------------------------------------------------------------

#[repr(C)]
#[derive(Clone, Copy)]
struct Rect { l: i32, t: i32, r: i32, b: i32 }
#[repr(C)]
#[derive(Clone, Copy)]
struct Pt { x: i32, y: i32 }
#[repr(C)]
#[derive(Clone, Copy)]
struct PF { x: F, y: F }
#[repr(C)]
#[derive(PartialEq)]
struct Guid(u32, u16, u16, [u8; 8]);
#[repr(C)]
struct WndClass {
    size: u32, style: u32, proc_: unsafe extern "system" fn(H, u32, usize, isize) -> isize,
    cls_extra: i32, wnd_extra: i32, inst: H, icon: H, cursor: H, bg: H,
    menu: *const u16, name: *const u16, icon_sm: H,
}
#[repr(C)]
struct Msg { hwnd: H, msg: u32, w: usize, l: isize, time: u32, pt: Pt, private: u32 }
#[repr(C)]
struct Paint { dc: H, erase: i32, rc: Rect, restore: i32, inc: i32, reserved: [u8; 32] }
#[repr(C)]
struct Nid {
    size: u32, hwnd: H, id: u32, flags: u32, cbmsg: u32, icon: H, tip: [u16; 128],
    state: u32, state_mask: u32, info: [u16; 256], version: u32, info_title: [u16; 64], info_flags: u32,
}
#[repr(C)]
struct AppBar { size: u32, hwnd: H, cbmsg: u32, edge: u32, rc: Rect, l: isize }
#[repr(C)]
struct Tme { size: u32, flags: u32, hwnd: H, hover: u32 }
#[repr(C)]
struct Bih { size: u32, w: i32, h: i32, planes: u16, bits: u16, compression: u32, image: u32, xppm: i32, yppm: i32, used: u32, important: u32 }
#[repr(C)]
struct GpInput { ver: u32, cb: H, no_bg_thread: i32, no_codecs: i32 }

#[link(name = "kernel32")]
extern "system" {
    fn GetModuleHandleW(n: *const u16) -> H;
    fn GetModuleFileNameW(m: H, b: *mut u16, n: u32) -> u32;
    fn GetCommandLineW() -> *const u16;
    fn ExitProcess(c: u32) -> !;
    fn QueryPerformanceCounter(c: *mut i64) -> i32;
    fn QueryPerformanceFrequency(f: *mut i64) -> i32;
    fn OpenProcess(access: u32, inherit: i32, pid: u32) -> H;
    fn CloseHandle(h: H) -> i32;
    fn QueryFullProcessImageNameW(h: H, f: u32, b: *mut u16, n: *mut u32) -> i32;
    fn GetSystemDirectoryW(b: *mut u16, n: u32) -> u32;
    fn GetProcessHeap() -> H;
    fn HeapAlloc(h: H, f: u32, n: usize) -> H;
    fn HeapFree(h: H, f: u32, p: H) -> i32;
    fn GetCurrentProcess() -> H;
    fn SetProcessWorkingSetSize(p: H, min: usize, max: usize) -> i32;
}
#[link(name = "user32")]
extern "system" {
    fn SetProcessDPIAware() -> i32;
    fn RegisterClassExW(c: *const WndClass) -> u16;
    fn CreateWindowExW(ex: u32, cls: *const u16, name: *const u16, style: u32, x: i32, y: i32,
                       w: i32, h: i32, parent: H, menu: H, inst: H, param: H) -> H;
    fn DefWindowProcW(h: H, m: u32, w: usize, l: isize) -> isize;
    fn GetMessageW(m: *mut Msg, h: H, a: u32, b: u32) -> i32;
    fn DispatchMessageW(m: *const Msg) -> isize;
    fn PostQuitMessage(c: i32);
    fn PostMessageW(h: H, m: u32, w: usize, l: isize) -> i32;
    fn FindWindowW(c: *const u16, n: *const u16) -> H;
    fn ShowWindow(h: H, c: i32) -> i32;
    fn SetWindowPos(h: H, after: H, x: i32, y: i32, w: i32, hh: i32, f: u32) -> i32;
    fn SetForegroundWindow(h: H) -> i32;
    fn AllowSetForegroundWindow(pid: u32) -> i32;
    fn SetWindowRgn(h: H, rgn: H, redraw: i32) -> i32;
    fn InvalidateRect(h: H, r: *const Rect, erase: i32) -> i32;
    fn BeginPaint(h: H, ps: *mut Paint) -> H;
    fn EndPaint(h: H, ps: *const Paint) -> i32;
    fn GetDC(h: H) -> H;
    fn ReleaseDC(h: H, dc: H) -> i32;
    fn FillRect(dc: H, r: *const Rect, b: H) -> i32;
    fn DrawTextW(dc: H, s: *const u16, n: i32, r: *mut Rect, f: u32) -> i32;
    fn DrawIconEx(dc: H, x: i32, y: i32, i: H, w: i32, h: i32, step: u32, b: H, f: u32) -> i32;
    fn DestroyIcon(i: H) -> i32;
    fn LoadImageW(i: H, n: *const u16, t: u32, w: i32, h: i32, f: u32) -> H;
    fn LoadCursorW(i: H, n: *const u16) -> H;
    fn SetTimer(h: H, id: usize, ms: u32, f: H) -> usize;
    fn KillTimer(h: H, id: usize) -> i32;
    fn SetCapture(h: H) -> H;
    fn ReleaseCapture() -> i32;
    fn TrackMouseEvent(t: *mut Tme) -> i32;
    fn ScreenToClient(h: H, p: *mut Pt) -> i32;
    fn GetCursorPos(p: *mut Pt) -> i32;
    fn GetSystemMetrics(i: i32) -> i32;
    fn SystemParametersInfoW(a: u32, b: u32, p: H, f: u32) -> i32;
    fn RegisterWindowMessageW(s: *const u16) -> u32;
    fn CreatePopupMenu() -> H;
    fn AppendMenuW(m: H, f: u32, id: usize, s: *const u16) -> i32;
    fn TrackPopupMenu(m: H, f: u32, x: i32, y: i32, r: i32, h: H, rc: *const Rect) -> i32;
    fn DestroyMenu(m: H) -> i32;
}
#[link(name = "gdi32")]
extern "system" {
    fn CreateCompatibleDC(dc: H) -> H;
    fn CreateDIBSection(dc: H, bmi: *const Bih, usage: u32, bits: *mut H, section: H, offset: u32) -> H;
    fn SelectObject(dc: H, o: H) -> H;
    fn DeleteObject(o: H) -> i32;
    fn DeleteDC(dc: H) -> i32;
    fn BitBlt(d: H, x: i32, y: i32, w: i32, h: i32, s: H, sx: i32, sy: i32, op: u32) -> i32;
    fn CreateSolidBrush(c: u32) -> H;
    fn CreateFontW(h: i32, w: i32, esc: i32, ori: i32, weight: i32, it: u32, un: u32, st: u32,
                   cs: u32, op: u32, cp: u32, q: u32, pf: u32, face: *const u16) -> H;
    fn SetTextColor(dc: H, c: u32) -> u32;
    fn SetBkMode(dc: H, m: i32) -> i32;
    fn CreateRoundRectRgn(a: i32, b: i32, c: i32, d: i32, w: i32, h: i32) -> H;
    fn GetDeviceCaps(dc: H, i: i32) -> i32;
}
#[link(name = "shell32")]
extern "system" {
    fn Shell_NotifyIconW(m: u32, d: *mut Nid) -> i32;
    fn SHAppBarMessage(m: u32, d: *mut AppBar) -> usize;
    fn ExtractIconExW(f: *const u16, i: i32, large: *mut H, small: *mut H, n: u32) -> u32;
}
#[link(name = "ole32")]
extern "system" {
    fn CoInitializeEx(r: H, f: u32) -> i32;
    fn CoCreateInstance(c: *const Guid, outer: H, ctx: u32, iid: *const Guid, p: *mut H) -> i32;
    fn CoTaskMemFree(p: H);
}
#[link(name = "advapi32")]
extern "system" {
    fn RegOpenKeyExW(k: H, s: *const u16, o: u32, sam: u32, r: *mut H) -> i32;
    fn RegQueryValueExW(k: H, n: *const u16, r: *mut u32, t: *mut u32, d: *mut u8, c: *mut u32) -> i32;
    fn RegSetValueExW(k: H, n: *const u16, r: u32, t: u32, d: *const u8, c: u32) -> i32;
    fn RegDeleteValueW(k: H, n: *const u16) -> i32;
    fn RegCloseKey(k: H) -> i32;
}
#[link(name = "version")]
extern "system" {
    fn GetFileVersionInfoSizeW(f: *const u16, h: *mut u32) -> u32;
    fn GetFileVersionInfoW(f: *const u16, h: u32, n: u32, d: H) -> i32;
    fn VerQueryValueW(b: H, s: *const u16, p: *mut H, n: *mut u32) -> i32;
}
#[link(name = "gdiplus")]
extern "system" {
    fn GdiplusStartup(token: *mut usize, input: *const GpInput, output: H) -> i32;
    fn GdipCreateFromHDC(dc: H, g: *mut H) -> i32;
    fn GdipDeleteGraphics(g: H) -> i32;
    fn GdipSetSmoothingMode(g: H, m: i32) -> i32;
    fn GdipCreateSolidFill(c: u32, b: *mut H) -> i32;
    fn GdipSetSolidFillColor(b: H, c: u32) -> i32;
    fn GdipCreateLineBrush(a: *const PF, b: *const PF, c1: u32, c2: u32, wrap: i32, o: *mut H) -> i32;
    fn GdipDeleteBrush(b: H) -> i32;
    fn GdipCreatePen1(c: u32, w: F, unit: i32, p: *mut H) -> i32;
    fn GdipSetPenStartCap(p: H, cap: i32) -> i32;
    fn GdipSetPenEndCap(p: H, cap: i32) -> i32;
    fn GdipSetPenColor(p: H, c: u32) -> i32;
    fn GdipSetPenWidth(p: H, w: F) -> i32;
    fn GdipDeletePen(p: H) -> i32;
    fn GdipFillEllipse(g: H, b: H, x: F, y: F, w: F, h: F) -> i32;
    fn GdipFillPolygon(g: H, b: H, p: *const PF, n: i32, mode: i32) -> i32;
    fn GdipDrawLine(g: H, p: H, x1: F, y1: F, x2: F, y2: F) -> i32;
    fn GdipDrawArc(g: H, p: H, x: F, y: F, w: F, h: F, start: F, sweep: F) -> i32;
    fn GdipDrawCurve(g: H, p: H, pts: *const PF, n: i32) -> i32;
    fn GdipCreatePath(mode: i32, p: *mut H) -> i32;
    fn GdipAddPathArc(p: H, x: F, y: F, w: F, h: F, start: F, sweep: F) -> i32;
    fn GdipClosePathFigure(p: H) -> i32;
    fn GdipFillPath(g: H, b: H, p: H) -> i32;
    fn GdipDrawPath(g: H, pen: H, p: H) -> i32;
    fn GdipDeletePath(p: H) -> i32;
    fn GdipResetPath(p: H) -> i32;
}

/// Null-terminated UTF-16 literal (ASCII only), stored once in the binary.
macro_rules! w {
    ($s:literal) => {{
        const S: &str = concat!($s, "\0");
        static W: [u16; S.len()] = {
            let b = S.as_bytes();
            let mut o = [0u16; S.len()];
            let mut i = 0;
            while i < b.len() { o[i] = b[i] as u16; i += 1; }
            o
        };
        W.as_ptr()
    }};
}

/// Calls COM method number `i` on interface pointer `o`: `com!(o, i, arg => Type, ...)`.
macro_rules! com {
    ($o:expr, $i:expr $(, $a:expr => $t:ty)*) => {{
        let o: H = $o;
        let f: unsafe extern "system" fn(H $(, $t)*) -> i32 = transmute(*(*(o as *const *const usize)).add($i));
        f(o $(, $a)*)
    }};
}

unsafe fn release(o: H) {
    if !o.is_null() {
        com!(o, 2);
    }
}

// ---------------------------------------------------------------------------------------------
// Constants
// ---------------------------------------------------------------------------------------------

const CLSID_MMDE: Guid = Guid(0xBCDE0395, 0xE52F, 0x467C, [0x8E, 0x3D, 0xC4, 0x57, 0x92, 0x91, 0x69, 0x2E]);
const IID_MMDE: Guid = Guid(0xA95664D2, 0x9614, 0x4F35, [0xA7, 0x46, 0xDE, 0x8D, 0xB6, 0x36, 0x17, 0xE6]);
const IID_ASM2: Guid = Guid(0x77AA99A0, 0x1BD6, 0x484F, [0x8B, 0xC7, 0x2C, 0x65, 0x4C, 0x9A, 0x9B, 0x6F]);
const IID_EPV: Guid = Guid(0x5CDF2C82, 0x841E, 0x4546, [0x97, 0x22, 0x0C, 0xF7, 0x40, 0x78, 0x22, 0x9A]);
const IID_ASC2: Guid = Guid(0xBFB7FF88, 0x7239, 0x4FC9, [0x8F, 0xA2, 0x07, 0xC9, 0x50, 0xBE, 0x9C, 0x6D]);
const IID_SAV: Guid = Guid(0x87CE5498, 0x68D6, 0x44E5, [0x92, 0x15, 0x6D, 0xA4, 0x7E, 0xF8, 0x83, 0xD8]);
const IID_AMI: Guid = Guid(0xC02216F6, 0x8C67, 0x4B5B, [0x9D, 0x00, 0xD0, 0x08, 0xE7, 0x3E, 0x00, 0x64]);
const IID_ASN: Guid = Guid(0x641DD20B, 0x4D41, 0x49CC, [0xAB, 0xA3, 0x17, 0x4B, 0x94, 0x77, 0xBB, 0x08]);
const IID_UNK: Guid = Guid(0, 0, 0, [0xC0, 0, 0, 0, 0, 0, 0, 0x46]);

const WM_ACTIVATE: u32 = 0x0006;
const WM_PAINT: u32 = 0x000F;
const WM_CLOSE: u32 = 0x0010;
const WM_ERASEBKGND: u32 = 0x0014;
const WM_KEYDOWN: u32 = 0x0100;
const WM_TIMER: u32 = 0x0113;
const WM_MOUSEMOVE: u32 = 0x0200;
const WM_LBUTTONDOWN: u32 = 0x0201;
const WM_LBUTTONUP: u32 = 0x0202;
const WM_RBUTTONUP: u32 = 0x0205;
const WM_MOUSEWHEEL: u32 = 0x020A;
const WM_CAPTURECHANGED: u32 = 0x0215;
const WM_MOUSELEAVE: u32 = 0x02A3;
const WM_REFRESH: u32 = 0x8001; // a new audio session appeared
const WM_TRAY: u32 = 0x8002; // tray icon mouse events
const WM_SHOWME: u32 = 0x8003; // sent by a second copy of the app

const T_REFRESH: usize = 1;
const T_FRAME: usize = 2; // ~60 fps while the panel is open: blob springs + level meters
const T_BLINK: usize = 3;
const T_UNBLINK: usize = 4;
const T_HAPPY: usize = 5;

// Layout, in 96-DPI pixels.
const WIDTH: i32 = 320;
const HEAD: i32 = 62;
const ROWH: i32 = 50;
const APPS_Y: i32 = HEAD + ROWH + 9;
const SL_X: i32 = 46;
const SL_END: i32 = WIDTH - 62;
const MUTE_X: i32 = WIDTH - 32;
const BLOB: Rect = Rect { l: 6, t: 2, r: 66, b: 62 };

// Colors. GDI+ takes 0xAARRGGBB, GDI text takes 0x00BBGGRR.
const BG: u32 = 0x002F_292A;
const TEXT: u32 = 0x00F3_EDEE;
const DIM: u32 = 0x00AA_9A9D;
const C_BORDER: u32 = 0xFF3E_3C46;
const C_DIVIDER: u32 = 0xFF38_363F;
const C_TRACK: u32 = 0xFF48_4652;
const C_ACCENT: u32 = 0xFFAA_8CFF;
const C_MUTED: u32 = 0xFF6E_6B78;
const C_THUMB: u32 = 0xFFF4_F1FF;
const C_LEVEL: u32 = 0xFFE6_DCFF; // live sound level, glowing inside the slider fill
const C_HOVER: u32 = 0xFF3A_3842;
const C_GLYPH: u32 = 0xFFD8_D5E2;
const C_RED: u32 = 0xFFFF_7A8A;
const C_BODY_TOP: u32 = 0xFFCD_BBFF;
const C_BODY_BOT: u32 = 0xFF8B_68F2;
const C_BLUSH: u32 = 0xA0FF_8FBF;
const C_INK: u32 = 0xFF2B_2240;
const C_BAND: u32 = 0xFFF3_F1F8;
const C_CUP: u32 = 0xFFFA_F9FD;
const C_CUSHION: u32 = 0xFFC8_C1DA;

// The blob, in a 100x100 design box. Its feet rest at (50, 91).
const BODY: [[PF; 4]; 4] = [
    [p(16.0, 74.0), p(14.0, 46.0), p(31.0, 32.0), p(50.0, 32.0)],
    [p(50.0, 32.0), p(69.0, 32.0), p(86.0, 46.0), p(84.0, 74.0)],
    [p(84.0, 74.0), p(83.0, 88.0), p(69.0, 91.0), p(50.0, 91.0)],
    [p(50.0, 91.0), p(31.0, 91.0), p(17.0, 88.0), p(16.0, 74.0)],
];
const BAND: [PF; 9] = [
    p(11.36, 51.65), p(16.74, 39.78), p(25.65, 30.27), p(37.14, 24.12), p(50.0, 22.0),
    p(62.86, 24.12), p(74.35, 30.27), p(83.26, 39.78), p(88.64, 51.65),
];
const OUTLINE: usize = 48;
/// The same curves as points, worked out once by the compiler. Only these move when he wiggles.
const SILHOUETTE: [PF; OUTLINE] = {
    let mut o = [p(0.0, 0.0); OUTLINE];
    let mut i = 0;
    while i < OUTLINE {
        let c = BODY[i / (OUTLINE / 4)];
        let t = (i % (OUTLINE / 4)) as F / (OUTLINE / 4) as F;
        let v = 1.0 - t;
        let (a, b, d, e) = (v * v * v, 3.0 * v * v * t, 3.0 * v * t * t, t * t * t);
        o[i] = p(a * c[0].x + b * c[1].x + d * c[2].x + e * c[3].x, a * c[0].y + b * c[1].y + d * c[2].y + e * c[3].y);
        i += 1;
    }
    o
};

const MAXR: usize = 13; // master + 12 apps
const MAXV: usize = 8; // audio sessions grouped under one app
const NONE: usize = usize::MAX;
const ALL: u32 = u32::MAX;
const MASCOT: u32 = 1;

const fn p(x: F, y: F) -> PF { PF { x, y } }
const fn bit(row: usize) -> u32 { 2 << row }
fn clampf(v: F, lo: F, hi: F) -> F { if v < lo { lo } else if v > hi { hi } else { v } }
fn fabs(v: F) -> F { if v < 0.0 { -v } else { v } }
fn pct(f: F) -> u32 { (clampf(f, 0.0, 1.0) * 100.0 + 0.5) as u32 }

// ---------------------------------------------------------------------------------------------
// State
// ---------------------------------------------------------------------------------------------

#[derive(Clone, Copy)]
struct Row {
    key: [u16; 260], // exe path, "*" for system sounds, "#pid" if the path is unreadable
    name: [u16; 48],
    icon: H,
    v: [H; MAXV], // ISimpleAudioVolume of each session of this app
    m: [H; MAXV], // IAudioMeterInformation of each session (may be null)
    nv: usize,
    lvl: F,   // displayed sound level 0..1 (jumps up, falls smoothly)
    lpx: i32, // that level in pixels, as last drawn
    vol: u32,
    mute: bool,
    sys: bool,
}
const ROW0: Row = unsafe { zeroed() };

#[derive(Clone, Copy)]
struct Anim { s: F, vs: F, w: F, vw: F, on: bool } // s: stretch, w: lean

struct App {
    hwnd: H, inst: H, dpi: i32, w: i32, h: i32, visible: bool, hidden_at: i64,
    font: H, font_title: H, font_small: H, bg: H, icon: H, icon_px: i32, taskbar_msg: u32,
    dc: H, bmp: H, bw: i32, bh: i32, dirty: u32, tdirty: u32, gdip: bool, tools: Tools, freq: i64, last: i64, fast: bool,
    enumr: H, mgr: H, epv: H, meter: H, dev: [u16; 128], registered: bool, need_reg: bool,
    rows: [Row; MAXR], nr: usize, snap: [Row; MAXR],
    drag: usize, hov: usize, zone: u8, tracking: bool, wheel: i32,
    anim: Anim, eye: (i32, i32), blink: bool, happy: bool, rng: u32,
}
static mut G: App = unsafe { zeroed() };
static HWND: AtomicPtr<c_void> = AtomicPtr::new(null_mut());

fn app() -> &'static mut App { unsafe { &mut *addr_of_mut!(G) } }

// IAudioSessionNotification: tells us when an app starts using audio. Called on a COM thread,
// so it only posts a message to the UI thread.
// The object is a pointer to its list of functions, which follows right behind it. It is filled in
// at start, because a ready-made one needs a section of its own in the exe.
static mut NOTIFY: [usize; 5] = [0; 5];

unsafe fn make_notify() {
    let n = addr_of_mut!(NOTIFY);
    let list = [n_qi as *const (), n_ref as *const (), n_ref as *const (), n_created as *const ()];
    (*n)[0] = n as usize + size_of::<usize>();
    for i in 0..list.len() { (*n)[i + 1] = list[i] as usize; }
}
unsafe extern "system" fn n_qi(this: H, iid: *const Guid, out: *mut H) -> i32 {
    if *iid == IID_UNK || *iid == IID_ASN {
        *out = this;
        0
    } else {
        *out = null_mut();
        0x8000_4002u32 as i32 // E_NOINTERFACE
    }
}
unsafe extern "system" fn n_ref(_: H) -> u32 { 1 } // static object: no ref counting needed
unsafe extern "system" fn n_created(_: H, _: H) -> i32 {
    PostMessageW(HWND.load(Ordering::Relaxed), WM_REFRESH, 0, 0);
    0
}
fn notify_ptr() -> H { addr_of_mut!(NOTIFY) as H }

// ---------------------------------------------------------------------------------------------
// Small helpers
// ---------------------------------------------------------------------------------------------

fn wlen(s: &[u16]) -> usize { s.iter().position(|&c| c == 0).unwrap_or(s.len()) }
/// Length of a null-terminated string we did not allocate.
unsafe fn zlen(mut p: *const u16) -> usize {
    let mut n = 0;
    while *p != 0 {
        p = p.add(1);
        n += 1;
    }
    n
}
fn weq(a: &[u16], b: &[u16]) -> bool { a[..wlen(a)] == b[..wlen(b)] }
fn lower(c: u16) -> u16 { if (b'A' as u16..=b'Z' as u16).contains(&c) { c + 32 } else { c } }

/// Appends ASCII `s` to the null-terminated string in `d`, returns the new length.
fn cat(d: &mut [u16], s: &[u8]) -> usize {
    let mut n = wlen(d);
    for &c in s {
        if n + 1 >= d.len() { break; }
        d[n] = c as u16;
        n += 1;
    }
    d[n] = 0;
    n
}
fn cat_num(d: &mut [u16], mut v: u32, hex_digits: usize) -> usize {
    let mut t = [0u8; 10];
    let mut i = t.len();
    loop {
        i -= 1;
        let r = if hex_digits > 0 { v % 16 } else { v % 10 } as u8;
        t[i] = if r < 10 { b'0' + r } else { b'a' + r - 10 };
        v = if hex_digits > 0 { v / 16 } else { v / 10 };
        if (hex_digits == 0 && v == 0) || (hex_digits > 0 && t.len() - i == hex_digits) { break; }
    }
    cat(d, &t[i..])
}

unsafe fn now() -> i64 {
    let mut c = 0;
    QueryPerformanceCounter(&mut c);
    c
}

/// One brush, pen and path for every shape. They live as long as the panel is open.
struct Tools { b: H, p: H, path: H }

impl Tools {
    unsafe fn new() -> Tools {
        let mut t: Tools = zeroed();
        GdipCreateSolidFill(0, &mut t.b);
        GdipCreatePen1(0, 1.0, 0, &mut t.p);
        GdipSetPenStartCap(t.p, 2); // round
        GdipSetPenEndCap(t.p, 2);
        GdipCreatePath(0, &mut t.path);
        t
    }
    unsafe fn free(&mut self) {
        GdipDeleteBrush(self.b);
        GdipDeletePen(self.p);
        GdipDeletePath(self.path);
        *self = zeroed();
    }
}

/// GDI+ drawing on one surface, anti-aliased.
struct Gx<'a> { g: H, t: &'a Tools }

impl<'a> Gx<'a> {
    unsafe fn new(dc: H, t: &'a Tools) -> Self {
        let mut g = null_mut();
        GdipCreateFromHDC(dc, &mut g);
        GdipSetSmoothingMode(g, 4); // anti-alias
        Gx { g, t }
    }
    unsafe fn brush(&self, c: u32) -> H {
        GdipSetSolidFillColor(self.t.b, c);
        self.t.b
    }
    unsafe fn pen(&self, c: u32, w: F) -> H {
        GdipSetPenColor(self.t.p, c);
        GdipSetPenWidth(self.t.p, w);
        self.t.p
    }
    unsafe fn ellipse(&self, c: u32, x: F, y: F, rx: F, ry: F) {
        GdipFillEllipse(self.g, self.brush(c), x - rx, y - ry, 2.0 * rx, 2.0 * ry);
    }
    unsafe fn line(&self, c: u32, w: F, x1: F, y1: F, x2: F, y2: F) {
        GdipDrawLine(self.g, self.pen(c, w), x1, y1, x2, y2);
    }
    unsafe fn arc(&self, c: u32, w: F, x: F, y: F, rx: F, ry: F, start: F, sweep: F) {
        GdipDrawArc(self.g, self.pen(c, w), x - rx, y - ry, 2.0 * rx, 2.0 * ry, start, sweep);
    }
    unsafe fn round_rect(&self, c: u32, l: F, t: F, r: F, b: F, rad: F, stroke: bool) {
        let path = self.t.path;
        GdipResetPath(path);
        let d = rad * 2.0;
        GdipAddPathArc(path, l, t, d, d, 180.0, 90.0);
        GdipAddPathArc(path, r - d, t, d, d, 270.0, 90.0);
        GdipAddPathArc(path, r - d, b - d, d, d, 0.0, 90.0);
        GdipAddPathArc(path, l, b - d, d, d, 90.0, 90.0);
        GdipClosePathFigure(path);
        if stroke {
            GdipDrawPath(self.g, self.pen(c, 1.0), path);
        } else {
            GdipFillPath(self.g, self.brush(c), path);
        }
    }
    /// Speaker glyph with 0-2 sound waves, or a red x when muted.
    unsafe fn speaker(&self, cx: F, cy: F, u: F, vol: u32, muted: bool, c: u32) {
        let x = cx - 3.0 * u;
        let pts = [
            p(x - 5.0 * u, cy - 2.5 * u), p(x - 2.0 * u, cy - 2.5 * u), p(x + 2.0 * u, cy - 6.0 * u),
            p(x + 2.0 * u, cy + 6.0 * u), p(x - 2.0 * u, cy + 2.5 * u), p(x - 5.0 * u, cy + 2.5 * u),
        ];
        GdipFillPolygon(self.g, self.brush(c), pts.as_ptr(), pts.len() as i32, 0);
        if muted {
            self.line(C_RED, 1.6 * u, x + 5.0 * u, cy - 3.0 * u, x + 10.0 * u, cy + 3.0 * u);
            self.line(C_RED, 1.6 * u, x + 10.0 * u, cy - 3.0 * u, x + 5.0 * u, cy + 3.0 * u);
        } else {
            if vol > 0 { self.arc(c, 1.6 * u, x + 2.0 * u, cy, 4.0 * u, 4.0 * u, -50.0, 100.0); }
            if vol > 50 { self.arc(c, 1.6 * u, x + 2.0 * u, cy, 7.5 * u, 7.5 * u, -50.0, 100.0); }
        }
    }
}

impl Drop for Gx<'_> {
    fn drop(&mut self) {
        unsafe { GdipDeleteGraphics(self.g); }
    }
}

unsafe fn text(dc: H, s: *const u16, r: Rect, font: H, color: u32, flags: u32) {
    let mut r = r;
    SelectObject(dc, font);
    SetTextColor(dc, color);
    // DT_SINGLELINE | DT_VCENTER | DT_NOPREFIX | DT_END_ELLIPSIS
    DrawTextW(dc, s, -1, &mut r, flags | 0x20 | 0x4 | 0x800 | 0x8000);
}

/// Friendly app name: the exe's "File description", else its file name without ".exe".
unsafe fn app_name(path: &[u16], out: &mut [u16; 48]) {
    out[0] = 0;
    let mut zero = 0u32;
    let size = GetFileVersionInfoSizeW(path.as_ptr(), &mut zero);
    let heap = GetProcessHeap();
    let buf = if size > 0 { HeapAlloc(heap, 0, size as usize) } else { null_mut() };
    if !buf.is_null() {
        if GetFileVersionInfoW(path.as_ptr(), 0, size, buf) != 0 {
            let mut v: H = null_mut();
            let mut len = 0u32;
            let lang = if VerQueryValueW(buf, w!("\\VarFileInfo\\Translation"), &mut v, &mut len) != 0 && len >= 4 {
                *(v as *const u32)
            } else {
                0x04B0_0409 // US English, Unicode
            };
            let mut q = [0u16; 48];
            cat(&mut q, b"\\StringFileInfo\\");
            cat_num(&mut q, lang & 0xFFFF, 4);
            cat_num(&mut q, lang >> 16, 4);
            cat(&mut q, b"\\FileDescription");
            if VerQueryValueW(buf, q.as_ptr(), &mut v, &mut len) != 0 && len > 1 {
                let s = core::slice::from_raw_parts(v as *const u16, len as usize);
                let mut n = 0;
                for &c in s.iter().take_while(|&&c| c != 0).take(out.len() - 1) {
                    out[n] = c;
                    n += 1;
                }
                while n > 0 && out[n - 1] == b' ' as u16 { n -= 1; }
                out[n] = 0;
            }
        }
        HeapFree(heap, 0, buf);
    }
    if out[0] == 0 {
        let n = wlen(path);
        let start = path[..n].iter().rposition(|&c| c == b'\\' as u16).map_or(0, |i| i + 1);
        let mut end = n;
        if end - start > 4 && path[end - 4..end].iter().map(|&c| lower(c)).eq(".exe".bytes().map(|c| c as u16)) {
            end -= 4;
        }
        let m = (end - start).min(out.len() - 1);
        out[..m].copy_from_slice(&path[start..start + m]);
        out[m] = 0;
        if (b'a' as u16..=b'z' as u16).contains(&out[0]) { out[0] -= 32; }
    }
}

/// Sort order: by name, case-insensitive, with "System sounds" last.
fn before(a: &Row, b: &Row) -> bool {
    if a.sys != b.sys { return b.sys; }
    for (x, y) in a.name.iter().zip(b.name.iter()) {
        let (x, y) = (lower(*x), lower(*y));
        if x != y { return x < y; }
        if x == 0 { break; }
    }
    false
}

// ---------------------------------------------------------------------------------------------
// The app
// ---------------------------------------------------------------------------------------------

impl App {
    fn s(&self, v: i32) -> i32 { v * self.dpi / 96 }
    fn u(&self) -> F { self.dpi as F / 96.0 }
    fn row_y(&self, i: usize) -> i32 {
        if i == 0 { self.s(HEAD) } else { self.s(APPS_Y + (i as i32 - 1) * ROWH) }
    }
    fn blob_rect(&self) -> Rect {
        Rect { l: self.s(BLOB.l), t: self.s(BLOB.t), r: self.s(BLOB.r), b: self.s(BLOB.b) }
    }
    fn part_rect(&self, part: usize) -> Rect {
        if part == 0 { return self.blob_rect(); }
        let y = self.row_y(part - 1);
        Rect { l: self.s(4), t: y, r: self.w - self.s(4), b: y + self.s(ROWH) }
    }
    /// Just the slider of row i: all a level-meter update repaints.
    fn track_rect(&self, i: usize) -> Rect {
        let ty = self.row_y(i) + self.s(35);
        Rect { l: self.s(SL_X - 10), t: ty - self.s(9), r: self.s(SL_END + 10), b: ty + self.s(9) }
    }
    fn sleeping(&self) -> bool { self.rows[0].mute }
    fn rand(&mut self) -> u32 {
        self.rng ^= self.rng << 13;
        self.rng ^= self.rng >> 17;
        self.rng ^= self.rng << 5;
        self.rng
    }

    /// Marks parts for redraw. Bit 0 is the blob, bit i+1 is row i.
    unsafe fn dirty(&mut self, mask: u32) {
        self.dirty |= mask;
        if !self.visible { return; }
        if mask == ALL {
            InvalidateRect(self.hwnd, null(), 0);
            return;
        }
        for part in 0..=self.nr {
            if mask & (1 << part) != 0 {
                let r = self.part_rect(part);
                InvalidateRect(self.hwnd, &r, 0);
            }
        }
    }

    // ----- audio -----

    unsafe fn device(&mut self) {
        if self.enumr.is_null()
            && CoCreateInstance(&CLSID_MMDE, null_mut(), 23, &IID_MMDE, &mut self.enumr) != 0
        {
            return;
        }
        let mut dev = null_mut();
        if com!(self.enumr, 4, 0u32 => u32, 1u32 => u32, &mut dev => *mut H) != 0 {
            self.drop_device();
            return;
        }
        let mut id: *mut u16 = null_mut();
        if com!(dev, 5, &mut id => *mut *mut u16) == 0 {
            let id_s = core::slice::from_raw_parts(id, zlen(id) + 1);
            if !weq(id_s, &self.dev) {
                // Default output changed (or first run): reconnect to the new device.
                self.drop_device();
                let n = id_s.len().min(self.dev.len());
                self.dev[..n].copy_from_slice(&id_s[..n]);
                self.dev[127] = 0;
                com!(dev, 3, &IID_ASM2 => *const Guid, 23u32 => u32, null_mut() => H, &mut self.mgr => *mut H);
                com!(dev, 3, &IID_EPV => *const Guid, 23u32 => u32, null_mut() => H, &mut self.epv => *mut H);
                com!(dev, 3, &IID_AMI => *const Guid, 23u32 => u32, null_mut() => H, &mut self.meter => *mut H);
                self.need_reg = !self.mgr.is_null();
            }
            CoTaskMemFree(id as H);
        }
        release(dev);
    }

    unsafe fn drop_device(&mut self) {
        if self.registered {
            com!(self.mgr, 7, notify_ptr() => H);
            self.registered = false;
        }
        release(self.mgr);
        release(self.epv);
        release(self.meter);
        self.mgr = null_mut();
        self.epv = null_mut();
        self.meter = null_mut();
        self.dev[0] = 0;
    }

    /// Lists the current audio sessions into `snap`, grouped by app. Returns the app count.
    unsafe fn collect(&mut self) -> usize {
        let mut ns = 0;
        let mut en = null_mut();
        if self.mgr.is_null() || com!(self.mgr, 5, &mut en => *mut H) != 0 { return 0; }
        let mut count = 0i32;
        com!(en, 3, &mut count => *mut i32);
        for i in 0..count {
            let mut ctl = null_mut();
            if com!(en, 4, i => i32, &mut ctl => *mut H) != 0 { continue; }
            let mut c2 = null_mut();
            com!(ctl, 0, &IID_ASC2 => *const Guid, &mut c2 => *mut H);
            release(ctl);
            if c2.is_null() { continue; }
            let mut state = 0i32;
            com!(c2, 3, &mut state => *mut i32);
            if state != 2 {
                // 2 = expired
                let mut key = [0u16; 260];
                let sys = com!(c2, 15) == 0;
                if sys {
                    key[0] = b'*' as u16;
                } else {
                    let mut pid = 0u32;
                    com!(c2, 14, &mut pid => *mut u32);
                    let h = OpenProcess(0x1000, 0, pid); // PROCESS_QUERY_LIMITED_INFORMATION
                    let mut n = 260u32;
                    if h.is_null() || QueryFullProcessImageNameW(h, 0, key.as_mut_ptr(), &mut n) == 0 {
                        key[0] = 0;
                        cat(&mut key, b"#");
                        cat_num(&mut key, pid, 0);
                    }
                    if !h.is_null() { CloseHandle(h); }
                }
                let (mut vol, mut meter) = (null_mut(), null_mut());
                com!(c2, 0, &IID_SAV => *const Guid, &mut vol => *mut H);
                com!(c2, 0, &IID_AMI => *const Guid, &mut meter => *mut H);
                let slot = match (0..ns).find(|&j| weq(&self.snap[j].key, &key)) {
                    Some(j) if self.snap[j].nv < MAXV => Some(j),
                    None if ns < MAXR - 1 => {
                        self.snap[ns] = ROW0;
                        self.snap[ns].key = key;
                        self.snap[ns].sys = sys;
                        ns += 1;
                        Some(ns - 1)
                    }
                    _ => None,
                };
                match slot {
                    Some(j) if !vol.is_null() => {
                        let s = &mut self.snap[j];
                        s.v[s.nv] = vol;
                        s.m[s.nv] = meter;
                        s.nv += 1;
                    }
                    _ => {
                        release(vol);
                        release(meter);
                    }
                }
            }
            release(c2);
        }
        release(en);
        if self.need_reg {
            // Must come after the first GetSessionEnumerator call, or Windows sends nothing.
            self.registered = com!(self.mgr, 6, notify_ptr() => H) == 0;
            self.need_reg = false;
        }
        ns
    }

    /// Syncs the rows with Windows. Cheap: names and icons are looked up once per app.
    unsafe fn refresh(&mut self) {
        if self.drag != NONE { return; }
        self.device();
        let mut mask = 0;

        let (mut vol, mut mute) = if cfg!(feature = "demo") { (self.rows[0].vol, self.rows[0].mute) } else { (0, false) };
        if !self.epv.is_null() {
            let (mut f, mut b) = (0.0 as F, 0i32);
            com!(self.epv, 9, &mut f => *mut F);
            com!(self.epv, 15, &mut b => *mut i32);
            vol = pct(f);
            mute = b != 0;
        }
        if mute != self.rows[0].mute { mask |= MASCOT; }
        if vol != self.rows[0].vol || mute != self.rows[0].mute { mask |= bit(0); }
        self.rows[0].vol = vol;
        self.rows[0].mute = mute;

        let ns = self.collect();
        #[cfg(feature = "demo")]
        let ns = self.demo(ns);
        for i in 0..ns {
            if self.snap[i].nv > 0 {
                let (mut f, mut b) = (0.0 as F, 0i32);
                com!(self.snap[i].v[0], 4, &mut f => *mut F);
                com!(self.snap[i].v[0], 6, &mut b => *mut i32);
                self.snap[i].vol = pct(f);
                self.snap[i].mute = b != 0;
            }
            match (1..self.nr).find(|&j| weq(&self.rows[j].key, &self.snap[i].key)) {
                Some(j) => {
                    self.snap[i].name = self.rows[j].name;
                    self.snap[i].icon = self.rows[j].icon;
                    self.snap[i].lvl = self.rows[j].lvl;
                    self.snap[i].lpx = self.rows[j].lpx;
                }
                None => self.describe(i),
            }
        }
        // Insertion sort: the list is tiny and usually already sorted.
        for i in 1..ns {
            let mut j = i;
            while j > 0 && before(&self.snap[j], &self.snap[j - 1]) {
                self.snap.swap(j, j - 1);
                j -= 1;
            }
        }

        let structural = ns + 1 != self.nr || (0..ns).any(|i| !weq(&self.snap[i].key, &self.rows[i + 1].key));
        for j in 1..self.nr {
            let r = &self.rows[j];
            for k in 0..r.nv {
                release(r.v[k]);
                release(r.m[k]);
            }
            if !r.icon.is_null() && !(0..ns).any(|i| self.snap[i].icon == r.icon) { DestroyIcon(r.icon); }
        }
        for i in 0..ns {
            let (o, n) = (&self.rows[i + 1], &self.snap[i]);
            if o.vol != n.vol || o.mute != n.mute { mask |= bit(i + 1); }
            self.rows[i + 1] = self.snap[i];
        }
        self.nr = ns + 1;

        if structural {
            if self.visible { self.layout(); }
            self.dirty(ALL);
        } else if mask != 0 {
            self.dirty(mask);
        }
    }

    /// Test builds only (`--features demo`): fake apps, for trying the UI without real audio.
    #[cfg(feature = "demo")]
    unsafe fn demo(&mut self, mut ns: usize) -> usize {
        if self.rows[0].vol == 0 && !self.rows[0].mute { self.rows[0].vol = 64; }
        let fake: [(&[u8], u32, bool); 4] = [
            (b"C:\\windows\\notepad.exe", 72, false),
            (b"C:\\windows\\system32\\winemine.exe", 35, true),
            (b"C:\\windows\\regedit.exe", 100, false),
            (b"*", 50, false),
        ];
        for (path, vol, mute) in fake {
            let s = &mut self.snap[ns];
            *s = ROW0;
            cat(&mut s.key, path);
            s.sys = path == b"*";
            s.vol = vol;
            s.mute = mute;
            if let Some(j) = (1..self.nr).find(|&j| weq(&self.rows[j].key, &self.snap[ns].key)) {
                self.snap[ns].vol = self.rows[j].vol;
                self.snap[ns].mute = self.rows[j].mute;
            }
            ns += 1;
        }
        ns
    }

    /// Name and icon for a newly seen app.
    unsafe fn describe(&mut self, i: usize) {
        let s = &mut self.snap[i];
        let mut small = null_mut();
        if s.sys {
            s.name = [0; 48];
            cat(&mut s.name, b"System sounds");
            let mut path = [0u16; 260];
            GetSystemDirectoryW(path.as_mut_ptr(), 240);
            cat(&mut path, b"\\SndVol.exe");
            ExtractIconExW(path.as_ptr(), 0, null_mut(), &mut small, 1);
        } else if s.key[0] == b'#' as u16 {
            s.name = [0; 48];
            cat(&mut s.name, b"App ");
            for &c in &s.key[1..wlen(&s.key)] { cat(&mut s.name, &[c as u8]); }
        } else {
            app_name(&s.key, &mut s.name);
            ExtractIconExW(s.key.as_ptr(), 0, null_mut(), &mut small, 1);
        }
        s.icon = small;
    }

    unsafe fn set_vol(&mut self, i: usize, v: i32) {
        let v = v.clamp(0, 100) as u32;
        let r = &mut self.rows[i];
        if v == r.vol { return; }
        let delta = v as F - r.vol as F;
        let unmute = r.mute && delta > 0.0; // turning it up un-mutes, like Windows does
        r.vol = v;
        r.mute &= !unmute;
        let f = v as F / 100.0;
        if i == 0 {
            if !self.epv.is_null() {
                com!(self.epv, 7, f => F, null() => *const Guid);
                if unmute { com!(self.epv, 14, 0 => i32, null() => *const Guid); }
            }
        } else {
            for &s in &r.v[..r.nv] {
                com!(s, 3, f => F, null() => *const Guid);
                if unmute { com!(s, 5, 0 => i32, null() => *const Guid); }
            }
        }
        self.dirty(bit(i) | if unmute && i == 0 { MASCOT } else { 0 });
        self.kick(fabs(delta) * 0.02, delta * 0.03);
    }

    unsafe fn toggle_mute(&mut self, i: usize) {
        let r = &mut self.rows[i];
        r.mute = !r.mute;
        let m = r.mute as i32;
        if i == 0 {
            if !self.epv.is_null() { com!(self.epv, 14, m => i32, null() => *const Guid); }
        } else {
            for &s in &r.v[..r.nv] { com!(s, 5, m => i32, null() => *const Guid); }
        }
        self.dirty(bit(i) | if i == 0 { MASCOT } else { 0 });
        self.kick(-2.4, 0.0);
    }

    // ----- the blob -----

    unsafe fn kick(&mut self, ds: F, dw: F) {
        let a = &mut self.anim;
        a.vs = clampf(a.vs + ds, -6.0, 6.0);
        a.vw = clampf(a.vw + dw, -5.0, 5.0);
        a.on = true;
        self.pace(true);
    }

    /// Frame timer speed: ~60 fps while something moves, 10 checks a second while all is still.
    unsafe fn pace(&mut self, fast: bool) {
        if fast == self.fast || !self.visible { return; }
        self.fast = fast;
        if fast { self.last = now(); }
        SetTimer(self.hwnd, T_FRAME, if fast { 15 } else { 100 }, null_mut());
    }

    /// One frame (only while the panel is open). Steps the blob's two damped springs
    /// (squash/stretch and lean) with real time, then the level meters. Only what moved is redrawn.
    unsafe fn frame(&mut self) {
        let t = now();
        let dt = clampf((t - self.last) as F / self.freq as F, 0.0, 0.05);
        self.last = t;
        if self.anim.on {
            let a = &mut self.anim;
            let mut left = dt;
            while left > 0.0 {
                let h = if left > 0.008 { 0.008 } else { left };
                left -= h;
                a.vs += (-260.0 * a.s - 9.0 * a.vs) * h;
                a.s = clampf(a.s + a.vs * h, -0.3, 0.3);
                a.vw += (-170.0 * a.w - 6.5 * a.vw) * h;
                a.w = clampf(a.w + a.vw * h, -0.3, 0.3);
            }
            if fabs(a.s) + fabs(a.w) < 0.002 && fabs(a.vs) + fabs(a.vw) < 0.03 {
                *a = Anim { on: false, s: 0.0, vs: 0.0, w: 0.0, vw: 0.0 };
            }
            self.dirty(MASCOT);
        }
        let sound = self.meters(dt);
        self.pace(self.anim.on || sound);
    }

    /// Reads each app's live peak level. Meters jump up instantly and fall back smoothly.
    /// Returns whether any meter is still showing sound.
    unsafe fn meters(&mut self, dt: F) -> bool {
        let width = (self.s(SL_END) - self.s(SL_X)) as F;
        let (mut mask, mut sound) = (0, false);
        for i in 0..self.nr {
            let mut peak: F = 0.0;
            let r = &self.rows[i];
            let list: &[H] = if i == 0 { core::slice::from_ref(&self.meter) } else { &r.m[..r.nv] };
            for &m in list {
                let mut f: F = 0.0;
                if !m.is_null() && com!(m, 3, &mut f => *mut F) == 0 && f > peak { peak = f; }
            }
            #[cfg(feature = "demo")]
            if self.rows[i].nv == 0 && i > 0 {
                // Fake music: a bouncing triangle wave per row, with the odd random kick.
                let ph = ((now() / (self.freq / 1000) / 3) as i32 + i as i32 * 71) % 200;
                peak = (ph - 100).abs() as F / 160.0 + if self.rand() % 9 == 0 { 0.25 } else { 0.0 };
            }
            let r = &mut self.rows[i];
            let fall = r.lvl - dt * 1.6;
            r.lvl = if peak > fall { peak } else { fall.max(0.0) };
            sound |= r.lvl > 0.0;
            let px = if r.mute { 0 } else { (clampf(r.lvl, 0.0, 1.0) * width) as i32 };
            if px != r.lpx {
                r.lpx = px;
                mask |= bit(i);
            }
        }
        if mask != 0 && self.visible {
            self.tdirty |= mask;
            for i in 0..self.nr {
                if mask & bit(i) != 0 {
                    let r = self.track_rect(i);
                    InvalidateRect(self.hwnd, &r, 0);
                }
            }
        }
        sound
    }

    unsafe fn schedule_blink(&mut self) {
        let ms = 2500 + self.rand() % 4500;
        SetTimer(self.hwnd, T_BLINK, ms, null_mut());
    }

    unsafe fn poke(&mut self) {
        let side = if self.rand() & 1 == 0 { 2.2 } else { -2.2 };
        self.kick(3.2, side);
        self.happy = true;
        self.dirty(MASCOT);
        SetTimer(self.hwnd, T_HAPPY, 900, null_mut());
    }

    /// Eyes follow the mouse a little.
    unsafe fn look(&mut self, x: i32, y: i32) {
        let e = if x < 0 {
            (0, 0)
        } else {
            ((x - self.s(36)) * 12 / self.s(140), (y - self.s(46)) * 8 / self.s(90))
        };
        let e = (e.0.clamp(-12, 12), e.1.clamp(-8, 8));
        if e != self.eye {
            self.eye = e;
            if !self.sleeping() { self.dirty(MASCOT); }
        }
    }

    unsafe fn draw_blob(&self, gx: &Gx) {
        let (u, a) = (self.u(), self.anim);
        let k = 0.5 * u; // design units -> pixels
        let r = self.blob_rect();
        let ox = (r.l + r.r) as F * 0.5 - 50.0 * k;
        let oy = r.b as F - 2.0 * u - 91.0 * k;
        // Jelly deformation: stretch around the feet, lean more toward the top.
        let tf = |x: F, y: F| -> PF {
            let h = (91.0 - y) / 60.0;
            p(ox + (50.0 + (x - 50.0) * (1.0 - 0.6 * a.s) + a.w * 40.0 * h * h) * k,
              oy + (91.0 - (91.0 - y) * (1.0 + a.s)) * k)
        };

        let band = BAND.map(|q| tf(q.x, q.y));
        GdipDrawCurve(gx.g, gx.pen(C_BAND, 6.0 * k), band.as_ptr(), band.len() as i32);

        let body = SILHOUETTE.map(|q| tf(q.x, q.y));
        let (top, bot) = (tf(50.0, 30.0), tf(50.0, 93.0));
        let mut grad = null_mut();
        GdipCreateLineBrush(&top, &bot, C_BODY_TOP, C_BODY_BOT, 1, &mut grad);
        GdipFillPolygon(gx.g, grad, body.as_ptr(), body.len() as i32, 0);
        GdipDeleteBrush(grad);

        for cx in [31.0, 69.0] {
            let c = tf(cx, 70.0);
            gx.ellipse(C_BLUSH, c.x, c.y, 5.0 * k, 2.6 * k);
        }
        let (ex, ey) = (self.eye.0 as F * 0.25, self.eye.1 as F * 0.25);
        for cx in [40.0, 60.0] {
            let c = tf(cx + ex, 63.0 + ey);
            if self.happy {
                gx.arc(C_INK, 2.2 * k, c.x, c.y + 2.0 * k, 4.0 * k, 3.5 * k, 200.0, 140.0); // ^ ^
            } else if self.blink || self.sleeping() {
                gx.arc(C_INK, 2.2 * k, c.x, c.y - 1.0 * k, 4.0 * k, 3.0 * k, 20.0, 140.0); // u u
            } else {
                gx.ellipse(C_INK, c.x, c.y, 3.6 * k, 3.6 * k * (1.0 + a.s));
            }
        }
        let c = tf(50.0 + ex * 0.5, 67.0 + ey * 0.5);
        gx.arc(C_INK, 2.4 * k, c.x, c.y, 5.0 * k, 4.0 * k, 25.0, 130.0);

        // Ear cups: a darker cushion peeking out on the side that touches the head.
        for (cx, inner) in [(13.0, 1.0), (87.0, -1.0)] {
            let (a1, b1) = (tf(cx - 7.0, 49.0), tf(cx + 7.0, 73.0));
            gx.round_rect(C_CUSHION, a1.x, a1.y, b1.x, b1.y, 6.0 * k, false);
            let sh = 3.0 * k * inner;
            let (l, r) = if inner > 0.0 { (a1.x, b1.x - sh) } else { (a1.x - sh, b1.x) };
            gx.round_rect(C_CUP, l, a1.y, r, b1.y, 6.0 * k, false);
        }
    }

    // ----- drawing -----

    /// Track, volume fill, live level and thumb.
    unsafe fn slider(&self, gx: &Gx, i: usize) {
        let (u, r) = (self.u(), &self.rows[i]);
        let (x0, x1) = (self.s(SL_X) as F, self.s(SL_END) as F);
        let ty = (self.row_y(i) + self.s(35)) as F;
        let xv = x0 + (x1 - x0) * r.vol as F / 100.0;
        let fill = if r.mute { C_MUTED } else { C_ACCENT };
        gx.line(C_TRACK, 4.0 * u, x0, ty, x1, ty);
        if r.vol > 0 { gx.line(fill, 4.0 * u, x0, ty, xv, ty); }
        if r.lpx > 0 {
            let xl = x0 + r.lpx as F;
            gx.line(C_LEVEL, 4.0 * u, x0, ty, if xl < xv { xl } else { xv }, ty);
        }
        let big = self.drag == i || (self.hov == i && self.zone == 1);
        gx.ellipse(C_THUMB, xv, ty, 7.5 * u, 7.5 * u);
        let dot = (if big { 4.5 } else { 3.2 }) * u;
        gx.ellipse(fill, xv, ty, dot, dot);
    }

    unsafe fn row_shapes(&self, gx: &Gx, i: usize) {
        let (u, r) = (self.u(), &self.rows[i]);
        let y0 = self.row_y(i) as F;
        self.slider(gx, i);

        let (mx, my) = (MUTE_X as F * u, y0 + 25.0 * u);
        if self.hov == i && self.zone == 2 { gx.ellipse(C_HOVER, mx, my, 15.0 * u, 15.0 * u); }
        gx.speaker(mx, my, u, r.vol, r.mute, C_GLYPH);

        if i == 0 {
            // Equalizer bars for the master row.
            for (n, hgt) in [(0.0, 4.0), (1.0, 7.0), (2.0, 5.0)] {
                let x = (20.0 + n * 6.0) * u;
                gx.line(C_ACCENT, 3.0 * u, x, my - hgt * u, x, my + hgt * u);
            }
        } else if r.icon.is_null() {
            gx.ellipse(C_MUTED, 26.0 * u, my, 8.0 * u, 8.0 * u);
        }
    }

    unsafe fn row_text(&self, dc: H, i: usize) {
        let r = &self.rows[i];
        let y0 = self.row_y(i);
        let (x0, x1) = (self.s(SL_X), self.s(SL_END));
        let name: *const u16 = if i > 0 {
            r.name.as_ptr()
        } else if self.epv.is_null() && !cfg!(feature = "demo") {
            w!("No audio device")
        } else {
            w!("Master")
        };
        text(dc, name, Rect { l: x0, t: y0 + self.s(5), r: x1 - self.s(42), b: y0 + self.s(25) }, self.font, TEXT, 0);
        let mut num = [0u16; 8];
        let label: *const u16 = if r.mute {
            w!("muted")
        } else {
            cat_num(&mut num, r.vol, 0);
            num.as_ptr()
        };
        text(dc, label, Rect { l: x1 - self.s(42), t: y0 + self.s(5), r: x1, b: y0 + self.s(25) }, self.font_small, DIM, 2);
        if i > 0 && !r.icon.is_null() {
            let c = self.icon_px;
            DrawIconEx(dc, self.s(26) - c / 2, y0 + self.s(25) - c / 2, r.icon, c, c, 0, null_mut(), 3);
        }
    }

    /// Redraws only the dirty parts into the back buffer: background, then shapes (GDI+),
    /// then text and icons (GDI). WM_PAINT then copies just the changed pixels to the screen.
    unsafe fn render(&mut self) {
        if self.bw != self.w || self.bh != self.h {
            if !self.dc.is_null() {
                DeleteDC(self.dc);
                DeleteObject(self.bmp);
            }
            // A 32-bit DIB: GDI+ draws straight into its memory (fast, and anti-aliased everywhere).
            let bih = Bih { size: size_of::<Bih>() as u32, w: self.w, h: -self.h, planes: 1, bits: 32,
                            compression: 0, image: 0, xppm: 0, yppm: 0, used: 0, important: 0 };
            let mut bits = null_mut();
            self.dc = CreateCompatibleDC(null_mut());
            self.bmp = CreateDIBSection(self.dc, &bih, 0, &mut bits, null_mut(), 0);
            SelectObject(self.dc, self.bmp);
            SetBkMode(self.dc, 1); // transparent text
            self.bw = self.w;
            self.bh = self.h;
            self.dirty = ALL;
        }
        let m = self.dirty;
        let t = self.tdirty & !m; // rows whose level meter moved, and nothing else
        if m == 0 && t == 0 { return; }
        self.dirty = 0;
        self.tdirty = 0;
        let (dc, u) = (self.dc, self.u());
        let parts = |nr: usize| (0..=nr).filter(move |&p| m & (1 << p) != 0);
        let tracks = |nr: usize| (0..nr).filter(move |&i| t & bit(i) != 0);

        if m == ALL {
            FillRect(dc, &Rect { l: 0, t: 0, r: self.w, b: self.h }, self.bg);
        } else {
            for p in parts(self.nr) { FillRect(dc, &self.part_rect(p), self.bg); }
            for i in tracks(self.nr) { FillRect(dc, &self.track_rect(i), self.bg); }
        }
        {
            let gx = Gx::new(dc, &self.tools);
            if m == ALL {
                gx.round_rect(C_BORDER, 0.0, 0.0, (self.w - 1) as F, (self.h - 1) as F, 10.0 * u, true);
                let y = self.s(HEAD + ROWH + 4) as F;
                gx.line(C_DIVIDER, 1.0, 16.0 * u, y, self.w as F - 16.0 * u, y);
            }
            for p in parts(self.nr) {
                if p == 0 { self.draw_blob(&gx) } else { self.row_shapes(&gx, p - 1) }
            }
            for i in tracks(self.nr) { self.slider(&gx, i); }
        } // GDI+ lets go of the surface here, before GDI draws text on it.

        if m == ALL {
            let (x, r) = (self.s(72), self.w - self.s(16));
            text(dc, w!("TinyMix"), Rect { l: x, t: self.s(12), r, b: self.s(32) }, self.font_title, TEXT, 0);
            let mut sub = [0u16; 32];
            let apps = self.nr - 1;
            let s: *const u16 = if apps == 0 {
                w!("Nothing is using sound")
            } else {
                cat_num(&mut sub, apps as u32, 0);
                cat(&mut sub, if apps == 1 { b" app" } else { b" apps" });
                sub.as_ptr()
            };
            text(dc, s, Rect { l: x, t: self.s(32), r, b: self.s(50) }, self.font_small, DIM, 0);
            if apps == 0 {
                let y = self.s(APPS_Y);
                text(dc, w!("Apps show up here when they play sound"),
                     Rect { l: self.s(16), t: y, r, b: y + self.s(40) }, self.font_small, DIM, 1);
            }
        }
        for p in parts(self.nr) {
            if p > 0 { self.row_text(dc, p - 1) }
        }
    }

    // ----- window -----

    /// Sizes the panel for the current rows and puts it in the corner next to the taskbar.
    unsafe fn layout(&mut self) {
        let apps_h = if self.nr > 1 { (self.nr as i32 - 1) * ROWH } else { 40 };
        let (w, h) = (self.s(WIDTH), self.s(APPS_Y + apps_h + 8));
        let resized = w != self.w || h != self.h;
        self.w = w;
        self.h = h;
        let mut wa = Rect { l: 0, t: 0, r: 0, b: 0 };
        SystemParametersInfoW(0x30, 0, &mut wa as *mut Rect as H, 0); // SPI_GETWORKAREA
        let mut ab: AppBar = zeroed();
        ab.size = size_of::<AppBar>() as u32;
        ab.edge = 3; // bottom, if the taskbar can't be found
        SHAppBarMessage(5, &mut ab); // ABM_GETTASKBARPOS
        let m = self.s(10);
        let x = if ab.edge == 0 { wa.l + m } else { wa.r - w - m };
        let y = if ab.edge == 1 { wa.t + m } else { wa.b - h - m };
        // HWND_TOPMOST, SWP_NOACTIVATE
        SetWindowPos(self.hwnd, -1isize as H, x, y, w, h, 0x10);
        if resized {
            let rad = self.s(20);
            SetWindowRgn(self.hwnd, CreateRoundRectRgn(0, 0, w + 1, h + 1, rad, rad), 1);
        }
    }

    unsafe fn show(&mut self) {
        if self.visible {
            SetForegroundWindow(self.hwnd);
            return;
        }
        if !self.gdip {
            let mut token = 0usize;
            let input = GpInput { ver: 1, cb: null_mut(), no_bg_thread: 0, no_codecs: 0 };
            GdiplusStartup(&mut token, &input, null_mut());
            self.gdip = true;
        }
        self.tools = Tools::new();
        self.refresh();
        self.layout();
        self.anim = Anim { s: -0.22, vs: 0.0, w: 0.0, vw: 0.0, on: true };
        self.dirty = ALL;
        self.render(); // fully drawn before it appears: no flash
        self.visible = true;
        ShowWindow(self.hwnd, 5); // SW_SHOW
        SetForegroundWindow(self.hwnd);
        SetTimer(self.hwnd, T_REFRESH, 1000, null_mut());
        self.fast = false;
        self.pace(true);
        let side = if self.rand() & 1 == 0 { 1.2 } else { -1.2 };
        self.kick(0.0, side);
        self.schedule_blink();
    }

    unsafe fn hide(&mut self) {
        if !self.visible { return; }
        self.visible = false;
        self.hidden_at = now();
        self.drag = NONE;
        self.hov = NONE;
        self.zone = 0;
        self.eye = (0, 0);
        self.blink = false;
        self.happy = false;
        self.anim = Anim { s: 0.0, vs: 0.0, w: 0.0, vw: 0.0, on: false };
        for r in &mut self.rows {
            r.lvl = 0.0;
            r.lpx = 0;
        }
        for t in [T_REFRESH, T_FRAME, T_BLINK, T_UNBLINK, T_HAPPY] { KillTimer(self.hwnd, t); }
        ShowWindow(self.hwnd, 0); // SW_HIDE
        // While closed we need almost nothing: drop the drawing tools and the back buffer
        // (rebuilt in ~1 ms on open) and hand the rest of our memory back to Windows.
        self.tools.free();
        if !self.dc.is_null() {
            DeleteDC(self.dc);
            DeleteObject(self.bmp);
            self.dc = null_mut();
            self.bw = 0;
        }
        SetProcessWorkingSetSize(GetCurrentProcess(), usize::MAX, usize::MAX);
    }

    unsafe fn tray(&mut self, op: u32) {
        let mut n: Nid = zeroed();
        n.size = size_of::<Nid>() as u32;
        n.hwnd = self.hwnd;
        n.id = 1;
        n.flags = 7; // NIF_MESSAGE | NIF_ICON | NIF_TIP
        n.cbmsg = WM_TRAY;
        n.icon = self.icon;
        cat(&mut n.tip, b"TinyMix");
        Shell_NotifyIconW(op, &mut n);
    }

    unsafe fn menu(&mut self) {
        let auto = autostart(None);
        let m = CreatePopupMenu();
        AppendMenuW(m, if auto { 8 } else { 0 }, 1, w!("Start with Windows")); // MF_CHECKED
        AppendMenuW(m, 0x800, 0, null()); // MF_SEPARATOR
        AppendMenuW(m, 0, 2, w!("Exit"));
        let mut pt = Pt { x: 0, y: 0 };
        GetCursorPos(&mut pt);
        SetForegroundWindow(self.hwnd);
        // TPM_RETURNCMD | TPM_NONOTIFY | TPM_RIGHTBUTTON | TPM_BOTTOMALIGN
        let cmd = TrackPopupMenu(m, 0x100 | 0x80 | 0x2 | 0x20, pt.x, pt.y, 0, self.hwnd, null());
        PostMessageW(self.hwnd, 0, 0, 0);
        DestroyMenu(m);
        match cmd {
            1 => { autostart(Some(!auto)); }
            2 => PostQuitMessage(0),
            _ => {}
        }
    }

    /// What is under the mouse: (row or NONE, zone). Zones: 1 slider, 2 mute button, 3 blob.
    fn hit(&self, x: i32, y: i32) -> (usize, u8) {
        let b = self.blob_rect();
        if x >= b.l && x < b.r && y >= b.t && y < b.b { return (NONE, 3); }
        for i in 0..self.nr {
            let y0 = self.row_y(i);
            if y < y0 || y >= y0 + self.s(ROWH) { continue; }
            if (x - self.s(MUTE_X)).abs() <= self.s(15) && (y - y0 - self.s(25)).abs() <= self.s(15) {
                return (i, 2);
            }
            if x >= self.s(SL_X - 8) && x <= self.s(SL_END + 8) && y >= y0 + self.s(20) { return (i, 1); }
            return (i, 0);
        }
        (NONE, 0)
    }

    unsafe fn hover(&mut self, x: i32, y: i32) {
        let (row, zone) = if x < 0 { (NONE, 0) } else { self.hit(x, y) };
        if row == self.hov && zone == self.zone { return; }
        if zone == 3 && self.zone != 3 { self.kick(0.9, 0.0); }
        let mut m = 0;
        if self.hov != NONE { m |= bit(self.hov); }
        if row != NONE { m |= bit(row); }
        self.hov = row;
        self.zone = zone;
        self.dirty(m);
    }

    unsafe fn drag_to(&mut self, x: i32) {
        let (x0, x1) = (self.s(SL_X), self.s(SL_END));
        self.set_vol(self.drag, ((x - x0) * 100 + (x1 - x0) / 2).div_euclid(x1 - x0));
    }
}

/// Reads (None) or sets (Some) the "Start with Windows" entry.
unsafe fn autostart(set: Option<bool>) -> bool {
    let mut k = null_mut();
    let hkcu = 0x8000_0001u32 as i32 as isize as H;
    if RegOpenKeyExW(hkcu, w!("Software\\Microsoft\\Windows\\CurrentVersion\\Run"), 0, 3, &mut k) != 0 {
        return false;
    }
    let name = w!("TinyMix");
    let on = match set {
        None => RegQueryValueExW(k, name, null_mut(), null_mut(), null_mut(), null_mut()) == 0,
        Some(true) => {
            let mut cmd = [0u16; 300];
            cmd[0] = b'"' as u16;
            GetModuleFileNameW(null_mut(), cmd[1..].as_mut_ptr(), 280);
            let n = cat(&mut cmd, b"\" /tray");
            RegSetValueExW(k, name, 0, 1, cmd.as_ptr() as *const u8, (n as u32 + 1) * 2) == 0
        }
        Some(false) => {
            RegDeleteValueW(k, name);
            false
        }
    };
    RegCloseKey(k);
    on
}

fn xy(l: isize) -> (i32, i32) { ((l & 0xFFFF) as i16 as i32, ((l >> 16) & 0xFFFF) as i16 as i32) }

unsafe extern "system" fn wndproc(h: H, m: u32, w: usize, l: isize) -> isize {
    let a = app();
    match m {
        WM_PAINT => {
            let mut ps: Paint = zeroed();
            let dc = BeginPaint(h, &mut ps);
            a.render();
            let r = ps.rc;
            BitBlt(dc, r.l, r.t, r.r - r.l, r.b - r.t, a.dc, r.l, r.t, 0x00CC_0020); // SRCCOPY
            EndPaint(h, &ps);
        }
        WM_ERASEBKGND => return 1,
        WM_ACTIVATE => if w & 0xFFFF == 0 { a.hide() }, // lost focus: tuck away like a flyout
        WM_CLOSE => a.hide(),
        WM_KEYDOWN => if w == 0x1B { a.hide() }, // Esc
        WM_TIMER => match w {
            T_REFRESH => a.refresh(),
            T_FRAME => a.frame(),
            T_BLINK => {
                KillTimer(h, T_BLINK);
                if !a.sleeping() && !a.happy {
                    a.blink = true;
                    a.dirty(MASCOT);
                    if a.rand() % 3 == 0 {
                        let side = if a.rand() & 1 == 0 { 0.9 } else { -0.9 };
                        a.kick(0.5, side); // little idle wiggle
                    }
                }
                SetTimer(h, T_UNBLINK, 120, null_mut());
            }
            T_UNBLINK => {
                KillTimer(h, T_UNBLINK);
                a.blink = false;
                a.dirty(MASCOT);
                a.schedule_blink();
            }
            T_HAPPY => {
                KillTimer(h, T_HAPPY);
                a.happy = false;
                a.dirty(MASCOT);
            }
            _ => {}
        },
        WM_MOUSEMOVE => {
            let (x, y) = xy(l);
            if !a.tracking {
                let mut t = Tme { size: size_of::<Tme>() as u32, flags: 2, hwnd: h, hover: 0 }; // TME_LEAVE
                TrackMouseEvent(&mut t);
                a.tracking = true;
            }
            if a.drag != NONE { a.drag_to(x) } else { a.hover(x, y) }
            a.look(x, y);
        }
        WM_MOUSELEAVE => {
            a.tracking = false;
            a.hover(-1, -1);
            a.look(-1, -1);
        }
        WM_LBUTTONDOWN => {
            let (x, y) = xy(l);
            match a.hit(x, y) {
                (r, 1) => {
                    a.drag = r;
                    SetCapture(h);
                    a.drag_to(x);
                    a.dirty(bit(r));
                }
                (r, 2) => a.toggle_mute(r),
                (_, 3) => a.poke(),
                _ => {}
            }
        }
        WM_LBUTTONUP => {
            if a.drag != NONE {
                let r = a.drag;
                a.drag = NONE;
                ReleaseCapture();
                a.dirty(bit(r));
            }
        }
        WM_CAPTURECHANGED => {
            if a.drag != NONE {
                let r = a.drag;
                a.drag = NONE;
                a.dirty(bit(r));
            }
        }
        WM_MOUSEWHEEL => {
            let mut pt = Pt { x: xy(l).0, y: xy(l).1 };
            ScreenToClient(h, &mut pt);
            let (r, _) = a.hit(pt.x, pt.y);
            if r != NONE {
                a.wheel += (w >> 16) as u16 as i16 as i32;
                let steps = a.wheel / 30; // 4% per notch, smooth on touchpads
                a.wheel -= steps * 30;
                a.set_vol(r, a.rows[r].vol as i32 + steps);
            }
        }
        WM_REFRESH => if a.visible { a.refresh() },
        WM_SHOWME => a.show(),
        WM_TRAY => match l as u32 {
            WM_LBUTTONUP => {
                // A click on the icon while open first closes the panel (focus loss), so ignore
                // the click that follows right after.
                if a.visible {
                    a.hide();
                } else if (now() - a.hidden_at) * 3 > a.freq {
                    a.show();
                }
            }
            WM_RBUTTONUP => a.menu(),
            _ => {}
        },
        _ if m == a.taskbar_msg && m != 0 => a.tray(0), // Explorer restarted: re-add the icon
        _ => return DefWindowProcW(h, m, w, l),
    }
    0
}

unsafe fn run() -> u32 {
    let class = w!("TinyMix");
    let other = FindWindowW(class, null());
    if !other.is_null() {
        // Already running: just open that one.
        AllowSetForegroundWindow(u32::MAX);
        PostMessageW(other, WM_SHOWME, 0, 0);
        return 0;
    }
    SetProcessDPIAware();
    CoInitializeEx(null_mut(), 0); // multithreaded: needed for session notifications

    make_notify();

    let a = app();
    a.inst = GetModuleHandleW(null());
    let screen = GetDC(null_mut());
    a.dpi = GetDeviceCaps(screen, 90).max(96); // LOGPIXELSY
    ReleaseDC(null_mut(), screen);
    QueryPerformanceFrequency(&mut a.freq);
    a.rng = (now() as u32) | 1;
    a.drag = NONE;
    a.hov = NONE;
    a.nr = 1;
    a.bg = CreateSolidBrush(BG);
    let face = w!("Segoe UI");
    a.font = CreateFontW(-a.s(13), 0, 0, 0, 400, 0, 0, 0, 1, 0, 0, 5, 0, face);
    a.font_title = CreateFontW(-a.s(15), 0, 0, 0, 600, 0, 0, 0, 1, 0, 0, 5, 0, face);
    a.font_small = CreateFontW(-a.s(12), 0, 0, 0, 400, 0, 0, 0, 1, 0, 0, 5, 0, face);
    a.icon_px = GetSystemMetrics(49); // SM_CXSMICON
    a.icon = LoadImageW(a.inst, 1 as *const u16, 1, a.icon_px, a.icon_px, 0);

    let wc = WndClass {
        size: size_of::<WndClass>() as u32, style: 0, proc_: wndproc, cls_extra: 0, wnd_extra: 0,
        inst: a.inst, icon: a.icon, cursor: LoadCursorW(null_mut(), 32512 as *const u16), bg: null_mut(),
        menu: null(), name: class, icon_sm: a.icon,
    };
    RegisterClassExW(&wc);
    // WS_EX_TOOLWINDOW | WS_EX_TOPMOST, WS_POPUP
    a.hwnd = CreateWindowExW(0x80 | 0x8, class, class, 0x8000_0000, 0, 0, 0, 0,
                             null_mut(), null_mut(), a.inst, null_mut());
    HWND.store(a.hwnd, Ordering::Relaxed);
    a.taskbar_msg = RegisterWindowMessageW(w!("TaskbarCreated"));
    a.tray(0); // NIM_ADD

    let cmd = GetCommandLineW();
    let cmd = core::slice::from_raw_parts(cmd, zlen(cmd));
    if !cmd.windows(5).any(|s| s.iter().map(|&c| lower(c)).eq("/tray".bytes().map(|c| c as u16))) {
        a.show();
    }

    let mut msg: Msg = zeroed();
    while GetMessageW(&mut msg, null_mut(), 0, 0) > 0 {
        DispatchMessageW(&msg);
    }
    app().tray(2); // NIM_DELETE
    0
}

#[no_mangle]
pub extern "C" fn start() -> ! {
    unsafe { ExitProcess(run()) }
}

#[panic_handler]
fn panic(_: &core::panic::PanicInfo) -> ! {
    unsafe { ExitProcess(1) }
}
