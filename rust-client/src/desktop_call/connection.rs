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
//!
//! The same stats say which encoder each video track we send runs on (calls
//! plan C1): its codec, libwebrtc's name for the encoder
//! (`encoderImplementation`) and whether it's a GPU's
//! (`powerEfficientEncoder`). Debug builds log each change to the QA event
//! log.
use super::time;
use livekit::{
    Room,
    prelude::{LocalTrack, TrackSource},
    webrtc::stats::{IceCandidateType, IceServerTransportProtocol, RtcStats},
};
use serde_json::{Value, json};
use std::{
    collections::{HashMap, VecDeque},
    time::Duration,
};
use tokio::sync::watch;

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

/// The encoder of one video track we send (calls plan C1).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Encoder {
    /// "H.264", "VP8"…
    pub codec: String,
    /// libwebrtc's name for it: "NVIDIA H264 Encoder", "libvpx",
    /// "OpenH264"…; one name for all of a simulcast track's layers.
    pub implementation: String,
    /// A GPU's encoder.
    pub hardware: bool,
}

impl Encoder {
    /// "H.264 · NVENC (GPU)", "VP8 · libvpx (CPU)": for the popover.
    pub fn describe(&self) -> String {
        let name = &self.implementation;
        let short = if name.contains("NVIDIA") {
            "NVENC"
        } else if name.contains("VAAPI") {
            "VA-API"
        } else {
            name.split_whitespace().next().unwrap_or("?")
        };
        let unit = if self.hardware { "GPU" } else { "CPU" };
        format!("{} · {short} ({unit})", self.codec)
    }
}

/// What the panel shows of the call's connection: the last minute of
/// samples, the server, and how media gets there; and the encoders of the
/// video we send.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Connection {
    samples: VecDeque<Sample>,
    /// The SFU's host, from its URL.
    pub server: Option<String>,
    /// How media reaches it: "UDP", "TCP", "TURN over TLS"…
    pub route: Option<&'static str>,
    /// The encoder of the screen or window we share, while we do.
    pub screen: Option<Encoder>,
    /// The encoder of our camera, while it's on.
    pub camera: Option<Encoder>,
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

/// The encoders of the video tracks we send, the screen's and the camera's,
/// from the publisher's stats. `source` names each local track's source by
/// its track ID. A track that hasn't encoded a frame yet has none.
pub(super) fn encoders(
    report: &[RtcStats],
    source: impl Fn(&str) -> Option<TrackSource>,
) -> (Option<Encoder>, Option<Encoder>) {
    let (mut screen, mut camera) = (None, None);
    for s in report {
        let RtcStats::OutboundRtp(o) = s else {
            continue;
        };
        let x = &o.outbound;
        if o.stream.kind != "video" || x.encoder_implementation.is_empty() {
            continue;
        }
        let track = report.iter().find_map(|m| match m {
            RtcStats::MediaSource(m) if m.rtc.id == x.media_source_id => {
                Some(m.source.track_identifier.as_str())
            }
            _ => None,
        });
        let slot = match track.and_then(&source) {
            Some(TrackSource::Screenshare) => &mut screen,
            Some(TrackSource::Camera) => &mut camera,
            _ => continue,
        };
        let codec = report
            .iter()
            .find_map(|c| match c {
                RtcStats::Codec(c) if c.rtc.id == o.stream.codec_id => {
                    Some(super::encoding::codec_name(&c.codec.mime_type))
                }
                _ => None,
            })
            .unwrap_or_default();
        let implementation = implementation(&x.encoder_implementation);
        // Not every build reports powerEfficientEncoder; the GPU encoders'
        // names say it too.
        let hardware = x.power_efficient_encoder
            || ["NVIDIA", "VAAPI", "VideoToolbox", "MediaCodec"]
                .iter()
                .any(|n| implementation.contains(n));
        // A simulcast track's layers: the first active one.
        if slot.is_none() || x.active {
            *slot = Some(Encoder {
                codec,
                implementation,
                hardware,
            });
        }
    }
    (screen, camera)
}

/// libwebrtc's encoder name without the simulcast wrapper:
/// "SimulcastEncoderAdapter (libvpx, libvpx)" is "libvpx".
fn implementation(raw: &str) -> String {
    let Some(inner) = raw
        .strip_prefix("SimulcastEncoderAdapter (")
        .and_then(|r| r.strip_suffix(')'))
    else {
        return raw.to_owned();
    };
    let mut names: Vec<&str> = Vec::new();
    for name in inner.split(", ") {
        if !names.contains(&name) {
            names.push(name);
        }
    }
    names.join(", ")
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
        let video = stats.as_ref().map(|stats| {
            let sources: HashMap<String, TrackSource> = lk
                .local_participant()
                .track_publications()
                .into_values()
                .filter_map(|p| match p.track() {
                    Some(LocalTrack::Video(t)) => Some((t.rtc_track().id(), p.source())),
                    _ => None,
                })
                .collect();
            encoders(&stats.publisher_stats, |id| sources.get(id).copied())
        });
        self.link.send_modify(|l| {
            l.push(sample);
            if route.is_some() {
                l.route = route;
            }
            // A gap keeps the encoders it last knew.
            if let Some((screen, camera)) = video {
                #[cfg(debug_assertions)]
                for (source, before, now) in [
                    ("screen", &l.screen, &screen),
                    ("camera", &l.camera, &camera),
                ] {
                    if let Some(e) = now.as_ref().filter(|_| before != now) {
                        crate::engine::qa::video_encoder(
                            source,
                            &e.codec,
                            &e.implementation,
                            e.hardware,
                        );
                    }
                }
                l.screen = screen;
                l.camera = camera;
            }
        });
        let _ = events.send(json!({"command": "voice_redraw"})).await;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use livekit::webrtc::stats::{
        CandidatePairStats, CodecStats, InboundRtpStats, LocalCandidateStats, MediaSourceStats,
        OutboundRtpStats, RemoteInboundRtpStats, TransportStats,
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

    /// An outbound video stream of track `track` in `codec`, with this
    /// encoder, and the media source and codec entries it points at.
    fn video_out(track: &str, codec: &str, encoder: &str, active: bool) -> [RtcStats; 3] {
        let mut out = OutboundRtpStats::default();
        out.stream.kind = "video".into();
        out.stream.codec_id = format!("codec-{track}");
        out.outbound.media_source_id = format!("source-{track}");
        out.outbound.encoder_implementation = encoder.into();
        out.outbound.active = active;
        let mut source = MediaSourceStats::default();
        source.rtc.id = format!("source-{track}");
        source.source.track_identifier = track.into();
        let mut c = CodecStats::default();
        c.rtc.id = format!("codec-{track}");
        c.codec.mime_type = format!("video/{codec}");
        [
            RtcStats::OutboundRtp(out),
            RtcStats::MediaSource(source),
            RtcStats::Codec(c),
        ]
    }

    #[test]
    fn each_sent_videos_encoder_by_source() {
        let simulcast = "SimulcastEncoderAdapter (libvpx, libvpx)";
        let mut report = Vec::new();
        report.extend(video_out("share", "H264", "NVIDIA H264 Encoder", true));
        // A simulcast camera: one stream per layer, the paused low one first.
        report.extend(video_out("cam", "VP8", simulcast, false));
        report.extend(video_out("cam", "VP8", simulcast, true));
        // A track that hasn't encoded yet, and one that isn't ours.
        report.extend(video_out("new", "VP8", "", true));
        report.extend(video_out("other", "VP8", "libvpx", true));
        let source = |id: &str| match id {
            "share" | "new" => Some(TrackSource::Screenshare),
            "cam" => Some(TrackSource::Camera),
            _ => None,
        };
        let (screen, camera) = encoders(&report, source);
        let screen = screen.expect("the share's encoder");
        // The GPU's encoder by its name, even without powerEfficientEncoder.
        assert_eq!(
            screen,
            Encoder {
                codec: "H.264".into(),
                implementation: "NVIDIA H264 Encoder".into(),
                hardware: true,
            }
        );
        assert_eq!(screen.describe(), "H.264 · NVENC (GPU)");
        let camera = camera.expect("the camera's encoder");
        assert_eq!(camera.implementation, "libvpx");
        assert_eq!(camera.describe(), "VP8 · libvpx (CPU)");
        // Nothing sent, nothing shown.
        assert_eq!(encoders(&report[..3], |_| None), (None, None));
        let open = Encoder {
            codec: "H.264".into(),
            implementation: "OpenH264".into(),
            hardware: false,
        };
        assert_eq!(open.describe(), "H.264 · OpenH264 (CPU)");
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
