//! Le minuteur de concentration.
use crate::core::FocusAction;
use crate::model::*;

#[derive(Default)]
pub struct FocusTimer {
    pub state: FocusState,
}

impl FocusTimer {
    /// Recale le temps restant. `true` au moment où la session se termine.
    pub fn tick(&mut self, now: i64, keep_history: bool) -> bool {
        let s = &mut self.state;
        let Some(deadline) = s.deadline.filter(|_| s.running) else { return false };
        // Arrondi à la seconde du dessus ; borné, car l'horloge de Windows peut reculer.
        s.remaining = (deadline - now + 999).div_euclid(1000).clamp(0, s.duration.into()) as u32;
        if s.remaining > 0 {
            return false;
        }
        if keep_history {
            s.history.push(FocusEntry { ended_at: deadline, minutes: f64::from(s.duration) / 60.0 });
            let extra = s.history.len().saturating_sub(100);
            s.history.drain(..extra);
        }
        self.stop();
        self.state.completed += 1;
        true
    }

    /// Appeler `tick` avant : une session finie entre-temps serait close ici sans historique ni notification.
    pub fn command(&mut self, action: FocusAction, now: i64) -> Result<(), &'static str> {
        self.tick(now, false);
        match action {
            FocusAction::Start => {
                let s = &mut self.state;
                if s.remaining == 0 {
                    s.remaining = s.duration;
                }
                s.deadline = Some(now + i64::from(s.remaining) * 1000);
                s.running = true;
            }
            FocusAction::Pause => self.stop(),
            FocusAction::Reset => {
                self.stop();
                self.state.remaining = self.state.duration;
            }
            FocusAction::Duration(minutes) => {
                if !(1..=180).contains(&minutes) {
                    return Err("Durée entre 1 et 180 minutes.");
                }
                self.stop();
                self.state.duration = minutes * 60;
                self.state.remaining = self.state.duration;
            }
        }
        Ok(())
    }

    fn stop(&mut self) {
        self.state.running = false;
        self.state.deadline = None;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pause_reprise_expiration_apres_veille_et_fin_unique() {
        let mut t = FocusTimer::default();
        t.command(FocusAction::Duration(25), 1000).unwrap();
        t.command(FocusAction::Start, 1000).unwrap();
        t.tick(11_000, false);
        assert_eq!(t.state.remaining, 1490);
        t.command(FocusAction::Pause, 11_000).unwrap();
        t.tick(900_000, false);
        assert_eq!(t.state.remaining, 1490);
        t.command(FocusAction::Start, 900_000).unwrap();
        assert!(t.tick(3_000_000, true));
        assert_eq!((t.state.completed, t.state.running), (1, false));
        assert_eq!(t.state.history, [FocusEntry { ended_at: 2_390_000, minutes: 25.0 }]);
        assert!(!t.tick(3_000_001, true));
        t.command(FocusAction::Reset, 3_000_001).unwrap();
        assert_eq!(t.state.remaining, 1500);
        assert!(t.command(FocusAction::Duration(0), 0).is_err());
        assert!(t.command(FocusAction::Duration(181), 0).is_err());
        assert_eq!(t.state.duration, 1500);
    }

    #[test]
    fn horloge_qui_recule_et_historique_borne() {
        let mut t = FocusTimer::default();
        t.command(FocusAction::Duration(1), 0).unwrap();
        t.command(FocusAction::Start, 10_000_000).unwrap();
        t.tick(0, false);
        assert_eq!(t.state.remaining, 60);
        for i in 0..101 {
            t.command(FocusAction::Reset, i * 100_000).unwrap();
            t.command(FocusAction::Start, i * 100_000).unwrap();
            assert!(t.tick(i * 100_000 + 60_000, true));
        }
        assert_eq!((t.state.history.len(), t.state.completed), (100, 101));
        assert_eq!(t.state.history[0].ended_at, 160_000);
    }
}
