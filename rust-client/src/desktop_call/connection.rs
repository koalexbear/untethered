//! Connection info for the Voice Connected panel (calls plan C4): ping and
//! packet loss to the SFU, read from libwebrtc's stats every two seconds
//! while a call's LiveKit room is up, and kept for a minute for the panel's
//! graph. DMs and voice rooms both run on LiveKit, so both call loops tick a
//! [`Sampler`]; nothing samples outside a call.
//!
//! Ping is the selected ICE candidate pair's current round-trip time (its
//! STUN checks), the publisher's first, else the subscriber's, else the
//! SFU's receiver reports. Packet loss is counted per RTP stream between two
//! samples: outbound from the SFU's receiver reports (remote-inbound-rtp)
//! against the packets we sent, inbound from the packets we received against
//! those the sequence numbers promised. The panel's colour takes the average
//! ping and the worse direction's loss over the last ten seconds.
use livekit::{
    Room,
    webrtc::stats::{IceCandidateType, IceServerTransportProtocol, RtcStats},
};
use serde_json::{Value, json};
use std::{
    collections::{HashMap, VecDeque},
    time::Duration,
};
use tokio::{sync::watch, time};

/// How often a call reads its stats.
pub const PERIOD: Duration = Duration::from_secs(2);
/// Samples kept for the graph: a minute.
pub const WINDOW: usize = 30;
/// Samples the colour and the loss figures look at: ten seconds.
const RECENT: usize = 5;
/// Fewer packets than this in [`RECENT`] say nothing about loss: a muted
/// microphone, or nobody sending us anything.
const MIN_PACKETS: u64 = 20;

/// Average ping, in milliseconds, from which the connection shows as fair
/// (amber), then poor (red). Discord publishes none; these are the
/// cut-offs its client is known to use.
pub const FAIR_PING: f32 = 250.;
pub const POOR_PING: f32 = 500.;
/// Packet loss, either way, from which the connection shows as fair, then
/// poor. Opus conceals a few percent; past fifteen speech breaks up.
pub const FAIR_LOSS: f32 = 0.05;
pub const POOR_LOSS: f32 = 0.15;

/// The connection's colour on the panel.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Quality {
    /// No ping measured yet, or not lately.
    #[default]
    Unknown,
    Good,
    Fair,
    Poor,
}

impl Quality {
    /// The bucket for an average ping and the worse direction's loss.
    pub fn of(ping: Option<f32>, loss: Option<f32>) -> Self {
        let Some(ping) = ping else {
            return Self::Unknown;
        };
        let loss = loss.unwrap_or(0.);
        if ping >= POOR_PING || loss >= POOR_LOSS {
            Self::Poor
        } else if ping >= FAIR_PING || loss >= FAIR_LOSS {
            Self::Fair
        } else {
            Self::Good
        }
    }
    /// Its name for the QA control map and the popover.
    pub fn name(self) -> &'static str {
        match self {
            Self::Unknown => "unknown",
            Self::Good => "good",
            Self::Fair => "fair",
            Self::Poor => "poor",
        }
    }
}

/// Packets that should have arrived in one interval, and those lost.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Count {
    pub lost: u64,
    pub expected: u64,
}

impl std::ops::Add for Count {
    type Output = Self;
    fn add(self, other: Self) -> Self {
        Self {
            lost: self.lost + other.lost,
            expected: self.expected + other.expected,
        }
    }
}

/// One reading: the ping then, and the packets lost since the last one.
/// A gap (reconnecting, no answer) has none of them.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Sample {
    /// Round-trip time to the SFU, in milliseconds.
    pub ping: Option<f32>,
    /// Packets we sent, and those the SFU says it lost.
    pub sent: Count,
    /// Packets due to us, and those that never came.
    pub received: Count,
}

/// What the panel shows of the call's connection: the last minute of
/// samples, the server, and how media gets there.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Connection {
    samples: VecDeque<Sample>,
    /// The SFU's host, from its URL.
    pub server: Option<String>,
    /// How media reaches it: "UDP", "TCP", "TURN over TLS"…
    pub route: Option<&'static str>,
}

impl Connection {
    pub fn push(&mut self, sample: Sample) {
        if self.samples.len() == WINDOW {
            self.samples.pop_front();
        }
        self.samples.push_back(sample);
    }
    fn recent(&self) -> impl Iterator<Item = &Sample> {
        self.samples.iter().rev().take(RECENT)
    }
    /// The latest ping, if the latest sample has one.
    pub fn ping(&self) -> Option<f32> {
        self.samples.back().and_then(|s| s.ping)
    }
    /// The average ping over the last ten seconds.
    pub fn average_ping(&self) -> Option<f32> {
        let (sum, n) = self
            .recent()
            .filter_map(|s| s.ping)
            .fold((0., 0u8), |(sum, n), p| (sum + p, n + 1));
        (n > 0).then(|| sum / f32::from(n))
    }
    fn loss(&self, count: impl Fn(&Sample) -> Count) -> Option<f32> {
        let total = self
            .recent()
            .map(count)
            .fold(Count::default(), |a, b| a + b);
        (total.expected >= MIN_PACKETS).then(|| (total.lost as f32 / total.expected as f32).min(1.))
    }
    /// The share of our packets lost on the way to the SFU, lately.
    pub fn outbound_loss(&self) -> Option<f32> {
        self.loss(|s| s.sent)
    }
    /// The share of packets to us lost on the way, lately.
    pub fn inbound_loss(&self) -> Option<f32> {
        self.loss(|s| s.received)
    }
    pub fn quality(&self) -> Quality {
        let loss = match (self.outbound_loss(), self.inbound_loss()) {
            (Some(a), Some(b)) => Some(a.max(b)),
            (a, b) => a.or(b),
        };
        Quality::of(self.average_ping(), loss)
    }
    /// Each sample's ping, oldest first, for the graph.
    pub fn pings(&self) -> impl ExactSizeIterator<Item = Option<f32>> + '_ {
        self.samples.iter().map(|s| s.ping)
    }
}

/// Each stream's counters at the last sample, by SSRC: losses are the
/// differences.
#[derive(Default)]
pub(super) struct Counters {
    /// Packets sent, and lost by the SFU's reports.
    sent: HashMap<u32, (u64, i64)>,
    /// Packets received, and lost.
    received: HashMap<u32, (u64, i64)>,
}

/// The change in one stream's (packets, lost) since `before`, or nothing on
/// its first sighting. Counters that went back (a reset) count as none.
fn delta(before: &HashMap<u32, (u64, i64)>, ssrc: u32, now: (u64, i64)) -> Option<(u64, u64)> {
    let (packets, lost) = before.get(&ssrc)?;
    Some((
        now.0.saturating_sub(*packets),
        u64::try_from(now.1 - lost).unwrap_or(0),
    ))
}

/// Read a sample from both peer connections' stats, and the route of the
/// selected candidate pair.
pub(super) fn read(
    reports: [&[RtcStats]; 2],
    counters: &mut Counters,
) -> (Sample, Option<&'static str>) {
    let mut sample = Sample::default();
    let mut route = None;
    for report in reports {
        if sample.ping.is_none()
            && let Some((ping, local)) = selected_pair(report)
        {
            sample.ping = ping;
            route = local;
        }
    }
    // The SFU's receiver reports: lost packets of each stream we send.
    let reported: HashMap<u32, (i64, f64)> = reports
        .iter()
        .flat_map(|r| r.iter())
        .filter_map(|s| match s {
            RtcStats::RemoteInboundRtp(r) => Some((
                r.stream.ssrc,
                (r.received.packets_lost, r.remote_inbound.round_trip_time),
            )),
            _ => None,
        })
        .collect();
    let (mut sent, mut received) = (HashMap::new(), HashMap::new());
    for s in reports.iter().flat_map(|r| r.iter()) {
        match s {
            RtcStats::OutboundRtp(o) => {
                let Some(&(lost, _)) = reported.get(&o.stream.ssrc) else {
                    continue;
                };
                let now = (o.sent.packets_sent, lost);
                if let Some((packets, lost)) = delta(&counters.sent, o.stream.ssrc, now) {
                    sample.sent = sample.sent
                        + Count {
                            lost: lost.min(packets),
                            expected: packets,
                        };
                }
                sent.insert(o.stream.ssrc, now);
            }
            RtcStats::InboundRtp(i) => {
                let now = (i.received.packets_received, i.received.packets_lost);
                if let Some((packets, lost)) = delta(&counters.received, i.stream.ssrc, now) {
                    sample.received = sample.received
                        + Count {
                            lost,
                            expected: packets + lost,
                        };
                }
                received.insert(i.stream.ssrc, now);
            }
            _ => (),
        }
    }
    *counters = Counters { sent, received };
    // No candidate pair measured yet: the receiver reports' round trip.
    if sample.ping.is_none() {
        sample.ping = reported
            .values()
            .map(|(_, rtt)| *rtt)
            .filter(|rtt| *rtt > 0.)
            .reduce(f64::min)
            .map(|rtt| (rtt * 1000.) as f32);
    }
    (sample, route)
}

/// The transport's selected candidate pair: its current round trip in
/// milliseconds (none before its first check), and its local candidate's
/// route.
fn selected_pair(report: &[RtcStats]) -> Option<(Option<f32>, Option<&'static str>)> {
    let pair_id = report.iter().find_map(|s| match s {
        RtcStats::Transport(t) if !t.transport.selected_candidate_pair_id.is_empty() => {
            Some(&t.transport.selected_candidate_pair_id)
        }
        _ => None,
    })?;
    let pair = report.iter().find_map(|s| match s {
        RtcStats::CandidatePair(p) if &p.rtc.id == pair_id => Some(&p.candidate_pair),
        _ => None,
    })?;
    let ping = (pair.current_round_trip_time > 0.)
        .then_some((pair.current_round_trip_time * 1000.) as f32);
    let route = report.iter().find_map(|s| match s {
        RtcStats::LocalCandidate(c) if c.rtc.id == pair.local_candidate_id => {
            let c = &c.local_candidate;
            Some(match (c.candidate_type, c.relay_protocol) {
                (Some(IceCandidateType::Relay), Some(IceServerTransportProtocol::Tls)) => {
                    "TURN over TLS"
                }
                (Some(IceCandidateType::Relay), Some(IceServerTransportProtocol::Tcp)) => {
                    "TURN over TCP"
                }
                (Some(IceCandidateType::Relay), _) => "TURN over UDP",
                _ if c.protocol.eq_ignore_ascii_case("tcp") => "TCP",
                _ => "UDP",
            })
        }
        _ => None,
    });
    Some((ping, route))
}

/// The host (and port, if any) of the SFU's URL.
pub(super) fn server_host(sfu: &str) -> Option<String> {
    let url = url::Url::parse(sfu).ok()?;
    let host = url.host_str()?;
    Some(match url.port() {
        Some(port) => format!("{host}:{port}"),
        None => host.to_owned(),
    })
}

/// Reads one LiveKit room's stats on a timer into the call's [`Connection`]. A
/// rejoin's new room gets a new sampler; the minute of samples carries on.
pub(super) struct Sampler {
    timer: time::Interval,
    counters: Counters,
    link: watch::Sender<Connection>,
}

impl Sampler {
    pub(super) fn new(link: &watch::Sender<Connection>, sfu: &str) -> Self {
        let server = server_host(sfu);
        link.send_if_modified(|l| {
            let changed = l.server != server;
            l.server = server;
            changed
        });
        let mut timer = time::interval(PERIOD);
        timer.set_missed_tick_behavior(time::MissedTickBehavior::Delay);
        Self {
            timer,
            counters: Counters::default(),
            link: link.clone(),
        }
    }
    /// The next sample is due.
    pub(super) async fn due(&mut self) {
        self.timer.tick().await;
    }
    /// Read `lk`'s stats into a sample and redraw the panel. A room that is
    /// reconnecting (`online` false) or doesn't answer in time leaves a gap.
    pub(super) async fn sample(
        &mut self,
        lk: &Room,
        online: bool,
        events: &async_channel::Sender<Value>,
    ) {
        let stats = if online {
            time::timeout(Duration::from_secs(1), lk.get_stats())
                .await
                .ok()
                .and_then(Result::ok)
        } else {
            None
        };
        let (sample, route) = match &stats {
            Some(stats) => read(
                [&stats.publisher_stats, &stats.subscriber_stats],
                &mut self.counters,
            ),
            None => {
                self.counters = Counters::default();
                (Sample::default(), None)
            }
        };
        self.link.send_modify(|l| {
            l.push(sample);
            if route.is_some() {
                l.route = route;
            }
        });
        let _ = events.send(json!({"command": "voice_redraw"})).await;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use livekit::webrtc::stats::{
        CandidatePairStats, InboundRtpStats, LocalCandidateStats, OutboundRtpStats,
        RemoteInboundRtpStats, TransportStats,
    };

    fn sample(ping: f32, sent: (u64, u64), received: (u64, u64)) -> Sample {
        Sample {
            ping: Some(ping),
            sent: Count {
                lost: sent.0,
                expected: sent.1,
            },
            received: Count {
                lost: received.0,
                expected: received.1,
            },
        }
    }

    #[test]
    fn the_buckets_follow_ping_and_loss() {
        assert_eq!(Quality::of(None, Some(0.5)), Quality::Unknown);
        assert_eq!(Quality::of(Some(40.), None), Quality::Good);
        assert_eq!(Quality::of(Some(249.), Some(0.049)), Quality::Good);
        assert_eq!(Quality::of(Some(250.), Some(0.)), Quality::Fair);
        assert_eq!(Quality::of(Some(40.), Some(0.05)), Quality::Fair);
        assert_eq!(Quality::of(Some(499.), Some(0.149)), Quality::Fair);
        assert_eq!(Quality::of(Some(500.), None), Quality::Poor);
        assert_eq!(Quality::of(Some(10.), Some(0.15)), Quality::Poor);
    }

    #[test]
    fn the_window_keeps_a_minute_and_judges_the_last_ten_seconds() {
        let mut link = Connection::default();
        assert_eq!(link.quality(), Quality::Unknown);
        for _ in 0..WINDOW + 7 {
            link.push(sample(600., (0, 100), (0, 100)));
        }
        assert_eq!(link.pings().len(), WINDOW);
        assert_eq!(link.quality(), Quality::Poor);
        // Good samples push the slow ones out of the last ten seconds: the
        // average falls to 484, 368, 252, 136 and 20 ms. The graph keeps
        // them.
        for n in 1..=RECENT {
            link.push(sample(20., (0, 100), (0, 100)));
            let expect = if n <= 3 { Quality::Fair } else { Quality::Good };
            assert_eq!(link.quality(), expect, "after {n} good samples");
        }
        assert_eq!(link.average_ping(), Some(20.));
        assert_eq!(
            link.pings().filter(|p| *p == Some(600.)).count(),
            WINDOW - RECENT
        );
    }

    #[test]
    fn loss_is_the_share_of_the_last_ten_seconds_and_needs_packets() {
        let mut link = Connection::default();
        // 8 of 100 lost each way in one sample, then four clean ones.
        link.push(sample(30., (8, 100), (0, 100)));
        assert_eq!(link.outbound_loss(), Some(0.08));
        assert_eq!(link.quality(), Quality::Fair);
        for _ in 0..4 {
            link.push(sample(30., (0, 100), (0, 100)));
        }
        assert_eq!(link.outbound_loss(), Some(8. / 500.));
        assert_eq!(link.quality(), Quality::Good);
        // Inbound, the worse direction, decides.
        link.push(sample(30., (0, 100), (200, 400)));
        assert_eq!(link.quality(), Quality::Poor);
        // A muted mic sends a handful of packets: no figure, no verdict.
        let mut quiet = Connection::default();
        quiet.push(sample(30., (5, 10), (0, 0)));
        assert_eq!(quiet.outbound_loss(), None);
        assert_eq!(quiet.inbound_loss(), None);
        assert_eq!(quiet.quality(), Quality::Good);
    }

    #[test]
    fn a_gap_has_no_ping_and_old_pings_carry_the_average() {
        let mut link = Connection::default();
        link.push(sample(100., (0, 0), (0, 0)));
        link.push(Sample::default());
        assert_eq!(link.ping(), None);
        assert_eq!(link.average_ping(), Some(100.));
        for _ in 0..RECENT {
            link.push(Sample::default());
        }
        assert_eq!(link.quality(), Quality::Unknown);
    }

    fn report(rtt: f64, sent: u64, sfu_lost: i64, received: u64, lost: i64) -> Vec<RtcStats> {
        let mut transport = TransportStats::default();
        transport.transport.selected_candidate_pair_id = "pair".into();
        let mut pair = CandidatePairStats::default();
        pair.rtc.id = "pair".into();
        pair.candidate_pair.local_candidate_id = "local".into();
        pair.candidate_pair.current_round_trip_time = rtt;
        let mut local = LocalCandidateStats::default();
        local.rtc.id = "local".into();
        local.local_candidate.protocol = "udp".into();
        local.local_candidate.candidate_type = Some(IceCandidateType::Host);
        let mut outbound = OutboundRtpStats::default();
        outbound.stream.ssrc = 1;
        outbound.sent.packets_sent = sent;
        let mut remote = RemoteInboundRtpStats::default();
        remote.stream.ssrc = 1;
        remote.received.packets_lost = sfu_lost;
        remote.remote_inbound.round_trip_time = 0.9;
        let mut inbound = InboundRtpStats::default();
        inbound.stream.ssrc = 7;
        inbound.received.packets_received = received;
        inbound.received.packets_lost = lost;
        vec![
            RtcStats::Transport(transport),
            RtcStats::CandidatePair(pair),
            RtcStats::LocalCandidate(local),
            RtcStats::OutboundRtp(outbound),
            RtcStats::RemoteInboundRtp(remote),
            RtcStats::InboundRtp(inbound),
        ]
    }

    #[test]
    fn stats_give_the_pairs_ping_and_each_streams_losses_since_the_last_sample() {
        let mut counters = Counters::default();
        let first = report(0.042, 1000, 10, 2000, 4);
        let (s, route) = read([&first, &[]], &mut counters);
        // First sighting: a ping, but no losses to difference yet.
        assert_eq!(s.ping, Some(42.));
        assert_eq!(route, Some("UDP"));
        assert_eq!((s.sent, s.received), (Count::default(), Count::default()));
        let second = report(0.3, 1100, 30, 2075, 29);
        let (s, _) = read([&first[..0], &second], &mut counters);
        assert_eq!(s.ping, Some(300.));
        assert_eq!(
            s.sent,
            Count {
                lost: 20,
                expected: 100
            }
        );
        assert_eq!(
            s.received,
            Count {
                lost: 25,
                expected: 100
            }
        );
        // A stream whose counters went back (republished) counts no loss.
        let reset = report(0.3, 5, 0, 3, 0);
        let (s, _) = read([&reset, &[]], &mut counters);
        assert_eq!(
            s.sent,
            Count {
                lost: 0,
                expected: 0
            }
        );
        assert_eq!(
            s.received,
            Count {
                lost: 0,
                expected: 0
            }
        );
    }

    #[test]
    fn without_a_measured_pair_the_receiver_reports_give_the_ping() {
        let mut counters = Counters::default();
        let unmeasured = report(0., 10, 0, 10, 0);
        let (s, _) = read([&unmeasured, &[]], &mut counters);
        assert_eq!(s.ping, Some(900.));
    }

    #[test]
    fn the_server_is_the_sfu_urls_host() {
        assert_eq!(
            server_host("wss://sfu.example.org/").as_deref(),
            Some("sfu.example.org")
        );
        assert_eq!(
            server_host("ws://127.0.0.1:18820").as_deref(),
            Some("127.0.0.1:18820")
        );
        assert_eq!(server_host("not a url"), None);
    }
}
