//! Minuteur de concentration.
use crate::core::{Command, FocusAction};
use crate::format;
use crate::model::*;
use crate::ui::kit::{self, clickable, text};
use crate::ui::state::AppState;
use crate::ui::theme::*;
use rust_glass::accessibility::Role;
use rust_glass::prelude::*;
use std::time::Duration;

#[derive(Default)]
pub struct State {}

/// Millisecondes restantes : l'échéance fait foi, même après une veille.
fn remaining_ms(f: &FocusState, now: i64) -> i64 {
    match f.deadline {
        Some(d) if f.running => (d - now).max(0),
        _ => f.remaining as i64 * 1000,
    }
}

fn clock(seconds: i64) -> String {
    format!("{:02}:{:02}", seconds / 60, seconds % 60)
}

/// Chiffres de même largeur : l'heure ne bouge pas quand elle change.
fn digits(ui: &mut Ui, center: Vec2, t: &str, size: f32, color: Color) {
    let style = TextStyle::new(size).weight(Weight::Semibold);
    let wide = ('0'..='9').map(|c| ui.layout_text(&c.to_string(), &style).size.x).fold(0.0, f32::max);
    let widths: Vec<f32> = t.chars().map(|c| if c.is_ascii_digit() { wide } else { wide * 0.5 }).collect();
    let mut x = center.x - widths.iter().sum::<f32>() * 0.5;
    for (c, w) in t.chars().zip(widths) {
        let l = ui.layout_text(&c.to_string(), &style);
        ui.painter().text(vec2(x + (w - l.size.x) * 0.5, center.y - l.size.y * 0.5), &l, color);
        x += w;
    }
}

/// Bouton principal : texte sombre, car toutes les teintes d'Orbit sont claires.
pub(super) fn primary(ui: &mut Ui, icon: Icon, label: &str, enabled: bool) -> bool {
    ui.add_enabled(enabled, |ui| {
        let l = ui.layout_text(label, &TextStyle::new(14.0).weight(Weight::Semibold));
        let r = ui.allocate(vec2(l.size.x + 58.0, 36.0));
        // Identité fixe : « Démarrer » devient « Pause » sans perdre la sélection au clavier.
        let (resp, h) = clickable(ui, "primary", r, label, 18.0);
        let accent = ui.ctx.theme.accent;
        let mut p = ui.painter();
        p.fill(r, Corner::Capsule, accent.lerp(Color::WHITE, 0.5 * h));
        p.icon(vec2(r.left() + 24.0, r.center().y), 16.0, icon, NIGHT);
        p.text(vec2(r.left() + 38.0, r.center().y - l.size.y * 0.5), &l, NIGHT);
        resp.clicked() && enabled
    })
}

fn duration(app: &mut AppState, minutes: u32) {
    // Visible tout de suite ; le cœur renvoie ensuite l'état validé.
    app.focus.duration = minutes * 60;
    app.focus.remaining = minutes * 60;
    app.core.send(Command::Focus(FocusAction::Duration(minutes)));
}

/// Durée ronde proposée d'un clic.
fn preset(ui: &mut Ui, minutes: u32, selected: bool) -> bool {
    let label = format!("{minutes} min");
    let r = ui.allocate(vec2(74.0, 34.0));
    let (resp, h) = clickable(ui, ("preset", minutes), r, &format!("{label}{}", if selected { ", choisi" } else { "" }), 17.0);
    let l = ui.layout_text(&label, &TextStyle::new(13.5).weight(if selected { Weight::Semibold } else { Weight::Medium }));
    let mut p = ui.painter();
    p.fill(r, Corner::Capsule, Color::white(if selected { 0.22 } else { 0.07 + 0.08 * h }));
    if selected {
        p.stroke(r.shrink(0.75), Corner::Capsule, 1.5, INK);
    }
    p.text_centered(r, &l, if selected { INK } else { MUTED }, 1.0);
    resp.clicked()
}

fn plural(n: usize) -> &'static str {
    if n > 1 { "s" } else { "" }
}

pub fn show(ui: &mut Ui, app: &mut AppState, _: &mut State) {
    let now = now();
    let f = &app.focus;
    let running = f.running;
    let left = remaining_ms(f, now);
    // Arrondi vers le haut : « 00:00 » n'apparaît qu'à la fin.
    let seconds = (left + 999) / 1000;
    let started = seconds < f.duration as i64 && seconds > 0;
    let done = if f.duration == 0 { 0.0 } else { (1.0 - seconds as f32 / f.duration as f32).clamp(0.0, 1.0) };
    if running && left > 0 {
        ui.ctx.request_repaint_after(Duration::from_millis(((left - 1) % 1000 + 1) as u64));
    }

    ui.card(|ui| {
        ui.space(12.0);
        let size = 268.0;
        let r = ui.allocate(vec2(ui.available_width(), size));
        let c = r.center();
        let status = if running { "Concentration en cours" } else if started { "En pause" } else { "Prêt à démarrer" };
        let ring = Rect::from_center_size(c, vec2(size, size));
        let id = ui.make_id("timer");
        if let Some(n) = ui.access(id, Role::ProgressIndicator, ring) {
            n.label("Temps restant").value(format!("{} · {status}", clock(seconds)));
        }
        let accent = ui.ctx.theme.accent;
        let color = if running || started { accent } else { accent.fade(0.6) };
        let mut p = ui.painter();
        let radius = size * 0.5 - 8.0;
        p.arc(c, radius, 10.0, 0.0, std::f32::consts::TAU, Color::white(0.09), Color::white(0.09));
        if done > 0.0 {
            p.arc(c, radius, 10.0, -std::f32::consts::FRAC_PI_2, std::f32::consts::TAU * done, color, color);
        }
        // Au-delà de 99 minutes il y a trois chiffres.
        digits(ui, c - vec2(0.0, 8.0), &clock(seconds), if seconds >= 6000 { 54.0 } else { 64.0 }, INK);
        let l = ui.layout_text(status, &TextStyle::new(14.0).weight(Weight::Medium));
        ui.painter().text(vec2(c.x - l.size.x * 0.5, c.y + 38.0), &l, MUTED);
        ui.space(14.0);

        ui.horizontal_centered(|ui| {
            let (icon, label) = if running {
                (Icon::Pause, "Pause")
            } else {
                (Icon::Play, if started { "Reprendre" } else { "Démarrer" })
            };
            if primary(ui, icon, label, true) {
                app.core.send(Command::Focus(if running { FocusAction::Pause } else { FocusAction::Start }));
            }
            ui.add_enabled(running || started || seconds == 0, |ui| {
                if ui.add(Button::new("Réinitialiser").icon(Icon::Refresh)).clicked() {
                    app.core.send(Command::Focus(FocusAction::Reset));
                }
            });
        });
        ui.space(14.0);

        let minutes = app.focus.duration / 60;
        ui.add_enabled(!running, |ui| {
            ui.horizontal_centered(|ui| {
                for m in [15, 25, 45, 60] {
                    if preset(ui, m, app.focus.duration == m * 60) {
                        duration(app, m);
                    }
                }
            });
            ui.horizontal_centered(|ui| {
                let mut v = minutes as f32;
                let r = ui.add(Slider::new(&mut v, 1.0..=180.0).step(1.0).width(300.0));
                ui.ctx.access_label(r.id, "Durée en minutes");
                if r.changed() {
                    duration(app, (v.round() as u32).clamp(1, 180));
                }
                let zone = ui.allocate(vec2(64.0, 24.0));
                text(ui, zone.min + vec2(4.0, 3.0), &format!("{minutes} min"), 14.0, Weight::Medium, INK, 60.0);
            });
        });
        ui.space(6.0);
        let bell = if app.prefs.notifications {
            "Une notification Windows vous prévient à la fin."
        } else {
            "Les notifications sont désactivées dans les paramètres d’Orbit."
        };
        let l = ui.layout_text(bell, &TextStyle::new(12.5));
        let r = ui.allocate(vec2(ui.available_width(), 18.0));
        let x = r.center().x - l.size.x * 0.5;
        ui.painter().icon(vec2(x - 12.0, r.center().y), 14.0, Icon::Bell, FAINT);
        ui.painter().text(vec2(x + 2.0, r.top()), &l, FAINT);
        ui.space(6.0);
    });

    let keep = app.prefs.focus_history;
    ui.grid(2, kit::GAP, |ui, column| {
        if column == 1 {
            kit::panel(ui, Icon::Bell, "Moins de distractions", |ui| {
                kit::body(ui, "Le mode Ne pas déranger se règle dans Windows. Orbit n’y touche pas.");
                kit::settings_link(ui, app, "Concentration Windows", SettingsTarget::Focus);
            });
            return;
        }
        kit::panel(ui, Icon::CheckCircle, "Vos sessions", |ui| {
            let n = app.focus.completed as usize;
            let r = ui.allocate(vec2(ui.available_width(), 42.0));
            let used = text(ui, r.min, &format::number(n as f64, 0), 32.0, Weight::Bold, INK, 120.0);
            let s = format!("session{0} terminée{0} depuis l’ouverture", plural(n));
            text(ui, r.min + vec2(used + 10.0, 17.0), &s, 13.5, Weight::Regular, MUTED, r.width() - used - 10.0);
            if !keep {
                kit::body(ui, "L’historique est désactivé dans les paramètres.");
                return;
            }
            let today = format::long_date(now);
            // `long_date` ne porte pas l'année ; 24 h de recul lève le doute.
            let day: Vec<_> =
                app.focus.history.iter().filter(|h| now - h.ended_at < 86_400_000 && format::long_date(h.ended_at) == today).collect();
            let total: f64 = day.iter().map(|h| h.minutes).sum();
            kit::detail(ui, "Aujourd’hui", &format!("{} session{} · {} min", day.len(), plural(day.len()), format::number(total, 0)));
            ui.spacing = 6.0;
            for h in app.focus.history.iter().rev().take(10) {
                kit::detail(ui, &format::date_time(h.ended_at), &format!("{} min", format::number(h.minutes, 0)));
            }
        });
    });
    kit::note(ui, "Le minuteur continue quand Orbit est réduit, et se recale après une veille.");
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::demo;

    #[test]
    fn le_temps_restant_vient_de_l_echeance() {
        let mut f = FocusState { remaining: 90, ..Default::default() };
        assert_eq!(remaining_ms(&f, 1000), 90_000);
        (f.running, f.deadline) = (true, Some(61_000));
        assert_eq!(remaining_ms(&f, 1000), 60_000);
        assert_eq!(remaining_ms(&f, 99_000), 0);
        assert_eq!((clock(65).as_str(), clock(10_800).as_str()), ("01:05", "180:00"));
    }

    #[test]
    fn les_boutons_commandent_le_minuteur() {
        let (mut s, rx) = demo::shell(Page::Focus);
        let mut screen = crate::ui::pages::diagnostics::Screen::new(1000, 900);
        screen.click(&mut s, "45 min");
        assert_eq!(s.app.focus.duration, 2700);
        screen.click(&mut s, "Démarrer");
        (s.app.focus.running, s.app.focus.deadline) = (true, Some(now() + 2_000_000));
        screen.click(&mut s, "Pause");
        screen.click(&mut s, "Réinitialiser");
        let sent: Vec<_> = rx.try_iter().collect();
        let wanted = [FocusAction::Duration(45), FocusAction::Start, FocusAction::Pause, FocusAction::Reset];
        assert_eq!(sent, wanted.map(Command::Focus));
    }

    #[test]
    #[ignore = "demande une carte graphique"]
    fn capture_en_cours() {
        let (mut s, _rx) = demo::shell(Page::Focus);
        s.app.prefs.focus_history = true;
        let history = (0..30).map(|i| FocusEntry { ended_at: now() - (30 - i) * 5_000_000, minutes: 25.0 }).collect();
        s.app.focus = FocusState {
            duration: 10_800,
            remaining: 10_800,
            deadline: Some(now() + 7_000_000),
            running: true,
            completed: 3,
            history,
        };
        demo::capture(&mut s, 900, 1150, "g focus en cours", |_, _| {});
    }
}
