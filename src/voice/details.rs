//! What the voice panel's "Voice connected" popout shows: the voice server, ping, packet loss and
//! the privacy codes. Nothing is measured on purpose: the ping is the round trip of the voice
//! heartbeat that is sent anyway, the loss is counted from the sequence numbers of the audio that
//! arrives, and the codes come from the DAVE groups. Kept in a static the UI reads (the voice task
//! runs off the UI thread); only the call's own connection fills the ping.

use crate::model::Id;
use std::collections::HashMap;
use std::sync::Mutex;
use std::time::Duration;

/// Packets counted before the loss figure is updated (about five seconds of one speaker).
const WINDOW: u32 = 250;

/// Counts lost packets from RTP sequence gaps, per SSRC.
#[derive(Default)]
pub struct LossMeter {
    last: HashMap<u32, u16>,
    got: u32,
    lost: u32,
}

impl LossMeter {
    /// One audio packet arrived. Returns the loss in percent each time a window is full.
    pub fn packet(&mut self, ssrc: u32, seq: u16) -> Option<f32> {
        if let Some(prev) = self.last.insert(ssrc, seq) {
            let step = seq.wrapping_sub(prev);
            // A small forward step skips `step - 1` packets; 0 or a step backwards (late, a
            // duplicate, a restart) counts as neither.
            match step {
                1 => {}
                2..=1000 => self.lost += u32::from(step) - 1,
                _ => return None,
            }
        }
        self.got += 1;
        (self.got + self.lost >= WINDOW).then(|| {
            let pct = self.lost as f32 * 100.0 / (self.got + self.lost) as f32;
            (self.got, self.lost) = (0, 0);
            pct
        })
    }
}

/// How well end-to-end encryption is going in the call.
#[derive(Clone, Debug, Default, PartialEq)]
pub enum E2ee {
    /// No DAVE: the call is encrypted to the server only (or not connected yet).
    #[default]
    Off,
    /// DAVE is on and the group is not formed yet.
    Pending,
    /// The voice privacy code, 30 digits in groups of five.
    On(String),
}

/// A copy for the UI.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Details {
    /// `host:port` of the voice server.
    pub server: Option<String>,
    pub rtt: Option<Duration>,
    /// Percent of audio packets lost in the last window.
    pub loss_pct: Option<f32>,
    pub e2ee: E2ee,
    /// Go Live streams of the call that have a code: (stream key, code).
    pub streams: Vec<(String, String)>,
}

#[derive(Default)]
struct State {
    /// The call's DAVE group (its channel id); 0 = no call.
    call: u64,
    server: Option<String>,
    rtt: Option<Duration>,
    loss: Option<f32>,
    meter: LossMeter,
    /// Group -> (E2EE on, code) of the call and of each Go Live stream.
    codes: HashMap<u64, (bool, Option<String>)>,
    /// Stream group -> stream key.
    streams: HashMap<u64, String>,
}

static STATE: Mutex<Option<State>> = Mutex::new(None);

fn with<T>(f: impl FnOnce(&mut State) -> T) -> T {
    let mut g = STATE.lock().unwrap_or_else(|e| e.into_inner());
    f(g.get_or_insert_with(State::default))
}

/// The call's own connection starts.
pub fn begin(call_group: Id, endpoint: &str) {
    with(|s| {
        s.call = call_group.0;
        s.server = Some(endpoint.to_owned());
        (s.rtt, s.loss, s.meter) = (None, None, LossMeter::default());
    });
}

/// The call of this DAVE group ended.
pub fn end(call_group: Id) {
    with(|s| {
        if s.call == call_group.0 {
            *s = State::default();
        }
    });
}

/// The heartbeat's round trip.
pub fn set_rtt(rtt: Duration) {
    with(|s| s.rtt = Some(rtt));
}

/// An audio packet arrived (any connection of the call).
pub fn packet(ssrc: u32, seq: u16) {
    with(|s| {
        if let Some(pct) = s.meter.packet(ssrc, seq) {
            s.loss = Some(pct);
        }
    });
}

/// A DAVE group's state: whether end-to-end encryption is on and its privacy code.
pub fn set_code(group: Id, on: bool, code: Option<String>) {
    with(|s| _ = s.codes.insert(group.0, (on, code)));
}

pub fn clear_code(group: Id) {
    with(|s| {
        s.codes.remove(&group.0);
        s.streams.remove(&group.0);
    });
}

/// This DAVE group belongs to a Go Live stream.
pub fn name_stream(group: Id, key: &str) {
    with(|s| _ = s.streams.insert(group.0, key.to_owned()));
}

pub fn snapshot() -> Details {
    with(|s| {
        let e2ee = match s.codes.get(&s.call) {
            Some((true, Some(code))) => E2ee::On(code.clone()),
            Some((true, None)) => E2ee::Pending,
            _ => E2ee::Off,
        };
        let mut streams: Vec<(String, String)> = s.streams.iter().filter_map(|(g, key)| Some((key.clone(), s.codes.get(g)?.1.clone()?))).collect();
        streams.sort();
        Details { server: s.server.clone(), rtt: s.rtt, loss_pct: s.loss, e2ee, streams }
    })
}

/// Test hook (`RUSTCORD_CALL_DEMO=details`, offline only): made-up numbers and codes.
pub fn demo(call_group: Id, stream_key: &str) {
    begin(call_group, "c-fra-demo.example:443");
    set_rtt(Duration::from_millis(38));
    with(|s| s.loss = Some(0.4));
    set_code(call_group, true, Some("12345 67890 24680 13579 11223 44556".into()));
    name_stream(Id(9_999_999), stream_key);
    set_code(Id(9_999_999), true, Some("98765 43210 86420 97531 66554 33221".into()));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn loss_is_counted_from_gaps_once_a_window_is_full() {
        let mut m = LossMeter::default();
        let mut out = None;
        let mut seq = 0u16;
        for i in 0..400 {
            // Every tenth packet never arrives.
            seq = seq.wrapping_add(if i % 10 == 9 { 2 } else { 1 });
            out = m.packet(7, seq).or(out);
        }
        let pct = out.expect("a window filled");
        assert!((pct - 10.0).abs() < 1.5, "{pct}");
    }

    #[test]
    fn late_duplicate_and_restarted_streams_count_as_neither() {
        let mut m = LossMeter::default();
        assert_eq!(m.packet(1, 100), None);
        m.packet(1, 100); // duplicate
        m.packet(1, 99); // late
        m.packet(1, 40_000); // a restart far away
        assert_eq!((m.lost, m.got), (0, 1));
        m.packet(1, 40_003); // two really missing
        assert_eq!(m.lost, 2);
        // the sequence wraps
        let mut m = LossMeter::default();
        m.packet(2, 65_535);
        m.packet(2, 0);
        assert_eq!(m.lost, 0);
    }

    #[test]
    fn the_snapshot_joins_the_call_group_and_the_named_streams() {
        // Distinct ids: the state is shared with the DAVE tests running beside this one.
        let (call, stream) = (Id(4_000_001), Id(4_000_002));
        set_code(call, true, None);
        with(|s| s.call = call.0);
        assert_eq!(snapshot().e2ee, E2ee::Pending);
        set_code(call, true, Some("1 2".into()));
        set_code(stream, true, Some("3 4".into()));
        assert!(snapshot().streams.iter().all(|(k, _)| k != "guild:1:2:3"), "a group nobody named is not listed");
        name_stream(stream, "guild:1:2:3");
        let d = snapshot();
        assert_eq!(d.e2ee, E2ee::On("1 2".into()));
        assert!(d.streams.contains(&("guild:1:2:3".into(), "3 4".into())));
        clear_code(call);
        assert_eq!(snapshot().e2ee, E2ee::Off);
        clear_code(stream);
    }
}
