//! Lance un script PowerShell de Windows, caché, avec ou sans droits administrateur.
//! Les scripts sont écrits dans Orbit : rien de ce que l'utilisateur tape n'y entre.
use std::os::windows::process::CommandExt;
use std::path::PathBuf;
use std::process::{Command, Stdio};
use windows::Win32::Foundation::{CloseHandle, HANDLE, HLOCAL, LocalFree};
use windows::Win32::Security::Authorization::ConvertSidToStringSidW;
use windows::Win32::Security::{GetTokenInformation, TOKEN_QUERY, TOKEN_USER, TokenUser};
use windows::Win32::System::Com::{COINIT_APARTMENTTHREADED, COINIT_DISABLE_OLE1DDE, CoInitializeEx};
use windows::Win32::System::SystemInformation::GetSystemDirectoryW;
use windows::Win32::System::Threading::{
    CREATE_NO_WINDOW, GetCurrentProcess, GetExitCodeProcess, INFINITE, OpenProcessToken, WaitForSingleObject,
};
use windows::Win32::UI::Shell::{SEE_MASK_NOASYNC, SEE_MASK_NOCLOSEPROCESS, SHELLEXECUTEINFOW, ShellExecuteExW};
use windows::Win32::UI::WindowsAndMessaging::SW_HIDE;
use windows::core::{HSTRING, PCWSTR, PWSTR, w};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Outcome {
    Done(u32),
    /// L'utilisateur a refusé l'accord administrateur, ou Windows n'a pas pu lancer PowerShell.
    Refused,
}

/// Chemin complet : un faux programme ailleurs n'est jamais lancé.
pub fn system() -> Option<PathBuf> {
    let mut b = [0u16; 260];
    // SAFETY : la fonction reçoit la taille du tampon avec lui.
    let n = unsafe { GetSystemDirectoryW(Some(&mut b)) } as usize;
    (n > 0 && n < b.len()).then(|| PathBuf::from(String::from_utf16_lossy(&b[..n])))
}

/// L'identifiant du compte ouvert : avec le mot de passe d'un autre, `HKCU` serait celui de l'administrateur.
pub fn account() -> Option<String> {
    let (mut token, mut size, mut sid) = (HANDLE::default(), 0, PWSTR::null());
    // De quoi loger la structure et l'identifiant, 68 octets au plus, sur un alignement de pointeur.
    let mut b = [0u64; 32];
    // SAFETY : tampon aligné et sa taille ; la poignée et le texte de Windows sont rendus une seule fois.
    unsafe {
        OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token).ok()?;
        let read = GetTokenInformation(token, TokenUser, Some(b.as_mut_ptr().cast()), size_of_val(&b) as u32, &mut size);
        let _ = CloseHandle(token);
        read.ok()?;
        ConvertSidToStringSidW((*b.as_ptr().cast::<TOKEN_USER>()).User.Sid, &mut sid).ok()?;
        let text = sid.to_string().ok();
        LocalFree(Some(HLOCAL(sid.0.cast())));
        text
    }
}

fn powershell() -> Option<PathBuf> {
    Some(system()?.join(r"WindowsPowerShell\v1.0\powershell.exe"))
}

/// Le script passe entre guillemets : il ne doit pas en contenir.
fn arguments(script: &str) -> Option<String> {
    let ok = !script.contains('"') && script.len() < 30_000;
    ok.then(|| format!("-NoProfile -NonInteractive -ExecutionPolicy Bypass -Command \"{script}\""))
}

pub fn as_user(script: &str) -> Outcome {
    let (Some(exe), Some(args)) = (powershell(), arguments(script)) else { return Outcome::Refused };
    let status = Command::new(exe)
        .raw_arg(args)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .creation_flags(CREATE_NO_WINDOW.0)
        .status();
    status.map_or(Outcome::Refused, |s| Outcome::Done(s.code().unwrap_or(-1) as u32))
}

/// Windows demande l'accord, puis on attend la fin.
pub fn as_admin(script: &str) -> Outcome {
    let (Some(exe), Some(args)) = (powershell(), arguments(script)) else { return Outcome::Refused };
    let (exe, args) = (HSTRING::from(exe.as_path()), HSTRING::from(args));
    let mut info = SHELLEXECUTEINFOW {
        cbSize: size_of::<SHELLEXECUTEINFOW>() as u32,
        fMask: SEE_MASK_NOCLOSEPROCESS | SEE_MASK_NOASYNC,
        lpVerb: w!("runas"),
        lpFile: PCWSTR(exe.as_ptr()),
        lpParameters: PCWSTR(args.as_ptr()),
        nShow: SW_HIDE.0,
        ..Default::default()
    };
    // SAFETY : les textes vivent jusqu'au bout de l'appel, et la poignée reçue n'est fermée qu'une fois.
    unsafe {
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE);
        if ShellExecuteExW(&mut info).is_err() || info.hProcess.is_invalid() {
            return Outcome::Refused;
        }
        let mut code = u32::MAX;
        WaitForSingleObject(info.hProcess, INFINITE);
        let _ = GetExitCodeProcess(info.hProcess, &mut code);
        let _ = CloseHandle(info.hProcess);
        Outcome::Done(code)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn trouve_le_compte() {
        let sid = account().unwrap();
        assert!(sid.starts_with("S-1-") && sid.chars().all(|c| c == 'S' || c == '-' || c.is_ascii_digit()));
    }

    #[test]
    fn rend_le_code_du_script() {
        assert_eq!(as_user("exit 3"), Outcome::Done(3));
        assert_eq!(as_user("Write-Output \"non\""), Outcome::Refused, "les guillemets casseraient la ligne");
    }
}
