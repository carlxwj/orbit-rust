//! Le volume et les sorties de son.
use super::hardware::links;
use crate::core::Command;
use crate::format;
use crate::model::*;
use crate::ui::kit::{self, clickable, text};
use crate::ui::state::AppState;
use crate::ui::theme::*;
use rust_glass::prelude::*;
use std::time::Duration;

/// Au plus une commande de volume par tranche de cette durée, en secondes.
const PACE: f64 = 0.06;
/// Après le relâchement, on attend au plus ce temps que Windows confirme la valeur.
const CONFIRM: f64 = 2.0;

#[derive(Default)]
pub struct State {
    /// Valeur choisie à la souris ou au clavier ; prime sur la mesure tant qu'elle n'est pas confirmée.
    local: Option<f32>,
    held: bool,
    touched: f64,
    sent: Option<(u8, f64)>,
}

impl State {
    /// La valeur à envoyer maintenant, s'il y en a une. `end` : relâchement, la valeur finale part toujours.
    fn due(&mut self, now: f64, end: bool) -> Option<u8> {
        let v = self.local?.round().clamp(0.0, 100.0) as u8;
        let wait = self.sent.is_some_and(|(s, at)| s == v || (!end && now - at < PACE));
        if wait {
            return None;
        }
        self.sent = Some((v, now));
        Some(v)
    }

    /// Rend la main à la mesure une fois la valeur confirmée, ou après le délai.
    fn settle(&mut self, measured: u8, now: f64) {
        if !self.held && self.local.is_some_and(|v| v.round() == measured as f32 || now - self.touched > CONFIRM) {
            (self.local, self.sent) = (None, None);
        }
    }
}

pub fn show(ui: &mut Ui, app: &mut AppState, st: &mut State) {
    let audio = app.live.as_ref().and_then(|l| l.audio.value.as_ref());
    let loading = app.live.is_none();
    let now = ui.ctx.time;
    match audio {
        Some(a) => st.settle(a.volume, now),
        None => *st = State::default(),
    }
    ui.card(|ui| {
        let head = ui.allocate(vec2(ui.available_width(), 64.0));
        let muted = audio.is_some_and(|a| a.muted);
        let button = rect(head.left(), head.top(), 64.0, 64.0);
        ui.add_enabled(audio.is_some(), |ui| {
            let help = if muted { "Rétablir le son" } else { "Couper le son" };
            let (r, h) = clickable(ui, "mute", button, help, 32.0);
            let color = if muted { ORANGE } else { INK };
            ui.painter().fill(button, Corner::Capsule, color.fade(0.12 + 0.08 * h));
            ui.painter().icon(button.center(), 30.0, if muted { Icon::VolumeX } else { Icon::Volume }, color);
            if r.on_hover_text(ui, help).clicked() {
                app.core.send(Command::Audio { volume: None, muted: Some(!muted) });
            }
        });
        let shown = audio.map(|a| st.local.unwrap_or(a.volume as f32));
        let value = shown.map_or("—".into(), |v| format!("{} %", v.round() as u8));
        // La place de « 100 % » : le nom ne bouge pas quand la valeur change.
        let width = ui.layout_text("100 %", &TextStyle::new(34.0).weight(Weight::Bold)).size.x + 2.0;
        let w = ui.layout_text(&value, &TextStyle::new(34.0).weight(Weight::Bold)).size.x;
        text(ui, vec2(head.right() - w, head.top() + 9.0), &value, 34.0, Weight::Bold, if muted { FAINT } else { INK }, width);
        let x = button.right() + 18.0;
        let room = head.right() - width - 18.0 - x;
        let name = audio.map_or(if loading { "Lecture du son…" } else { "Aucune sortie de son" }, |a| format::or_unavailable(&a.name));
        text(ui, vec2(x, head.top() + 9.0), name, 19.0, Weight::Semibold, INK, room);
        let status = match audio {
            Some(_) if muted => "Son coupé",
            Some(_) => "Sortie par défaut de Windows",
            None if loading => "",
            None => "Windows ne donne pas accès au son pour le moment",
        };
        text(ui, vec2(x, head.top() + 36.0), status, 13.5, Weight::Regular, if muted { ORANGE } else { MUTED }, room);
        ui.space(6.0);
        ui.add_enabled(audio.is_some(), |ui| {
            let mut v = shown.unwrap_or(0.0);
            let width = ui.available_width();
            let slider = Slider::new(&mut v, 0.0..=100.0).width(width).scale(1.15);
            // Sans pas sous la souris, pour qu'elle glisse ; 1 % par touche au clavier.
            let r = ui.add(if st.held { slider } else { slider.step(1.0) });
            ui.ctx.access_label(r.id, "Volume");
            if audio.is_none() {
                return;
            }
            if r.changed() || r.held {
                st.local = Some(v);
                st.touched = now;
            }
            st.held = r.held;
            if let Some(volume) = st.due(now, r.released) {
                app.core.send(Command::Audio { volume: Some(volume), muted: None });
            }
            if st.local.is_some() {
                let wait = if r.held { PACE } else { CONFIRM };
                let pending = st.sent.is_none_or(|(s, _)| Some(s as f32) != st.local.map(f32::round));
                ui.ctx.request_repaint_after(Duration::from_secs_f64(if pending { PACE } else { wait }));
            }
        });
    });
    kit::panel(ui, Icon::Headset, "Sorties disponibles", |ui| match audio.map(|a| a.outputs.as_slice()) {
        None if loading => kit::empty(ui, "Lecture des sorties…", "", true),
        None => kit::empty(ui, "Le son ne répond pas", "Les paramètres de Windows restent accessibles ci-dessous.", false),
        Some([]) => kit::empty(ui, "Aucune sortie listée", "La liste arrive avec une prochaine mesure.", false),
        Some(list) => list.iter().for_each(|o| output(ui, o)),
    });
    links(ui, app, &[("Changer de sortie dans Windows", SettingsTarget::Sound)]);
    kit::note(ui, "Le volume agit sur la sortie par défaut. Pour changer de sortie, passez par Windows.");
}

fn output(ui: &mut Ui, o: &AudioOutput) {
    let r = ui.allocate(vec2(ui.available_width(), 46.0));
    ui.painter().icon(vec2(r.left() + 14.0, r.center().y), 22.0, Icon::Volume, if o.is_default { INK } else { FAINT });
    let x = r.left() + 42.0;
    let room = r.right() - x - 36.0;
    text(ui, vec2(x, r.top() + 4.0), format::or_unavailable(&o.name), 14.5, Weight::Medium, INK, room);
    let about = if o.is_default { "Sortie par défaut" } else { "Disponible" };
    text(ui, vec2(x, r.top() + 25.0), about, 12.5, Weight::Regular, FAINT, room);
    if o.is_default {
        ui.painter().icon(vec2(r.right() - 14.0, r.center().y), 18.0, Icon::Check, GREEN);
    }
}

#[cfg(test)]
mod tests {
    use super::super::hardware::probe::Probe;
    use super::*;
    use crate::core::Event;
    use crate::demo;
    use rust_glass::input;

    #[test]
    fn cadence_et_valeur_finale() {
        let mut st = State { local: Some(10.2), held: true, ..Default::default() };
        assert_eq!(st.due(1.0, false), Some(10));
        assert_eq!(st.due(1.5, false), None, "même valeur");
        st.local = Some(20.0);
        assert_eq!(st.due(1.51, false), Some(20));
        st.local = Some(30.0);
        assert_eq!(st.due(1.55, false), None, "trop tôt");
        assert_eq!(st.due(1.55, true), Some(30), "la valeur finale part toujours");
        st.settle(20, 1.6);
        assert_eq!(st.local, Some(30.0));
        st.held = false;
        st.touched = 1.55;
        st.settle(20, 1.7);
        assert_eq!(st.local, Some(30.0), "mesure en retard");
        st.settle(30, 1.8);
        assert_eq!(st.local, None);
    }

    fn measured(volume: u8) -> Event {
        let mut l = demo::live(1, now());
        l.audio.value.as_mut().unwrap().volume = volume;
        Event::Live(Box::new(l))
    }
    fn volumes(p: &Probe) -> Vec<u8> {
        p.commands().into_iter().filter_map(|c| if let Command::Audio { volume, .. } = c { volume } else { None }).collect()
    }

    #[test]
    fn la_souris_prime_sur_la_mesure_pendant_le_geste() {
        let mut p = Probe::new(Page::Audio, |_| {});
        let r = p.find("Volume").expect("curseur");
        let at = |k: f32| input::Event::PointerMoved(vec2(r.left() + r.width() * k, r.center().y));
        p.step(&[at(0.42)]);
        p.step(&[input::Event::PointerDown]);
        for i in 0..=30 {
            p.step(&[at(0.42 + 0.01 * i as f32)]);
            if i == 15 {
                p.receive(measured(3));
            }
        }
        let local = p.shell.pages.audio.local.expect("geste en cours");
        assert!(local > 60.0, "{local}");
        p.step(&[input::Event::PointerUp]);
        p.wait(2);
        let sent = volumes(&p);
        // 32 images de 16 ms : 512 ms, soit 9 envois au plus, et la valeur finale.
        assert!((2..=10).contains(&sent.len()), "{sent:?}");
        assert!(sent.is_sorted() && *sent.last().unwrap() as f32 == p.shell.pages.audio.local.unwrap().round());
        p.receive(measured(*sent.last().unwrap()));
        p.wait(2);
        assert_eq!(p.shell.pages.audio.local, None);
    }

    #[test]
    fn clavier_et_muet() {
        let mut p = Probe::new(Page::Audio, |_| {});
        p.click("Couper le son");
        assert_eq!(p.commands(), [Command::Audio { volume: None, muted: Some(true) }]);
        p.increment("Volume");
        assert_eq!(volumes(&p), [43]);
        p.receive(measured(43));
        p.wait(2);
        let Some(l) = &mut p.shell.app.live else { panic!() };
        l.audio.value = None;
        p.wait(3);
        p.increment("Volume");
        assert!(volumes(&p).is_empty(), "rien à régler sans sortie audio");
    }
}
