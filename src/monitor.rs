//! Cadence de la collecte : quand mesurer, quand relire l'inventaire. Aucune lecture ici, seulement des échéances.
//! L'horloge est monotone, en ms, et passée par l'appelant : changer l'heure du PC ne décale rien.

/// L'inventaire est relu au plus tard après ce délai, fenêtre visible.
const INVENTORY_AGE: i64 = 300_000;
/// Windows annonce un branchement par une rafale de messages : on attend qu'elle se calme.
const HOTPLUG: i64 = 1200;
const REFRESH: i64 = 10_000;

pub struct Monitor {
    pub visible: bool,
    pub suspended: bool,
    next_sample: i64,
    hotplug: Option<i64>,
    dirty: bool,
    reading: bool,
    last_inventory: i64,
    last_refresh: Option<i64>,
}

impl Monitor {
    pub fn new(now: i64) -> Self {
        Self {
            visible: true,
            suspended: false,
            next_sample: now,
            hotplug: None,
            dirty: true,
            reading: false,
            last_inventory: now,
            last_refresh: None,
        }
    }

    /// Mesure sans attendre l'échéance (fenêtre montrée ou cachée, intervalle changé).
    pub fn sample_now(&mut self, now: i64) {
        self.next_sample = now;
    }

    pub fn set_visible(&mut self, visible: bool, now: i64) {
        if self.visible != visible {
            self.visible = visible;
            self.sample_now(now);
        }
    }

    pub fn suspend(&mut self) {
        self.suspended = true;
    }

    /// `true` si le PC sortait bien de veille : les relevés d'avant ne valent plus rien.
    pub fn resume(&mut self, now: i64) -> bool {
        let waking = std::mem::take(&mut self.suspended);
        if waking {
            self.dirty = true;
            self.sample_now(now);
        }
        waking
    }

    pub fn hardware_changed(&mut self, now: i64) {
        self.hotplug = Some(now + HOTPLUG);
    }

    pub fn refresh(&mut self, now: i64) -> Result<(), &'static str> {
        if self.last_refresh.is_some_and(|t| now - t < REFRESH) {
            return Err("Attendez quelques secondes avant une nouvelle analyse.");
        }
        self.last_refresh = Some(now);
        // Une lecture en cours répond déjà à la demande.
        self.dirty |= !self.reading;
        Ok(())
    }

    pub fn sample_due(&self, now: i64) -> bool {
        !self.suspended && now >= self.next_sample
    }

    /// Une mesure vient de finir ; `delay` vient de `logic::effective_interval`.
    pub fn sampled(&mut self, now: i64, delay: Option<u32>) {
        self.next_sample = now + delay.map_or(INVENTORY_AGE, i64::from);
    }

    /// `true` une fois quand il faut lancer une lecture de l'inventaire. Appeler `inventory_done` à sa fin.
    pub fn inventory_due(&mut self, now: i64) -> bool {
        if self.hotplug.is_some_and(|t| now >= t) {
            self.hotplug = None;
            self.dirty = true;
        }
        let due = self.visible && !self.suspended && !self.reading && (self.dirty || now - self.last_inventory > INVENTORY_AGE);
        if due {
            (self.dirty, self.reading, self.last_inventory) = (false, true, now);
        }
        due
    }

    pub fn inventory_done(&mut self) {
        self.reading = false;
    }

    /// Prochaine échéance ; `None` pendant la veille.
    pub fn next(&self) -> Option<i64> {
        (!self.suspended).then(|| self.hotplug.map_or(self.next_sample, |t| t.min(self.next_sample)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn one_sample_then_the_delay() {
        let mut m = Monitor::new(0);
        assert!(m.sample_due(0), "première mesure tout de suite");
        m.sampled(40, Some(3000));
        assert_eq!(m.next(), Some(3040), "le délai part de la fin de la mesure");
        assert!(!m.sample_due(3039));
        assert!(m.sample_due(3040));
    }

    #[test]
    fn showing_the_window_measures_at_once() {
        let mut m = Monitor::new(0);
        m.set_visible(false, 10);
        m.sampled(20, Some(60_000));
        m.set_visible(false, 30);
        assert_eq!(m.next(), Some(60_020), "sans changement, l'échéance reste");
        m.set_visible(true, 500);
        assert!(m.sample_due(500));
    }

    #[test]
    fn nothing_runs_during_sleep() {
        let mut m = Monitor::new(0);
        assert!(m.inventory_due(0));
        m.inventory_done();
        m.sampled(0, Some(3000));
        m.suspend();
        m.hardware_changed(100);
        assert_eq!(m.next(), None);
        assert!(!m.sample_due(9_000_000) && !m.inventory_due(9_000_000));
        assert!(m.resume(9_000_000));
        assert!(m.sample_due(9_000_000) && m.inventory_due(9_000_000));
        assert!(!m.resume(9_000_001), "Windows annonce souvent le réveil deux fois");
    }

    #[test]
    fn a_burst_of_changes_reads_once() {
        let mut m = Monitor::new(0);
        assert!(m.inventory_due(0));
        m.inventory_done();
        m.sampled(0, Some(10_000));
        for t in [1000, 1500, 2000] {
            m.hardware_changed(t);
        }
        assert_eq!(m.next(), Some(3200));
        assert!(!m.inventory_due(3199));
        assert!(m.inventory_due(3200));
        assert!(!m.inventory_due(3201), "une seule lecture à la fois");
        m.hardware_changed(3300);
        assert!(!m.inventory_due(4500));
        m.inventory_done();
        assert!(m.inventory_due(4600), "un branchement pendant la lecture en demande une autre");
    }

    #[test]
    fn inventory_is_kept_five_minutes_and_only_read_when_visible() {
        let mut m = Monitor::new(0);
        assert!(m.inventory_due(0));
        m.inventory_done();
        assert!(!m.inventory_due(300_000));
        m.set_visible(false, 300_001);
        assert!(!m.inventory_due(300_001));
        m.set_visible(true, 300_002);
        assert!(m.inventory_due(300_002));
    }

    #[test]
    fn refresh_is_limited() {
        let mut m = Monitor::new(0);
        assert!(m.inventory_due(0));
        assert!(m.refresh(100).is_ok());
        m.inventory_done();
        assert!(!m.inventory_due(200), "la lecture en cours a répondu");
        assert!(m.refresh(10_099).is_err());
        assert!(m.refresh(10_100).is_ok());
        assert!(m.inventory_due(10_100));
    }
}
