//! La fenêtre sans barre de titre : déplacement par le haut, bords, coins ronds, position retenue,
//! et les messages Windows dont le cœur a besoin (veille, branchements, écrans, visibilité).
use crate::core::{Command, Core};
use crate::storage::WindowBounds;
use crate::tray;
use rust_glass::winit::raw_window_handle::*;
use rust_glass::winit::window::Window;
use std::cell::Cell;
use std::sync::atomic::{AtomicIsize, Ordering::Relaxed};
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Dwm::*;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::UI::HiDpi::{GetDpiForMonitor, GetDpiForWindow, MDT_EFFECTIVE_DPI};
use windows::Win32::UI::Shell::{DefSubclassProc, RemoveWindowSubclass, SetWindowSubclass};
use windows::Win32::UI::WindowsAndMessaging::*;

/// Largeur d'un bouton de fenêtre et hauteur de la bande du haut.
pub const BUTTON: f32 = 46.0;
pub const BAR: f32 = 32.0;
/// Taille au premier lancement et taille minimale, en points.
pub const SIZE: (f32, f32) = (1280.0, 820.0);
pub const MIN_SIZE: (f32, f32) = (820.0, 560.0);
/// Bords qui redimensionnent, et bande qui déplace, en points.
const EDGE: f32 = 6.0;
const GRIP: f32 = 30.0;

static WINDOW: AtomicIsize = AtomicIsize::new(0);

struct State {
    core: Core,
    visible: Cell<bool>,
}

/// Prépare la fenêtre encore cachée. `bounds` : position enregistrée.
pub fn install(w: &Window, core: Core, bounds: Option<WindowBounds>) {
    let Ok(handle) = w.window_handle() else { return };
    let RawWindowHandle::Win32(raw) = handle.as_raw() else { return };
    let h = HWND(raw.hwnd.get() as _);
    WINDOW.store(raw.hwnd.get(), Relaxed);
    if let Some(b) = bounds {
        restore(w, h, b);
    }
    let state = Box::into_raw(Box::new(State { core, visible: Cell::new(false) }));
    let corners = DWMWCP_ROUND;
    // SAFETY : la fenêtre existe et appartient à ce fil ; `state` est repris au message WM_NCDESTROY, ou ici en cas d'échec.
    unsafe {
        if !SetWindowSubclass(h, Some(messages), 1, state as usize).as_bool() {
            drop(Box::from_raw(state));
        }
        let _ = DwmSetWindowAttribute(h, DWMWA_WINDOW_CORNER_PREFERENCE, (&raw const corners).cast(), size_of_val(&corners) as u32);
        SendMessageW(h, WM_SETICON, Some(WPARAM(ICON_BIG as usize)), Some(LPARAM(tray::icon(SM_CXICON).0 as isize)));
        SendMessageW(h, WM_SETICON, Some(WPARAM(ICON_SMALL as usize)), Some(LPARAM(tray::icon(SM_CXSMICON).0 as isize)));
        // Recalcule le cadre avec nos messages en place.
        let _ = SetWindowPos(h, None, 0, 0, 0, 0, SWP_FRAMECHANGED | SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE);
    }
}

/// La fenêtre d'Orbit comme parent d'une boîte de dialogue ouverte depuis un autre fil (winit la refuse hors du sien).
pub struct Owner(std::num::NonZeroIsize);

pub fn owner() -> Option<Owner> {
    std::num::NonZeroIsize::new(WINDOW.load(Relaxed)).map(Owner)
}

impl HasWindowHandle for Owner {
    fn window_handle(&self) -> Result<WindowHandle<'_>, HandleError> {
        // SAFETY : la fenêtre vit jusqu'à la fin du programme ; Windows vérifie de toute façon la poignée.
        Ok(unsafe { WindowHandle::borrow_raw(Win32WindowHandle::new(self.0).into()) })
    }
}
impl HasDisplayHandle for Owner {
    fn display_handle(&self) -> Result<DisplayHandle<'_>, HandleError> {
        Ok(DisplayHandle::windows())
    }
}

fn monitor(m: HMONITOR) -> Option<MONITORINFO> {
    let mut i = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
    // SAFETY : la structure porte sa taille.
    unsafe { GetMonitorInfoW(m, &mut i) }.as_bool().then_some(i)
}

fn scale(dpi: u32) -> f64 {
    dpi.max(96) as f64 / 96.0
}

/// Position en pixels de l'écran, taille en points : la taille reste juste si l'échelle de l'écran change.
fn bounds(h: HWND) -> Option<WindowBounds> {
    let mut p = WINDOWPLACEMENT { length: size_of::<WINDOWPLACEMENT>() as u32, ..Default::default() };
    // SAFETY : la structure porte sa taille ; les autres appels ne font que lire la fenêtre.
    unsafe {
        GetWindowPlacement(h, &mut p).ok()?;
        let r = p.rcNormalPosition;
        // `rcNormalPosition` part du coin de la zone de travail, pas de celui de l'écran.
        let i = monitor(MonitorFromRect(&r, MONITOR_DEFAULTTONEAREST))?;
        let s = scale(GetDpiForWindow(h));
        Some(WindowBounds {
            x: (r.left + i.rcWork.left - i.rcMonitor.left) as f64,
            y: (r.top + i.rcWork.top - i.rcMonitor.top) as f64,
            width: (r.right - r.left) as f64 / s,
            height: (r.bottom - r.top) as f64 / s,
            maximized: IsZoomed(h).as_bool() || IsIconic(h).as_bool() && p.flags.contains(WPF_RESTORETOMAXIMIZED),
        })
    }
}

/// Ramène la position enregistrée dans la zone de travail d'un écran : `(x, y, largeur, hauteur)` en pixels.
fn fit(b: WindowBounds, work: RECT, scale: f64) -> (i32, i32, i32, i32) {
    let side = |points: f64, min: f32, room: i32| ((points.max(min as f64) * scale) as i32).min(room);
    let (w, h) = (side(b.width, MIN_SIZE.0, work.right - work.left), side(b.height, MIN_SIZE.1, work.bottom - work.top));
    ((b.x as i32).min(work.right - w).max(work.left), (b.y as i32).min(work.bottom - h).max(work.top), w, h)
}

fn restore(w: &Window, h: HWND, b: WindowBounds) {
    if ![b.x, b.y, b.width, b.height].iter().all(|v| v.is_finite()) {
        return;
    }
    let (x, y) = (b.x as i32, b.y as i32);
    let r = RECT { left: x, top: y, right: x.saturating_add(b.width as i32), bottom: y.saturating_add(b.height as i32) };
    // SAFETY : la fenêtre existe, cachée ; les pointeurs visent des variables locales de la taille annoncée.
    unsafe {
        let m = MonitorFromRect(&r, MONITOR_DEFAULTTONEAREST);
        let Some(i) = monitor(m) else { return };
        let (mut dpi, mut dpi_y) = (96, 96);
        let _ = GetDpiForMonitor(m, MDT_EFFECTIVE_DPI, &mut dpi, &mut dpi_y);
        let (x, y, width, height) = fit(b, i.rcWork, scale(dpi));
        let place = || {
            let _ = SetWindowPos(h, None, x, y, width, height, SWP_NOZORDER | SWP_NOACTIVATE);
        };
        place();
        // Passer sur un écran d'une autre échelle a pu changer la taille.
        place();
        if b.maximized {
            // Windows montre toujours une fenêtre qu'il agrandit : voilée, elle ne clignote pas.
            let cloak = |on: bool| {
                let on = windows::core::BOOL::from(on);
                let _ = DwmSetWindowAttribute(h, DWMWA_CLOAK, (&raw const on).cast(), size_of_val(&on) as u32);
            };
            cloak(true);
            w.set_maximized(true);
            cloak(false);
        }
    }
}

unsafe extern "system" fn messages(h: HWND, msg: u32, wp: WPARAM, lp: LPARAM, id: usize, state: usize) -> LRESULT {
    // SAFETY : `state` est la boîte donnée à SetWindowSubclass, libérée seulement au dernier message ; `lp` a le type
    // documenté pour chaque message lu.
    unsafe {
        if msg == WM_NCDESTROY {
            let _ = RemoveWindowSubclass(h, Some(messages), id);
            drop(Box::from_raw(state as *mut State));
            return DefSubclassProc(h, msg, wp, lp);
        }
        let s = &*(state as *const State);
        let save = || {
            if let Some(b) = bounds(h) {
                s.core.send(Command::Window(b));
            }
        };
        match msg {
            WM_NCCALCSIZE if wp.0 != 0 && IsZoomed(h).as_bool() => {
                let res = DefSubclassProc(h, msg, wp, lp);
                if let Some(m) = monitor(MonitorFromWindow(h, MONITOR_DEFAULTTONEAREST)) {
                    // Une ligne libre en bas, sinon la barre des tâches masquée ne revient plus.
                    let inside = &mut *(lp.0 as *mut RECT);
                    inside.bottom = inside.bottom.min(m.rcMonitor.bottom - 1);
                }
                return res;
            }
            WM_NCHITTEST => {
                let mut r = RECT::default();
                if GetWindowRect(h, &mut r).is_ok() {
                    let scale = scale(GetDpiForWindow(h)) as f32;
                    let points = |v: i32| v as f32 / scale;
                    let (x, y) = (points(lp.0 as i16 as i32 - r.left), points((lp.0 >> 16) as i16 as i32 - r.top));
                    if let Some(code) = hit(x, y, points(r.right - r.left), points(r.bottom - r.top), IsZoomed(h).as_bool()) {
                        return LRESULT(code as isize);
                    }
                }
            }
            WM_WINDOWPOSCHANGED => {
                let res = DefSubclassProc(h, msg, wp, lp);
                let visible = IsWindowVisible(h).as_bool() && !IsIconic(h).as_bool();
                if s.visible.replace(visible) != visible {
                    s.core.send(Command::Visible(visible));
                    if !visible {
                        save();
                    }
                }
                return res;
            }
            WM_EXITSIZEMOVE => save(),
            WM_POWERBROADCAST => match wp.0 as u32 {
                PBT_APMSUSPEND => s.core.send(Command::Suspend),
                PBT_APMRESUMEAUTOMATIC | PBT_APMRESUMESUSPEND => s.core.send(Command::Resume),
                _ => {}
            },
            WM_DEVICECHANGE | WM_DISPLAYCHANGE => s.core.send(Command::HardwareChanged),
            // Windows s'éteint : le programme est arrêté dès que ce message est traité.
            WM_ENDSESSION if wp.0 != 0 => {
                save();
                s.core.stop();
                tray::remove();
            }
            _ => {}
        }
        DefSubclassProc(h, msg, wp, lp)
    }
}

/// Ce que Windows doit faire à cet endroit ; `None` : c'est à l'appli.
fn hit(x: f32, y: f32, width: f32, height: f32, maximized: bool) -> Option<u32> {
    if !maximized {
        let edge = match (x < EDGE, x > width - EDGE, y < EDGE, y > height - EDGE) {
            (true, _, true, _) => HTTOPLEFT,
            (true, _, _, true) => HTBOTTOMLEFT,
            (_, true, true, _) => HTTOPRIGHT,
            (_, true, _, true) => HTBOTTOMRIGHT,
            (true, ..) => HTLEFT,
            (_, true, ..) => HTRIGHT,
            (_, _, true, _) => HTTOP,
            (_, _, _, true) => HTBOTTOM,
            _ => HTCLIENT,
        };
        if edge != HTCLIENT {
            return Some(edge);
        }
    }
    (y < GRIP && x < width - 3.0 * BUTTON).then_some(HTCAPTION)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_top_moves_the_window_without_covering_the_buttons() {
        let z = |x, y, maximized| hit(x, y, 1000.0, 650.0, maximized);
        assert_eq!(z(400.0, 20.0, false), Some(HTCAPTION));
        assert_eq!(z(980.0, 20.0, false), None, "la croix se clique");
        assert_eq!(z(999.0, 0.0, true), None, "la croix se clique dans le coin, agrandie");
        assert_eq!(z(400.0, 0.0, true), Some(HTCAPTION));
        assert_eq!(z(400.0, 31.0, false), None);
        assert_eq!(z(2.0, 2.0, false), Some(HTTOPLEFT));
        assert_eq!(z(998.0, 300.0, false), Some(HTRIGHT));
        assert_eq!(z(500.0, 648.0, false), Some(HTBOTTOM));
    }

    #[test]
    fn a_lost_window_comes_back_on_a_screen() {
        let work = RECT { left: 0, top: 0, right: 2560, bottom: 1392 };
        let b = |x, y, width, height| WindowBounds { x, y, width, height, maximized: false };
        assert_eq!(fit(b(100.0, 50.0, 1280.0, 820.0), work, 1.0), (100, 50, 1280, 820));
        assert_eq!(fit(b(5000.0, -300.0, 1280.0, 820.0), work, 1.0), (1280, 0, 1280, 820));
        assert_eq!(fit(b(0.0, 0.0, 10.0, 10.0), work, 1.5), (0, 0, 1230, 840), "au moins la taille minimale");
        assert_eq!(fit(b(0.0, 0.0, 9e9, 9e9), work, 1.0), (0, 0, 2560, 1392));
    }
}
