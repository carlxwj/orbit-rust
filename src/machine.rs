//! Le vrai PC vu par le cœur : lectures natives, boîtes de dialogue, ouverture d'une page Windows.
use crate::apps;
use crate::core::{Command, Done, Reading};
use crate::engine::World;
use crate::model::*;
use crate::native::{self, Read, fast::Fast};
use crate::storage::{self, Store};
use crate::{maintain, startup, tray, tweaks, window};
use std::path::PathBuf;
use std::sync::mpsc::Sender;
use std::time::Instant;
use windows::Win32::Foundation::FILETIME;
use windows::Win32::System::Com::{COINIT_APARTMENTTHREADED, COINIT_DISABLE_OLE1DDE, CoInitializeEx};
use windows::Win32::System::ProcessStatus::{GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS_EX};
use windows::Win32::System::Threading::{GetCurrentProcess, GetProcessTimes};
use windows::Win32::UI::Shell::ShellExecuteW;
use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;
use windows::core::{HSTRING, w};

pub struct Machine {
    dir: PathBuf,
    tx: Sender<Command>,
    start: Instant,
    /// Créé à la première mesure, dans le fil qui s'en sert.
    fast: Option<Fast>,
}

impl Machine {
    pub fn new(dir: PathBuf, tx: Sender<Command>) -> Self {
        Self { dir, tx, start: Instant::now(), fast: None }
    }

    /// Lance `work` à part ; son résultat revient au cœur. `false` si Windows refuse un fil de plus.
    fn spawn(&self, name: &str, work: impl FnOnce() -> Done + Send + 'static) -> bool {
        let tx = self.tx.clone();
        let job = move || {
            let _ = tx.send(Command::Done(work()));
        };
        std::thread::Builder::new().name(name.into()).spawn(job).is_ok()
    }
}

fn dialog(title: &str) -> rfd::FileDialog {
    let d = rfd::FileDialog::new().set_title(title);
    match window::owner() {
        Some(w) => d.set_parent(&w),
        None => d,
    }
}

impl World for Machine {
    fn ticks(&self) -> i64 {
        self.start.elapsed().as_millis() as i64
    }
    fn now(&self) -> i64 {
        now()
    }
    fn sample(&mut self, inventory: Option<&Inventory>, outputs: &[AudioOutput]) -> LiveSample {
        native::com();
        self.fast.get_or_insert_with(Fast::new).sample(inventory, outputs)
    }
    fn forget(&mut self) {
        if let Some(f) = &mut self.fast {
            f.forget();
        }
    }

    fn usage(&self) -> (Option<f64>, Option<f64>) {
        let (mut created, mut ended, mut kernel, mut user) = Default::default();
        let mut m = PROCESS_MEMORY_COUNTERS_EX::default();
        // SAFETY : la poignée du processus courant n'est pas à fermer, et la taille donnée est celle de la structure.
        let (times, memory) = unsafe {
            let p = GetCurrentProcess();
            let size = size_of_val(&m) as u32;
            (GetProcessTimes(p, &mut created, &mut ended, &mut kernel, &mut user), GetProcessMemoryInfo(p, (&raw mut m).cast(), size))
        };
        // Unités de 100 ns.
        let ms = |t: FILETIME| ((t.dwHighDateTime as u64) << 32 | t.dwLowDateTime as u64) as f64 / 10_000.0;
        (times.is_ok().then(|| ms(kernel) + ms(user)), memory.is_ok().then_some(m.PrivateUsage as f64))
    }

    fn audio(&self, volume: Option<u8>, muted: Option<bool>) -> Read<AudioState> {
        native::com();
        native::audio::read(volume, muted, false)
    }

    // shortcut: une lecture bloquée pour toujours par Windows empêcherait les suivantes ; à borner si cela se voit un jour.
    fn read_inventory(&self) -> bool {
        self.spawn("orbit-inventory", || {
            native::com();
            let inventory = native::inventory::read();
            let photo = inventory.system.photo.as_ref().and_then(|p| storage::decode_image(p.as_ref()));
            let outputs = native::audio::read(None, None, true).map(|a| a.outputs);
            Done::Inventory(Box::new(Reading { inventory, outputs, photo }))
        })
    }

    fn open(&self, target: String) {
        self.spawn("orbit-open", move || {
            // SAFETY : textes terminés par zéro ; COM est propre à ce fil, qui finit juste après.
            let r = unsafe {
                let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE);
                ShellExecuteW(None, w!("open"), &HSTRING::from(target), None, None, SW_SHOWNORMAL)
            };
            Done::Opened(r.0 as isize > 32)
        });
    }

    fn choose_image(&self, target: ImageTarget) -> bool {
        let store = Store::new(self.dir.clone());
        self.spawn("orbit-image", move || {
            let file = dialog("Choisir une image pour Orbit").add_filter("Images", &["png", "jpg", "jpeg", "webp"]).pick_file();
            let result = file.map(|f| store.import_image(&f, &target));
            Done::Image(target, result)
        })
    }

    fn export(&self, title: &'static str, name: String, content: String) -> bool {
        self.spawn("orbit-export", move || {
            let extension = name.rsplit('.').next().unwrap_or_default().to_string();
            let file = dialog(title).set_file_name(&name).add_filter(extension.to_uppercase(), &[extension]).save_file();
            Done::Export(file.map(|f| std::fs::write(f, content).is_ok()))
        })
    }

    fn read_apps(&self) -> bool {
        self.spawn("orbit-apps", || Done::Apps(apps::installed()))
    }
    fn install(&self, id: String) -> bool {
        self.spawn("orbit-install", move || {
            let step = apps::install(&id);
            Done::Installed(id, step)
        })
    }
    fn open_app_list(&self) -> bool {
        self.spawn("orbit-list", || {
            let file = dialog("Ouvrir une liste d’applis").add_filter("Liste d’applis", &["json"]).pick_file();
            Done::AppList(file.map(|f| apps::open_list(&f)))
        })
    }
    fn tweaks(&self, changes: Vec<(&'static str, bool)>) -> bool {
        let store = Store::new(self.dir.clone());
        self.spawn("orbit-tweaks", move || {
            let (states, error) = tweaks::apply(&store, &changes);
            Done::Tweaks(states, error)
        })
    }
    fn restore_point(&self) -> bool {
        self.spawn("orbit-restore", || Done::RestorePoint(tweaks::restore_point()))
    }
    fn maintain(&self, job: maintain::Job) -> bool {
        self.spawn("orbit-maintain", move || {
            let message = maintain::run(&job);
            Done::Maintain(maintain::present(), message)
        })
    }

    fn starts_at_login(&self) -> Option<bool> {
        (self.dir == storage::default_dir()).then(startup::is_on)
    }
    fn start_at_login(&self, on: bool) -> bool {
        // Un essai avec `--data-dir` ne touche pas au démarrage de Windows.
        self.dir != storage::default_dir() || startup::set(on)
    }
    fn focusing(&self, running: bool) {
        tray::set_focusing(running);
    }
    fn notify(&self, title: &str, body: &str) {
        tray::notify(title, body);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn orbit_measures_itself() {
        let m = Machine::new(PathBuf::new(), std::sync::mpsc::channel().0);
        let (cpu, memory) = m.usage();
        assert!(cpu.is_some_and(|v| v >= 0.0));
        assert!(memory.is_some_and(|v| v > 100_000.0));
    }
}
