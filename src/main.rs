//! Options : `--hidden` (ouverture de session), `--data-dir <dossier>` (essais), `--gpu` (rendu par la carte graphique).
#![windows_subsystem = "windows"]
use orbit::{core, storage, tray, ui, window};
use std::path::PathBuf;
use std::sync::{Arc, OnceLock};
use windows::Win32::UI::WindowsAndMessaging::{MB_ICONERROR, MessageBoxW};
use windows::core::{HSTRING, w};

fn main() {
    let args: Vec<_> = std::env::args_os().skip(1).collect();
    let has = |name: &str| args.iter().any(|a| a == name);
    // Le processeur dessine par défaut : même rendu, 30 Mo au lieu de 200, et le pilote Direct3D 12 d'AMD
    // occupait un cœur entier tant que la fenêtre était visible.
    let (hidden, software) = (has("--hidden"), !has("--gpu"));
    let Some(_lock) = tray::only_instance(!hidden) else { return };
    let dir = args.iter().position(|a| a == "--data-dir").and_then(|i| args.get(i + 1)).map_or_else(storage::default_dir, PathBuf::from);

    // La fenêtre n'existe pas encore : le cœur la réveillera dès qu'elle aura rempli `waker`.
    let waker: Arc<OnceLock<rust_glass::context::Waker>> = Default::default();
    let ready = waker.clone();
    let (core, events, bootstrap) = core::start(dir, move || {
        if let Some(w) = ready.get() {
            w.wake();
        }
    });
    let hidden = hidden && bootstrap.preferences.start_minimized;
    if hidden {
        core.send(core::Command::Visible(false));
    }
    tray::start(core.clone());
    let mut shell = ui::Shell::new(core, events, bootstrap);
    shell.waker = waker;
    let options = rust_glass::Options {
        title: "Orbit".into(),
        size: window::SIZE,
        min_size: window::MIN_SIZE,
        visible: !hidden,
        software,
        ..Default::default()
    };
    let ran = rust_glass::run(options, shell);
    tray::remove();
    let Err(error) = ran else { return };

    let text = HSTRING::from(format!(
        "La fenêtre n’a pas pu s’ouvrir. Redémarrez le PC ou mettez à jour le pilote graphique, puis réessayez.\n\n{error}"
    ));
    // SAFETY : textes terminés par zéro.
    unsafe { MessageBoxW(None, &text, w!("Orbit ne peut pas démarrer"), MB_ICONERROR) };
}
