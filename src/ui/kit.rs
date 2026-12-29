//! Les briques communes des pages. Toute page se construit avec elles.
use super::state::AppState;
use super::theme::*;
use crate::core::Command;
use crate::model::SettingsTarget;
use rust_glass::accessibility::Role;
use rust_glass::context::Cursor;
use rust_glass::prelude::*;
use std::hash::Hash;

/// Une ligne de texte à une position, coupée par « … » au-delà de `width`. Rend sa largeur.
pub fn text(ui: &mut Ui, pos: Vec2, t: &str, size: f32, weight: Weight, color: Color, width: f32) -> f32 {
    let style = TextStyle::new(size).weight(weight);
    let mut l = ui.layout_text(t, &style);
    if l.size.x > width {
        let chars: Vec<char> = t.chars().collect();
        let cut = |n: usize| format!("{}…", chars[..n].iter().collect::<String>().trim_end());
        let (mut low, mut high) = (0, chars.len());
        while low < high {
            let n = (low + high).div_ceil(2);
            if ui.layout_text(&cut(n), &style).size.x <= width { low = n } else { high = n - 1 }
        }
        l = ui.layout_text(&cut(low), &style);
    }
    ui.painter().text(pos, &l, color);
    l.size.x
}

/// Une ligne de texte dans la mise en page, coupée par « … ».
pub fn line(ui: &mut Ui, t: &str, size: f32, weight: Weight, color: Color) {
    let r = ui.allocate(vec2(ui.available_width(), (size * 1.4).ceil()));
    text(ui, r.min, t, size, weight, color, r.width());
}

/// Zone cliquable accessible au clavier et au lecteur d'écran. Rend aussi le survol, de 0 à 1.
pub fn clickable(ui: &mut Ui, key: impl Hash, zone: Rect, name: &str, corner: f32) -> (Response, f32) {
    let id = ui.make_id(key);
    let r = ui.interact(id, zone, Sense::Click);
    if r.hovered {
        ui.ctx.cursor = Cursor::Pointer;
    }
    ui.ctx.focusable(id);
    if let Some(n) = ui.access(id, Role::Button, zone) {
        n.label(name);
    }
    let h = ui.ctx.animate_bool(id.with("hover"), r.hovered, Tuning::SNAP);
    ui.focus_ring(id, zone, corner);
    (r, h)
}

/// Bouton rond avec une icône et une bulle d'aide.
pub fn round_button(ui: &mut Ui, key: impl Hash, zone: Rect, icon: Icon, help: &str) -> bool {
    let (r, h) = clickable(ui, key, zone, help, zone.height() * 0.5);
    let mut p = ui.painter();
    p.fill(zone, Corner::Capsule, Color::white(0.06 + 0.12 * h));
    p.icon(zone.center(), zone.width() * 0.5, icon, INK);
    r.on_hover_text(ui, help).clicked()
}

/// Panneau titré. `action` : texte d'un lien à droite du titre ; rend `true` au clic.
pub fn panel_action(ui: &mut Ui, icon: Icon, title: &str, action: Option<&str>, f: impl FnOnce(&mut Ui)) -> bool {
    ui.card(|ui| {
        let head = ui.allocate(vec2(ui.available_width(), 26.0));
        ui.painter().icon(vec2(head.left() + 9.0, head.center().y), 17.0, icon, MUTED);
        let mut right = head.right();
        let mut clicked = false;
        if let Some(a) = action {
            let w = ui.layout_text(a, &TextStyle::new(13.0).weight(Weight::Medium)).size.x;
            let zone = rect(right - w - 20.0, head.top() - 1.0, w + 20.0, 28.0);
            let (r, h) = clickable(ui, ("action", title), zone, a, 14.0);
            ui.painter().fill(zone, Corner::Capsule, Color::white(0.10 * h));
            text(ui, vec2(zone.left() + 10.0, zone.top() + 6.0), a, 13.0, Weight::Medium, MUTED.lerp(INK, h), w + 1.0);
            clicked = r.clicked();
            right = zone.left() - 8.0;
        }
        text(ui, vec2(head.left() + 26.0, head.top() + 3.0), title, 15.0, Weight::Semibold, INK, right - head.left() - 26.0);
        f(ui);
        clicked
    })
}

pub fn panel(ui: &mut Ui, icon: Icon, title: &str, f: impl FnOnce(&mut Ui)) {
    panel_action(ui, icon, title, None, f);
}

/// Libellé à gauche, valeur à droite ; la valeur passe à la ligne si elle est longue.
pub fn detail(ui: &mut Ui, label: &str, value: &str) {
    let w = ui.available_width();
    let left = (w * 0.42).min(220.0);
    let value = crate::format::or_unavailable(value);
    let color = if value == crate::format::UNAVAILABLE { FAINT } else { INK };
    let l = ui.layout_text(value, &TextStyle::new(13.5).weight(Weight::Medium).wrap(w - left - 12.0).align(TextAlign::Right));
    let r = ui.allocate(vec2(w, l.size.y.max(19.0) + 5.0));
    text(ui, r.min + vec2(0.0, 1.0), label, 13.5, Weight::Regular, MUTED, left);
    ui.painter().text(vec2(r.right() - l.size.x, r.top() + 1.0), &l, color);
}

/// Texte courant qui passe à la ligne.
pub fn body(ui: &mut Ui, t: &str) {
    let style = TextStyle::new(13.5).wrap(ui.available_width());
    ui.styled_text(t, style, MUTED);
}

/// Explication discrète avec une icône « i ».
pub fn note(ui: &mut Ui, t: &str) {
    let w = ui.available_width();
    let l = ui.layout_text(t, &TextStyle::new(12.5).wrap(w - 26.0));
    let r = ui.allocate(vec2(w, l.size.y.max(18.0)));
    let mut p = ui.painter();
    p.icon(vec2(r.left() + 8.0, r.top() + 9.0), 15.0, Icon::Info, FAINT);
    p.text(vec2(r.left() + 26.0, r.top()), &l, FAINT);
}

/// Rien à montrer (ou pas encore, avec `loading`).
pub fn empty(ui: &mut Ui, title: &str, t: &str, loading: bool) {
    ui.space(14.0);
    if loading {
        ui.horizontal_centered(|ui| ui.spinner());
    } else {
        ui.horizontal_centered(|ui| {
            let r = ui.allocate(vec2(26.0, 26.0));
            ui.painter().icon(r.center(), 24.0, Icon::Info, FAINT);
        });
    }
    let w = ui.available_width();
    for (t, size, weight, color) in [(title, 15.0, Weight::Semibold, INK), (t, 13.5, Weight::Regular, MUTED)] {
        if !t.is_empty() {
            let l = ui.layout_text(t, &TextStyle::new(size).weight(weight).wrap(w.min(460.0)).align(TextAlign::Center));
            let r = ui.allocate(vec2(w, l.size.y));
            ui.painter().text(vec2(r.center().x - l.size.x * 0.5, r.top()), &l, color);
        }
    }
    ui.space(14.0);
}

/// Bouton qui ouvre une page des paramètres Windows.
pub fn settings_link(ui: &mut Ui, app: &AppState, label: &str, target: SettingsTarget) {
    if ui.add(Button::new(label).icon(Icon::External)).clicked() {
        app.core.send(Command::OpenSettings(target));
    }
}

/// Petite étiquette colorée.
pub fn badge(ui: &mut Ui, t: &str, color: Color) {
    let l = ui.layout_text(t, &TextStyle::new(12.0).weight(Weight::Semibold));
    let r = ui.allocate(l.size + vec2(18.0, 8.0));
    let mut p = ui.painter();
    p.fill(r, Corner::Capsule, color.fade(0.16));
    p.text_centered(r, &l, color, 1.0);
}

/// Ligne de réglage : titre et explication à gauche, contrôle de `width` points à droite.
pub fn setting(ui: &mut Ui, title: &str, description: &str, width: f32, f: impl FnOnce(&mut Ui)) {
    let w = ui.available_width();
    let left = w - width - 16.0;
    let t = ui.layout_text(title, &TextStyle::new(14.0).weight(Weight::Medium).wrap(left));
    let d = (!description.is_empty()).then(|| ui.layout_text(description, &TextStyle::new(12.5).wrap(left)));
    let h = t.size.y + d.as_ref().map_or(0.0, |d| d.size.y + 3.0);
    let r = ui.allocate(vec2(w, h.max(36.0) + 6.0));
    let top = r.center().y - h * 0.5;
    ui.painter().text(vec2(r.left(), top), &t, INK);
    if let Some(d) = d {
        ui.painter().text(vec2(r.left(), top + t.size.y + 3.0), &d, FAINT);
    }
    let zone = rect(r.right() - width, r.top(), width, r.height());
    ui.row_in_rect(("setting", title), zone, |ui| {
        ui.horizontal_right(f);
    });
}

/// Interrupteur nommé `title` pour les lecteurs d'écran ; rend `true` s'il a changé.
pub fn switch(ui: &mut Ui, title: &str, description: &str, on: &mut bool) -> bool {
    let mut changed = false;
    setting(ui, title, description, 64.0, |ui| {
        let r = ui.add(Toggle::new(on));
        ui.ctx.access_label(r.id, title);
        changed = r.changed();
    });
    changed
}

/// Combien de colonnes d'au moins `min` points tiennent, entre 1 et `max`.
pub fn columns(ui: &Ui, min: f32, max: usize) -> usize {
    (((ui.available_width() + GAP) / (min + GAP)) as usize).clamp(1, max)
}

/// Écart entre deux cartes.
pub const GAP: f32 = 14.0;

/// Grille de `count` cases sur autant de lignes qu'il faut.
pub fn tiles(ui: &mut Ui, min: f32, max: usize, count: usize, mut f: impl FnMut(&mut Ui, usize)) {
    let n = columns(ui, min, max);
    let spacing = std::mem::replace(&mut ui.spacing, GAP);
    for start in (0..count).step_by(n) {
        ui.grid(n, GAP, |ui, c| {
            if start + c < count {
                f(ui, start + c);
            }
        });
    }
    ui.spacing = spacing;
}

/// Dialogue titré, avec défilement s'il dépasse la fenêtre. À appeler à chaque image, même fermé.
/// `height` : hauteur souhaitée du contenu, réduite si la fenêtre est trop petite.
pub fn dialog(ctx: &mut Context, key: &'static str, open: &mut bool, title: &str, width: f32, height: f32, f: impl FnOnce(&mut Ui)) {
    let (w, h) = (width.min(ctx.screen.width() - 40.0), height.min(ctx.screen.height() - 150.0));
    let mut close = false;
    modal(ctx, Id::new(key), open, w, |ui| {
        let head = ui.allocate(vec2(ui.available_width(), 32.0));
        text(ui, head.min + vec2(0.0, 3.0), title, 18.0, Weight::Bold, INK, head.width() - 44.0);
        close = round_button(ui, "close", rect(head.right() - 32.0, head.top(), 32.0, 32.0), Icon::Close, "Fermer");
        ScrollArea::new().id(key).height(h).show(ui, f);
    });
    if close {
        *open = false;
    }
}

/// Photo du profil, sinon initiales, sinon une silhouette.
pub fn avatar(ui: &mut Ui, zone: Rect, app: &AppState) {
    let name = app.inventory.as_ref().map_or("", |i| i.system.display_name.as_str());
    let size = zone.width();
    if let Some(id) = app.images.get(super::state::AVATAR) {
        ui.painter().image(zone, Corner::Capsule, *id, rect(0.0, 0.0, 1.0, 1.0), Color::WHITE);
        return;
    }
    ui.painter().fill(zone, Corner::Capsule, Color::white(0.14));
    let initials: String =
        name.split([' ', '.', '_', '-']).filter_map(|w| w.chars().next()).take(2).flat_map(char::to_uppercase).collect();
    if initials.is_empty() {
        ui.painter().icon(zone.center(), size * 0.55, Icon::User, MUTED);
    } else {
        let l = ui.layout_text(&initials, &TextStyle::new(size * 0.38).weight(Weight::Semibold));
        ui.painter().text_centered(zone, &l, INK, 1.0);
    }
}
