//! L'icône près de l'horloge et son menu, les notifications, et l'instance unique (la fenêtre cachée sert de rendez-vous).
use crate::core::{Command, Core, FocusAction};
use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, AtomicIsize, AtomicU32, Ordering::Relaxed};
use windows::Win32::Foundation::*;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Threading::CreateMutexW;
use windows::Win32::UI::Shell::*;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{HSTRING, PCWSTR, w};

const CLASS: PCWSTR = w!("OrbitNotification");
const CLICK: u32 = WM_APP;
/// Envoyé par une seconde ouverture.
const OPEN: u32 = WM_APP + 1;
const MENU_OPEN: usize = 1;
const MENU_FOCUS: usize = 2;
const MENU_QUIT: usize = 3;

static WINDOW: AtomicIsize = AtomicIsize::new(0);
/// Message envoyé par Windows quand la barre des tâches (re)démarre.
static TASKBAR: AtomicU32 = AtomicU32::new(0);
static FOCUSING: AtomicBool = AtomicBool::new(false);
static CORE: OnceLock<Core> = OnceLock::new();

/// Le verrou de l'instance unique ; `None` si Orbit tourne déjà, et la première fenêtre est alors ramenée devant si `show`.
pub fn only_instance(show: bool) -> Option<HANDLE> {
    // SAFETY : noms constants ; la poignée est rendue à l'appelant ou fermée ici.
    unsafe {
        if let Ok(lock) = CreateMutexW(None, false, w!("Local\\Orbit-Rust")) {
            if GetLastError() != ERROR_ALREADY_EXISTS {
                return Some(lock);
            }
            let _ = CloseHandle(lock);
        }
        // La première ouverture vient peut-être de commencer : son icône arrive dans l'instant.
        for _ in 0..if show { 30 } else { 0 } {
            if let Ok(h) = FindWindowW(CLASS, None) {
                let mut pid = 0;
                GetWindowThreadProcessId(h, Some(&mut pid));
                let _ = AllowSetForegroundWindow(pid);
                let _ = PostMessageW(Some(h), OPEN, WPARAM(0), LPARAM(0));
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(100));
        }
        None
    }
}

/// Fenêtre invisible dans son propre fil : elle dort jusqu'au prochain clic. Pas une fenêtre « message seulement »,
/// qui ne recevrait pas l'annonce du redémarrage de l'Explorateur.
pub fn start(core: Core) {
    let _ = CORE.set(core);
    let _ = std::thread::Builder::new().name("orbit-tray".into()).spawn(|| {
        // SAFETY : classe et fenêtre appartiennent à ce fil, qui vit autant que le programme.
        unsafe {
            let class = WNDCLASSW { lpfnWndProc: Some(messages), lpszClassName: CLASS, ..Default::default() };
            RegisterClassW(&class);
            TASKBAR.store(RegisterWindowMessageW(w!("TaskbarCreated")), Relaxed);
            let Ok(h) = CreateWindowExW(Default::default(), CLASS, None, Default::default(), 0, 0, 0, 0, None, None, None, None) else { return };
            WINDOW.store(h.0 as isize, Relaxed);
            add(h);
            let mut m = MSG::default();
            while GetMessageW(&mut m, None, 0, 0).0 > 0 {
                DispatchMessageW(&m);
            }
        }
    });
}

/// Sans cela, une icône morte resterait affichée jusqu'au passage de la souris.
pub fn remove() {
    if let Some(h) = window() {
        // SAFETY : `data` est complète et la fenêtre est celle de l'icône.
        let _ = unsafe { Shell_NotifyIconW(NIM_DELETE, &data(h)) };
    }
}

/// Une notification Windows.
pub fn notify(title: &str, body: &str) {
    if let Some(h) = window() {
        let mut d = data(h);
        d.uFlags = NIF_INFO;
        d.dwInfoFlags = NIIF_USER | NIIF_LARGE_ICON;
        d.hBalloonIcon = icon(SM_CXICON);
        copy(&mut d.szInfoTitle, title);
        copy(&mut d.szInfo, body);
        // SAFETY : `data` est complète, textes terminés par zéro.
        let _ = unsafe { Shell_NotifyIconW(NIM_MODIFY, &d) };
    }
}

/// Le menu propose l'action inverse.
pub fn set_focusing(running: bool) {
    FOCUSING.store(running, Relaxed);
}

/// Le logo mis dans l'exe par `build.rs`. Partagé : il n'est pas à détruire.
pub fn icon(size: SYSTEM_METRICS_INDEX) -> HICON {
    // SAFETY : 1 est le numéro que build.rs donne au logo.
    unsafe {
        let side = GetSystemMetrics(size);
        GetModuleHandleW(None)
            .and_then(|m| LoadImageW(Some(m.into()), PCWSTR(1 as _), IMAGE_ICON, side, side, LR_SHARED))
            .map(|h| HICON(h.0))
            .or_else(|_| LoadIconW(None, IDI_APPLICATION))
            .unwrap_or_default()
    }
}

fn window() -> Option<HWND> {
    Some(WINDOW.load(Relaxed)).filter(|h| *h != 0).map(|h| HWND(h as _))
}

fn data(h: HWND) -> NOTIFYICONDATAW {
    NOTIFYICONDATAW { cbSize: size_of::<NOTIFYICONDATAW>() as u32, hWnd: h, uID: 1, ..Default::default() }
}

/// Recopie `text`, coupé pour laisser le zéro final.
fn copy(to: &mut [u16], text: &str) {
    let room = to.len().saturating_sub(1);
    for (c, u) in to[..room].iter_mut().zip(text.encode_utf16()) {
        *c = u;
    }
}

fn add(h: HWND) {
    let mut d = data(h);
    d.uFlags = NIF_ICON | NIF_MESSAGE | NIF_TIP;
    d.uCallbackMessage = CLICK;
    d.hIcon = icon(SM_CXSMICON);
    copy(&mut d.szTip, "Orbit");
    // SAFETY : `d` est complète. Un échec (barre pas encore prête) est rattrapé par `TaskbarCreated`.
    let _ = unsafe { Shell_NotifyIconW(NIM_ADD, &d) };
}

fn send(c: Command) {
    if let Some(core) = CORE.get() {
        core.send(c);
    }
}

fn menu(h: HWND) {
    let focus = if FOCUSING.load(Relaxed) { "Mettre en pause la concentration" } else { "Démarrer la concentration" };
    // SAFETY : le menu est détruit avant de sortir.
    let choice = unsafe {
        let Ok(menu) = CreatePopupMenu() else { return };
        let _ = AppendMenuW(menu, MF_STRING, MENU_OPEN, w!("Ouvrir Orbit"));
        let _ = AppendMenuW(menu, MF_STRING, MENU_FOCUS, &HSTRING::from(focus));
        let _ = AppendMenuW(menu, MF_SEPARATOR, 0, None);
        let _ = AppendMenuW(menu, MF_STRING, MENU_QUIT, w!("Quitter"));
        let _ = SetMenuDefaultItem(menu, MENU_OPEN as u32, 0);
        let mut p = POINT::default();
        let _ = GetCursorPos(&mut p);
        // Sinon le menu ne se ferme pas en cliquant ailleurs.
        let _ = SetForegroundWindow(h);
        let choice = TrackPopupMenu(menu, TPM_RIGHTBUTTON | TPM_RETURNCMD | TPM_NONOTIFY, p.x, p.y, None, h, None);
        let _ = DestroyMenu(menu);
        choice.0 as usize
    };
    match choice {
        MENU_OPEN => send(Command::Show),
        MENU_FOCUS => send(Command::Focus(if FOCUSING.load(Relaxed) { FocusAction::Pause } else { FocusAction::Start })),
        MENU_QUIT => send(Command::Quit),
        _ => {}
    }
}

unsafe extern "system" fn messages(h: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match (msg, lp.0 as u32) {
        (CLICK, WM_LBUTTONUP | NIN_BALLOONUSERCLICK) | (OPEN, _) => send(Command::Show),
        (CLICK, WM_RBUTTONUP) => menu(h),
        _ if msg != 0 && msg == TASKBAR.load(Relaxed) => add(h),
        // SAFETY : traitement par défaut, avec les valeurs reçues.
        _ => return unsafe { DefWindowProcW(h, msg, wp, lp) },
    }
    LRESULT(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn long_texts_keep_their_final_zero() {
        let mut b = [0u16; 8];
        copy(&mut b, "Concentration");
        assert_eq!(crate::native::wide(&b), "Concent");
        assert_eq!(b[7], 0);
    }
}
