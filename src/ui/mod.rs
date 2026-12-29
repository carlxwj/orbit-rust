//! La fenêtre d'Orbit : barre latérale de verre, page qui défile dessous, boutons de fenêtre.
pub mod chart;
pub mod kit;
pub mod pages;
pub mod search;
pub mod state;
pub mod theme;

use crate::core::{Command, Event};
use crate::format;
use crate::model::Page;
use kit::{GAP, clickable, round_button, text};
use pages::{Pages, description, icon, title};
use rust_glass::context::HostCommand;
use rust_glass::input::Key;
use rust_glass::prelude::*;
use rust_glass::winit::window::Window;
use state::AppState;
use std::sync::{Arc, OnceLock};
use std::sync::mpsc::Receiver;
use theme::*;

/// Ordre de la barre latérale ; Alt+1 à Alt+9 ouvrent les neuf premières.
const NAVIGATION: [Page; 17] = [
    Page::Overview,
    Page::Performance,
    Page::Hardware,
    Page::Devices,
    Page::Displays,
    Page::Storage,
    Page::Network,
    Page::Audio,
    Page::Diagnostics,
    Page::Install,
    Page::Optimize,
    Page::Maintain,
    Page::Lab,
    Page::History,
    Page::Topology,
    Page::Focus,
    Page::Settings,
];
const MARGIN: f32 = 12.0;
const TOP: f32 = 44.0;

pub struct Shell {
    pub app: AppState,
    pub pages: Pages,
    search: search::State,
    rx: Receiver<Event>,
    window: Option<Arc<Window>>,
    images: Vec<(crate::model::ImageTarget, crate::model::Picture)>,
    refreshed: Option<f64>,
    quitting: bool,
    /// Position enregistrée, appliquée à la création de la fenêtre.
    bounds: Option<crate::storage::WindowBounds>,
    /// Rempli dès que la fenêtre existe : c'est par lui que le cœur la réveille.
    pub waker: Arc<OnceLock<rust_glass::context::Waker>>,
}

impl Shell {
    pub fn new(core: crate::core::Core, rx: Receiver<Event>, mut b: crate::core::Bootstrap) -> Self {
        let images = std::mem::take(&mut b.images);
        let bounds = b.window;
        Self {
            app: AppState::new(core, b),
            pages: Pages::default(),
            search: Default::default(),
            rx,
            window: None,
            images,
            refreshed: None,
            quitting: false,
            bounds,
            waker: Default::default(),
        }
    }

    fn events(&mut self, ctx: &mut Context) {
        while let Ok(e) = self.rx.try_recv() {
            match e {
                Event::Show => ctx.show_window(),
                Event::Quit => {
                    self.quitting = true;
                    ctx.host_commands.push(HostCommand::Close);
                }
                e => self.app.apply(ctx, e),
            }
        }
    }

    fn shortcuts(&mut self, ctx: &mut Context) {
        if ctx.input.modifiers.command && ctx.input.take_key(Key::Char('k')) {
            self.app.search = !self.app.search;
        }
        if ctx.input.modifiers.alt && !self.app.search {
            for (i, c) in ('1'..='9').enumerate() {
                if ctx.input.take_key(Key::Char(c)) {
                    self.app.navigate(NAVIGATION[i]);
                }
            }
        }
    }

    /// Graphite, avec deux lueurs neutres pour que le verre ait quelque chose à courber.
    fn background(&self, ctx: &mut Context) {
        let s = ctx.screen.expand(64.0);
        let glow = self.app.prefs.transparency;
        let accent = theme::accent(self.app.prefs.accent);
        let mut p = ctx.background();
        p.gradient(s, 0.0, Color::hex(0x212121), Color::hex(0x111111), vec2(0.4, 1.0));
        if glow {
            let r = s.width() * 0.34;
            p.shadow(Rect::from_center_size(vec2(s.left() + 150.0, s.top() + 120.0), vec2(r, r)), Corner::Capsule, 220.0, accent.fade(0.16));
            p.shadow(Rect::from_center_size(vec2(s.left() + 110.0, s.bottom() - 90.0), vec2(r * 0.8, r * 0.6)), Corner::Capsule, 200.0, accent.fade(0.10));
            p.shadow(Rect::from_center_size(vec2(s.right() - 160.0, s.top() + 60.0), vec2(r, r * 0.5)), Corner::Capsule, 240.0, Color::white(0.07));
        }
    }

    fn sidebar(&mut self, ui: &mut Ui, zone: Rect, open: bool) {
        let x = zone.left() + 10.0;
        let w = zone.width() - 20.0;
        ui.painter().icon(vec2(zone.left() + if open { 30.0 } else { zone.width() * 0.5 }, zone.top() + 30.0), 24.0, Icon::Orbit, INK);
        if open {
            text(ui, vec2(zone.left() + 50.0, zone.top() + 18.0), "Orbit", 18.0, Weight::Bold, INK, 90.0);
        }
        let fold = rect(zone.right() - 42.0, zone.top() + 14.0, 32.0, 32.0);
        if open && round_button(ui, "fold", fold, Icon::Sidebar, "Replier la barre latérale") {
            self.app.edit(|p| p.collapsed_sidebar = true);
        }
        let mut y = zone.top() + 58.0;
        if !open {
            if round_button(ui, "unfold", rect(zone.center().x - 16.0, y, 32.0, 32.0), Icon::ChevronRight, "Déplier la barre latérale") {
                self.app.edit(|p| p.collapsed_sidebar = false);
            }
            y += 40.0;
        }
        let bottom = zone.bottom() - 108.0;
        ui.in_rect("nav", Rect { min: vec2(x, y), max: vec2(x + w, bottom) }, |ui| {
            ScrollArea::new().id("nav").fade(0.0, 18.0).show(ui, |ui| {
                ui.spacing = 1.0;
                for (i, p) in NAVIGATION.into_iter().enumerate() {
                    if p == Page::Focus {
                        ui.space(8.0);
                    }
                    let shortcut = if i < 9 { format!("{} · Alt+{}", title(p), i + 1) } else { title(p).into() };
                    if self.nav_item(ui, p, open, &shortcut) {
                        self.app.navigate(p);
                        ui.ctx.request_relayout();
                    }
                }
            });
        });

        // En bas : l'état de la collecte, puis le profil.
        let (color, status, detail) = match &self.app.live {
            Some(l) if l.collector.value.is_some() => (GREEN, "Mesures en direct", format::time(l.timestamp)),
            Some(l) => (ORANGE, "Collecte partielle", format::time(l.timestamp)),
            None => (ORANGE, "Connexion au système…", String::new()),
        };
        let y = zone.bottom() - 96.0;
        if open {
            ui.painter().fill(rect(x + 11.0, y + 9.0, 8.0, 8.0), Corner::Capsule, color);
            let used = text(ui, vec2(x + 28.0, y + 4.0), status, 12.5, Weight::Medium, MUTED, w - 40.0);
            text(ui, vec2(x + 36.0 + used, y + 4.0), &detail, 12.5, Weight::Regular, FAINT, w - 44.0 - used);
        } else {
            ui.painter().fill(rect(zone.center().x - 4.0, y + 9.0, 8.0, 8.0), Corner::Capsule, color);
        }
        let me = rect(x, zone.bottom() - 64.0, w, 52.0);
        let (r, h) = clickable(ui, "account", me, "Mon compte", 16.0);
        let active = self.app.prefs.page == Page::Account;
        ui.painter().fill(me, 16.0, Color::white(if active { 0.16 } else { 0.05 + 0.07 * h }));
        let photo = Rect::from_center_size(vec2(if open { me.left() + 27.0 } else { me.center().x }, me.center().y), vec2(34.0, 34.0));
        kit::avatar(ui, photo, &self.app);
        if open {
            let name = self.app.inventory.as_ref().map_or("Votre profil", |i| format::or_unavailable(&i.system.display_name));
            text(ui, vec2(photo.right() + 10.0, me.top() + 8.0), name, 13.5, Weight::Semibold, INK, me.right() - photo.right() - 20.0);
            text(ui, vec2(photo.right() + 10.0, me.top() + 27.0), "Compte Windows", 12.0, Weight::Regular, FAINT, me.right() - photo.right() - 20.0);
        }
        let r = if open { r } else { r.on_hover_text(ui, "Mon compte") };
        if r.clicked() {
            self.app.navigate(Page::Account);
            ui.ctx.request_relayout();
        }
    }

    fn nav_item(&self, ui: &mut Ui, p: Page, open: bool, help: &str) -> bool {
        let r = ui.allocate(vec2(ui.available_width(), if self.app.prefs.compact { 32.0 } else { 34.0 }));
        let active = self.app.prefs.page == p;
        let (resp, h) = clickable(ui, p, r, title(p), 12.0);
        let color = if active { INK } else { MUTED.lerp(INK, h) };
        ui.painter().fill(r, 12.0, Color::white(if active { 0.16 } else { 0.08 * h }));
        let c = vec2(if open { r.left() + 21.0 } else { r.center().x }, r.center().y);
        ui.painter().icon(c, 18.0, icon(p), color);
        if open {
            let weight = if active { Weight::Semibold } else { Weight::Medium };
            text(ui, vec2(r.left() + 42.0, r.center().y - 9.5), title(p), 14.0, weight, color, r.width() - 60.0);
            if p == Page::Focus && self.app.focus.running {
                ui.painter().fill(Rect::from_center_size(vec2(r.right() - 14.0, r.center().y), vec2(7.0, 7.0)), Corner::Capsule, GREEN);
            }
        }
        resp.on_hover_text(ui, help).clicked()
    }

    fn page(&mut self, ui: &mut Ui) {
        let p = self.app.prefs.page;
        ScrollArea::new().id(title(p)).insets(TOP, 28.0).fade(26.0, 0.0).content_width(ui.available_width().min(1320.0) - 44.0).show(ui, |ui| {
            ui.spacing = if self.app.prefs.compact { 10.0 } else { GAP };
            let r = ui.allocate(vec2(ui.available_width(), if p == Page::Overview { 74.0 } else { 58.0 }));
            let mut y = r.top();
            if p == Page::Overview {
                let day = format::long_date(crate::model::now());
                text(ui, vec2(r.left(), y), &day, 13.0, Weight::Medium, FAINT, r.width() - 130.0);
                y += 18.0;
            }
            text(ui, vec2(r.left(), y), title(p), 28.0, Weight::Bold, INK, r.width() - 130.0);
            text(ui, vec2(r.left(), y + 36.0), description(p), 14.0, Weight::Regular, MUTED, r.width() - 130.0);
            self.pages.show(ui, &mut self.app);
        });
    }

    fn tools(&mut self, ui: &mut Ui, zone: Rect) {
        let b = |i: f32| rect(zone.left() + 5.0 + i * 38.0, zone.top() + 5.0, 34.0, 34.0);
        if round_button(ui, "search", b(0.0), Icon::Search, "Rechercher · Ctrl+K") {
            self.app.search = true;
        }
        let waiting = self.refreshed.is_some_and(|t| ui.ctx.time - t < 1.8);
        ui.add_enabled(!waiting, |ui| {
            if round_button(ui, "refresh", b(1.0), Icon::Refresh, "Relire l’inventaire du PC") {
                self.refreshed = Some(ui.ctx.time);
                self.app.core.send(Command::Refresh);
            }
        });
        if waiting {
            ui.ctx.request_repaint_after(std::time::Duration::from_millis(1800));
        }
    }

    fn window_buttons(&mut self, ui: &mut Ui, width: f32) {
        use crate::window::{BUTTON, BAR};
        let big = self.window.as_ref().is_some_and(|w| w.is_maximized());
        let names = ["Réduire", if big { "Rétablir" } else { "Agrandir" }, "Fermer"];
        for (i, name) in names.into_iter().enumerate() {
            let b = rect(width - (3 - i) as f32 * BUTTON, 0.0, BUTTON, BAR);
            let (r, h) = clickable(ui, ("window", i), b, name, 0.0);
            let mut p = ui.painter();
            p.fill(b, 0.0, if i == 2 { Color::hex(0xC42B1C).fade(h) } else { Color::white(0.14 * h) });
            let c = b.center();
            match i {
                0 => p.line(vec2(c.x - 5.0, c.y), vec2(c.x + 5.0, c.y), 1.0, INK),
                1 if big => {
                    p.line(vec2(c.x - 3.0, c.y - 5.0), vec2(c.x + 5.0, c.y - 5.0), 1.0, INK);
                    p.line(vec2(c.x + 5.0, c.y - 5.0), vec2(c.x + 5.0, c.y + 3.0), 1.0, INK);
                    p.stroke(rect(c.x - 5.0, c.y - 3.0, 8.0, 8.0), 1.0, 1.0, INK);
                }
                1 => p.stroke(rect(c.x - 5.0, c.y - 5.0, 10.0, 10.0), 1.0, 1.0, INK),
                _ => {
                    p.line(vec2(c.x - 5.0, c.y - 5.0), vec2(c.x + 5.0, c.y + 5.0), 1.0, INK);
                    p.line(vec2(c.x - 5.0, c.y + 5.0), vec2(c.x + 5.0, c.y - 5.0), 1.0, INK);
                }
            }
            if let (true, Some(w)) = (r.clicked(), &self.window) {
                match i {
                    0 => w.set_minimized(true),
                    1 => w.set_maximized(!big),
                    _ => ui.ctx.host_commands.push(HostCommand::Close),
                }
            }
        }
    }
}

impl App for Shell {
    fn setup(&mut self, ctx: &mut Context) {
        if let Some(w) = ctx.waker() {
            let _ = self.waker.set(w);
        }
        theme::apply(ctx, &self.app.prefs);
        for (target, picture) in std::mem::take(&mut self.images) {
            self.app.set_image(ctx, &target, Some(picture));
        }
    }

    fn update(&mut self, ctx: &mut Context, _: &FrameInfo) {
        self.events(ctx);
        theme::apply(ctx, &self.app.prefs);
        self.shortcuts(ctx);
        self.background(ctx);

        let s = ctx.screen;
        // Trop étroit pour les noms : la barre se replie d'elle-même.
        let open = !self.app.prefs.collapsed_sidebar && s.width() >= 820.0;
        let side = rect(MARGIN, MARGIN, if open { 224.0 } else { 60.0 }, s.height() - 2.0 * MARGIN);
        let main = Rect { min: vec2(side.right() + 2.0, 0.0), max: s.max };
        let glass = theme::glass(ctx);
        region(ctx, "page", main, |ui| self.page(ui));
        if self.app.prefs.page == Page::Install {
            pages::install::bar(ctx, &mut self.app, main, glass);
        }
        Panel::new("sidebar", side).padding(0.0).corner(24.0).material(glass).show(ctx, |ui| self.sidebar(ui, side, open));
        let tools = rect(s.right() - 24.0 - 82.0, TOP, 82.0, 44.0);
        Panel::new("tools", tools).padding(0.0).corner(Corner::Capsule).material(glass).show(ctx, |ui| self.tools(ui, tools));
        region(ctx, "window", rect(s.right() - 3.0 * crate::window::BUTTON, 0.0, 3.0 * crate::window::BUTTON, crate::window::BAR), |ui| {
            self.window_buttons(ui, s.width())
        });
        search::show(ctx, &mut self.app, &mut self.search);
    }

    fn woken(&mut self, ctx: &mut Context) {
        self.events(ctx);
        ctx.request_repaint();
    }

    fn decorations(&self) -> bool {
        false
    }

    fn host_window(&mut self, w: Arc<Window>) {
        crate::window::install(&w, self.app.core.clone(), self.bounds.take());
        self.window = Some(w);
    }

    fn close_requested(&mut self, ctx: &mut Context) -> bool {
        if self.app.prefs.close_to_tray && !self.quitting {
            ctx.hide_window();
            return false;
        }
        true
    }

    fn closed(&mut self) {
        self.app.core.stop();
    }
}
