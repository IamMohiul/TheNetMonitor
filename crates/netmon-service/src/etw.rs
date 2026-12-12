//! Per-app traffic capture with Event Tracing for Windows (ETW).
//!
//! The Microsoft-Windows-Kernel-Network provider reports every TCP and UDP
//! send and receive with the process id, the byte count and both addresses.
//! This needs administrator rights, which is why it runs in the service.

use std::collections::HashMap;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, OnceLock};
use std::time::Duration;

use netmon_core::netclass::{LocalNets, Scope};
use parking_lot::{Mutex, RwLock};
use windows::core::{GUID, PCWSTR, PWSTR};
use windows::Win32::Foundation::{ERROR_ALREADY_EXISTS, ERROR_SUCCESS, ERROR_WMI_INSTANCE_NOT_FOUND};
use windows::Win32::System::Diagnostics::Etw::*;

const SESSION_NAME: &str = "TheNetMonitor-Network";
const KERNEL_NETWORK: GUID = GUID::from_u128(0x7dd42a49_5329_4832_8dfd_43d979153a88);
const KEYWORD_IPV4: u64 = 0x10;
const KEYWORD_IPV6: u64 = 0x20;

/// Byte counts for one process since the last tick.
#[derive(Clone, Copy, Debug, Default)]
pub struct Counters {
    pub inet_rx: u64,
    pub inet_tx: u64,
    pub lan_rx: u64,
    pub lan_tx: u64,
}

impl Counters {
    pub fn add(&mut self, o: &Counters) {
        self.inet_rx += o.inet_rx;
        self.inet_tx += o.inet_tx;
        self.lan_rx += o.lan_rx;
        self.lan_tx += o.lan_tx;
    }
}

pub struct Shared {
    pub pending: Mutex<HashMap<u32, Counters>>,
    pub nets: RwLock<Arc<LocalNets>>,
    pub error: Mutex<Option<String>>,
    pub events: AtomicU64,
    pub stopping: AtomicBool,
}

impl Shared {
    pub fn new() -> Arc<Self> {
        Arc::new(Self {
            pending: Mutex::new(HashMap::new()),
            nets: RwLock::new(Arc::new(netmon_core::adapters::local_nets())),
            error: Mutex::new(Some("Starting capture…".into())),
            events: AtomicU64::new(0),
            stopping: AtomicBool::new(false),
        })
    }
}

static SHARED: OnceLock<Arc<Shared>> = OnceLock::new();

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

/// EVENT_TRACE_PROPERTIES followed by room for the session name.
struct Properties {
    buf: Vec<u64>,
}

impl Properties {
    fn new() -> Self {
        let size = std::mem::size_of::<EVENT_TRACE_PROPERTIES>() + 1024;
        let mut p = Self { buf: vec![0u64; size.div_ceil(8)] };
        let props = p.as_mut();
        props.Wnode.BufferSize = size as u32;
        props.Wnode.Flags = WNODE_FLAG_TRACED_GUID;
        props.Wnode.ClientContext = 1; // QPC timestamps
        props.LogFileMode = EVENT_TRACE_REAL_TIME_MODE;
        props.BufferSize = 64; // KB
        props.MinimumBuffers = 4;
        props.MaximumBuffers = 64;
        props.FlushTimer = 1; // deliver events every second
        props.LoggerNameOffset = std::mem::size_of::<EVENT_TRACE_PROPERTIES>() as u32;
        p
    }
    fn as_mut(&mut self) -> &mut EVENT_TRACE_PROPERTIES {
        unsafe { &mut *(self.buf.as_mut_ptr() as *mut EVENT_TRACE_PROPERTIES) }
    }
    fn ptr(&mut self) -> *mut EVENT_TRACE_PROPERTIES {
        self.buf.as_mut_ptr() as *mut EVENT_TRACE_PROPERTIES
    }
}

/// Stops our session (also one left over from a crashed run).
pub fn stop_session() {
    let name = wide(SESSION_NAME);
    let mut props = Properties::new();
    unsafe {
        let _ = ControlTraceW(
            CONTROLTRACE_HANDLE::default(),
            PCWSTR(name.as_ptr()),
            props.ptr(),
            EVENT_TRACE_CONTROL_STOP,
        );
    }
}

fn run_session() -> Result<(), String> {
    let name = wide(SESSION_NAME);
    let mut props = Properties::new();
    let mut handle = CONTROLTRACE_HANDLE::default();
    unsafe {
        let mut rc = StartTraceW(&mut handle, PCWSTR(name.as_ptr()), props.ptr());
        if rc == ERROR_ALREADY_EXISTS {
            stop_session();
            props = Properties::new();
            rc = StartTraceW(&mut handle, PCWSTR(name.as_ptr()), props.ptr());
        }
        if rc != ERROR_SUCCESS {
            return Err(format!("Could not start network capture (error {}). Is the service running as administrator?", rc.0));
        }
        let rc = EnableTraceEx2(
            handle,
            &KERNEL_NETWORK,
            EVENT_CONTROL_CODE_ENABLE_PROVIDER.0,
            TRACE_LEVEL_VERBOSE as u8,
            KEYWORD_IPV4 | KEYWORD_IPV6,
            0,
            0,
            None,
        );
        if rc != ERROR_SUCCESS {
            stop_session();
            return Err(format!("Could not enable the network provider (error {}).", rc.0));
        }

        let mut logger_name = wide(SESSION_NAME);
        let mut logfile = EVENT_TRACE_LOGFILEW::default();
        logfile.LoggerName = PWSTR(logger_name.as_mut_ptr());
        logfile.Anonymous1.ProcessTraceMode = PROCESS_TRACE_MODE_REAL_TIME | PROCESS_TRACE_MODE_EVENT_RECORD;
        logfile.Anonymous2.EventRecordCallback = Some(on_event);
        let trace = OpenTraceW(&mut logfile);
        if trace.Value == u64::MAX {
            stop_session();
            return Err("Could not open the capture session.".into());
        }
        if let Some(s) = SHARED.get() {
            *s.error.lock() = None;
        }
        crate::info!("network capture started");
        // Blocks until the session is stopped.
        let rc = ProcessTrace(&[trace], None, None);
        let _ = CloseTrace(trace);
        if rc != ERROR_SUCCESS && rc != ERROR_WMI_INSTANCE_NOT_FOUND {
            crate::warn!("ProcessTrace ended with error {}", rc.0);
        }
    }
    Ok(())
}

/// Starts the capture thread. It restarts the session if it ever stops.
pub fn start(shared: Arc<Shared>) {
    let _ = SHARED.set(shared.clone());
    std::thread::Builder::new()
        .name("etw".into())
        .spawn(move || {
            while !shared.stopping.load(Ordering::Relaxed) {
                if let Err(e) = run_session() {
                    crate::warn!("{}", e);
                    *shared.error.lock() = Some(e);
                }
                if shared.stopping.load(Ordering::Relaxed) {
                    break;
                }
                std::thread::sleep(Duration::from_secs(5));
            }
        })
        .expect("spawn etw thread");
}

pub fn stop(shared: &Shared) {
    shared.stopping.store(true, Ordering::Relaxed);
    stop_session();
}

fn read_u32(data: &[u8], off: usize) -> Option<u32> {
    data.get(off..off + 4).map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
}

fn read_v4(data: &[u8], off: usize) -> Option<IpAddr> {
    data.get(off..off + 4).map(|b| IpAddr::V4(Ipv4Addr::new(b[0], b[1], b[2], b[3])))
}

fn read_v6(data: &[u8], off: usize) -> Option<IpAddr> {
    let b = data.get(off..off + 16)?;
    let mut a = [0u8; 16];
    a.copy_from_slice(b);
    Some(IpAddr::V6(Ipv6Addr::from(a)))
}

unsafe extern "system" fn on_event(record: *mut EVENT_RECORD) {
    let Some(shared) = SHARED.get() else { return };
    let rec = &*record;
    if rec.EventHeader.ProviderId != KERNEL_NETWORK || rec.UserData.is_null() {
        return;
    }
    // TCP: 10 send v4, 11 recv v4, 26 send v6, 27 recv v6
    // UDP: 42 send v4, 43 recv v4, 58 send v6, 59 recv v6
    let (send, v6) = match rec.EventHeader.EventDescriptor.Id {
        10 | 42 => (true, false),
        11 | 43 => (false, false),
        26 | 58 => (true, true),
        27 | 59 => (false, true),
        _ => return,
    };
    let data = std::slice::from_raw_parts(rec.UserData as *const u8, rec.UserDataLength as usize);
    // Layout: PID u32, size u32, daddr, saddr, ...
    let (Some(pid), Some(size)) = (read_u32(data, 0), read_u32(data, 4)) else { return };
    let (daddr, saddr) = if v6 {
        (read_v6(data, 8), read_v6(data, 24))
    } else {
        (read_v4(data, 8), read_v4(data, 12))
    };
    let (Some(daddr), Some(saddr)) = (daddr, saddr) else { return };

    let scope = {
        let nets = shared.nets.read();
        // Packet direction decides which address is the far end when our own
        // address list is momentarily out of date.
        let fallback = if send { daddr } else { saddr };
        nets.classify_pair(daddr, saddr, fallback)
    };
    let size = size as u64;
    let mut pending = shared.pending.lock();
    let c = pending.entry(pid).or_default();
    match (scope, send) {
        (Scope::Internet, true) => c.inet_tx += size,
        (Scope::Internet, false) => c.inet_rx += size,
        (Scope::Lan, true) => c.lan_tx += size,
        (Scope::Lan, false) => c.lan_rx += size,
        (Scope::Local, _) => {}
    }
    shared.events.fetch_add(1, Ordering::Relaxed);
}
