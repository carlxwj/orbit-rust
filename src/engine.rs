//! Le travail du cœur : ses échéances et ses réponses aux commandes. Tout ce qui touche Windows passe par `World`.
use crate::apps::{self, Step};
use crate::maintain::{self, Job};
use crate::core::{Bootstrap, Command, Done, Event, ExportFormat, Reading};
use crate::diagnostics::lab::{self, LabMetric, LabSession, SelfUsage};
use crate::focus::FocusTimer;
use crate::logic;
use crate::model::*;
use crate::monitor::Monitor;
use crate::native::Read;
use crate::storage::{Store, WindowBounds};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender};
use std::time::{Duration, Instant};

/// Mesures gardées en mémoire et dans l'historique (une heure au plus).
const HISTORY: usize = 1200;
const HISTORY_AGE: i64 = 3_600_000;
const LAB_POINTS: usize = 3600;
const LAB_SESSIONS: usize = 12;
/// Écriture de l'historique et du labo pendant qu'ils grandissent.
const CHECKPOINT: i64 = 60_000;

/// Le PC, à remplacer par un faux dans les tests. Seul `sample` prend un peu de temps ;
/// ce qui est long part dans un fil et revient par `Command::Done` (`true` : le fil est parti).
pub trait World {
    /// Horloge monotone, en ms : elle décide des échéances.
    fn ticks(&self) -> i64;
    /// Heure du PC, en ms depuis 1970 : elle date les données.
    fn now(&self) -> i64;
    fn sample(&mut self, inventory: Option<&Inventory>, outputs: &[AudioOutput]) -> LiveSample;
    fn forget(&mut self);
    /// Temps processeur consommé par Orbit (ms) et mémoire privée (octets).
    fn usage(&self) -> (Option<f64>, Option<f64>);
    fn audio(&self, volume: Option<u8>, muted: Option<bool>) -> Read<AudioState>;
    fn read_inventory(&self) -> bool;
    fn open(&self, target: String);
    fn choose_image(&self, target: ImageTarget) -> bool;
    fn export(&self, title: &'static str, name: String, content: String) -> bool;
    fn read_apps(&self) -> bool;
    fn install(&self, id: String) -> bool;
    fn open_app_list(&self) -> bool;
    fn tweaks(&self, changes: Vec<(&'static str, bool)>) -> bool;
    fn restore_point(&self) -> bool;
    fn maintain(&self, job: Job) -> bool;
    /// Orbit est-il dans le démarrage de Windows ? `None` : on ne regarde pas (essais).
    fn starts_at_login(&self) -> Option<bool>;
    fn start_at_login(&self, on: bool) -> bool;
    fn focusing(&self, running: bool);
    fn notify(&self, title: &str, body: &str);
}

/// Dort jusqu'à la prochaine commande ou échéance.
pub fn run<W: World>(mut e: Engine<W>, commands: Receiver<Command>, events: Sender<Event>, wake: impl Fn()) {
    let flush = |e: &mut Engine<W>| {
        if !e.out.is_empty() {
            for event in e.out.drain(..) {
                let _ = events.send(event);
            }
            wake();
        }
    };
    loop {
        e.tick();
        flush(&mut e);
        let first = match e.wait() {
            None => commands.recv().unwrap_or(Command::Shutdown),
            Some(d) => match commands.recv_timeout(d) {
                Ok(c) => c,
                Err(RecvTimeoutError::Timeout) => continue,
                Err(RecvTimeoutError::Disconnected) => Command::Shutdown,
            },
        };
        for c in merge(first, commands.try_iter()) {
            if c == Command::Shutdown {
                e.shutdown();
                return flush(&mut e);
            }
            e.handle(c);
        }
        // Les réponses partent avant la mesure, qui prend un peu de temps.
        flush(&mut e);
    }
}

/// Garde la dernière de plusieurs commandes identiques qui se suivent (nom en cours de frappe, volume qu'on fait
/// glisser) : sans cela, une vieille réponse effacerait ce que l'utilisateur vient de faire.
fn merge(first: Command, rest: impl Iterator<Item = Command>) -> Vec<Command> {
    let mut all = vec![first];
    for c in rest {
        match (all.last_mut(), c) {
            (Some(Command::Preferences(old)), Command::Preferences(new)) => *old = new,
            (Some(Command::Audio { volume, muted }), Command::Audio { volume: v, muted: m }) => {
                (*volume, *muted) = (v.or(*volume), m.or(*muted))
            }
            (_, c) => all.push(c),
        }
    }
    all
}

pub struct Engine<W> {
    world: W,
    store: Store,
    prefs: Preferences,
    monitor: Monitor,
    focus: FocusTimer,
    inventory: Option<Box<Inventory>>,
    outputs: Vec<AudioOutput>,
    live: Option<Box<LiveSample>>,
    history: Vec<LiveSample>,
    history_saved: i64,
    lab: Vec<LabSession>,
    active: Option<String>,
    lab_saved: i64,
    /// Dernier relevé d'Orbit sur lui-même : horloge et temps processeur, en ms.
    usage: Option<(i64, f64)>,
    /// L'utilisateur a choisi son image.
    own_avatar: bool,
    /// Image du compte Windows.
    photo: Option<Picture>,
    /// Une boîte de dialogue est ouverte.
    dialog: bool,
    window: Option<WindowBounds>,
    reading_apps: bool,
    /// Applis demandées et où elles en sont.
    installs: Vec<(String, Step)>,
    out: Vec<Event>,
}

impl<W: World> Engine<W> {
    pub fn load(world: W, store: Store) -> (Self, Bootstrap) {
        let mut prefs = store.load_preferences();
        let mut focus = FocusTimer::default();
        if prefs.focus_history {
            focus.state.history = store.load_focus();
        }
        let history = if prefs.history { store.load_history() } else { Vec::new() };
        let lab = store.load_lab();
        if let Some(real) = world.starts_at_login() {
            // L'exe a pu bouger : le chemin est réécrit.
            if real {
                world.start_at_login(true);
            }
            // Préférences reprises de l'ancienne version, ou entrée retirée à la main : Windows a raison.
            if prefs.start_at_login != real {
                prefs.start_at_login = real;
                let _ = store.save_preferences(&prefs);
            }
        }
        let b = Bootstrap {
            images: store.load_images(&prefs),
            window: store.load_window(),
            preferences: prefs.clone(),
            focus: focus.state.clone(),
            history: history.clone(),
            lab: lab.clone(),
        };
        let e = Self::new(world, store, prefs, focus, history, lab, &b);
        (e, b)
    }

    fn new(world: W, store: Store, prefs: Preferences, focus: FocusTimer, history: Vec<LiveSample>, lab: Vec<LabSession>, b: &Bootstrap) -> Self {
        let now = world.ticks();
        Self {
            monitor: Monitor::new(now),
            world,
            store,
            prefs,
            focus,
            inventory: None,
            outputs: Vec::new(),
            live: None,
            history,
            history_saved: now,
            lab,
            active: None,
            lab_saved: now,
            usage: None,
            own_avatar: b.images.iter().any(|(t, _)| *t == ImageTarget::Avatar),
            photo: None,
            dialog: false,
            window: b.window,
            reading_apps: false,
            installs: Vec::new(),
            out: Vec::new(),
        }
    }

    fn toast(&mut self, text: impl Into<String>) {
        self.out.push(Event::Toast(text.into()));
    }

    /// Temps avant la prochaine échéance ; `None` : seule une commande peut réveiller le fil.
    fn wait(&self) -> Option<Duration> {
        let now = self.world.now();
        let lab = self.session().map(|s| s.started_at + s.duration_ms - now);
        let focus = self.focus.state.deadline.filter(|_| self.focus.state.running).map(|t| t - now);
        let measure = self.monitor.next().map(|t| t - self.world.ticks());
        [lab, focus, measure].into_iter().flatten().min().map(|ms| Duration::from_millis(ms.max(1) as u64))
    }

    /// Fait tout ce qui est arrivé à échéance.
    fn tick(&mut self) {
        self.focus_tick();
        if self.session().is_some_and(|s| self.world.now() - s.started_at >= s.duration_ms) {
            self.stop_lab();
        }
        let now = self.world.ticks();
        if self.monitor.sample_due(now) {
            self.sample();
        }
        if self.monitor.inventory_due(now) && !self.world.read_inventory() {
            self.monitor.inventory_done();
        }
    }

    fn sample(&mut self) {
        let start = Instant::now();
        let sample = self.world.sample(self.inventory.as_deref(), &self.outputs);
        let duration = start.elapsed().as_secs_f64() * 1000.0;
        let ticks = self.world.ticks();
        let delay = logic::effective_interval(self.prefs.interval, self.monitor.visible, self.prefs.background_eco, false);
        self.monitor.sampled(ticks, delay);
        self.record_lab(&sample, duration);
        if self.prefs.history {
            self.history.retain(|s| s.timestamp > sample.timestamp - HISTORY_AGE);
            self.history.drain(..self.history.len().saturating_sub(HISTORY - 1));
            self.history.push(sample.clone());
            if ticks - self.history_saved >= CHECKPOINT {
                self.history_saved = ticks;
                let _ = self.store.save_history(&self.history);
            }
        }
        let sample = Box::new(sample);
        self.live = Some(sample.clone());
        self.out.push(Event::Live(sample));
    }

    fn handle(&mut self, c: Command) {
        let now = self.world.ticks();
        match c {
            Command::Preferences(p) => self.set_preferences(*p),
            Command::OpenSettings(t) => self.world.open(settings_uri(t).into()),
            Command::OpenVolume(id) => {
                let letter = matches!(id.as_bytes(), [l, b':', b'\\'] if l.is_ascii_alphabetic());
                if letter && self.inventory.as_ref().is_some_and(|i| i.volumes.iter().any(|v| v.id == id)) {
                    self.world.open(id);
                } else {
                    self.toast("Ce lecteur n’est plus là.");
                }
            }
            Command::Audio { volume, muted } => match self.world.audio(volume.map(|v| v.min(100)), muted) {
                Ok(mut a) => {
                    a.outputs = self.outputs.clone();
                    if let Some(live) = &mut self.live {
                        live.audio = Metric::new(Some(a), "Windows Core Audio");
                        self.out.push(Event::Live(live.clone()));
                    }
                }
                Err(_) => self.toast("Le volume n’a pas pu être changé."),
            },
            Command::Refresh => {
                if let Err(e) = self.monitor.refresh(now) {
                    self.toast(e);
                }
            }
            Command::Focus(action) => {
                self.focus_tick();
                if let Err(e) = self.focus.command(action, self.world.now()) {
                    self.toast(e);
                }
                self.emit_focus();
            }
            Command::ChooseImage(target) => {
                let known = match &target {
                    ImageTarget::Avatar => true,
                    ImageTarget::Device(id) => self.inventory.as_ref().is_some_and(|i| i.devices.iter().any(|d| d.id == *id)),
                };
                if known && !self.dialog {
                    self.dialog = self.world.choose_image(target);
                }
            }
            Command::RemoveAvatar => {
                self.store.remove_avatar();
                self.own_avatar = false;
                self.out.push(Event::Image(ImageTarget::Avatar, self.photo.clone()));
            }
            Command::Reset => self.reset(),
            Command::LabStart { name, duration_ms, metrics } => self.start_lab(&name, duration_ms, metrics),
            Command::LabStop => self.stop_lab(),
            Command::LabDelete(id) => {
                if self.active.as_ref() == Some(&id) {
                    self.stop_lab();
                }
                self.lab.retain(|s| s.id != id);
                self.save_lab();
                self.emit_lab();
            }
            Command::LabExport(id, format) => match self.lab.iter().find(|s| s.id == id) {
                Some(s) => {
                    let (name, content) = (format!("orbit-labo-{}.{}", s.started_at, extension(format)), lab::export(s, format));
                    self.export("Exporter la session anonymisée", name, content);
                }
                None => self.toast("Cette session n’existe plus."),
            },
            Command::HistoryExport(ExportFormat::Html) => self.toast("L’historique s’exporte en JSON ou en CSV."),
            Command::HistoryExport(_) if self.history.is_empty() => self.toast("Aucune mesure enregistrée à exporter."),
            Command::HistoryExport(format) => {
                let content = lab::export_history(&self.history, self.prefs.interval, format);
                self.export("Exporter les mesures anonymisées", format!("orbit-historique.{}", extension(format)), content);
            }
            Command::HistoryClear => {
                self.history.clear();
                self.store.clear_history();
                self.out.push(Event::History(Vec::new()));
            }
            Command::ReadApps => {
                if !self.reading_apps {
                    self.reading_apps = self.world.read_apps();
                }
                if !self.reading_apps {
                    self.out.push(Event::Apps(None));
                }
            }
            Command::Install(ids) => {
                if self.installing() {
                    return self.toast("Une installation est déjà en cours.");
                }
                self.installs.clear();
                for id in ids {
                    if self.installs.iter().all(|(i, _)| *i != id) {
                        self.installs.push((id, Step::Waiting));
                    }
                }
                self.next_install();
            }
            Command::InstallCancel => {
                for (_, s) in self.installs.iter_mut().filter(|(_, s)| *s == Step::Waiting) {
                    *s = Step::Cancelled;
                }
                self.out.push(Event::Installs(self.installs.clone()));
            }
            Command::SaveAppList(ids) if ids.is_empty() => self.toast("Cochez d’abord des applis."),
            Command::SaveAppList(ids) => self.export("Enregistrer ma liste d’applis", "mes-applis.json".into(), apps::write_list(&ids)),
            // L'interface attend chaque réponse avant de redemander.
            Command::Tweaks(changes) => {
                if !self.world.tweaks(changes) {
                    self.handle(Command::Done(Done::Tweaks(Default::default(), Some("Windows n’a pas pu lire ces réglages."))));
                }
            }
            Command::Maintain(job) => {
                if !self.world.maintain(job) {
                    self.handle(Command::Done(Done::Maintain(Default::default(), Some("Windows n’a pas pu lancer ce travail.".into()))));
                }
            }
            Command::OpenTool(i) => {
                if let Some(path) = maintain::tool(i) {
                    self.world.open(path);
                }
            }
            Command::RestorePoint => {
                if !self.world.restore_point() {
                    self.handle(Command::Done(Done::RestorePoint("Le point de restauration n’a pas pu être lancé.")));
                }
            }
            Command::OpenAppList => {
                if !self.dialog {
                    self.dialog = self.world.open_app_list();
                }
            }
            Command::Visible(v) => self.monitor.set_visible(v, now),
            Command::HardwareChanged => self.monitor.hardware_changed(now),
            Command::Suspend => self.monitor.suspend(),
            Command::Resume => {
                if self.monitor.resume(now) {
                    self.world.forget();
                    self.usage = None;
                    self.focus_tick();
                    self.emit_focus();
                }
            }
            Command::Show => self.out.push(Event::Show),
            Command::Quit => self.out.push(Event::Quit),
            Command::Window(b) => {
                if self.window != Some(b) && self.store.save_window(b).is_ok() {
                    self.window = Some(b);
                }
            }
            Command::Done(d) => self.done(d),
            // Traité par la boucle.
            Command::Shutdown => {}
        }
    }

    fn done(&mut self, d: Done) {
        match d {
            Done::Inventory(r) => self.set_inventory(*r),
            Done::Image(target, result) => {
                self.dialog = false;
                match result {
                    None => {}
                    Some(Err(e)) => self.toast(e),
                    Some(Ok((picture, file))) => {
                        match &target {
                            ImageTarget::Avatar => self.own_avatar = true,
                            ImageTarget::Device(id) => {
                                self.prefs.devices.entry(id.clone()).or_default().image = Some(file);
                                self.save_preferences();
                                self.out.push(Event::Preferences(Box::new(self.prefs.clone())));
                            }
                        }
                        self.out.push(Event::Image(target, Some(picture)));
                    }
                }
            }
            Done::Export(result) => {
                self.dialog = false;
                if let Some(ok) = result {
                    self.toast(if ok { "Fichier enregistré." } else { "Le fichier n’a pas pu être écrit." });
                }
            }
            Done::Apps(result) => {
                self.reading_apps = false;
                if let Err(e) = &result {
                    self.toast(e.as_str());
                }
                self.out.push(Event::Apps(result.ok()));
            }
            Done::Installed(id, step) => {
                if let Some(i) = self.installs.iter_mut().find(|(i, _)| *i == id) {
                    i.1 = step;
                }
                self.next_install();
            }
            Done::AppList(result) => {
                self.dialog = false;
                match result {
                    None => {}
                    Some(Ok(ids)) => self.out.push(Event::AppList(ids)),
                    Some(Err(e)) => self.toast(e),
                }
            }
            Done::Tweaks(states, error) => {
                if let Some(e) = error {
                    self.toast(e);
                }
                self.out.push(Event::Tweaks(states));
            }
            Done::Maintain(present, message) => {
                if let Some(m) = &message {
                    self.toast(m.clone());
                }
                self.out.push(Event::Maintain(present, message));
            }
            Done::RestorePoint(message) => {
                self.toast(message);
                self.out.push(Event::RestorePoint);
            }
            Done::Opened(ok) => {
                if !ok {
                    self.toast("Windows n’a pas pu ouvrir cette page.");
                }
            }
        }
    }

    fn installing(&self) -> bool {
        self.installs.iter().any(|(_, s)| matches!(s, Step::Waiting | Step::Installing))
    }

    /// Lance l'appli suivante, ou annonce la fin.
    fn next_install(&mut self) {
        while let Some((id, step)) = self.installs.iter_mut().find(|(_, s)| *s == Step::Waiting) {
            if self.world.install(id.clone()) {
                *step = Step::Installing;
                break;
            }
            *step = Step::Failed("Windows a refusé de lancer l’installation.".into());
        }
        self.out.push(Event::Installs(self.installs.clone()));
        if self.installs.is_empty() || self.installing() {
            return;
        }
        let failed = self.installs.iter().filter(|(_, s)| matches!(s, Step::Failed(_))).count();
        let mut text = match failed {
            0 => "Installation terminée.".to_string(),
            1 => "Installation terminée, avec un échec.".into(),
            n => format!("Installation terminée, avec {n} échecs."),
        };
        if self.installs.iter().any(|(_, s)| *s == Step::Restart) {
            text += " Redémarrez le PC pour tout finir.";
        }
        if self.prefs.notifications && !self.monitor.visible {
            self.world.notify("Applis", &text);
        }
        self.toast(text);
    }

    fn set_inventory(&mut self, r: Reading) {
        self.monitor.inventory_done();
        let mut inventory = r.inventory;
        // Un périphérique débranché reste affiché, sans batterie inventée.
        for old in self.inventory.take().into_iter().flat_map(|i| i.devices) {
            if !inventory.devices.iter().any(|d| d.id == old.id) {
                let battery = Metric { value: None, state: MetricState::TemporarilyUnavailable, ..old.battery };
                inventory.devices.push(Peripheral { presence: Presence::Disconnected, battery, ..old });
            }
        }
        if let Ok(o) = r.outputs {
            self.outputs = o;
        }
        if self.photo != r.photo {
            self.photo = r.photo;
            if !self.own_avatar {
                self.out.push(Event::Image(ImageTarget::Avatar, self.photo.clone()));
            }
        }
        self.store.log_issues(&inventory.issues);
        let inventory = Box::new(inventory);
        self.inventory = Some(inventory.clone());
        self.out.push(Event::Inventory(inventory));
    }

    fn save_preferences(&mut self) {
        if self.store.save_preferences(&self.prefs).is_err() {
            self.toast("Les préférences n’ont pas pu être enregistrées.");
        }
    }

    fn set_preferences(&mut self, mut p: Preferences) {
        if let Err(e) = logic::validate_preferences(&p) {
            self.toast(e);
            self.out.push(Event::Preferences(Box::new(self.prefs.clone())));
            return;
        }
        if p.start_at_login != self.prefs.start_at_login && !self.world.start_at_login(p.start_at_login) {
            p.start_at_login = self.prefs.start_at_login;
            self.toast("Windows a refusé de changer le lancement au démarrage.");
        }
        if (p.interval, p.background_eco) != (self.prefs.interval, self.prefs.background_eco) {
            self.monitor.sample_now(self.world.ticks());
        }
        if self.prefs.history && !p.history {
            self.history.clear();
            self.store.clear_history();
        }
        if self.prefs.focus_history && !p.focus_history {
            self.focus.state.history.clear();
            self.store.clear_focus();
            self.emit_focus();
        }
        self.prefs = p;
        self.save_preferences();
        self.out.push(Event::Preferences(Box::new(self.prefs.clone())));
    }

    fn emit_focus(&mut self) {
        self.world.focusing(self.focus.state.running);
        self.out.push(Event::Focus(self.focus.state.clone()));
    }

    fn focus_tick(&mut self) {
        if self.focus.tick(self.world.now(), self.prefs.focus_history) {
            self.emit_focus();
            if self.prefs.focus_history {
                let _ = self.store.save_focus(&self.focus.state.history);
            }
            if self.prefs.notifications {
                self.world.notify("Concentration", "Session terminée. Prenez une petite pause.");
            }
        }
    }

    fn session(&self) -> Option<&LabSession> {
        let id = self.active.as_ref()?;
        self.lab.iter().find(|s| s.id == *id)
    }

    fn emit_lab(&mut self) {
        self.out.push(Event::Lab(self.lab.clone(), self.active.clone()));
    }

    fn save_lab(&mut self) {
        self.lab_saved = self.world.ticks();
        if self.store.save_lab(&self.lab).is_err() {
            self.toast("Les sessions du labo n’ont pas pu être enregistrées.");
        }
    }

    fn start_lab(&mut self, name: &str, duration_ms: i64, metrics: Vec<LabMetric>) {
        if self.active.is_some() {
            return self.toast("Une session est déjà en cours.");
        }
        let name = match lab::validate_start(name, duration_ms, &metrics) {
            Ok(n) => n,
            Err(e) => return self.toast(e),
        };
        let started_at = self.world.now();
        // L'horloge peut reculer : jamais deux sessions avec le même id.
        let id = (started_at..).map(|t| format!("{t:x}")).find(|id| self.lab.iter().all(|s| s.id != *id)).unwrap_or_default();
        self.lab.drain(..self.lab.len().saturating_sub(LAB_SESSIONS - 1));
        self.lab.push(LabSession {
            id: id.clone(),
            name,
            started_at,
            ended_at: None,
            duration_ms,
            interval_ms: self.prefs.interval,
            metrics,
            points: Vec::new(),
            version: 1,
        });
        self.active = Some(id);
        // Premier relevé, pour que la charge d'Orbit soit connue dès le premier point.
        self.usage = None;
        self.own_usage();
        self.save_lab();
        self.emit_lab();
    }

    fn stop_lab(&mut self) {
        let now = self.world.now();
        let Some(id) = self.active.take() else { return };
        if let Some(s) = self.lab.iter_mut().find(|s| s.id == id) {
            // Après une veille, l'heure a pu dépasser de loin la durée demandée.
            s.ended_at = Some(now.min(s.started_at + s.duration_ms));
        }
        self.save_lab();
        self.emit_lab();
    }

    /// Charge d'Orbit depuis le relevé précédent (100 = un cœur) et sa mémoire.
    fn own_usage(&mut self) -> (Option<f64>, Option<f64>) {
        let (cpu, memory) = self.world.usage();
        let before = std::mem::replace(&mut self.usage, cpu.map(|c| (self.world.ticks(), c)));
        let load = before.zip(self.usage).filter(|((t0, c0), (t1, c1))| t1 > t0 && c1 >= c0);
        (load.map(|((t0, c0), (t1, c1))| 100.0 * (c1 - c0) / (t1 - t0) as f64), memory)
    }

    fn record_lab(&mut self, sample: &LiveSample, duration: f64) {
        let Some(id) = self.active.clone() else { return };
        let (cpu, memory) = self.own_usage();
        let point = lab::record(sample, SelfUsage { cpu, memory, collector_duration: Some(duration) });
        let Some(s) = self.lab.iter_mut().find(|s| s.id == id) else { return };
        s.points.push(point);
        let full = s.points.len() >= LAB_POINTS;
        self.out.push(Event::LabPoint(id, point));
        if full {
            self.stop_lab();
        } else if self.world.ticks() - self.lab_saved >= CHECKPOINT {
            self.save_lab();
        }
    }

    fn export(&mut self, title: &'static str, name: String, content: String) {
        if !self.dialog {
            self.dialog = self.world.export(title, name, content);
        }
    }

    fn reset(&mut self) {
        self.store.reset();
        let images = std::mem::take(&mut self.prefs.devices).into_iter().filter(|(_, d)| d.image.is_some());
        self.out.extend(images.map(|(id, _)| Event::Image(ImageTarget::Device(id), None)));
        self.prefs = Preferences::default();
        self.world.start_at_login(false);
        self.focus = FocusTimer::default();
        self.history.clear();
        self.lab.clear();
        self.active = None;
        self.window = None;
        self.own_avatar = false;
        self.monitor.sample_now(self.world.ticks());
        self.out.push(Event::Preferences(Box::default()));
        self.out.push(Event::Image(ImageTarget::Avatar, self.photo.clone()));
        self.out.push(Event::History(Vec::new()));
        self.emit_focus();
        self.emit_lab();
    }

    fn shutdown(&mut self) {
        self.stop_lab();
        if self.prefs.history && !self.history.is_empty() {
            let _ = self.store.save_history(&self.history);
        }
        // Le bouton « Quitter complètement » ferme même si la croix range la fenêtre près de l'horloge.
        self.out.push(Event::Quit);
    }
}

fn extension(f: ExportFormat) -> &'static str {
    match f {
        ExportFormat::Json => "json",
        ExportFormat::Csv => "csv",
        ExportFormat::Html => "html",
    }
}

/// Les seules pages que l'interface peut ouvrir.
fn settings_uri(t: SettingsTarget) -> &'static str {
    use SettingsTarget::*;
    match t {
        Wifi => "ms-settings:network-wifi",
        Bluetooth => "ms-settings:bluetooth",
        Vpn => "ms-settings:network-vpn",
        Airplane => "ms-settings:network-airplanemode",
        Sound => "ms-settings:sound",
        Display | Hdr => "ms-settings:display",
        Graphics => "ms-settings:display-advancedgraphics",
        AdvancedDisplay => "ms-settings:display-advanced",
        Storage => "ms-settings:storagesense",
        Cleanup => "ms-settings:storagepolicies",
        Account => "ms-settings:yourinfo",
        Accounts => "ms-settings:emailandaccounts",
        Security => "windowsdefender:",
        Updates => "ms-settings:windowsupdate",
        Notifications => "ms-settings:notifications",
        Power => "ms-settings:powersleep",
        Network => "ms-settings:network-status",
        Focus => "ms-settings:quiethours",
        Accessibility => "ms-settings:easeofaccess",
        Personalization => "ms-settings:personalization",
    }
}

#[cfg(test)]
#[path = "engine_tests.rs"]
mod tests;
