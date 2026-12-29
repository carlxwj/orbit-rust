//! Couleurs d'Orbit : verre graphite, texte clair, une couleur par mesure. Aucun bleu.
use crate::model::{Accent, Preferences};
use rust_glass::prelude::*;

pub const INK: Color = Color::hex(0xFAFAFC);
pub const MUTED: Color = Color::hex(0xC4C4CE);
/// Le plus discret lisible sur les panneaux (4,5:1 au moins).
pub const FAINT: Color = Color::hex(0x9A9AA6);
pub const NIGHT: Color = Color::hex(0x151515);
pub const GREEN: Color = Color::hex(0x3DDC84);
pub const ORANGE: Color = Color::hex(0xFFB454);
pub const RED: Color = Color::hex(0xFF6B6B);

pub const CPU: Color = INK;
pub const GPU: Color = ORANGE;
pub const RAM: Color = GREEN;
pub const VRAM: Color = Color::hex(0xE58FB5);
pub const DISK: Color = Color::hex(0xC9B6FF);
pub const HEAT: Color = Color::hex(0xFF7A66);

pub fn accent(a: Accent) -> Color {
    match a {
        Accent::Graphite => Color::hex(0xE4E4EA),
        Accent::Sand => Color::hex(0xE8C9A0),
        Accent::Lavender => Color::hex(0xC9B6FF),
    }
}

/// À appeler à chaque image : les préférences s'appliquent tout de suite.
pub fn apply(ctx: &mut Context, p: &Preferences) {
    ctx.theme.dark = true;
    ctx.theme.adaptive = false;
    ctx.theme.focus_ring = true;
    ctx.theme.accent = accent(p.accent);
    ctx.theme.reduce_motion = p.reduced_motion;
    ctx.theme.reduce_transparency = !p.transparency;
    ctx.theme.spacing = if p.compact { 7.0 } else { 10.0 };
}

/// Le verre fumé des panneaux flottants : le fond passe, le texte clair reste lisible.
pub fn glass(ctx: &Context) -> Material {
    let mut m = ctx.theme.thick;
    m.tint = Some(Color::black(if ctx.theme.reduce_transparency { 0.72 } else { 0.30 }));
    m
}
