//! Lecture directe de Windows. Chaque lecture échoue seule, sans bloquer les autres.
pub mod audio;
pub mod counters;
pub mod cpu;
pub mod devices;
pub mod displays;
pub mod energy;
pub mod fast;
pub mod gpu;
pub mod inventory;
pub mod network;
pub mod sensors;
pub mod smbios;
pub mod storage;
pub mod system;
pub mod vpn;
pub mod wifi;
pub mod wmi;

use crate::model::MetricState;
use windows::Win32::Foundation::{E_ACCESSDENIED, ERROR_ACCESS_DENIED};
use windows::Win32::System::Com::{COINIT_MULTITHREADED, CoInitializeEx};

/// Une lecture : la valeur, ou la raison de son absence.
pub type Read<T> = Result<T, MetricState>;

/// À utiliser avec `.map_err(state)`.
pub fn state(e: windows::core::Error) -> MetricState {
    if e.code() == E_ACCESSDENIED || e.code() == ERROR_ACCESS_DENIED.to_hresult() {
        MetricState::PermissionRequired
    } else {
        MetricState::TemporarilyUnavailable
    }
}

/// Prépare COM pour ce fil ; sans effet s'il l'est déjà.
pub fn com() {
    thread_local!(static READY: () = {
        // SAFETY : appelé une fois par fil, qui garde COM jusqu'à sa fin.
        let _ = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
    });
    READY.with(|_| ());
}

/// Texte Windows terminé par zéro (ou rempli).
pub fn wide(text: &[u16]) -> String {
    String::from_utf16_lossy(text.split(|c| *c == 0).next().unwrap_or_default()).trim().to_string()
}

/// Valeur texte du registre (HKEY_LOCAL_MACHINE). Une liste de textes est jointe par « · ».
pub fn registry(path: &str, name: &str) -> Option<String> {
    use windows::Win32::System::Registry::{HKEY_LOCAL_MACHINE, RRF_RT_REG_DWORD, RRF_RT_REG_MULTI_SZ, RRF_RT_REG_SZ, RegGetValueW, REG_DWORD};
    use windows::core::HSTRING;
    let mut data = [0u16; 2048];
    let mut bytes = size_of_val(&data) as u32;
    let mut kind = Default::default();
    // SAFETY : `bytes` annonce la taille exacte de `data` ; Windows refuse d'écrire au-delà.
    let result = unsafe {
        RegGetValueW(
            HKEY_LOCAL_MACHINE,
            &HSTRING::from(path),
            &HSTRING::from(name),
            RRF_RT_REG_SZ | RRF_RT_REG_MULTI_SZ | RRF_RT_REG_DWORD,
            Some(&mut kind),
            Some(data.as_mut_ptr().cast()),
            Some(&mut bytes),
        )
    };
    if result.is_err() {
        return None;
    }
    if kind == REG_DWORD {
        return Some((data[0] as u32 | (data[1] as u32) << 16).to_string());
    }
    let text = String::from_utf16_lossy(data.get(..bytes as usize / 2)?);
    let parts: Vec<&str> = text.split('\0').map(str::trim).filter(|s| !s.is_empty()).collect();
    (!parts.is_empty()).then(|| parts.join(" · "))
}
