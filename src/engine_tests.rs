//! Le cœur avec un faux PC et une fausse horloge : aucune attente, aucune donnée réelle.
use super::*;
use crate::core::{Core, FocusAction};
use crate::demo;
use std::path::PathBuf;
use std::sync::mpsc::channel;
use std::sync::{Arc, Mutex};

#[derive(Default)]
struct Log {
    /// Heure de départ : assez ancienne pour que l'horloge du test ne dépasse jamais la vraie.
    base: i64,
    time: i64,
    samples: usize,
    forgets: usize,
    inventories: usize,
    login: Vec<bool>,
    refuse_login: bool,
    in_windows: Option<bool>,
    opened: Vec<String>,
    dialogs: Vec<String>,
    notified: usize,
    installs: Vec<String>,
    cpu: f64,
}

#[derive(Clone, Default)]
struct Fake(Arc<Mutex<Log>>);

impl Fake {
    fn log<T>(&self, f: impl FnOnce(&mut Log) -> T) -> T {
        f(&mut self.0.lock().unwrap())
    }
}

impl World for Fake {
    fn ticks(&self) -> i64 {
        self.log(|l| l.time)
    }
    fn now(&self) -> i64 {
        self.log(|l| l.base + l.time)
    }
    fn sample(&mut self, _: Option<&Inventory>, _: &[AudioOutput]) -> LiveSample {
        self.log(|l| l.samples += 1);
        demo::live(1, self.now())
    }
    fn forget(&mut self) {
        self.log(|l| l.forgets += 1);
    }
    fn usage(&self) -> (Option<f64>, Option<f64>) {
        (Some(self.log(|l| l.cpu)), Some(1024.0))
    }
    fn audio(&self, volume: Option<u8>, muted: Option<bool>) -> Read<AudioState> {
        let volume = volume.ok_or(MetricState::TemporarilyUnavailable)?;
        Ok(AudioState { volume, muted: muted == Some(true), name: "Sortie".into(), outputs: Vec::new() })
    }
    fn read_inventory(&self) -> bool {
        self.log(|l| l.inventories += 1);
        true
    }
    fn open(&self, target: String) {
        self.log(|l| l.opened.push(target));
    }
    fn choose_image(&self, _: ImageTarget) -> bool {
        self.log(|l| l.dialogs.push("image".into()));
        true
    }
    fn export(&self, _: &'static str, name: String, _: String) -> bool {
        self.log(|l| l.dialogs.push(name));
        true
    }
    fn read_apps(&self) -> bool {
        true
    }
    fn install(&self, id: String) -> bool {
        self.log(|l| l.installs.push(id));
        true
    }
    fn open_app_list(&self) -> bool {
        self.log(|l| l.dialogs.push("liste".into()));
        true
    }
    fn tweaks(&self, _: Vec<(&'static str, bool)>) -> bool {
        false
    }
    fn restore_point(&self) -> bool {
        false
    }
    fn maintain(&self, _: crate::maintain::Job) -> bool {
        false
    }
    fn starts_at_login(&self) -> Option<bool> {
        self.log(|l| l.in_windows)
    }
    fn start_at_login(&self, on: bool) -> bool {
        self.log(|l| l.login.push(on));
        !self.log(|l| l.refuse_login)
    }
    fn focusing(&self, _: bool) {}
    fn notify(&self, _: &str, _: &str) {
        self.log(|l| l.notified += 1);
    }
}

/// Un dossier de données jeté à la fin du test.
struct Dir(PathBuf);
impl Dir {
    fn new(name: &str) -> Self {
        let d = std::env::temp_dir().join(format!("orbit-essai-{}-{name}", std::process::id())).join("Orbit Rust");
        std::fs::create_dir_all(&d).unwrap();
        Self(d)
    }
    fn store(&self) -> Store {
        Store::new(self.0.clone())
    }
}
impl Drop for Dir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(self.0.parent().unwrap());
    }
}

fn engine(dir: &Dir) -> (Engine<Fake>, Fake) {
    let fake = Fake::default();
    fake.log(|l| l.base = now() - 4 * HISTORY_AGE);
    (Engine::load(fake.clone(), dir.store()).0, fake)
}

/// Avance l'horloge comme le ferait le fil : d'échéance en échéance.
fn advance(e: &mut Engine<Fake>, f: &Fake, ms: i64) {
    let end = f.ticks() + ms;
    loop {
        e.tick();
        let next = e.wait().map_or(i64::MAX, |d| f.ticks() + d.as_millis() as i64);
        if next > end {
            return f.log(|l| l.time = end);
        }
        f.log(|l| l.time = next);
    }
}

fn reading() -> Done {
    Done::Inventory(Box::new(Reading { inventory: demo::inventory(), outputs: Ok(Vec::new()), photo: None }))
}

fn toasts(e: &Engine<Fake>) -> usize {
    e.out.iter().filter(|e| matches!(e, Event::Toast(_))).count()
}

fn start(name: &str, duration_ms: i64) -> Command {
    Command::LabStart { name: name.into(), duration_ms, metrics: vec![LabMetric::Cpu] }
}

#[test]
fn the_pace_follows_the_window_and_sleep() {
    let dir = Dir::new("cadence");
    let (mut e, f) = engine(&dir);
    advance(&mut e, &f, 29_999);
    assert_eq!(f.log(|l| l.samples), 10, "toutes les 3 s");
    e.handle(Command::Visible(false));
    advance(&mut e, &f, 179_999);
    assert_eq!(f.log(|l| l.samples), 13, "une par minute, fenêtre cachée");
    e.handle(Command::Suspend);
    advance(&mut e, &f, 9_000_000);
    assert_eq!(f.log(|l| (l.samples, l.forgets)), (13, 0));
    assert_eq!(e.wait(), None, "le fil dort pour de bon");
    e.handle(Command::Resume);
    e.handle(Command::Resume);
    e.tick();
    assert_eq!(f.log(|l| (l.samples, l.forgets)), (14, 1));
}

#[test]
fn preferences_are_checked_saved_and_returned() {
    let dir = Dir::new("preferences");
    let (mut e, f) = engine(&dir);
    advance(&mut e, &f, 0);
    e.out.clear();
    e.handle(Command::Preferences(Box::new(Preferences { interval: 1, ..Default::default() })));
    assert_eq!(toasts(&e), 1);
    assert_eq!(e.out.pop(), Some(Event::Preferences(Box::default())), "les anciennes reviennent");

    e.out.clear();
    let wanted = Preferences { interval: 1000, start_at_login: true, ..Default::default() };
    e.handle(Command::Preferences(Box::new(wanted.clone())));
    assert_eq!(e.out, [Event::Preferences(Box::new(wanted.clone()))]);
    assert_eq!(dir.store().load_preferences(), wanted);
    let before = f.log(|l| l.samples);
    advance(&mut e, &f, 1000);
    assert_eq!(f.log(|l| l.samples), before + 2, "tout de suite, puis au nouveau rythme");

    f.log(|l| l.refuse_login = true);
    e.handle(Command::Preferences(Box::new(Preferences { start_at_login: false, ..wanted.clone() })));
    assert!(e.prefs.start_at_login, "Windows a refusé : la préférence dit la vérité");
    assert_eq!(f.log(|l| l.login.clone()), [true, false]);
}

#[test]
fn windows_has_the_last_word_on_the_startup_entry() {
    let dir = Dir::new("demarrage");
    dir.store().save_preferences(&Preferences { start_at_login: true, ..Default::default() }).unwrap();
    let load = |real| {
        let f = Fake::default();
        f.log(|l| l.in_windows = real);
        (Engine::load(f.clone(), dir.store()).1.preferences.start_at_login, f.log(|l| l.login.clone()))
    };
    assert_eq!(load(None), (true, vec![]));
    assert_eq!(load(Some(false)), (false, vec![]), "reprise de l'ancienne version, sans entrée");
    assert!(!dir.store().load_preferences().start_at_login);
    assert_eq!(load(Some(true)), (true, vec![true]), "le chemin est réécrit");
}

#[test]
fn only_known_targets_are_opened() {
    let dir = Dir::new("ouvrir");
    let (mut e, f) = engine(&dir);
    let volume = |v: &str| Command::OpenVolume(v.into());
    e.handle(volume("C:\\"));
    e.handle(Command::Done(reading()));
    let mut fake = demo::inventory().volumes[0].clone();
    fake.id = "C:\\Windows\\notepad.exe".into();
    e.inventory.as_mut().unwrap().volumes.push(fake);
    for v in ["calc.exe", "C:\\Windows\\notepad.exe", "\\\\serveur\\partage", ""] {
        e.handle(volume(v));
    }
    assert!(f.log(|l| l.opened.is_empty()));
    assert_eq!(toasts(&e), 5);
    e.handle(volume("C:\\"));
    e.handle(Command::OpenSettings(SettingsTarget::Sound));
    assert_eq!(f.log(|l| l.opened.clone()), ["C:\\", "ms-settings:sound"]);
}

#[test]
fn an_unplugged_device_stays_without_a_battery() {
    let dir = Dir::new("debranche");
    let (mut e, _) = engine(&dir);
    e.handle(Command::Done(reading()));
    let mut second = demo::inventory();
    let gone = second.devices.remove(0);
    e.handle(Command::Done(Done::Inventory(Box::new(Reading { inventory: second, outputs: Ok(Vec::new()), photo: None }))));
    let kept = e.inventory.as_ref().unwrap().devices.iter().find(|d| d.id == gone.id).unwrap();
    assert_eq!((kept.presence, kept.battery.value, kept.battery.state), (Presence::Disconnected, None, MetricState::TemporarilyUnavailable));
}

#[test]
fn the_account_picture_never_replaces_the_chosen_one() {
    let dir = Dir::new("avatar");
    let (mut e, _) = engine(&dir);
    let photo = |v| Picture { width: 1, height: 1, rgba: vec![v; 4] };
    let with = |p| Command::Done(Done::Inventory(Box::new(Reading { inventory: demo::inventory(), outputs: Ok(Vec::new()), photo: Some(p) })));
    let images = |e: &mut Engine<Fake>| e.out.drain(..).filter(|e| matches!(e, Event::Image(..))).collect::<Vec<_>>();
    e.handle(with(photo(1)));
    assert_eq!(images(&mut e), [Event::Image(ImageTarget::Avatar, Some(photo(1)))]);
    e.handle(with(photo(1)));
    assert_eq!(images(&mut e), [], "rien à renvoyer si elle n'a pas changé");
    e.handle(Command::Done(Done::Image(ImageTarget::Avatar, Some(Ok((photo(2), "avatar.png".into()))))));
    images(&mut e);
    e.handle(with(photo(3)));
    assert_eq!(images(&mut e), []);
    e.handle(Command::RemoveAvatar);
    assert_eq!(images(&mut e), [Event::Image(ImageTarget::Avatar, Some(photo(3)))]);
}

#[test]
fn one_dialog_at_a_time() {
    let dir = Dir::new("dialogue");
    let (mut e, f) = engine(&dir);
    e.handle(Command::ChooseImage(ImageTarget::Device("inconnu".into())));
    e.handle(Command::ChooseImage(ImageTarget::Avatar));
    e.handle(Command::ChooseImage(ImageTarget::Avatar));
    assert_eq!(f.log(|l| l.dialogs.len()), 1);
    e.handle(Command::Done(Done::Image(ImageTarget::Avatar, None)));
    e.handle(Command::ChooseImage(ImageTarget::Avatar));
    assert_eq!(f.log(|l| l.dialogs.len()), 2);
}

#[test]
fn volume_changes_show_without_a_new_measure() {
    let dir = Dir::new("volume");
    let (mut e, f) = engine(&dir);
    advance(&mut e, &f, 0);
    e.out.clear();
    e.handle(Command::Audio { volume: Some(250), muted: None });
    let Some(Event::Live(s)) = e.out.pop() else { panic!("un état attendu") };
    assert_eq!(s.audio.value.map(|a| a.volume), Some(100));
    e.handle(Command::Audio { volume: None, muted: Some(true) });
    assert_eq!(toasts(&e), 1);
}

#[test]
fn focus_ends_once_with_the_window_hidden() {
    let dir = Dir::new("concentration");
    let (mut e, f) = engine(&dir);
    e.handle(Command::Preferences(Box::new(Preferences { focus_history: true, ..Default::default() })));
    e.handle(Command::Focus(FocusAction::Duration(1)));
    e.handle(Command::Focus(FocusAction::Start));
    e.handle(Command::Visible(false));
    advance(&mut e, &f, 59_000);
    assert_eq!(f.log(|l| l.notified), 0);
    advance(&mut e, &f, 2000);
    assert_eq!(f.log(|l| l.notified), 1);
    advance(&mut e, &f, 600_000);
    assert_eq!(f.log(|l| l.notified), 1);
    assert_eq!(dir.store().load_focus().len(), 1);
}

#[test]
fn the_lab_ends_by_itself_and_measures_orbit() {
    let dir = Dir::new("labo");
    let (mut e, f) = engine(&dir);
    advance(&mut e, &f, 0);
    e.handle(start("  Essai  ", 10_000));
    e.handle(start("Autre", 10_000));
    assert_eq!((e.lab.len(), toasts(&e)), (1, 1), "une session à la fois");
    f.log(|l| l.cpu = 1500.0);
    advance(&mut e, &f, 60_000);
    let s = &e.lab[0];
    assert_eq!((e.active.clone(), s.name.as_str(), s.points.len()), (None, "Essai", 3));
    assert_eq!(s.ended_at, Some(s.started_at + 10_000), "à la durée demandée, pas à la mesure suivante");
    assert_eq!(s.points[0].orbit_cpu, Some(50.0), "1,5 s de processeur en 3 s");
    let saved = dir.store().load_lab();
    assert_eq!((saved.len(), saved[0].points.len(), saved[0].ended_at), (1, 3, s.ended_at));

    for i in 0..14 {
        e.handle(start(&i.to_string(), 10_000));
        e.handle(Command::LabStop);
    }
    assert_eq!(e.lab.len(), LAB_SESSIONS);
    let ids: std::collections::HashSet<_> = e.lab.iter().map(|s| &s.id).collect();
    assert_eq!(ids.len(), LAB_SESSIONS, "des ids différents même à la même milliseconde");
}

#[test]
fn history_is_kept_an_hour_and_erased_when_refused() {
    let dir = Dir::new("historique");
    let (mut e, f) = engine(&dir);
    e.handle(Command::HistoryExport(ExportFormat::Csv));
    assert_eq!(toasts(&e), 1, "rien à exporter");
    e.handle(Command::Preferences(Box::new(Preferences { history: true, interval: 10_000, ..Default::default() })));
    advance(&mut e, &f, 2 * HISTORY_AGE);
    assert_eq!(e.history.len(), 360);
    assert!(dir.0.join("metrics-history.json").exists());
    e.handle(Command::HistoryExport(ExportFormat::Csv));
    assert_eq!(f.log(|l| l.dialogs.clone()), ["orbit-historique.csv"]);
    e.handle(Command::Preferences(Box::default()));
    assert!(e.history.is_empty() && dir.store().load_history().is_empty());
}

#[test]
fn reset_forgets_everything() {
    let dir = Dir::new("effacer");
    let (mut e, f) = engine(&dir);
    advance(&mut e, &f, 0);
    e.handle(Command::Preferences(Box::new(Preferences { history: true, start_at_login: true, compact: true, ..Default::default() })));
    e.handle(start("Essai", 60_000));
    advance(&mut e, &f, 5000);
    e.out.clear();
    e.handle(Command::Reset);
    assert!(e.lab.is_empty() && e.history.is_empty() && e.active.is_none());
    assert_eq!(f.log(|l| l.login.clone()), [true, false]);
    for wanted in [Event::Preferences(Box::default()), Event::History(Vec::new()), Event::Lab(Vec::new(), None)] {
        assert!(e.out.contains(&wanted), "{wanted:?}");
    }
    let (_, b) = Engine::load(Fake::default(), dir.store());
    assert_eq!((b.preferences, b.lab.len(), b.history.len()), (Preferences::default(), 0, 0));
}

#[test]
fn repeated_commands_are_merged_but_keep_their_order() {
    let p = |interval| Command::Preferences(Box::new(Preferences { interval, ..Default::default() }));
    let a = |volume, muted| Command::Audio { volume, muted };
    let rest = [p(3000), a(Some(1), None), a(None, Some(true)), a(Some(2), None), Command::Refresh, p(5000)];
    assert_eq!(merge(p(1000), rest.into_iter()), [p(3000), a(Some(2), Some(true)), Command::Refresh, p(5000)]);
}

#[test]
fn the_thread_answers_wakes_and_stops_fast() {
    let dir = Dir::new("fil");
    let (e, f) = engine(&dir);
    let (commands, received) = channel();
    let (events, rx) = channel();
    let wakes = Arc::new(Mutex::new(0));
    let w = wakes.clone();
    let thread = std::thread::spawn(move || run(e, received, events, move || *w.lock().unwrap() += 1));
    let core = Core(commands);
    let wait = Duration::from_secs(5);
    assert!(matches!(rx.recv_timeout(wait), Ok(Event::Live(_))));
    core.send(start("Essai", 60_000));
    core.send(Command::Show);
    while rx.recv_timeout(wait).unwrap() != Event::Show {}
    core.send(Command::Shutdown);
    core.send(Command::Shutdown);
    while rx.recv_timeout(wait).unwrap() != Event::Quit {}
    let t = Instant::now();
    core.stop();
    assert!(t.elapsed() < Duration::from_secs(1));
    thread.join().unwrap();
    assert!(*wakes.lock().unwrap() >= 2);
    assert_eq!(f.log(|l| (l.samples, l.inventories)), (1, 1), "aucune boucle active");
    assert!(dir.store().load_lab()[0].ended_at.is_some(), "la session en cours est fermée et enregistrée");
}

#[test]
fn apps_install_one_after_the_other() {
    let dir = Dir::new("applis");
    let (mut e, f) = engine(&dir);
    let ids = ["A.A", "B.B", "A.A", "C.C"].map(String::from).to_vec();
    e.handle(Command::Install(ids.clone()));
    assert_eq!(f.log(|l| l.installs.clone()), ["A.A"], "une à la fois");
    e.handle(Command::Install(ids));
    assert_eq!((f.log(|l| l.installs.len()), toasts(&e)), (1, 1), "pas deux files");
    e.handle(Command::Done(Done::Installed("A.A".into(), Step::Failed("Non".into()))));
    assert_eq!(f.log(|l| l.installs.clone()), ["A.A", "B.B"], "un échec n'arrête pas la suite");
    e.handle(Command::InstallCancel);
    e.out.clear();
    e.handle(Command::Done(Done::Installed("B.B".into(), Step::Installed)));
    assert_eq!(f.log(|l| l.installs.len()), 2, "le reste est annulé");
    let steps = [Step::Failed("Non".into()), Step::Installed, Step::Cancelled];
    let end = ["A.A", "B.B", "C.C"].map(String::from).into_iter().zip(steps).collect();
    assert_eq!(e.out, [Event::Installs(end), Event::Toast("Installation terminée, avec un échec.".into())]);
}

#[test]
fn an_app_list_is_saved_and_opened() {
    let dir = Dir::new("liste");
    let (mut e, f) = engine(&dir);
    e.handle(Command::SaveAppList(Default::default()));
    assert_eq!((toasts(&e), f.log(|l| l.dialogs.len())), (1, 0), "rien à enregistrer");
    e.handle(Command::SaveAppList(["A.A".to_string()].into()));
    e.handle(Command::OpenAppList);
    assert_eq!(f.log(|l| l.dialogs.clone()), ["mes-applis.json"], "une boîte à la fois");
    e.handle(Command::Done(Done::Export(None)));
    e.handle(Command::OpenAppList);
    e.handle(Command::Done(Done::AppList(Some(Err("Illisible")))));
    assert_eq!((toasts(&e), f.log(|l| l.dialogs.len())), (2, 2));
}
