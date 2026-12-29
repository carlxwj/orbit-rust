//! Lectures WMI bornées dans le temps.
use super::*;
use std::collections::HashMap;
use std::sync::mpsc::channel;
use std::time::Duration;
use windows::Win32::System::Com::*;
use windows::Win32::System::Rpc::{RPC_C_AUTHN_WINNT, RPC_C_AUTHZ_NONE};
use windows::Win32::System::Variant::{VAR_CHANGE_FLAGS, VARIANT, VT_BSTR, VT_EMPTY, VT_NULL, VariantChangeTypeEx};
use windows::Win32::System::Wmi::*;
use windows::core::{BSTR, Error, HSTRING, IUnknown, PCWSTR, Param};

/// Une ligne WMI. Les nombres sont en texte, les valeurs nulles absentes.
pub type Row = HashMap<&'static str, String>;

/// Délai entre deux lignes, comme l'original.
const ROW_TIMEOUT: i32 = 3000;
/// Délai total, connexion comprise.
const TOTAL_TIMEOUT: Duration = Duration::from_secs(10);
const LOCALE_INVARIANT: u32 = 0x7f;

/// `SELECT columns FROM class`. La lecture se fait dans un fil détaché : un service WMI bloqué ne bloque jamais l'appelant.
pub fn query(namespace: &'static str, class: &'static str, columns: &'static [&'static str]) -> Read<Vec<Row>> {
    let (send, receive) = channel();
    std::thread::Builder::new()
        .name("wmi".into())
        .spawn(move || {
            com();
            let _ = send.send(run(namespace, class, columns).map_err(wmi_state));
        })
        .map_err(|_| MetricState::TemporarilyUnavailable)?;
    receive.recv_timeout(TOTAL_TIMEOUT).unwrap_or(Err(MetricState::TemporarilyUnavailable))
}

fn wmi_state(e: Error) -> MetricState {
    match WBEMSTATUS(e.code().0) {
        WBEM_E_ACCESS_DENIED => MetricState::PermissionRequired,
        WBEM_E_INVALID_NAMESPACE | WBEM_E_INVALID_CLASS | WBEM_E_NOT_FOUND | WBEM_E_NOT_SUPPORTED | WBEM_E_PROVIDER_NOT_CAPABLE => {
            MetricState::Unsupported
        }
        _ => state(e),
    }
}

/// WMI refuse des lectures sans ce niveau d'emprunt d'identité. Le réglage vaut pour cette interface seulement :
/// passer par un `cast` vers `IUnknown` réglerait un autre mandataire, sans effet ici.
fn allow(proxy: impl Param<IUnknown>) -> windows::core::Result<()> {
    // SAFETY : `proxy` est un objet COM vivant.
    unsafe {
        CoSetProxyBlanket(
            proxy,
            RPC_C_AUTHN_WINNT,
            RPC_C_AUTHZ_NONE,
            PCWSTR::null(),
            RPC_C_AUTHN_LEVEL_CALL,
            RPC_C_IMP_LEVEL_IMPERSONATE,
            None,
            EOAC_NONE,
        )
    }
}

fn run(namespace: &str, class: &str, columns: &'static [&'static str]) -> windows::core::Result<Vec<Row>> {
    let none = BSTR::new();
    let sql = BSTR::from(format!("SELECT {} FROM {class}", columns.join(",")));
    // SAFETY : COM est prêt sur ce fil ; chaque objet est libéré par son `Drop`.
    unsafe {
        let locator: IWbemLocator = CoCreateInstance(&WbemLocator, None, CLSCTX_INPROC_SERVER)?;
        let services =
            locator.ConnectServer(&BSTR::from(namespace), &none, &none, &none, WBEM_FLAG_CONNECT_USE_MAX_WAIT.0, &none, None)?;
        allow(&services)?;
        let found = services.ExecQuery(&BSTR::from("WQL"), &sql, WBEM_FLAG_FORWARD_ONLY | WBEM_FLAG_RETURN_IMMEDIATELY, None)?;
        allow(&found)?;
        let mut rows = Vec::new();
        loop {
            let (mut item, mut count) = ([None], 0);
            let status = found.Next(ROW_TIMEOUT, &mut item, &mut count);
            status.ok()?;
            let Some(object) = item[0].take() else {
                // Fin normale : WBEM_S_FALSE. Sinon le délai est dépassé, et une liste incomplète serait trompeuse.
                return if status.0 == WBEM_S_FALSE.0 { Ok(rows) } else { Err(Error::from_hresult(windows::Win32::Foundation::RPC_E_TIMEOUT)) };
            };
            rows.push(columns.iter().filter_map(|c| Some((*c, property(&object, c)?))).collect());
        }
    }
}

fn property(object: &IWbemClassObject, name: &str) -> Option<String> {
    let (mut value, mut text) = (VARIANT::default(), VARIANT::default());
    // SAFETY : les deux VARIANT sont initialisés, et vidés par leur `Drop`.
    unsafe {
        object.Get(&HSTRING::from(name), 0, &mut value, None, None).ok()?;
        if value.vt() == VT_NULL || value.vt() == VT_EMPTY {
            return None;
        }
        // Sans langue : un nombre à virgule garde son point.
        VariantChangeTypeEx(&mut text, &value, LOCALE_INVARIANT, VAR_CHANGE_FLAGS(0), VT_BSTR).ok()?;
    }
    let text = BSTR::try_from(&text).ok()?.to_string().trim().to_string();
    (!text.is_empty()).then_some(text)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn refus_et_absence_distingues() {
        let of = |s: WBEMSTATUS| wmi_state(Error::from_hresult(windows::core::HRESULT(s.0)));
        assert_eq!(of(WBEM_E_ACCESS_DENIED), MetricState::PermissionRequired);
        assert_eq!(of(WBEM_E_INVALID_NAMESPACE), MetricState::Unsupported);
        assert_eq!(of(WBEM_E_FAILED), MetricState::TemporarilyUnavailable);
    }
}
