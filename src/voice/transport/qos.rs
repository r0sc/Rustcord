//! "High packet priority" (Settings > Voice & Video > Advanced): the voice UDP socket marks its
//! packets as expedited traffic. Unix: DSCP 46 (EF) through `IP_TOS` / `IPV6_TCLASS`. Windows:
//! the qWAVE service (`QOSAddSocketToFlow` with the voice traffic type; the OS then picks the
//! DSCP value and honours it only where the network policy allows). A failure is silent: the
//! call works the same without the mark. The setting is read when a voice connection opens.

use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use tokio::net::UdpSocket;

static ON: AtomicBool = AtomicBool::new(false);

/// From now on new voice connections mark their packets (a running call keeps its socket).
pub fn set_high_priority(on: bool) {
    ON.store(on, Relaxed);
}

/// Marks `sock` when the setting is on. True when the mark was applied.
pub fn apply(sock: &UdpSocket) -> bool {
    ON.load(Relaxed) && mark(sock)
}

/// DSCP 46 in the upper six bits of the TOS byte.
#[cfg(unix)]
const TOS_EF: libc::c_int = 46 << 2;

#[cfg(unix)]
fn mark(sock: &UdpSocket) -> bool {
    use std::os::fd::AsRawFd;
    let v4 = sock.local_addr().is_ok_and(|a| a.is_ipv4());
    let (level, name) = if v4 { (libc::IPPROTO_IP, libc::IP_TOS) } else { (libc::IPPROTO_IPV6, libc::IPV6_TCLASS) };
    // A local: a raw borrow of the const itself would be a temporary (E0745).
    let tos = TOS_EF;
    // SAFETY: setsockopt on a live socket with a pointer to one c_int of the stated size.
    unsafe { libc::setsockopt(sock.as_raw_fd(), level, name, (&raw const tos).cast(), size_of::<libc::c_int>() as libc::socklen_t) == 0 }
}

#[cfg(windows)]
fn mark(sock: &UdpSocket) -> bool {
    use std::os::windows::io::AsRawSocket;
    use std::sync::atomic::AtomicUsize;
    use windows::Win32::Foundation::HANDLE;
    use windows::Win32::NetworkManagement::QoS::{QOS_NON_ADAPTIVE_FLOW, QOS_VERSION, QOSAddSocketToFlow, QOSCreateHandle, QOSTrafficTypeVoice};
    use windows::Win32::Networking::WinSock::SOCKET;
    // One qWAVE handle for the process (the flows go away with their sockets); 0 = not made yet,
    // so a stopped service is retried at the next call.
    static HANDLE_BITS: AtomicUsize = AtomicUsize::new(0);
    let mut bits = HANDLE_BITS.load(Relaxed);
    if bits == 0 {
        let version = QOS_VERSION { MajorVersion: 1, MinorVersion: 0 };
        let mut h = HANDLE::default();
        // SAFETY: both pointers are to live locals.
        if !unsafe { QOSCreateHandle(&version, &mut h) }.as_bool() {
            return false;
        }
        bits = h.0 as usize;
        HANDLE_BITS.store(bits, Relaxed);
    }
    let mut flow = 0u32;
    // SAFETY: the handle is the one made above, the socket is live and connected (no destination
    // needed), `flow` is a live local.
    unsafe { QOSAddSocketToFlow(HANDLE(bits as *mut _), SOCKET(sock.as_raw_socket() as usize), None, QOSTrafficTypeVoice, Some(QOS_NON_ADAPTIVE_FLOW), &mut flow) }.as_bool()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn the_mark_is_applied_only_when_switched_on() {
        let sock = UdpSocket::bind("127.0.0.1:0").await.unwrap();
        set_high_priority(false);
        assert!(!apply(&sock), "off: untouched");
        #[cfg(unix)]
        {
            use std::os::fd::AsRawFd;
            set_high_priority(true);
            assert!(apply(&sock));
            let mut tos: libc::c_int = 0;
            let mut len = size_of::<libc::c_int>() as libc::socklen_t;
            // SAFETY: getsockopt into a c_int of the stated size on a live socket.
            let rc = unsafe { libc::getsockopt(sock.as_raw_fd(), libc::IPPROTO_IP, libc::IP_TOS, (&raw mut tos).cast(), &raw mut len) };
            assert_eq!((rc, tos), (0, TOS_EF));
            set_high_priority(false);
        }
    }

    /// Windows: the qWAVE service answers (not asserted: it can be disabled or need a connected socket).
    #[cfg(windows)]
    #[tokio::test]
    async fn qwave_flow_on_a_connected_socket() {
        // `connect` on UDP only picks the route, nothing is sent; loopback has no QoS-capable interface.
        let sock = UdpSocket::bind("0.0.0.0:0").await.unwrap();
        sock.connect("203.0.113.9:50000").await.unwrap();
        // The service may be stopped (then false), but the answer is stable and `apply` follows the switch.
        let first = mark(&sock);
        assert_eq!(mark(&sock), first, "a second flow on the same socket answers alike (last error {:?})", std::io::Error::last_os_error());
        set_high_priority(false);
        assert!(!apply(&sock), "off: untouched");
        set_high_priority(true);
        assert_eq!(apply(&sock), first);
        set_high_priority(false);
    }
}
