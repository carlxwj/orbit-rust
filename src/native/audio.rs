use super::*;
use crate::model::{AudioOutput, AudioState};
use windows::Win32::Devices::FunctionDiscovery::PKEY_Device_FriendlyName;
use windows::Win32::Media::Audio::Endpoints::IAudioEndpointVolume;
use windows::Win32::Media::Audio::{DEVICE_STATE_ACTIVE, IMMDevice, IMMDeviceEnumerator, MMDeviceEnumerator, eConsole, eRender};
use windows::Win32::System::Com::{CLSCTX_ALL, CoCreateInstance, CoTaskMemFree, STGM_READ};
use windows::core::Result as Win;

/// Règle d'abord le volume et le muet s'ils sont donnés, puis lit la sortie par défaut.
/// La liste des sorties n'est remplie que si `outputs`.
pub fn read(volume: Option<u8>, muted: Option<bool>, outputs: bool) -> Read<AudioState> {
    com();
    // SAFETY : COM est prêt sur ce fil ; les interfaces se libèrent seules.
    unsafe { read_endpoint(volume, muted, outputs) }.map_err(state)
}

unsafe fn read_endpoint(volume: Option<u8>, muted: Option<bool>, outputs: bool) -> Win<AudioState> {
    // SAFETY : appels COM documentés ; les contextes d'événement nuls sont permis.
    unsafe {
        let enumerator: IMMDeviceEnumerator = CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)?;
        let device = enumerator.GetDefaultAudioEndpoint(eRender, eConsole)?;
        let endpoint: IAudioEndpointVolume = device.Activate(CLSCTX_ALL, None)?;
        if let Some(volume) = volume {
            endpoint.SetMasterVolumeLevelScalar(volume.min(100) as f32 / 100.0, std::ptr::null())?;
        }
        if let Some(muted) = muted {
            endpoint.SetMute(muted, std::ptr::null())?;
        }
        let default = id(&device)?;
        let mut list = Vec::new();
        if outputs {
            let all = enumerator.EnumAudioEndpoints(eRender, DEVICE_STATE_ACTIVE)?;
            for i in 0..all.GetCount()?.min(64) {
                // Une sortie débranchée pendant la lecture ne fait pas perdre les autres.
                let Ok(item) = all.Item(i) else { continue };
                let Ok(id) = id(&item) else { continue };
                list.push(AudioOutput { name: name(&item), is_default: id == default, id });
            }
        }
        Ok(AudioState {
            volume: percent(endpoint.GetMasterVolumeLevelScalar()?),
            muted: endpoint.GetMute()?.as_bool(),
            name: name(&device),
            outputs: list,
        })
    }
}

fn percent(level: f32) -> u8 {
    (level * 100.0).round().clamp(0.0, 100.0) as u8
}

unsafe fn id(device: &IMMDevice) -> Win<String> {
    // SAFETY : la chaîne rendue par GetId est terminée par zéro et libérée ici, une seule fois.
    unsafe {
        let text = device.GetId()?;
        let id = String::from_utf16_lossy(text.as_wide());
        CoTaskMemFree(Some(text.0 as _));
        Ok(id)
    }
}

unsafe fn name(device: &IMMDevice) -> String {
    // SAFETY : lecture seule ; PROPVARIANT se libère seul.
    let name = unsafe { device.OpenPropertyStore(STGM_READ).and_then(|store| store.GetValue(&PKEY_Device_FriendlyName)) };
    let name = name.map(|v| v.to_string()).unwrap_or_default();
    if name.is_empty() { "Sortie audio".into() } else { name }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn volume_arrondi_et_borne() {
        assert_eq!([0.0, 0.424, 0.425, 1.0, 1.2, -0.1].map(percent), [0, 42, 43, 100, 100, 0]);
    }

    #[test]
    #[ignore = "matériel réel, lecture seule"]
    fn audio_reel() {
        let start = std::time::Instant::now();
        match read(None, None, true) {
            Ok(a) => {
                println!(
                    "sorties {}, par défaut {}, {:?}",
                    a.outputs.len(),
                    a.outputs.iter().filter(|o| o.is_default).count(),
                    start.elapsed()
                );
                assert!(a.volume <= 100 && !a.name.is_empty());
                assert_eq!(read(None, None, false).map(|b| (b.volume, b.muted, b.outputs.len())), Ok((a.volume, a.muted, 0)));
            }
            Err(e) => println!("audio : {e:?}"),
        }
    }
}
