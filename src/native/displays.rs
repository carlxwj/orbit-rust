use super::devices::registry;
use super::*;
use crate::model::{Display, Metric};
use windows::Win32::Devices::Display::*;
use windows::Win32::Foundation::{ERROR_INSUFFICIENT_BUFFER, LUID, POINT, WIN32_ERROR};
use windows::Win32::Graphics::Gdi::{
    DEVMODEW, ENUM_DISPLAY_SETTINGS_MODE, EnumDisplaySettingsW, MONITOR_DEFAULTTONEAREST, MonitorFromPoint,
};
use windows::Win32::UI::HiDpi::{
    DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, GetDpiForMonitor, MDT_EFFECTIVE_DPI, SetThreadDpiAwarenessContext,
};
use windows::core::HSTRING;

pub fn read() -> Read<Vec<Display>> {
    // SAFETY : ne change que ce fil, le temps de la lecture. Sans cela, Windows donnerait des positions et une échelle virtuelles.
    unsafe {
        let old = SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        let displays = read_all();
        if !old.0.is_null() {
            SetThreadDpiAwarenessContext(old);
        }
        displays
    }
}

fn read_all() -> Read<Vec<Display>> {
    let (paths, modes) = config()?;
    Ok(paths.iter().filter_map(|path| display(path, &modes)).collect())
}

fn config() -> Read<(Vec<DISPLAYCONFIG_PATH_INFO>, Vec<DISPLAYCONFIG_MODE_INFO>)> {
    // La configuration peut changer entre la demande de taille et la lecture : on recommence.
    for _ in 0..3 {
        let (mut path_count, mut mode_count) = (0, 0);
        // SAFETY : sorties vivantes ; les tableaux ont les tailles transmises.
        unsafe {
            check(GetDisplayConfigBufferSizes(QDC_ONLY_ACTIVE_PATHS, &mut path_count, &mut mode_count))?;
            let mut paths = vec![DISPLAYCONFIG_PATH_INFO::default(); path_count as usize];
            let mut modes = vec![DISPLAYCONFIG_MODE_INFO::default(); mode_count as usize];
            let code =
                QueryDisplayConfig(QDC_ONLY_ACTIVE_PATHS, &mut path_count, paths.as_mut_ptr(), &mut mode_count, modes.as_mut_ptr(), None);
            if code == ERROR_INSUFFICIENT_BUFFER {
                continue;
            }
            check(code)?;
            paths.truncate(path_count as usize);
            modes.truncate(mode_count as usize);
            return Ok((paths, modes));
        }
    }
    Err(MetricState::TemporarilyUnavailable)
}

fn check(code: WIN32_ERROR) -> Read<()> {
    code.ok().map_err(state)
}

fn display(path: &DISPLAYCONFIG_PATH_INFO, modes: &[DISPLAYCONFIG_MODE_INFO]) -> Option<Display> {
    let (source, target) = (&path.sourceInfo, &path.targetInfo);
    let find = |kind, adapter: LUID, id| modes.iter().find(|m| m.infoType == kind && m.id == id && m.adapterId == adapter);
    // SAFETY : `infoType` dit quel membre de l'union est rempli.
    let area = unsafe { find(DISPLAYCONFIG_MODE_INFO_TYPE_SOURCE, source.adapterId, source.id)?.Anonymous.sourceMode };
    let signal = find(DISPLAYCONFIG_MODE_INFO_TYPE_TARGET, target.adapterId, target.id)
        .map(|m| unsafe { m.Anonymous.targetMode.targetVideoSignalInfo.vSyncFreq });
    let refresh = signal.and_then(hertz).or_else(|| hertz(target.refreshRate));

    let mut source_name = DISPLAYCONFIG_SOURCE_DEVICE_NAME::default();
    let mut target_name = DISPLAYCONFIG_TARGET_DEVICE_NAME::default();
    let mut color = DISPLAYCONFIG_GET_ADVANCED_COLOR_INFO::default();
    let mut color2 = ColorInfo2::default();
    // SAFETY : chaque structure est en repr(C) et commence par l'en-tête que `ask` remplit.
    let (color, color2) = unsafe {
        ask(&mut source_name, DISPLAYCONFIG_DEVICE_INFO_GET_SOURCE_NAME, source.adapterId, source.id);
        ask(&mut target_name, DISPLAYCONFIG_DEVICE_INFO_GET_TARGET_NAME, target.adapterId, target.id);
        (
            ask(&mut color, DISPLAYCONFIG_DEVICE_INFO_GET_ADVANCED_COLOR_INFO, target.adapterId, target.id)
                .then_some((color.Anonymous.value, color.bitsPerColorChannel)),
            ask(&mut color2, GET_ADVANCED_COLOR_INFO_2, target.adapterId, target.id).then_some((color2.flags, color2.bits, color2.mode)),
        )
    };
    let device_name = wide(&source_name.viewGdiDeviceName);
    let device_path = wide(&target_name.monitorDevicePath);
    let name = wide(&target_name.monitorFriendlyDeviceName);
    let edid = registry_path(&device_path).and_then(|key| registry(&key, "EDID")).and_then(|bytes| parse_edid(&bytes)).unwrap_or_default();
    let color = colors(color, color2);

    let length = |v: Option<u32>, unit| Metric::new(v.map(f64::from), "EDID").unit(unit);
    const COLOR: &str = "DisplayConfig advanced color";
    Some(Display {
        id: if device_path.is_empty() { format!("{device_name}#{}", target.id) } else { device_path },
        name: if name.is_empty() { device_name.clone() } else { name },
        manufacturer: edid.manufacturer,
        primary: area.position.x == 0 && area.position.y == 0,
        x: area.position.x,
        y: area.position.y,
        width: area.width,
        height: area.height,
        refresh: Metric::new(refresh, "QueryDisplayConfig/vSync").unit("Hz"),
        scale: Metric::new(scale(area.position.x, area.position.y), "GetDpiForMonitor").unit("%"),
        orientation: orientation(target.rotation).into(),
        connection: connection(target.outputTechnology).into(),
        native_width: length(edid.native.map(|n| n.0), "px"),
        native_height: length(edid.native.map(|n| n.1), "px"),
        width_cm: length(edid.size_cm.map(|s| s.0), "cm"),
        height_cm: length(edid.size_cm.map(|s| s.1), "cm"),
        hdr: Metric::new(color.map(|c| c.0), COLOR),
        hdr_supported: Metric::new(color.map(|c| c.1), COLOR),
        bits: Metric::new(color.map(|c| c.2).filter(|b| *b > 0).map(f64::from), COLOR).unit("bits"),
        modes: modes_of(&device_name),
        edid: edid.summary,
        device_name,
    })
}

/// Fait remplir `packet` par Windows ; vrai si la réponse est valable.
///
/// SAFETY : `T` doit être une structure DISPLAYCONFIG en repr(C) qui commence par l'en-tête.
unsafe fn ask<T>(packet: &mut T, kind: DISPLAYCONFIG_DEVICE_INFO_TYPE, adapter: LUID, id: u32) -> bool {
    let header = (packet as *mut T).cast::<DISPLAYCONFIG_DEVICE_INFO_HEADER>();
    // SAFETY : garanti par l'appelant ; la taille transmise est celle de `T`.
    unsafe {
        *header = DISPLAYCONFIG_DEVICE_INFO_HEADER { r#type: kind, size: size_of::<T>() as u32, adapterId: adapter, id };
        DisplayConfigGetDeviceInfo(header) == 0
    }
}

/// DISPLAYCONFIG_GET_ADVANCED_COLOR_INFO_2 (Windows 11 24H2), absente de la crate `windows`.
const GET_ADVANCED_COLOR_INFO_2: DISPLAYCONFIG_DEVICE_INFO_TYPE = DISPLAYCONFIG_DEVICE_INFO_TYPE(15);
#[repr(C)]
#[derive(Default)]
struct ColorInfo2 {
    header: DISPLAYCONFIG_DEVICE_INFO_HEADER,
    flags: u32,
    encoding: i32,
    bits: u32,
    mode: i32,
}

/// (HDR actif, HDR pris en charge, bits par couleur). La réponse 24H2 passe d'abord : l'ancienne dit aussi « actif »
/// pour la gestion automatique des couleurs en SDR.
fn colors(old: Option<(u32, u32)>, new: Option<(u32, u32, i32)>) -> Option<(bool, bool, u32)> {
    const HDR: i32 = 2;
    new.map(|(flags, bits, mode)| (mode == HDR, flags & 1 << 4 != 0, bits))
        .or(old.map(|(flags, bits)| (flags & 2 != 0, flags & 1 != 0, bits)))
}

fn hertz(r: DISPLAYCONFIG_RATIONAL) -> Option<f64> {
    (r.Numerator > 0 && r.Denominator > 0).then(|| r.Numerator as f64 / r.Denominator as f64)
}

fn scale(x: i32, y: i32) -> Option<f64> {
    let (mut dpi, mut same) = (0, 0);
    // SAFETY : MONITOR_DEFAULTTONEAREST rend toujours un écran ; sorties vivantes.
    unsafe {
        let monitor = MonitorFromPoint(POINT { x: x.saturating_add(1), y: y.saturating_add(1) }, MONITOR_DEFAULTTONEAREST);
        GetDpiForMonitor(monitor, MDT_EFFECTIVE_DPI, &mut dpi, &mut same).ok()?;
    }
    (dpi > 0).then(|| (dpi as f64 / 0.96).round())
}

fn modes_of(device: &str) -> Vec<String> {
    let device = HSTRING::from(device);
    let mut modes = Vec::new();
    for i in 0..1024 {
        let mut mode = DEVMODEW { dmSize: size_of::<DEVMODEW>() as u16, ..Default::default() };
        // SAFETY : nom terminé par zéro, structure vivante dont la taille est remplie.
        if !unsafe { EnumDisplaySettingsW(&device, ENUM_DISPLAY_SETTINGS_MODE(i), &mut mode) }.as_bool() {
            break;
        }
        let text = format!("{} × {} · {} Hz", mode.dmPelsWidth, mode.dmPelsHeight, mode.dmDisplayFrequency);
        if !modes.contains(&text) {
            modes.push(text);
        }
    }
    modes
}

fn orientation(rotation: DISPLAYCONFIG_ROTATION) -> &'static str {
    match rotation {
        DISPLAYCONFIG_ROTATION_ROTATE90 | DISPLAYCONFIG_ROTATION_ROTATE270 => "Portrait",
        _ => "Paysage",
    }
}

fn connection(technology: DISPLAYCONFIG_VIDEO_OUTPUT_TECHNOLOGY) -> &'static str {
    match technology {
        DISPLAYCONFIG_OUTPUT_TECHNOLOGY_HDMI => "HDMI",
        DISPLAYCONFIG_OUTPUT_TECHNOLOGY_DISPLAYPORT_EXTERNAL | DISPLAYCONFIG_OUTPUT_TECHNOLOGY_DISPLAYPORT_EMBEDDED => "DisplayPort",
        DISPLAYCONFIG_OUTPUT_TECHNOLOGY_INTERNAL => "Interne",
        DISPLAYCONFIG_OUTPUT_TECHNOLOGY_LVDS => "LVDS",
        DISPLAYCONFIG_OUTPUT_TECHNOLOGY_DVI => "DVI",
        DISPLAYCONFIG_OUTPUT_TECHNOLOGY_HD15 => "VGA",
        DISPLAYCONFIG_OUTPUT_TECHNOLOGY_MIRACAST => "Miracast",
        _ => "Non disponible",
    }
}

/// `\\?\DISPLAY#MODELE#INSTANCE#{…}` vers la clé qui contient l'EDID.
fn registry_path(device_path: &str) -> Option<String> {
    let mut parts = device_path.split('#').skip(1);
    let (model, instance) = (parts.next()?, parts.next()?);
    Some(format!(r"SYSTEM\CurrentControlSet\Enum\DISPLAY\{model}\{instance}\Device Parameters"))
}

#[derive(Clone, Debug, PartialEq)]
struct Edid {
    manufacturer: String,
    size_cm: Option<(u32, u32)>,
    native: Option<(u32, u32)>,
    summary: String,
}

impl Default for Edid {
    fn default() -> Self {
        Self { manufacturer: String::new(), size_cm: None, native: None, summary: "EDID non accessible".into() }
    }
}

/// Bloc de base de l'EDID. Le numéro de série (octets 12 à 15 et descripteurs) n'est jamais lu.
fn parse_edid(bytes: &[u8]) -> Option<Edid> {
    let b: &[u8; 128] = bytes.first_chunk()?;
    if b[..8] != [0, 255, 255, 255, 255, 255, 255, 0] || b.iter().fold(0u8, |sum, byte| sum.wrapping_add(*byte)) != 0 {
        return None;
    }
    let code = u16::from_be_bytes([b[8], b[9]]);
    let letters = [code >> 10 & 31, code >> 5 & 31, code & 31];
    let valid = letters.iter().all(|l| (1..=26).contains(l));
    let manufacturer: String = if valid { letters.iter().map(|l| (b'@' + *l as u8) as char).collect() } else { String::new() };
    let pair = |w: u32, h: u32| (w > 0 && h > 0).then_some((w, h));
    // Un seul des deux octets rempli donne un rapport d'image, pas une taille.
    let size_cm = pair(b[21] as u32, b[22] as u32);
    let preferred = b[24] & 2 != 0 && (b[54] != 0 || b[55] != 0);
    let high = |byte: u8| (byte as u32 & 0xF0) << 4;
    let native = pair(b[56] as u32 | high(b[58]), b[59] as u32 | high(b[61])).filter(|_| preferred);
    let maker = if valid { &manufacturer } else { "inconnu" };
    let summary = format!("EDID {}.{} · checksum valide · fabricant {maker}", b[18], b[19]);
    Some(Edid { manufacturer, size_cm, native, summary })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sealed(mut b: Vec<u8>) -> Vec<u8> {
        b[127] = 0;
        b[127] = b[..127].iter().fold(0u8, |s, x| s.wrapping_add(*x)).wrapping_neg();
        b
    }

    fn sample() -> Vec<u8> {
        let mut b = vec![0; 128];
        b[1..7].fill(255);
        // « DMO », avec un numéro de série qui ne doit pas ressortir.
        b[8..10].copy_from_slice(&(4u16 << 10 | 13 << 5 | 15).to_be_bytes());
        b[12..16].copy_from_slice(&[0x21, 0x43, 0x65, 0x87]);
        b[72..90].copy_from_slice(b"\0\0\0\xFF\0SERIE-SECRETE");
        (b[18], b[19], b[21], b[22], b[24]) = (1, 4, 59, 33, 2);
        // 2560 × 1440
        (b[54], b[56], b[58], b[59], b[61]) = (1, 0, 0xA0, 0xA0, 0x50);
        sealed(b)
    }

    #[test]
    fn edid_valide_sans_numero_de_serie() {
        let edid = parse_edid(&sample()).unwrap();
        assert_eq!((edid.manufacturer.as_str(), edid.size_cm, edid.native), ("DMO", Some((59, 33)), Some((2560, 1440))));
        assert_eq!(edid.summary, "EDID 1.4 · checksum valide · fabricant DMO");
        // Les blocs d'extension ne gênent pas.
        assert_eq!(parse_edid(&[sample(), vec![7; 128]].concat()), Some(edid));
    }

    #[test]
    fn edid_tronque_ou_incoherent() {
        let good = sample();
        assert_eq!(parse_edid(&good[..127]), None);
        assert_eq!(parse_edid(&[]), None);
        let mut bad = good.clone();
        bad[30] ^= 1;
        assert_eq!(parse_edid(&bad), None);
        let mut header = good.clone();
        header[3] = 0;
        assert_eq!(parse_edid(&sealed(header)), None);
        // Rapport d'image au lieu d'une taille, pas de définition préférée, fabricant impossible.
        let mut odd = good;
        (odd[8], odd[9], odd[22], odd[24]) = (0, 0, 0, 0);
        let odd = parse_edid(&sealed(odd)).unwrap();
        assert_eq!((odd.manufacturer.as_str(), odd.size_cm, odd.native), ("", None, None));
    }

    #[test]
    fn hdr_actif_ou_simple_gestion_des_couleurs() {
        assert_eq!(colors(None, None), None);
        assert_eq!(colors(Some((3, 10)), None), Some((true, true, 10)));
        // Gestion automatique des couleurs : l'ancienne réponse croit le HDR actif, la nouvelle non.
        assert_eq!(colors(Some((3, 10)), Some((0b1101_0011, 10, 1))), Some((false, true, 10)));
        assert_eq!(colors(Some((3, 10)), Some((0b0011_0011, 10, 2))), Some((true, true, 10)));
        assert_eq!(size_of::<ColorInfo2>(), 36);
    }

    #[test]
    fn frequence_orientation_connexion_et_cle() {
        let hz = |n, d| hertz(DISPLAYCONFIG_RATIONAL { Numerator: n, Denominator: d });
        assert_eq!([hz(60, 1), hz(60, 0), hz(0, 1)], [Some(60.0), None, None]);
        assert!((hz(239_970, 1000).unwrap() - 239.97).abs() < 1e-9);
        assert_eq!([1, 2, 3, 4].map(|r| orientation(DISPLAYCONFIG_ROTATION(r))), ["Paysage", "Portrait", "Paysage", "Portrait"]);
        assert_eq!(
            [5, 10, 11, 0, 99, i32::MIN].map(|t| connection(DISPLAYCONFIG_VIDEO_OUTPUT_TECHNOLOGY(t))),
            ["HDMI", "DisplayPort", "DisplayPort", "VGA", "Non disponible", "Interne"]
        );
        assert_eq!(
            registry_path(r"\\?\DISPLAY#DMO0001#5&1&0&UID1#{guid}").as_deref(),
            Some(r"SYSTEM\CurrentControlSet\Enum\DISPLAY\DMO0001\5&1&0&UID1\Device Parameters")
        );
        assert_eq!(registry_path("").or(registry_path("a#b")), None);
    }

    #[test]
    #[ignore = "matériel réel"]
    fn ecrans_reels() {
        let start = std::time::Instant::now();
        let all = read().unwrap();
        println!("{} écrans en {:?}", all.len(), start.elapsed());
        for d in all {
            println!(
                "{}×{} @{:?} Hz, {:?} %, natif {:?}×{:?}, {:?}×{:?} cm, HDR {:?}/{:?}, {:?} bits, {} modes, {} {}, principal {}",
                d.width,
                d.height,
                d.refresh.value,
                d.scale.value,
                d.native_width.value,
                d.native_height.value,
                d.width_cm.value,
                d.height_cm.value,
                d.hdr.value,
                d.hdr_supported.value,
                d.bits.value,
                d.modes.len(),
                d.connection,
                d.orientation,
                d.primary
            );
        }
    }
}
