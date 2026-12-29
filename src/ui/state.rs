//! Ce que toutes les pages lisent. Seuls `apply` et l'interface le modifient.
use crate::core::{Bootstrap, Command, Core, Event};
use crate::diagnostics::lab::LabSession;
use crate::model::*;
use rust_glass::prelude::*;
use std::collections::HashMap;

/// Clé de l'avatar dans `AppState::images` ; les autres clés sont des ids de périphériques.
pub const AVATAR: &str = "avatar";
/// Mesures gardées en mémoire.
pub const HISTORY: usize = 1200;
const LAB_POINTS: usize = 3600;

pub struct AppState {
    pub core: Core,
    pub prefs: Preferences,
    pub inventory: Option<Box<Inventory>>,
    pub live: Option<Box<LiveSample>>,
    pub history: Vec<LiveSample>,
    pub lab: Vec<LabSession>,
    pub lab_active: Option<String>,
    pub focus: FocusState,
    pub images: HashMap<String, ImageId>,
    pub search: bool,
}

impl AppState {
    pub fn new(core: Core, b: Bootstrap) -> Self {
        Self {
            core,
            prefs: b.preferences,
            inventory: None,
            live: None,
            history: b.history,
            lab: b.lab,
            lab_active: None,
            focus: b.focus,
            images: HashMap::new(),
            search: false,
        }
    }

    pub fn navigate(&mut self, page: Page) {
        self.edit(|p| p.page = page);
    }

    /// Modifie les préférences : visible tout de suite, enregistré par le cœur.
    pub fn edit(&mut self, f: impl FnOnce(&mut Preferences)) {
        f(&mut self.prefs);
        self.core.send(Command::Preferences(Box::new(self.prefs.clone())));
    }

    pub fn set_image(&mut self, ctx: &mut Context, target: &ImageTarget, picture: Option<Picture>) {
        let key = match target {
            ImageTarget::Avatar => AVATAR.to_string(),
            ImageTarget::Device(id) => id.clone(),
        };
        let new = picture.map(|p| ctx.add_image(p.width, p.height, p.rgba));
        let old = match new {
            Some(id) => self.images.insert(key, id),
            None => self.images.remove(&key),
        };
        if let Some(old) = old {
            ctx.remove_image(old);
        }
    }

    /// `Show` et `Quit` sont traités par la fenêtre.
    pub fn apply(&mut self, ctx: &mut Context, e: Event) {
        match e {
            Event::Live(s) => {
                // Une action audio renvoie aussi l'état : jamais deux points au même instant.
                if self.history.last().is_none_or(|l| l.timestamp != s.timestamp) {
                    if self.history.len() >= HISTORY {
                        self.history.remove(0);
                    }
                    self.history.push((*s).clone());
                }
                self.live = Some(s);
            }
            Event::Inventory(i) => self.inventory = Some(i),
            Event::Preferences(p) => self.prefs = *p,
            Event::Focus(f) => self.focus = f,
            Event::Lab(sessions, active) => (self.lab, self.lab_active) = (sessions, active),
            Event::LabPoint(id, point) => {
                if let Some(s) = self.lab.iter_mut().find(|s| s.id == id)
                    && s.points.last().is_none_or(|p| p.timestamp != point.timestamp)
                    && s.points.len() < LAB_POINTS
                {
                    s.points.push(point);
                }
            }
            Event::History(h) => self.history = h,
            Event::Image(target, picture) => self.set_image(ctx, &target, picture),
            Event::Toast(t) => ctx.toast(None, t),
            Event::Show | Event::Quit => {}
        }
    }

    pub fn device_name<'a>(&'a self, d: &'a Peripheral) -> &'a str {
        self.prefs.devices.get(&d.id).and_then(|p| p.name.as_deref()).filter(|n| !n.is_empty()).unwrap_or(&d.name)
    }
    pub fn device_category(&self, d: &Peripheral) -> Category {
        self.prefs.devices.get(&d.id).and_then(|p| p.category).unwrap_or(d.category)
    }
    pub fn device_connection(&self, d: &Peripheral) -> Connection {
        self.prefs.devices.get(&d.id).and_then(|p| p.connection).unwrap_or(d.connection)
    }
    pub fn device_hidden(&self, d: &Peripheral) -> bool {
        self.prefs.devices.get(&d.id).and_then(|p| p.hidden).unwrap_or(false)
    }
    pub fn display_name<'a>(&'a self, d: &'a Display) -> &'a str {
        self.prefs.monitor_names.get(&d.id).filter(|n| !n.is_empty()).unwrap_or(&d.name)
    }
}

pub fn category_icon(c: Category) -> Icon {
    match c {
        Category::Keyboard => Icon::Keyboard,
        Category::Mouse => Icon::Mouse,
        Category::Headset => Icon::Headset,
        Category::Controller => Icon::Gamepad,
        Category::Audio => Icon::Volume,
        Category::Receiver => Icon::Wifi,
        Category::Other => Icon::Bluetooth,
    }
}
