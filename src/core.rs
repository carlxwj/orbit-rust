//! Le cœur : un fil qui possède les préférences, la collecte, l'historique, le minuteur et le labo.
//! L'interface lui envoie des `Command` et reçoit des `Event`.
use crate::apps::Step;
use crate::diagnostics::lab::{LabMetric, LabPoint, LabSession};
use crate::engine::Engine;
use crate::machine::Machine;
use crate::maintain::Job;
use crate::model::*;
use crate::native::Read;
use crate::storage::{Store, WindowBounds};
use crate::tweaks::States;
use std::collections::BTreeSet;
use std::path::PathBuf;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::time::{Duration, Instant};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FocusAction {
    Start,
    Pause,
    Reset,
    /// Minutes, de 1 à 180.
    Duration(u32),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ExportFormat {
    Json,
    Csv,
    Html,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Command {
    /// Remplace toutes les préférences (validées, enregistrées, puis renvoyées par `Event::Preferences`).
    Preferences(Box<Preferences>),
    OpenSettings(SettingsTarget),
    /// Ouvre un volume connu de l'inventaire dans l'Explorateur.
    OpenVolume(String),
    Audio { volume: Option<u8>, muted: Option<bool> },
    /// Relit l'inventaire (au plus une fois toutes les 10 s).
    Refresh,
    Focus(FocusAction),
    /// Ouvre le choix de fichier Windows, puis enregistre l'image.
    ChooseImage(ImageTarget),
    RemoveAvatar,
    /// Efface préférences, images et historiques. L'interface a déjà demandé confirmation.
    Reset,
    LabStart { name: String, duration_ms: i64, metrics: Vec<LabMetric> },
    LabStop,
    LabDelete(String),
    LabExport(String, ExportFormat),
    HistoryExport(ExportFormat),
    /// L'interface a déjà demandé confirmation.
    HistoryClear,
    /// Cherche les applis déjà installées (une quinzaine de secondes, avec Internet).
    ReadApps,
    /// Installe ces applis l'une après l'autre. L'interface a déjà fait choisir l'utilisateur.
    Install(Vec<String>),
    /// Vide la file ; l'installation en cours va au bout.
    InstallCancel,
    SaveAppList(BTreeSet<String>),
    OpenAppList,
    /// Change ces réglages Windows ; liste vide : les lire seulement.
    Tweaks(Vec<(&'static str, bool)>),
    RestorePoint,
    Maintain(Job),
    /// Outil de Windows, par son rang.
    OpenTool(usize),
    /// La fenêtre est visible, ou cachée/réduite.
    Visible(bool),
    /// Un périphérique ou un écran a changé.
    HardwareChanged,
    Suspend,
    Resume,
    /// Demandes de la zone de notification, rendues à l'interface.
    Show,
    Quit,
    /// Nouvelle position de la fenêtre, à enregistrer.
    Window(WindowBounds),
    /// Un travail lancé dans un autre fil est fini.
    Done(Done),
    /// Enregistre tout et arrête le fil.
    Shutdown,
}

/// Résultat d'un travail trop long pour le fil du cœur.
#[derive(Clone, Debug, PartialEq)]
pub enum Done {
    Inventory(Box<Reading>),
    /// `None` : choix annulé. Sinon l'image et le nom de son fichier.
    Image(ImageTarget, Option<Result<(Picture, String), &'static str>>),
    /// `None` : enregistrement annulé. Sinon, écrit ou non.
    Export(Option<bool>),
    Opened(bool),
    Apps(Result<BTreeSet<String>, String>),
    Installed(String, Step),
    /// `None` : choix annulé.
    AppList(Option<Result<BTreeSet<String>, &'static str>>),
    Tweaks(States, Option<&'static str>),
    /// Le message à montrer.
    RestorePoint(&'static str),
    /// Applis intégrées présentes, et le message à montrer.
    Maintain(BTreeSet<&'static str>, Option<String>),
}

/// L'inventaire et ce qui se lit avec lui.
#[derive(Clone, Debug, PartialEq)]
pub struct Reading {
    pub inventory: Inventory,
    pub outputs: Read<Vec<AudioOutput>>,
    /// Image du compte Windows.
    pub photo: Option<Picture>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Event {
    Live(Box<LiveSample>),
    Inventory(Box<Inventory>),
    Preferences(Box<Preferences>),
    Focus(FocusState),
    /// Toutes les sessions, et l'id de celle en cours.
    Lab(Vec<LabSession>, Option<String>),
    LabPoint(String, LabPoint),
    /// L'historique remplacé en entier.
    History(Vec<LiveSample>),
    /// Image choisie ou retirée (`None`).
    Image(ImageTarget, Option<Picture>),
    /// Applis déjà installées ; `None` : lecture impossible, un message l'a dit.
    Apps(Option<BTreeSet<String>>),
    /// La file d'installation, dans l'ordre.
    Installs(Vec<(String, Step)>),
    /// Liste ouverte depuis un fichier.
    AppList(BTreeSet<String>),
    /// État réel des réglages Windows ; un réglage illisible n'y est pas.
    Tweaks(States),
    /// Le point de restauration est fini, réussi ou non.
    RestorePoint,
    /// Le travail demandé est fini. Applis intégrées présentes, et ce qui s'est passé.
    Maintain(BTreeSet<&'static str>, Option<String>),
    /// Message court à montrer.
    Toast(String),
    /// Ramener la fenêtre devant (zone de notification, seconde ouverture).
    Show,
    /// Quitter vraiment, même si la fermeture range dans la zone de notification.
    Quit,
}

/// Ce que l'interface reçoit avant sa première image.
#[derive(Clone, Debug, Default)]
pub struct Bootstrap {
    pub preferences: Preferences,
    pub focus: FocusState,
    pub history: Vec<LiveSample>,
    pub lab: Vec<LabSession>,
    pub images: Vec<(ImageTarget, Picture)>,
    pub window: Option<WindowBounds>,
}

/// La poignée gardée par l'interface.
#[derive(Clone)]
pub struct Core(pub Sender<Command>);

impl Core {
    pub fn send(&self, c: Command) {
        let _ = self.0.send(c);
    }

    /// Fait tout enregistrer et attend la fin du fil, 2 s au plus.
    pub fn stop(&self) {
        let end = Instant::now() + Duration::from_secs(2);
        // Le fil fini, personne ne reçoit plus : l'envoi échoue.
        while self.0.send(Command::Shutdown).is_ok() && Instant::now() < end {
            std::thread::sleep(Duration::from_millis(5));
        }
    }
}

/// Lit les fichiers de `dir`, lance le fil, et appelle `wake` après chaque lot d'événements envoyé.
pub fn start(dir: PathBuf, wake: impl Fn() + Send + Sync + 'static) -> (Core, Receiver<Event>, Bootstrap) {
    let (commands, received) = channel();
    let (events, rx) = channel();
    let (engine, bootstrap) = Engine::load(Machine::new(dir.clone(), commands.clone()), Store::new(dir));
    let _ = std::thread::Builder::new().name("orbit-core".into()).spawn(move || crate::engine::run(engine, received, events, wake));
    (Core(commands), rx, bootstrap)
}
