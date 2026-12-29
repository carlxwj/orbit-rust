use super::*;
use crate::model::Adapter;
use windows::Win32::Foundation::{ERROR_BUFFER_OVERFLOW, ERROR_NO_DATA, WIN32_ERROR};
use windows::Win32::NetworkManagement::IpHelper::*;
use windows::Win32::NetworkManagement::Ndis::IfOperStatusUp;
use windows::Win32::Networking::WinSock::{AF_INET, AF_UNSPEC, SOCKADDR_IN};

/// Cartes actives (hors boucle locale) avec leurs compteurs d'octets.
/// `GetAdaptersAddresses` ne rend que les cartes liées à IP : pas les filtres NDIS, qui doubleraient chaque carte.
pub fn read() -> Read<Vec<Adapter>> {
    // Des u64 pour l'alignement des structures.
    let mut buffer = vec![0u64; 4096];
    let mut first = buffer.as_mut_ptr().cast::<IP_ADAPTER_ADDRESSES_LH>();
    let flags = GAA_FLAG_SKIP_ANYCAST | GAA_FLAG_SKIP_MULTICAST | GAA_FLAG_SKIP_DNS_SERVER;
    let mut code = ERROR_BUFFER_OVERFLOW.0;
    for _ in 0..4 {
        let mut size = (buffer.len() * 8) as u32;
        // SAFETY : `first` pointe un tampon vivant de `size` octets.
        code = unsafe { GetAdaptersAddresses(AF_UNSPEC.0 as u32, flags, None, Some(first), &mut size) };
        if code != ERROR_BUFFER_OVERFLOW.0 {
            break;
        }
        buffer = vec![0; size as usize / 8 + 512];
        first = buffer.as_mut_ptr().cast();
    }
    match WIN32_ERROR(code) {
        WIN32_ERROR(0) => {}
        ERROR_NO_DATA => return Ok(Vec::new()),
        e => return Err(state(e.into())),
    }
    let mut adapters = Vec::new();
    let mut next = first.cast_const();
    // SAFETY : après un succès, la liste chaînée et ses chaînes vivent dans `buffer`, qui survit à la boucle.
    unsafe {
        while let Some(a) = next.as_ref() {
            next = a.Next;
            if a.OperStatus != IfOperStatusUp || a.IfType == IF_TYPE_SOFTWARE_LOOPBACK {
                continue;
            }
            let mut row = MIB_IF_ROW2 { InterfaceLuid: a.Luid, ..Default::default() };
            // Sans compteur, la carte est omise plutôt que comptée à 0.
            if GetIfEntry2(&mut row).0 != 0 || a.AdapterName.is_null() || a.FriendlyName.is_null() {
                continue;
            }
            adapters.push(Adapter {
                id: String::from_utf8_lossy(a.AdapterName.as_bytes()).into_owned(),
                name: String::from_utf16_lossy(a.FriendlyName.as_wide()),
                kind: kind(a.IfType).into(),
                status: "Connecté".into(),
                speed: speed(a.TransmitLinkSpeed),
                ipv4: ipv4(a.FirstUnicastAddress),
                received: row.InOctets,
                sent: row.OutOctets,
            });
        }
    }
    Ok(adapters)
}

unsafe fn ipv4(mut next: *const IP_ADAPTER_UNICAST_ADDRESS_LH) -> Vec<String> {
    let mut list = Vec::new();
    // SAFETY : liste chaînée rendue par Windows ; la famille et la longueur sont vérifiées avant de lire l'adresse.
    unsafe {
        while let Some(address) = next.as_ref() {
            next = address.Next;
            let socket = address.Address;
            let long_enough = socket.iSockaddrLength as usize >= size_of::<SOCKADDR_IN>() && !socket.lpSockaddr.is_null();
            if long_enough && (*socket.lpSockaddr).sa_family == AF_INET {
                let ip = socket.lpSockaddr.cast::<SOCKADDR_IN>().read_unaligned().sin_addr.S_un.S_addr;
                list.push(std::net::Ipv4Addr::from(ip.to_ne_bytes()).to_string());
            }
        }
    }
    list
}

fn kind(code: u32) -> &'static str {
    match code {
        IF_TYPE_ETHERNET_CSMACD => "Ethernet",
        IF_TYPE_IEEE80211 => "Wi-Fi",
        IF_TYPE_PPP => "PPP",
        IF_TYPE_TUNNEL => "Tunnel",
        IF_TYPE_WWANPP | IF_TYPE_WWANPP2 => "Réseau mobile",
        IF_TYPE_PROP_VIRTUAL => "Virtuelle",
        _ => "Autre",
    }
}

/// Windows donne u64::MAX pour un débit inconnu ; ici, 0 veut dire inconnu.
fn speed(bits: u64) -> u64 {
    if bits == u64::MAX { 0 } else { bits }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn types_et_debits() {
        assert_eq!(
            [6, 71, 23, 131, 243, 53, 9999].map(kind),
            ["Ethernet", "Wi-Fi", "PPP", "Tunnel", "Réseau mobile", "Virtuelle", "Autre"]
        );
        assert_eq!([speed(u64::MAX), speed(1_000_000_000)], [0, 1_000_000_000]);
    }

    #[test]
    #[ignore = "matériel réel"]
    fn reseau_reel() {
        let start = std::time::Instant::now();
        let all = read().unwrap();
        println!("{} cartes en {:?}", all.len(), start.elapsed());
        for a in &all {
            println!("{} · {} bit/s · {} IPv4 · reçu {} envoyé {}", a.kind, a.speed, a.ipv4.len(), a.received, a.sent);
        }
        let ids: std::collections::HashSet<_> = all.iter().map(|a| &a.id).collect();
        assert_eq!(ids.len(), all.len());
    }
}
