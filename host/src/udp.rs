//! Video and audio over UDP for network sessions — see "UDP media" in PROTOCOL.md.
use crate::secure::seal_datagram;
use std::collections::VecDeque;
use std::io;
use std::net::{SocketAddr, UdpSocket};

pub const CHUNK: usize = 1200;
const GROUP: usize = 10;
/// Recent frames kept for NACKs (~0.5 s at 60 fps).
const CACHE_FRAMES: usize = 32;

const KIND_VIDEO: u8 = 1;
const KIND_PARITY: u8 = 2;
const KIND_AUDIO: u8 = 3;
const KIND_PROBE: u8 = 4;

// Errors with no io::ErrorKind of their own, by number.
#[cfg(any(target_os = "macos", target_os = "ios"))]
const ENOBUFS: i32 = 55;
#[cfg(any(target_os = "macos", target_os = "ios"))]
pub(crate) const EHOSTDOWN: i32 = 64;
#[cfg(target_os = "linux")]
const ENOBUFS: i32 = 105;
#[cfg(target_os = "linux")]
pub(crate) const EHOSTDOWN: i32 = 112;
#[cfg(windows)]
const ENOBUFS: i32 = 10055; // WSAENOBUFS
#[cfg(windows)]
pub(crate) const EHOSTDOWN: i32 = 10064; // WSAEHOSTDOWN
#[cfg(not(any(target_os = "macos", target_os = "ios", target_os = "linux", windows)))]
const ENOBUFS: i32 = -1; // (no such number: only the ErrorKinds count)
#[cfg(not(any(target_os = "macos", target_os = "ios", target_os = "linux", windows)))]
pub(crate) const EHOSTDOWN: i32 = -1;

/// A send error that loses one datagram but not the session: a full socket buffer, a refused port (on
/// Windows reported as a reset), or the iPad's Wi-Fi gone for a moment (no route, host or network down).
/// The TCP connection decides whether the session is over.
fn lost_datagram(e: &io::Error) -> bool {
    use io::ErrorKind::*;
    matches!(e.kind(), WouldBlock | ConnectionRefused | ConnectionReset | HostUnreachable | NetworkUnreachable | NetworkDown)
        || matches!(e.raw_os_error(), Some(c) if c == ENOBUFS || c == EHOSTDOWN)
}

/// The seq of a session's datagrams to the client. It is also their nonce, so it never goes back: every
/// UDP socket of the session (the client may set UDP up again after UDP_OFF) takes the next numbers from
/// this one counter.
#[derive(Clone, Default)]
pub struct Seq(std::sync::Arc<std::sync::atomic::AtomicU64>);

impl Seq {
    fn next(&self) -> u64 {
        self.0.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
    }
}

pub struct UdpTx {
    /// tells this socket apart from the one before it (the input thread follows the current one)
    pub id: u64,
    sock: UdpSocket,
    key: [u8; 32],
    seq: Seq,
    audio_seq: u32,
    /// frame_id → plaintext bodies of its video chunks, for resends
    cache: VecDeque<(u32, Vec<Vec<u8>>)>,
    /// counters for the bitrate controller, reset by take_counts()
    sent_chunks: u32,
    resent_chunks: u32,
}

impl UdpTx {
    /// `seq`: the session's counter, shared by all its sockets (one key for the session).
    pub fn new(peer: SocketAddr, key: [u8; 32], seq: Seq) -> io::Result<Self> {
        let bind: SocketAddr = if peer.is_ipv4() { "0.0.0.0:0".parse().unwrap() } else { "[::]:0".parse().unwrap() };
        let sock = UdpSocket::bind(bind)?;
        sock.connect(peer)?;
        static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
        let id = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        Ok(UdpTx { id, sock, key, seq, audio_seq: 0, cache: VecDeque::new(), sent_chunks: 0, resent_chunks: 0 })
    }

    fn send_body(&mut self, body: &[u8]) -> io::Result<()> {
        let dg = self.seal(body);
        match self.sock.send(&dg) {
            Ok(_) => Ok(()),
            Err(e) if lost_datagram(&e) => Ok(()),
            Err(e) => Err(e),
        }
    }

    /// A second handle on the socket, for paced sending outside the lock.
    pub fn socket(&self) -> io::Result<UdpSocket> {
        self.sock.try_clone()
    }

    fn seal(&mut self, body: &[u8]) -> Vec<u8> {
        seal_datagram(&self.key, self.seq.next(), body)
    }

    /// Splits a frame into sealed datagrams: chunks plus one parity per group of chunks. The caller
    /// sends them (paced) without holding the lock, so audio is not held up behind a keyframe.
    /// `recovery`: the frame refers only to a long-term reference the client showed (flags bit 2).
    pub fn prepare_frame(&mut self, frame_id: u32, keyframe: bool, recovery: bool, config: Option<(&[u8], &[u8])>, data: &[u8]) -> Vec<Vec<u8>> {
        let mut payload = Vec::with_capacity(data.len() + 64);
        if let Some((sps, pps)) = config {
            payload.extend_from_slice(&(sps.len() as u16).to_be_bytes());
            payload.extend_from_slice(sps);
            payload.extend_from_slice(&(pps.len() as u16).to_be_bytes());
            payload.extend_from_slice(pps);
        }
        payload.extend_from_slice(data);
        let flags = keyframe as u8 | (config.is_some() as u8) << 1 | (recovery as u8) << 2;
        let count = payload.len().div_ceil(CHUNK).max(1);
        let mut bodies = Vec::with_capacity(count);
        for (i, piece) in payload.chunks(CHUNK).enumerate() {
            let mut b = Vec::with_capacity(14 + piece.len());
            b.push(KIND_VIDEO);
            b.extend_from_slice(&frame_id.to_be_bytes());
            b.extend_from_slice(&(i as u16).to_be_bytes());
            b.extend_from_slice(&(count as u16).to_be_bytes());
            b.push(flags);
            b.extend_from_slice(&(payload.len() as u32).to_be_bytes());
            b.extend_from_slice(piece);
            bodies.push(b);
        }
        let mut out = Vec::with_capacity(count + count / GROUP + 1);
        for (g, group) in payload.chunks(CHUNK * GROUP).enumerate() {
            for i in g * GROUP..(g * GROUP + group.len().div_ceil(CHUNK)) {
                let dg = self.seal(&bodies[i]);
                out.push(dg);
            }
            // every group, also of one chunk (then a copy: on a still screen most frames are one chunk)
            let n = group.len().div_ceil(CHUNK);
            let mut parity = vec![0u8; CHUNK.min(group.len())];
            for piece in group.chunks(CHUNK) {
                for (p, x) in parity.iter_mut().zip(piece) {
                    *p ^= x;
                }
            }
            // same header as a chunk (index = first chunk of the group), then the group size
            let mut b = Vec::with_capacity(16 + parity.len());
            b.push(KIND_PARITY);
            b.extend_from_slice(&frame_id.to_be_bytes());
            b.extend_from_slice(&((g * GROUP) as u16).to_be_bytes());
            b.extend_from_slice(&(count as u16).to_be_bytes());
            b.push(flags);
            b.extend_from_slice(&(payload.len() as u32).to_be_bytes());
            b.extend_from_slice(&(n as u16).to_be_bytes());
            b.extend_from_slice(&parity);
            let dg = self.seal(&b);
            out.push(dg);
        }
        self.sent_chunks += count as u32;
        self.cache.push_back((frame_id, bodies));
        while self.cache.len() > CACHE_FRAMES {
            self.cache.pop_front();
        }
        out
    }

    /// Resends the chunks a NACK asked for, if the frame is still cached; no indices: the whole frame
    /// (the client got no datagram of it).
    pub fn resend(&mut self, frame_id: u32, indices: &[u16]) -> io::Result<()> {
        let Some(pos) = self.cache.iter().position(|(id, _)| *id == frame_id) else { return Ok(()) };
        let bodies: Vec<Vec<u8>> = if indices.is_empty() {
            self.cache[pos].1.clone()
        } else {
            indices.iter().filter_map(|&i| self.cache[pos].1.get(i as usize).cloned()).collect()
        };
        self.resent_chunks += bodies.len() as u32;
        for b in bodies {
            self.send_body(&b)?;
        }
        Ok(())
    }

    /// The test mode loses this frame: it is not resent either.
    pub fn forget(&mut self, frame_id: u32) {
        self.cache.retain(|(id, _)| *id != frame_id);
    }

    /// An empty datagram that tells the client UDP gets through.
    pub fn send_probe(&mut self) -> io::Result<()> {
        self.send_body(&[KIND_PROBE])
    }

    pub fn send_audio(&mut self, pcm: &[u8]) -> io::Result<()> {
        let mut b = Vec::with_capacity(5 + pcm.len());
        b.push(KIND_AUDIO);
        b.extend_from_slice(&self.audio_seq.to_be_bytes());
        b.extend_from_slice(pcm);
        self.audio_seq = self.audio_seq.wrapping_add(1);
        self.send_body(&b)
    }

    /// (chunks sent, chunks resent) since the last call.
    pub fn take_counts(&mut self) -> (u32, u32) {
        let c = (self.sent_chunks, self.resent_chunks);
        self.sent_chunks = 0;
        self.resent_chunks = 0;
        c
    }
}

/// Sends a frame's datagrams. Small frames go at once; large ones (keyframes, full-screen changes) in
/// The writer's own handle on the current socket (paced sending happens outside the lock), tagged with
/// the UdpTx it came from: a socket the client set up anew (UDP_OFF, then UDP again) replaces it, even
/// with no frame sent in between.
pub fn follow_socket(cached: &mut Option<(u64, UdpSocket)>, u: &UdpTx) {
    if cached.as_ref().map(|c| c.0) != Some(u.id) {
        *cached = u.socket().ok().map(|s| (u.id, s));
    }
}

/// bursts of 8 at `pace_kbps`, so the iPad's Wi-Fi queue is not flooded by a hundred packets at once.
pub fn send_paced(sock: &UdpSocket, dgs: &[Vec<u8>], pace_kbps: u32) -> io::Result<()> {
    const BURST: usize = 8;
    const UNPACED: usize = 16;
    let start = std::time::Instant::now();
    let mut sent_bytes = 0usize;
    for (i, dg) in dgs.iter().enumerate() {
        match sock.send(dg) {
            Ok(_) => {}
            Err(e) if lost_datagram(&e) => {}
            Err(e) => return Err(e),
        }
        sent_bytes += dg.len();
        if dgs.len() > UNPACED && (i + 1) % BURST == 0 {
            let due = std::time::Duration::from_secs_f64(sent_bytes as f64 * 8.0 / (pace_kbps.max(1000) as f64 * 1000.0));
            if let Some(wait) = due.checked_sub(start.elapsed()) {
                std::thread::sleep(wait);
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_writer_follows_a_replaced_socket() {
        let a = UdpSocket::bind("127.0.0.1:0").unwrap();
        let b = UdpSocket::bind("127.0.0.1:0").unwrap();
        let seq = Seq::default();
        let first = UdpTx::new(a.local_addr().unwrap(), [1; 32], seq.clone()).unwrap();
        let mut cached = None;
        follow_socket(&mut cached, &first);
        assert_eq!(cached.as_ref().unwrap().1.peer_addr().unwrap(), a.local_addr().unwrap());
        // the client set UDP up again (another port) between two frames: the writer must not keep the old one
        let second = UdpTx::new(b.local_addr().unwrap(), [1; 32], seq).unwrap();
        follow_socket(&mut cached, &second);
        assert_eq!(cached.as_ref().unwrap().1.peer_addr().unwrap(), b.local_addr().unwrap());
    }

    #[test]
    fn a_wifi_dropout_loses_datagrams_not_the_session() {
        use io::ErrorKind::*;
        for k in [WouldBlock, ConnectionRefused, ConnectionReset, HostUnreachable, NetworkUnreachable, NetworkDown] {
            assert!(lost_datagram(&io::Error::from(k)), "{k:?}");
        }
        // ENOBUFS and EHOSTDOWN have no ErrorKind: by number, per system
        for code in [ENOBUFS, EHOSTDOWN] {
            assert!(lost_datagram(&io::Error::from_raw_os_error(code)), "errno {code}");
        }
        // a real failure still ends the session
        assert!(!lost_datagram(&io::Error::from(PermissionDenied)));
        assert!(!lost_datagram(&io::Error::from(InvalidInput)));
    }

    #[test]
    fn a_second_socket_of_a_session_goes_on_with_the_seq() {
        // the seq is the nonce and the key is the session's: a new socket (the client set up UDP again
        // after UDP_OFF) must not count from 0 again
        let key = [4u8; 32];
        let rx = UdpSocket::bind("127.0.0.1:0").unwrap();
        rx.set_read_timeout(Some(std::time::Duration::from_millis(200))).unwrap();
        let seq = Seq::default();
        let mut first = UdpTx::new(rx.local_addr().unwrap(), key, seq.clone()).unwrap();
        first.send_probe().unwrap();
        first.send_probe().unwrap();
        drop(first);
        let mut second = UdpTx::new(rx.local_addr().unwrap(), key, seq.clone()).unwrap();
        second.send_probe().unwrap();
        let mut buf = [0u8; 2048];
        let seqs: Vec<u64> = (0..3).map(|_| {
            let n = rx.recv(&mut buf).unwrap();
            crate::secure::open_datagram(&key, &buf[..n]).unwrap().0
        }).collect();
        assert_eq!(seqs, vec![0, 1, 2]);
    }

    #[test]
    fn frame_flags_in_the_chunk_header() {
        let key = [3u8; 32];
        let mut u = UdpTx::new("127.0.0.1:9".parse().unwrap(), key, Seq::default()).unwrap();
        let flags = |dgs: Vec<Vec<u8>>| crate::secure::open_datagram(&key, &dgs[0]).unwrap().1[9];
        assert_eq!(flags(u.prepare_frame(1, true, false, Some((b"s", b"p")), b"frame")), 3);
        assert_eq!(flags(u.prepare_frame(2, false, false, None, b"frame")), 0);
        assert_eq!(flags(u.prepare_frame(3, false, true, None, b"frame")), 4); // recovery
    }

    fn open(key: &[u8; 32], dg: &[u8]) -> Vec<u8> {
        crate::secure::open_datagram(key, dg).unwrap().1.to_vec()
    }

    #[test]
    fn every_group_has_a_parity_even_of_one_chunk() {
        let key = [5u8; 32];
        let mut u = UdpTx::new("127.0.0.1:9".parse().unwrap(), key, Seq::default()).unwrap();
        // a still screen: a frame of one chunk gets a copy of it as its parity
        let dgs = u.prepare_frame(1, false, false, None, &[7u8; 700]);
        assert_eq!(dgs.len(), 2);
        let (c, p) = (open(&key, &dgs[0]), open(&key, &dgs[1]));
        assert_eq!((c[0], p[0]), (KIND_VIDEO, KIND_PARITY));
        assert_eq!(&p[1..14], &c[1..14]); // the chunk header
        assert_eq!(u16::from_be_bytes([p[14], p[15]]), 1);
        assert_eq!(&p[16..], &c[14..]);
        // 11 chunks: groups of 10 and 1, each with its parity
        let dgs = u.prepare_frame(2, false, false, None, &vec![1u8; 11 * CHUNK - 300]);
        let kinds: Vec<u8> = dgs.iter().map(|d| open(&key, d)[0]).collect();
        assert_eq!(kinds.iter().filter(|&&k| k == KIND_PARITY).count(), 2);
        assert_eq!(kinds.len(), 13);
    }

    #[test]
    fn a_nack_listing_no_chunks_resends_the_whole_frame() {
        let key = [6u8; 32];
        let rx = UdpSocket::bind("127.0.0.1:0").unwrap();
        rx.set_read_timeout(Some(std::time::Duration::from_millis(200))).unwrap();
        let mut u = UdpTx::new(rx.local_addr().unwrap(), key, Seq::default()).unwrap();
        u.prepare_frame(9, false, false, None, &vec![3u8; 3 * CHUNK - 10]); // 3 chunks, not sent
        u.resend(9, &[]).unwrap();
        let mut got = Vec::new();
        let mut buf = [0u8; 2048];
        while let Ok(n) = rx.recv(&mut buf) {
            let b = open(&key, &buf[..n]);
            got.push((b[0], u16::from_be_bytes([b[5], b[6]])));
        }
        assert_eq!(got, vec![(KIND_VIDEO, 0), (KIND_VIDEO, 1), (KIND_VIDEO, 2)]);
        assert_eq!(u.take_counts().1, 3);
        u.resend(77, &[]).unwrap(); // not cached: nothing
    }

    #[test]
    fn large_frames_are_paced_small_ones_are_not() {
        let rx = UdpSocket::bind("127.0.0.1:0").unwrap();
        let tx = UdpSocket::bind("127.0.0.1:0").unwrap();
        tx.connect(rx.local_addr().unwrap()).unwrap();
        let big: Vec<Vec<u8>> = (0..100).map(|_| vec![0u8; 1240]).collect();
        let t = std::time::Instant::now();
        send_paced(&tx, &big, 40_000).unwrap();
        let ms = t.elapsed().as_secs_f64() * 1000.0;
        // 124 kB at 40 Mbit/s ≈ 25 ms (the last burst is not waited for)
        assert!((18.0..45.0).contains(&ms), "100 datagrams took {ms:.1} ms");
        let small: Vec<Vec<u8>> = (0..10).map(|_| vec![0u8; 1240]).collect();
        let t = std::time::Instant::now();
        send_paced(&tx, &small, 40_000).unwrap();
        assert!(t.elapsed().as_millis() < 5);
    }
}
