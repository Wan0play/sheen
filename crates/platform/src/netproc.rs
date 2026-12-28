//! Per-process TCP and UDP connections (IPv4 and IPv6) via `GetExtendedTcpTable` / `GetExtendedUdpTable`.
use std::ffi::c_void;
use std::net::{Ipv4Addr, Ipv6Addr};
use windows::Win32::Foundation::{ERROR_INSUFFICIENT_BUFFER, NO_ERROR};
use windows::Win32::NetworkManagement::IpHelper::*;

const AF_INET_RAW: u32 = 2;
const AF_INET6_RAW: u32 = 23;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Proto {
    Tcp,
    Udp,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NetConn {
    pub pid: u32,
    pub proto: Proto,
    pub local_addr: String,
    pub local_port: u16,
    pub remote_addr: String,
    pub remote_port: u16,
    pub state: &'static str,
}

pub fn tcp_state_name(state: u32) -> &'static str {
    match state {
        1 => "CLOSED",
        2 => "LISTEN",
        3 => "SYN_SENT",
        4 => "SYN_RCVD",
        5 => "ESTABLISHED",
        6 => "FIN_WAIT1",
        7 => "FIN_WAIT2",
        8 => "CLOSE_WAIT",
        9 => "CLOSING",
        10 => "LAST_ACK",
        11 => "TIME_WAIT",
        12 => "DELETE_TCB",
        _ => "UNKNOWN",
    }
}

fn port_from_dw(dw: u32) -> u16 {
    u16::from_be(dw as u16)
}

fn ipv4_str(dw: u32) -> String {
    Ipv4Addr::from(dw.to_ne_bytes()).to_string()
}

fn ipv6_str(bytes: &[u8; 16]) -> String {
    Ipv6Addr::from(*bytes).to_string()
}

fn parse_table<Row: Copy>(buf: &[u8], header_bytes: usize, mut map_row: impl FnMut(&Row) -> NetConn) -> Vec<NetConn> {
    if buf.len() < header_bytes || header_bytes < size_of::<u32>() {
        return Vec::new();
    }
    let count = unsafe { std::ptr::read_unaligned(buf.as_ptr() as *const u32) } as usize;
    let row_size = size_of::<Row>();
    let max_rows = (buf.len() - header_bytes) / row_size;
    let n = count.min(max_rows);
    let mut out = Vec::with_capacity(n);
    for i in 0..n {
        let off = header_bytes + i * row_size;
        let row = unsafe { std::ptr::read_unaligned(buf.as_ptr().add(off) as *const Row) };
        out.push(map_row(&row));
    }
    out
}

unsafe fn query_table(mut fetch: impl FnMut(Option<*mut c_void>, &mut u32) -> u32) -> Option<Vec<u8>> {
    let mut size = 0u32;
    let first = fetch(None, &mut size);
    if first != ERROR_INSUFFICIENT_BUFFER.0 && first != NO_ERROR.0 {
        return None;
    }
    if size == 0 {
        return Some(Vec::new());
    }
    let mut buf = vec![0u8; size as usize];
    for _ in 0..4 {
        let res = fetch(Some(buf.as_mut_ptr() as *mut c_void), &mut size);
        if res == NO_ERROR.0 {
            return Some(buf);
        }
        if res != ERROR_INSUFFICIENT_BUFFER.0 || size == 0 {
            return None;
        }
        buf.resize(size as usize, 0);
    }
    None
}

/// Enumerate all active TCP and UDP sockets (IPv4 + IPv6) with owning PIDs.
pub fn connections() -> Vec<NetConn> {
    let mut out = Vec::new();
    unsafe {
        if let Some(buf) = query_table(|p, sz| GetExtendedTcpTable(p, sz, false, AF_INET_RAW, TCP_TABLE_OWNER_PID_ALL, 0)) {
            let hdr = std::mem::offset_of!(MIB_TCPTABLE_OWNER_PID, table);
            out.extend(parse_table::<MIB_TCPROW_OWNER_PID>(&buf, hdr, |r| NetConn {
                pid: r.dwOwningPid,
                proto: Proto::Tcp,
                local_addr: ipv4_str(r.dwLocalAddr),
                local_port: port_from_dw(r.dwLocalPort),
                remote_addr: ipv4_str(r.dwRemoteAddr),
                remote_port: if r.dwState == 2 { 0 } else { port_from_dw(r.dwRemotePort) },
                state: tcp_state_name(r.dwState),
            }));
        }
        if let Some(buf) = query_table(|p, sz| GetExtendedTcpTable(p, sz, false, AF_INET6_RAW, TCP_TABLE_OWNER_PID_ALL, 0)) {
            let hdr = std::mem::offset_of!(MIB_TCP6TABLE_OWNER_PID, table);
            out.extend(parse_table::<MIB_TCP6ROW_OWNER_PID>(&buf, hdr, |r| NetConn {
                pid: r.dwOwningPid,
                proto: Proto::Tcp,
                local_addr: ipv6_str(&r.ucLocalAddr),
                local_port: port_from_dw(r.dwLocalPort),
                remote_addr: ipv6_str(&r.ucRemoteAddr),
                remote_port: if r.dwState == 2 { 0 } else { port_from_dw(r.dwRemotePort) },
                state: tcp_state_name(r.dwState),
            }));
        }
        if let Some(buf) = query_table(|p, sz| GetExtendedUdpTable(p, sz, false, AF_INET_RAW, UDP_TABLE_OWNER_PID, 0)) {
            let hdr = std::mem::offset_of!(MIB_UDPTABLE_OWNER_PID, table);
            out.extend(parse_table::<MIB_UDPROW_OWNER_PID>(&buf, hdr, |r| NetConn {
                pid: r.dwOwningPid,
                proto: Proto::Udp,
                local_addr: ipv4_str(r.dwLocalAddr),
                local_port: port_from_dw(r.dwLocalPort),
                remote_addr: "*".into(),
                remote_port: 0,
                state: "UDP",
            }));
        }
        if let Some(buf) = query_table(|p, sz| GetExtendedUdpTable(p, sz, false, AF_INET6_RAW, UDP_TABLE_OWNER_PID, 0)) {
            let hdr = std::mem::offset_of!(MIB_UDP6TABLE_OWNER_PID, table);
            out.extend(parse_table::<MIB_UDP6ROW_OWNER_PID>(&buf, hdr, |r| NetConn {
                pid: r.dwOwningPid,
                proto: Proto::Udp,
                local_addr: ipv6_str(&r.ucLocalAddr),
                local_port: port_from_dw(r.dwLocalPort),
                remote_addr: "*".into(),
                remote_port: 0,
                state: "UDP",
            }));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn addr_and_port_formatting_and_bounds_check() {
        // 127.0.0.1 in network byte order
        let lo = u32::from_ne_bytes([127, 0, 0, 1]);
        assert_eq!(ipv4_str(lo), "127.0.0.1");
        assert_eq!(port_from_dw(u16::to_be(8080) as u32), 8080);
        assert_eq!(ipv6_str(&[0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 1]), "::1");
        assert_eq!(tcp_state_name(5), "ESTABLISHED");
        assert_eq!(tcp_state_name(999), "UNKNOWN");

        // Truncated/oversized count must never read out of bounds.
        let mut fake = vec![0u8; 4];
        fake[..4].copy_from_slice(&100u32.to_le_bytes());
        let rows = parse_table::<MIB_UDPROW_OWNER_PID>(&fake, 4, |r| NetConn {
            pid: r.dwOwningPid,
            proto: Proto::Udp,
            local_addr: ipv4_str(r.dwLocalAddr),
            local_port: port_from_dw(r.dwLocalPort),
            remote_addr: "*".into(),
            remote_port: 0,
            state: "UDP",
        });
        assert!(rows.is_empty());
    }

    #[test]
    fn live_connections_detects_bound_loopback_socket() {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let conns = connections();
        let my_pid = std::process::id();
        assert!(conns.iter().any(|c| c.pid == my_pid && c.proto == Proto::Tcp && c.local_port == port), "expected TCP listener port {port} for pid {my_pid}");
        drop(listener);
    }
}
