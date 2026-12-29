//! La mesure rapide, répétée toutes les 1 à 10 s.
use super::counters::{Counters, Values};
use super::energy::Energy;
use super::gpu::{Adl, CardSensors, Nvml};
use super::*;
use crate::logic::{CpuTimes, cpu_delta, network_rates, percent};
use crate::model::*;
use std::sync::mpsc::{Receiver, TryRecvError, channel};
use std::time::{Duration, Instant};

/// Windows compte le temps processeur par pas de 15,6 ms : sur un écart trop court, la charge serait fausse.
const MIN_CPU_GAP: Duration = Duration::from_millis(100);
const SENSORS_EVERY: i64 = 30_000;

/// Garde ce qu'il faut entre deux mesures (compteurs PDH, temps CPU, octets réseau, énergie) et les sondes des pilotes graphiques.
pub struct Fast {
    counters: Counters,
    nvml: Option<Nvml>,
    adl: Option<Adl>,
    energy: Energy,
    cpu: (Instant, Vec<CpuTimes>),
    network: Option<(i64, Vec<Adapter>)>,
    sensors: SensorCache,
}

impl Fast {
    pub fn new() -> Self {
        Self {
            counters: Counters::open(),
            nvml: Nvml::load(),
            adl: Adl::load(),
            energy: Energy::open(),
            cpu: (Instant::now(), cpu::times()),
            network: None,
            sensors: SensorCache::default(),
        }
    }
    /// Une mesure complète. `outputs` : sorties audio déjà connues, recopiées telles quelles.
    pub fn sample(&mut self, inventory: Option<&Inventory>, outputs: &[AudioOutput]) -> LiveSample {
        com();
        let (cpu, per_core) = match self.cpu_step() {
            Some((before, after)) => cpu_delta(&before, &after),
            None => (None, Vec::new()),
        };
        let current = (now(), network::read().unwrap_or_default());
        let network = network_rates(self.network.as_ref(), &current);
        self.network = Some(current);
        let audio = audio::read(None, None, false).map(|a| AudioState { outputs: outputs.to_vec(), ..a });
        assemble(self.read(inventory), cpu, per_core, network, audio)
    }
    /// Après une veille : oublie les relevés précédents, sinon les taux seraient faux.
    pub fn forget(&mut self) {
        self.counters = Counters::open();
        self.cpu = (Instant::now(), cpu::times());
        self.network = None;
        self.energy.forget();
    }

    /// Relevés d'avant et de maintenant, ou `None` s'ils sont trop proches (l'ancien est alors gardé).
    fn cpu_step(&mut self) -> Option<(Vec<CpuTimes>, Vec<CpuTimes>)> {
        if self.cpu.0.elapsed() < MIN_CPU_GAP {
            return None;
        }
        let after = cpu::times();
        let before = std::mem::replace(&mut self.cpu, (Instant::now(), after.clone())).1;
        Some((before, after))
    }

    fn read(&mut self, inventory: Option<&Inventory>) -> Readings {
        self.sensors.update(inventory);
        Readings {
            // Sans inventaire, la liste DXGI suffit et donne les mêmes identifiants.
            gpus: match inventory.map(|i| &i.gpus).filter(|g| !g.is_empty()) {
                Some(gpus) => gpus.clone(),
                None => gpu::adapters().unwrap_or_default(),
            },
            sensors: [self.nvml.as_ref().map(Nvml::read), self.adl.as_ref().map(Adl::read)].into_iter().flatten().flatten().collect(),
            cpu_power: self.energy.present().then(|| self.energy.watts()),
            counters: self.counters.read(),
            cpu_temperature: sensors::cpu_temperature(&self.sensors.values).map(|v| (v, self.sensors.at)),
            memory: system::memory().unwrap_or_default(),
            battery: system::battery(),
            uptime: system::uptime(),
        }
    }
}

impl Default for Fast {
    fn default() -> Self {
        Self::new()
    }
}

/// Sondes de LibreHardwareMonitor, relues par un fil à part : WMI est trop lent pour la mesure rapide.
#[derive(Default)]
struct SensorCache {
    at: i64,
    values: Vec<Sensor>,
    job: Option<Receiver<Read<Vec<Sensor>>>>,
}

impl SensorCache {
    fn update(&mut self, inventory: Option<&Inventory>) {
        if let Some(i) = inventory.filter(|i| i.timestamp > self.at) {
            (self.at, self.values) = (i.timestamp, i.sensors.clone());
        }
        match self.job.as_ref().map(Receiver::try_recv) {
            Some(Err(TryRecvError::Empty)) => return,
            // Un échec vide la liste : une vieille température ne doit pas passer pour actuelle.
            Some(result) => {
                (self.at, self.values, self.job) = (now(), result.ok().and_then(Result::ok).unwrap_or_default(), None);
            }
            None => {}
        }
        // Liste vide : LibreHardwareMonitor est absent ou arrêté. Le prochain inventaire le redira.
        if !self.values.is_empty() && now() - self.at > SENSORS_EVERY {
            let (send, receive) = channel();
            let job = std::thread::Builder::new().name("sensors".into()).spawn(move || {
                let _ = send.send(sensors::read());
            });
            self.job = job.ok().map(|_| receive);
        }
    }
}

struct Readings {
    gpus: Vec<GpuInfo>,
    sensors: Vec<CardSensors>,
    /// `None` : aucun compteur d'énergie ; `Some(None)` : pas encore deux relevés.
    cpu_power: Option<Option<f64>>,
    counters: Values,
    /// Valeur et heure de lecture.
    cpu_temperature: Option<(f64, i64)>,
    memory: MemorySample,
    battery: Option<f64>,
    uptime: f64,
}

fn assemble(r: Readings, cpu: Option<f64>, per_core: Vec<f64>, network: Vec<NetworkSample>, audio: Read<AudioState>) -> LiveSample {
    use MetricState::TemporarilyUnavailable;
    let c = &r.counters;
    let mut cpu_temperature = Metric::new(r.cpu_temperature.map(|t| t.0), "LibreHardwareMonitor").unit("°C");
    if let Some((_, at)) = r.cpu_temperature {
        cpu_temperature.updated_at = at;
    }
    let (audio, audio_state) = match audio {
        Ok(audio) => (Some(audio), MetricState::Available),
        Err(state) => (None, state),
    };
    LiveSample {
        timestamp: now(),
        cpu: percent(cpu, "Temps processeur Windows").missing(TemporarilyUnavailable),
        per_core,
        cpu_mhz: Metric::new(c.cpu_mhz, "PDH · fréquence de base × performance").unit("MHz").missing(TemporarilyUnavailable),
        cpu_temperature,
        cpu_power: Metric::new(r.cpu_power.flatten(), "Compteur d’énergie Windows (EMI)")
            .unit("W")
            .missing(if r.cpu_power.is_some() { TemporarilyUnavailable } else { MetricState::Unsupported }),
        memory: r.memory,
        gpus: gpu::samples(&r.gpus, &r.sensors, c),
        network,
        disk_read: Metric::new(c.disk_read, "PDH PhysicalDisk").unit("o/s").missing(TemporarilyUnavailable),
        disk_write: Metric::new(c.disk_write, "PDH PhysicalDisk").unit("o/s").missing(TemporarilyUnavailable),
        disk_activity: percent(c.disk_idle.map(|idle| (100.0 - idle).clamp(0.0, 100.0)), "PDH PhysicalDisk · % Idle Time")
            .missing(TemporarilyUnavailable),
        audio: Metric::new(audio, "Windows Core Audio").missing(audio_state),
        battery: percent(r.battery, "GetSystemPowerStatus"),
        uptime: r.uptime,
        collector: Metric::new(Some("Connecté".into()), "Orbit"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn readings() -> Readings {
        Readings {
            gpus: Vec::new(),
            sensors: Vec::new(),
            cpu_power: None,
            counters: Values::default(),
            cpu_temperature: None,
            memory: system::memory().unwrap(),
            battery: None,
            uptime: 1.0,
        }
    }

    #[test]
    fn echec_isole_cpu_et_ram_restent_disponibles() {
        let s = assemble(readings(), Some(12.0), vec![12.0], Vec::new(), Err(MetricState::TemporarilyUnavailable));
        assert_eq!((s.cpu.value, s.audio.value, s.audio.state), (Some(12.0), None, MetricState::TemporarilyUnavailable));
        assert!(s.memory.total > 0);
        assert_eq!((s.disk_read.value, s.disk_activity.value, s.cpu_mhz.value), (None, None, None));
        assert_eq!((s.battery.value, s.battery.state), (None, MetricState::Unsupported));
        assert_eq!((s.cpu_temperature.state, s.cpu_power.state), (MetricState::Unsupported, MetricState::Unsupported));
        let s = assemble(Readings { cpu_power: Some(None), ..readings() }, None, vec![], vec![], Err(MetricState::Error));
        assert_eq!(s.cpu_power.state, MetricState::TemporarilyUnavailable);
    }

    #[test]
    fn unites_bornes_et_heure_des_sondes() {
        let counters = Values { disk_read: Some(5.0), disk_idle: Some(103.0), cpu_mhz: Some(4800.0), ..Default::default() };
        let r = Readings { counters, cpu_temperature: Some((61.0, 42)), ..readings() };
        let s = assemble(r, None, Vec::new(), Vec::new(), Err(MetricState::Error));
        assert_eq!((s.disk_read.value, s.disk_read.unit.as_deref()), (Some(5.0), Some("o/s")));
        assert_eq!(s.disk_activity.value, Some(0.0));
        assert_eq!((s.cpu_temperature.value, s.cpu_temperature.updated_at), (Some(61.0), 42));
        assert_eq!((s.cpu.state, s.audio.state), (MetricState::TemporarilyUnavailable, MetricState::Error));
    }

    #[test]
    #[ignore = "lit la vraie machine"]
    fn mesure_reelle_et_poignees() {
        use windows::Win32::System::Threading::{GetCurrentProcess, GetProcessHandleCount};
        let handles = || {
            let mut n = 0;
            // SAFETY : pseudo-poignée du processus, sortie locale.
            unsafe { GetProcessHandleCount(GetCurrentProcess(), &mut n) }.unwrap();
            n
        };
        let start = Instant::now();
        let mut fast = Fast::new();
        println!("ouverture : {:?} ; NVML {} ; ADL {} ; énergie {}", start.elapsed(), fast.nvml.is_some(), fast.adl.is_some(), fast.energy.present());
        println!("premier relevé : fréquence {:?}, disque {:?}", fast.read(None).counters.cpu_mhz, fast.read(None).counters.disk_idle);
        std::thread::sleep(Duration::from_secs(1));
        println!("cœurs mesurés : {:?}", fast.cpu_step().map(|(a, b)| (a.len(), b.len())));
        let s = assemble(fast.read(None), None, Vec::new(), Vec::new(), Err(MetricState::Unsupported));
        println!("MHz {:?} ; activité {:?}", s.cpu_mhz.value, s.disk_activity.value);
        println!("processeur : {:?} W", s.cpu_power.value);
        println!("lecture {:?} ; écriture {:?}", s.disk_read.value, s.disk_write.value);
        println!("mémoire {} / {} ; batterie {:?} ; durée {}", s.memory.used, s.memory.total, s.battery.state, s.uptime);
        for g in &s.gpus {
            println!("GPU : charge {:?}, utilisée {:?}, totale {:?}", g.load.value, g.used.value, g.total.value);
            println!("GPU : partagée {:?}, température {:?}", g.shared.value, g.temperature.value);
            println!("GPU : point chaud {:?}, mémoire {:?} °C", g.hotspot.value, g.memory_temperature.value);
            println!("GPU : {:?} MHz, mémoire {:?} MHz, {:?} W, ventilateur {:?} %", g.clock.value, g.memory_clock.value, g.power.value, g.fan.value);
        }
        assert!(!s.gpus.is_empty() && s.gpus[0].used.value.is_some() && s.gpus[0].load.value.is_some());
        let mut times = Vec::new();
        let before = handles();
        for i in 0..300 {
            let t = Instant::now();
            fast.read(None);
            cpu::times();
            times.push(t.elapsed());
            if i % 100 == 0 {
                fast.forget();
            }
        }
        times.sort();
        println!("poignées {before} → {} ; médiane {:?}, p95 {:?}, max {:?}", handles(), times[150], times[285], times[299]);
        assert!(handles() <= before + 10);
        assert!(times[150] < Duration::from_millis(50));
    }

    #[test]
    #[ignore = "lit la vraie machine"]
    fn mesure_complete_reelle() {
        use windows::Win32::System::Threading::{GetCurrentProcess, GetProcessHandleCount};
        let handles = || {
            let mut n = 0;
            // SAFETY : pseudo-poignée du processus, sortie locale.
            unsafe { GetProcessHandleCount(GetCurrentProcess(), &mut n) }.unwrap();
            n
        };
        let mut fast = Fast::new();
        let first = fast.sample(None, &[]);
        assert!(first.cpu.value.is_none() && first.per_core.is_empty());
        for _ in 0..3 {
            std::thread::sleep(Duration::from_millis(500));
            let t = Instant::now();
            let s = fast.sample(None, &[]);
            println!("{:?} ; CPU {:?} ; cœurs {}", t.elapsed(), s.cpu.value, s.per_core.len());
            println!("réseaux {:?} ; audio {:?}", s.network.iter().map(|n| n.download.state).collect::<Vec<_>>(), s.audio.state);
            assert_eq!(s.per_core.len(), cpu::logical());
        }
        let before = handles();
        let mut times: Vec<_> = (0..300).map(|_| { let t = Instant::now(); fast.sample(None, &[]); t.elapsed() }).collect();
        times.sort();
        println!("poignées {before} → {} ; médiane {:?}, p95 {:?}, max {:?}", handles(), times[150], times[285], times[299]);
        assert!(handles() <= before + 10);
    }
}
