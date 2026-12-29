//! Compte, micrologiciel, version de Windows, mémoire, batterie et durée de fonctionnement.
use super::*;
use crate::model::MemorySample;
use windows::Win32::Foundation::TBS_E_TPM_NOT_FOUND;
use windows::Win32::System::TpmBaseServices::*;
use windows::Win32::Foundation::{CloseHandle, HANDLE, HLOCAL, LocalFree};
use windows::Win32::Security::Authentication::Identity::{GetUserNameExW, NameDisplay};
use windows::Win32::Security::Authorization::ConvertSidToStringSidW;
use windows::Win32::Security::{GetTokenInformation, TOKEN_QUERY, TOKEN_USER, TokenUser};
use windows::Win32::System::Power::{GetSystemPowerStatus, SYSTEM_POWER_STATUS};
use windows::Win32::System::SystemInformation::*;
use windows::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};
use windows::Win32::System::WindowsProgramming::GetUserNameW;
use windows::Win32::NetworkManagement::NetManagement::{NetApiBufferFree, NetUserGetInfo, USER_INFO_24};
use windows::core::{HSTRING, PWSTR};

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Profile {
    pub hostname: String,
    pub username: String,
    pub display_name: String,
    pub photo: Option<String>,
    /// Vide si Windows ne le dit pas (compte d'entreprise, par exemple).
    pub account_type: String,
}

pub fn profile() -> Read<Profile> {
    let username = username().unwrap_or_default();
    Ok(Profile {
        hostname: hostname().unwrap_or_default(),
        display_name: display_name().filter(|n| !n.is_empty()).unwrap_or_else(|| username.clone()),
        account_type: account_type(&username).unwrap_or_default().into(),
        username,
        photo: photo(),
    })
}

fn hostname() -> Option<String> {
    let mut name = [0; 256];
    let mut size = name.len() as u32;
    // SAFETY : `size` annonce la longueur de `name`.
    unsafe { GetComputerNameExW(ComputerNameDnsHostname, Some(PWSTR(name.as_mut_ptr())), &mut size) }.ok()?;
    Some(wide(&name))
}

fn username() -> Option<String> {
    let mut name = [0; 257];
    let mut size = name.len() as u32;
    // SAFETY : `size` annonce la longueur de `name`.
    unsafe { GetUserNameW(Some(PWSTR(name.as_mut_ptr())), &mut size) }.ok()?;
    Some(wide(&name))
}

fn display_name() -> Option<String> {
    let mut name = [0; 512];
    let mut size = name.len() as u32;
    // SAFETY : `size` annonce la longueur de `name`.
    unsafe { GetUserNameExW(NameDisplay, Some(PWSTR(name.as_mut_ptr())), &mut size) }.then(|| wide(&name))
}

fn account_type(username: &str) -> Option<&'static str> {
    let mut info = std::ptr::null_mut();
    // SAFETY : au niveau 24, Windows alloue un USER_INFO_24, libéré ici après lecture.
    unsafe {
        let status = NetUserGetInfo(None, &HSTRING::from(username), 24, &mut info);
        let internet = (status == 0 && !info.is_null()).then(|| (*info.cast::<USER_INFO_24>()).usri24_internet_identity.as_bool());
        NetApiBufferFree(Some(info.cast()));
        internet.map(|yes| if yes { "Compte Microsoft" } else { "Compte local" })
    }
}

fn photo() -> Option<String> {
    let key = format!(r"SOFTWARE\Microsoft\Windows\CurrentVersion\AccountPicture\Users\{}", sid()?);
    let files = ["Image448", "Image240", "Image192", "Image96"].iter().filter_map(|name| registry(&key, name));
    files.into_iter().find(|file| std::path::Path::new(file).is_file())
}

fn sid() -> Option<String> {
    // SAFETY : le jeton et le texte alloués par Windows sont libérés sur tous les chemins.
    // Le tampon est aligné pour TOKEN_USER, et le SID pointe dedans tant qu'il est vivant.
    unsafe {
        let mut token = HANDLE::default();
        OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token).ok()?;
        let mut data = [0u64; 32];
        let mut size = 0;
        let read = GetTokenInformation(token, TokenUser, Some(data.as_mut_ptr().cast()), size_of_val(&data) as u32, &mut size);
        let _ = CloseHandle(token);
        read.ok()?;
        let user = &*data.as_ptr().cast::<TOKEN_USER>();
        let mut text = PWSTR::null();
        ConvertSidToStringSidW(user.User.Sid, &mut text).ok()?;
        let sid = text.to_string().ok();
        LocalFree(Some(HLOCAL(text.0.cast())));
        sid
    }
}

/// `(UEFI, démarrage sécurisé)`
pub fn firmware() -> Read<(Option<bool>, Option<bool>)> {
    let mut kind = FIRMWARE_TYPE::default();
    // SAFETY : écrit dans une variable locale.
    let uefi = unsafe { GetFirmwareType(&mut kind) }.is_ok().then_some(kind == FirmwareTypeUefi);
    let secure = registry(r"SYSTEM\CurrentControlSet\Control\SecureBoot\State", "UEFISecureBootEnabled").map(|v| v == "1");
    Ok((uefi, secure))
}

/// Ce que le registre sait sans WMI.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Declared {
    pub cpu: String,
    pub cpu_vendor: String,
    pub cores: Option<f64>,
    pub board_vendor: String,
    pub board: String,
    pub board_version: String,
    pub bios: String,
    /// `MM/JJ/AAAA`
    pub bios_date: String,
    pub os: String,
    pub build: String,
}

pub fn declared() -> Read<Declared> {
    let cpu = |name| registry(r"HARDWARE\DESCRIPTION\System\CentralProcessor\0", name).unwrap_or_default();
    let bios = |name| registry(r"HARDWARE\DESCRIPTION\System\BIOS", name).unwrap_or_default();
    let os = |name| registry(r"SOFTWARE\Microsoft\Windows NT\CurrentVersion", name).unwrap_or_default();
    let build = os("CurrentBuildNumber");
    Ok(Declared {
        cpu: cpu("ProcessorNameString"),
        cpu_vendor: cpu("VendorIdentifier"),
        cores: super::cpu::physical(),
        board_vendor: bios("BaseBoardManufacturer"),
        board: bios("BaseBoardProduct"),
        board_version: bios("BaseBoardVersion"),
        bios: bios("BIOSVersion"),
        bios_date: bios("BIOSReleaseDate"),
        os: os_name(&os("ProductName"), &os("DisplayVersion"), &build),
        build: [build, os("UBR")].into_iter().filter(|s| !s.is_empty()).collect::<Vec<_>>().join("."),
    })
}

/// Le registre de Windows 11 annonce encore « Windows 10 ».
fn os_name(product: &str, version: &str, build: &str) -> String {
    let eleven = build.parse::<u32>().is_ok_and(|b| b >= 22000);
    let product = if eleven { product.replace("Windows 10", "Windows 11") } else { product.into() };
    format!("{product} {version}").trim().into()
}

/// `None` si Windows ne répond pas.
pub fn memory() -> Option<MemorySample> {
    let mut status = MEMORYSTATUSEX { dwLength: size_of::<MEMORYSTATUSEX>() as u32, ..Default::default() };
    // SAFETY : `dwLength` annonce la taille de la structure.
    unsafe { GlobalMemoryStatusEx(&mut status) }.ok()?;
    let (total, free) = (status.ullTotalPhys, status.ullAvailPhys);
    let used = total.checked_sub(free).filter(|_| total > 0)?;
    Some(MemorySample { total, free, used, percent: used as f64 / total as f64 * 100.0 })
}

/// En % ; `None` sans batterie ou si Windows ne connaît pas son niveau.
pub fn battery() -> Option<f64> {
    const NO_BATTERY: u8 = 128;
    let mut status = SYSTEM_POWER_STATUS::default();
    // SAFETY : écrit dans une variable locale.
    unsafe { GetSystemPowerStatus(&mut status) }.ok()?;
    (status.BatteryLifePercent != 255 && status.BatteryFlag & NO_BATTERY == 0).then_some(status.BatteryLifePercent as f64)
}

/// Secondes depuis le démarrage.
pub fn uptime() -> f64 {
    // SAFETY : simple lecture d'un compteur.
    unsafe { GetTickCount64() as f64 / 1000.0 }
}

/// Version du TPM. Les services de base répondent sans droits administrateur, contrairement à WMI.
pub fn tpm() -> Read<String> {
    let mut info = TPM_DEVICE_INFO::default();
    // SAFETY : la taille donnée est celle de la structure, qui vit pendant l'appel.
    match unsafe { Tbsi_GetDeviceInfo(size_of_val(&info) as u32, (&raw mut info).cast()) } {
        0 if info.tpmVersion == TPM_VERSION_20 => Ok("2.0".into()),
        0 if info.tpmVersion == TPM_VERSION_12 => Ok("1.2".into()),
        r if r == 0 || r == TBS_E_TPM_NOT_FOUND.0 as u32 => Err(MetricState::Unsupported),
        _ => Err(MetricState::TemporarilyUnavailable),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nom_de_windows() {
        assert_eq!(os_name("Windows 10 Pro", "25H2", "26200"), "Windows 11 Pro 25H2");
        assert_eq!(os_name("Windows 10 Pro", "22H2", "19045"), "Windows 10 Pro 22H2");
        assert_eq!(os_name("", "", ""), "");
    }

    #[test]
    fn memoire_coherente() {
        let m = memory().unwrap();
        assert!(m.total > 0 && m.used + m.free == m.total && (0.0..=100.0).contains(&m.percent));
    }
}
