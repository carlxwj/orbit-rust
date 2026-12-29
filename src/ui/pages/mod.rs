//! Une page par module : `State` garde ce qui lui est propre, `show` la dessine.
pub mod overview;
pub mod performance;
pub mod hardware;
pub mod devices;
pub mod displays;
pub mod storage;
pub mod network;
pub mod audio;
pub mod account;
pub mod focus;
pub mod settings;
pub mod diagnostics;
pub mod lab;
pub mod topology;
pub mod history;
pub mod install;
pub mod maintain;
pub mod optimize;

use super::state::AppState;
use crate::model::Page;
use rust_glass::prelude::*;

#[derive(Default)]
pub struct Pages {
    pub overview: overview::State,
    pub performance: performance::State,
    pub hardware: hardware::State,
    pub devices: devices::State,
    pub displays: displays::State,
    pub storage: storage::State,
    pub network: network::State,
    pub audio: audio::State,
    pub account: account::State,
    pub focus: focus::State,
    pub settings: settings::State,
    pub diagnostics: diagnostics::State,
    pub lab: lab::State,
    pub topology: topology::State,
    pub history: history::State,
    pub install: install::State,
    pub optimize: optimize::State,
    pub maintain: maintain::State,
}

impl Pages {
    pub fn show(&mut self, ui: &mut Ui, app: &mut AppState) {
        if app.prefs.page != Page::Optimize {
            app.tweaks.asked = false;
        }
        if app.prefs.page != Page::Maintain {
            app.maintain.asked = false;
        }
        match app.prefs.page {
            Page::Overview => overview::show(ui, app, &mut self.overview),
            Page::Performance => performance::show(ui, app, &mut self.performance),
            Page::Hardware => hardware::show(ui, app, &mut self.hardware),
            Page::Devices => devices::show(ui, app, &mut self.devices),
            Page::Displays => displays::show(ui, app, &mut self.displays),
            Page::Storage => storage::show(ui, app, &mut self.storage),
            Page::Network => network::show(ui, app, &mut self.network),
            Page::Audio => audio::show(ui, app, &mut self.audio),
            Page::Account => account::show(ui, app, &mut self.account),
            Page::Focus => focus::show(ui, app, &mut self.focus),
            Page::Settings => settings::show(ui, app, &mut self.settings),
            Page::Diagnostics => diagnostics::show(ui, app, &mut self.diagnostics),
            Page::Lab => lab::show(ui, app, &mut self.lab),
            Page::Topology => topology::show(ui, app, &mut self.topology),
            Page::History => history::show(ui, app, &mut self.history),
            Page::Install => install::show(ui, app, &mut self.install),
            Page::Optimize => optimize::show(ui, app, &mut self.optimize),
            Page::Maintain => maintain::show(ui, app, &mut self.maintain),
        }
    }
}

pub const ALL: [Page; 18] = [
    Page::Overview,
    Page::Performance,
    Page::Hardware,
    Page::Devices,
    Page::Displays,
    Page::Storage,
    Page::Network,
    Page::Audio,
    Page::Account,
    Page::Focus,
    Page::Settings,
    Page::Diagnostics,
    Page::Lab,
    Page::Topology,
    Page::History,
    Page::Install,
    Page::Optimize,
    Page::Maintain,
];

pub fn title(p: Page) -> &'static str {
    match p {
        Page::Overview => "Accueil",
        Page::Performance => "Performances",
        Page::Hardware => "Matériel",
        Page::Devices => "Périphériques",
        Page::Displays => "Écrans",
        Page::Storage => "Stockage",
        Page::Network => "Réseau",
        Page::Audio => "Audio",
        Page::Account => "Mon compte",
        Page::Focus => "Concentration",
        Page::Settings => "Paramètres",
        Page::Diagnostics => "Diagnostics",
        Page::Lab => "Performance Lab",
        Page::Topology => "Cartographie",
        Page::Install => "Installation",
        Page::Optimize => "Optimisation",
        Page::Maintain => "Entretien",
        Page::History => "Historique",
    }
}

pub fn description(p: Page) -> &'static str {
    match p {
        Page::Overview => "L’essentiel de votre PC au même endroit.",
        Page::Performance => "Charge, mémoire, disques et réseau en direct.",
        Page::Hardware => "Les composants de votre ordinateur.",
        Page::Devices => "Vos appareils, leurs connexions et leurs batteries.",
        Page::Displays => "Résolution, fréquence et HDR, écran par écran.",
        Page::Storage => "Vos volumes et vos disques physiques.",
        Page::Network => "Vos connexions et votre activité réseau.",
        Page::Audio => "Le volume et la sortie de son de Windows.",
        Page::Account => "Votre profil Windows.",
        Page::Focus => "Un minuteur pour travailler sans interruption.",
        Page::Settings => "L’apparence et le comportement d’Orbit.",
        Page::Diagnostics => "Un état de santé fondé sur des mesures vérifiées.",
        Page::Lab => "Mesurez, comparez, exportez.",
        Page::Topology => "Ce qui est relié à quoi, d’après Windows.",
        Page::Install => "Cochez vos applis : elles s’installent à la suite.",
        Page::Optimize => "Des réglages Windows utiles, tous réversibles.",
        Page::Maintain => "Réparer, nettoyer et alléger Windows.",
        Page::History => "Vos mesures locales au fil du temps.",
    }
}

pub fn icon(p: Page) -> Icon {
    match p {
        Page::Overview => Icon::Home,
        Page::Performance => Icon::Wave,
        Page::Hardware => Icon::Cpu,
        Page::Devices => Icon::Keyboard,
        Page::Displays => Icon::Desktop,
        Page::Storage => Icon::Disk,
        Page::Network => Icon::Wifi,
        Page::Audio => Icon::Volume,
        Page::Account => Icon::User,
        Page::Focus => Icon::Moon,
        Page::Settings => Icon::Gear,
        Page::Diagnostics => Icon::Shield,
        Page::Lab => Icon::Flask,
        Page::Topology => Icon::Network,
        Page::Install => Icon::Download,
        Page::Optimize => Icon::Sliders,
        Page::Maintain => Icon::Sparkles,
        Page::History => Icon::Calendar,
    }
}
