//! Network adapter counters (Wi-Fi, Ethernet, VPN, ...) and this computer's
//! own addresses. Works without administrator rights.

use std::collections::HashMap;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};
use std::time::Instant;

use windows::Win32::Foundation::{ERROR_BUFFER_OVERFLOW, NO_ERROR};
use windows::Win32::NetworkManagement::IpHelper::{
    FreeMibTable, GetAdaptersAddresses, GetIfTable2, GAA_FLAG_SKIP_ANYCAST, GAA_FLAG_SKIP_DNS_SERVER,
    GAA_FLAG_SKIP_MULTICAST, IP_ADAPTER_ADDRESSES_LH, MIB_IF_ROW2, MIB_IF_TABLE2,
};
use windows::Win32::NetworkManagement::Ndis::IfOperStatusUp;
use windows::Win32::Networking::WinSock::SOCKADDR;

use crate::model::{AdapterKind, AdapterRate, Rate};
use crate::netclass::LocalNets;

const IF_TYPE_ETHERNET: u32 = 6;
const IF_TYPE_PPP: u32 = 23;
const IF_TYPE_LOOPBACK: u32 = 24;
const IF_TYPE_PROP_VIRTUAL: u32 = 53;
const IF_TYPE_WIFI: u32 = 71;
const IF_TYPE_TUNNEL: u32 = 131;
const IF_TYPE_WWANPP: u32 = 243;
const IF_TYPE_WWANPP2: u32 = 244;

// TUNNEL_TYPE values of system tunnels that are not real connections.
const TUNNEL_6TO4: i32 = 11;
const TUNNEL_ISATAP: i32 = 13;
const TUNNEL_TEREDO: i32 = 14;
const TUNNEL_IPHTTPS: i32 = 15;

#[derive(Clone, Debug)]
pub struct AdapterSample {
    pub id: String,
    pub name: String,
    pub description: String,
    pub kind: AdapterKind,
    pub link_speed: u64,
    pub rx: u64,
    pub tx: u64,
}

fn wide_to_string(buf: &[u16]) -> String {
    let end = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
    String::from_utf16_lossy(&buf[..end])
}

fn classify(row: &MIB_IF_ROW2, description: &str) -> Option<AdapterKind> {
    let flags = row.InterfaceAndOperStatusFlags._bitfield;
    let hardware = flags & 0x01 != 0;
    let filter = flags & 0x02 != 0;
    if filter || row.Type == IF_TYPE_LOOPBACK || row.OperStatus != IfOperStatusUp {
        return None;
    }
    let tunnel = row.TunnelType.0;
    if matches!(tunnel, TUNNEL_6TO4 | TUNNEL_ISATAP | TUNNEL_TEREDO | TUNNEL_IPHTTPS) {
        return None;
    }
    let d = description.to_ascii_lowercase();
    // WAN Miniport entries are Windows' built-in RAS plumbing, not connections.
    if d.contains("loopback") || d.contains("kernel debug") || d.starts_with("wan miniport") {
        return None;
    }
    let virtual_machine = d.contains("hyper-v") || d.contains("virtualbox") || d.contains("vmware");
    Some(match row.Type {
        IF_TYPE_WIFI if hardware => AdapterKind::Wifi,
        IF_TYPE_ETHERNET if hardware => AdapterKind::Ethernet,
        IF_TYPE_WWANPP | IF_TYPE_WWANPP2 => AdapterKind::Mobile,
        _ if virtual_machine => AdapterKind::Other,
        IF_TYPE_ETHERNET | IF_TYPE_PPP | IF_TYPE_PROP_VIRTUAL | IF_TYPE_TUNNEL => AdapterKind::Vpn,
        _ => AdapterKind::Other,
    })
}

/// Reads the byte counters of every connected adapter.
pub fn read_adapters() -> Vec<AdapterSample> {
    let mut out = Vec::new();
    unsafe {
        let mut table: *mut MIB_IF_TABLE2 = std::ptr::null_mut();
        if GetIfTable2(&mut table) != NO_ERROR || table.is_null() {
            return out;
        }
        let count = (*table).NumEntries as usize;
        let rows = std::slice::from_raw_parts((*table).Table.as_ptr(), count);
        for row in rows {
            let description = wide_to_string(&row.Description);
            let Some(kind) = classify(row, &description) else { continue };
            let g = row.InterfaceGuid;
            out.push(AdapterSample {
                id: format!("{:08x}-{:04x}-{:04x}", g.data1, g.data2, g.data3),
                name: wide_to_string(&row.Alias),
                description,
                kind,
                link_speed: row.ReceiveLinkSpeed.max(row.TransmitLinkSpeed),
                rx: row.InOctets,
                tx: row.OutOctets,
            });
        }
        FreeMibTable(table as *const _);
    }
    out
}

/// Turns successive counter samples into rates.
#[derive(Default)]
pub struct AdapterMeter {
    last: HashMap<String, (u64, u64)>,
    last_time: Option<Instant>,
}

impl AdapterMeter {
    pub fn sample(&mut self) -> Vec<AdapterRate> {
        let now = Instant::now();
        let dt = self
            .last_time
            .map(|t| now.duration_since(t).as_secs_f64())
            .unwrap_or(0.0);
        self.last_time = Some(now);
        let samples = read_adapters();
        let mut next = HashMap::with_capacity(samples.len());
        let mut out = Vec::with_capacity(samples.len());
        for s in samples {
            let rate = match self.last.get(&s.id) {
                // Counters can reset when an adapter reconnects: ignore going backwards.
                Some(&(rx, tx)) if dt > 0.0 => Rate {
                    down: s.rx.saturating_sub(rx) as f64 / dt,
                    up: s.tx.saturating_sub(tx) as f64 / dt,
                },
                _ => Rate::default(),
            };
            next.insert(s.id.clone(), (s.rx, s.tx));
            out.push(AdapterRate {
                id: s.id,
                name: s.name,
                description: s.description,
                kind: s.kind,
                rate,
                link_speed: s.link_speed,
                total_down: s.rx,
                total_up: s.tx,
            });
        }
        self.last = next;
        out.sort_by(|a, b| {
            b.kind
                .is_physical()
                .cmp(&a.kind.is_physical())
                .then_with(|| a.name.cmp(&b.name))
        });
        out
    }
}

/// Total of the physical adapters (VPN traffic is already counted on them).
pub fn physical_total(adapters: &[AdapterRate]) -> Rate {
    adapters
        .iter()
        .filter(|a| a.kind.is_physical())
        .fold(Rate::default(), |acc, a| Rate {
            down: acc.down + a.rate.down,
            up: acc.up + a.rate.up,
        })
}

unsafe fn sockaddr_to_ip(sa: *const SOCKADDR, len: i32) -> Option<IpAddr> {
    if sa.is_null() {
        return None;
    }
    let bytes = std::slice::from_raw_parts(sa as *const u8, len.max(0) as usize);
    let family = u16::from_ne_bytes([*bytes.first()?, *bytes.get(1)?]);
    match family {
        2 if bytes.len() >= 8 => Some(IpAddr::V4(Ipv4Addr::new(bytes[4], bytes[5], bytes[6], bytes[7]))),
        23 if bytes.len() >= 24 => {
            let mut a = [0u8; 16];
            a.copy_from_slice(&bytes[8..24]);
            Some(IpAddr::V6(Ipv6Addr::from(a)))
        }
        _ => None,
    }
}

/// This computer's unicast addresses and their on-link subnets.
pub fn local_nets() -> LocalNets {
    let mut nets = LocalNets::default();
    let flags = GAA_FLAG_SKIP_ANYCAST | GAA_FLAG_SKIP_MULTICAST | GAA_FLAG_SKIP_DNS_SERVER;
    let mut size: u32 = 32 * 1024;
    for _ in 0..4 {
        // u64 elements keep the buffer aligned for the structs inside it.
        let mut buf: Vec<u64> = vec![0; (size as usize).div_ceil(8)];
        let first = buf.as_mut_ptr() as *mut IP_ADAPTER_ADDRESSES_LH;
        let ret = unsafe { GetAdaptersAddresses(0, flags, None, Some(first), &mut size) };
        if ret == ERROR_BUFFER_OVERFLOW.0 {
            continue;
        }
        if ret != NO_ERROR.0 {
            break;
        }
        unsafe {
            let mut adapter = first as *const IP_ADAPTER_ADDRESSES_LH;
            while !adapter.is_null() {
                let mut ua = (*adapter).FirstUnicastAddress;
                while !ua.is_null() {
                    let sa = (*ua).Address;
                    if let Some(ip) = sockaddr_to_ip(sa.lpSockaddr, sa.iSockaddrLength) {
                        nets.addrs.push(ip);
                        nets.nets.push((ip, (*ua).OnLinkPrefixLength));
                    }
                    ua = (*ua).Next;
                }
                adapter = (*adapter).Next;
            }
        }
        break;
    }
    nets
}
