//! WebRTC's statistics, as far as calls read them, grouped as the SDK groups
//! them. What a browser leaves out is 0, empty or `None`.
use serde_json::Value;

#[derive(Clone, Debug)]
pub enum RtcStats {
    Codec(CodecStats),
    InboundRtp(InboundRtpStats),
    OutboundRtp(OutboundRtpStats),
    RemoteInboundRtp(RemoteInboundRtpStats),
    MediaSource(MediaSourceStats),
    Transport(TransportStats),
    CandidatePair(CandidatePairStats),
    LocalCandidate(LocalCandidateStats),
}

macro_rules! groups {
    ($($name:ident { $($field:ident: $type:ty),* $(,)? })*) => {$(
        #[derive(Clone, Debug, Default)]
        pub struct $name { $(pub $field: $type),* }
    )*};
}
groups! {
    Rtc { id: String }
    Stream { ssrc: u32, kind: String, transport_id: String, codec_id: String }
    Received { packets_received: u64, packets_lost: i64 }
    Sent { packets_sent: u64 }
    Outbound {
        media_source_id: String,
        active: bool,
        encoder_implementation: String,
        power_efficient_encoder: bool,
    }
    RemoteInbound { round_trip_time: f64 }
    Codec { mime_type: String }
    Source { track_identifier: String }
    Transport { selected_candidate_pair_id: String }
    CandidatePair { local_candidate_id: String, current_round_trip_time: f64 }
    LocalCandidate {
        protocol: String,
        candidate_type: Option<IceCandidateType>,
        relay_protocol: Option<IceServerTransportProtocol>,
    }

    CodecStats { rtc: Rtc, codec: Codec }
    InboundRtpStats { rtc: Rtc, stream: Stream, received: Received }
    OutboundRtpStats { rtc: Rtc, stream: Stream, sent: Sent, outbound: Outbound }
    RemoteInboundRtpStats {
        rtc: Rtc, stream: Stream, received: Received, remote_inbound: RemoteInbound,
    }
    MediaSourceStats { rtc: Rtc, source: Source }
    TransportStats { rtc: Rtc, transport: Transport }
    CandidatePairStats { rtc: Rtc, candidate_pair: CandidatePair }
    LocalCandidateStats { rtc: Rtc, local_candidate: LocalCandidate }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum IceCandidateType {
    Host,
    Srflx,
    Prflx,
    Relay,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum IceServerTransportProtocol {
    Udp,
    Tcp,
    Tls,
}

/// Both connections' reports from `js/livekit.js`.
pub(crate) fn read(json: &str) -> Option<[Vec<RtcStats>; 2]> {
    let reports: [Vec<Value>; 2] = serde_json::from_str(json).ok()?;
    Some(reports.map(|r| r.iter().filter_map(stat).collect()))
}

fn stat(v: &Value) -> Option<RtcStats> {
    let text = |name: &str| v[name].as_str().unwrap_or_default().to_owned();
    // Counters are whole numbers that JavaScript may print as fractions.
    let number = |name: &str| v[name].as_f64().unwrap_or_default();
    let rtc = Rtc { id: text("id") };
    let stream = || Stream {
        ssrc: number("ssrc") as u32,
        kind: text("kind"),
        transport_id: text("transportId"),
        codec_id: text("codecId"),
    };
    let received = || Received {
        packets_received: number("packetsReceived") as u64,
        packets_lost: number("packetsLost") as i64,
    };
    Some(match v["type"].as_str()? {
        "codec" => RtcStats::Codec(CodecStats {
            rtc,
            codec: Codec {
                mime_type: text("mimeType"),
            },
        }),
        "inbound-rtp" => RtcStats::InboundRtp(InboundRtpStats {
            rtc,
            stream: stream(),
            received: received(),
        }),
        "outbound-rtp" => RtcStats::OutboundRtp(OutboundRtpStats {
            rtc,
            stream: stream(),
            sent: Sent {
                packets_sent: number("packetsSent") as u64,
            },
            outbound: Outbound {
                media_source_id: text("mediaSourceId"),
                active: v["active"].as_bool().unwrap_or_default(),
                encoder_implementation: text("encoderImplementation"),
                power_efficient_encoder: v["powerEfficientEncoder"].as_bool().unwrap_or_default(),
            },
        }),
        "remote-inbound-rtp" => RtcStats::RemoteInboundRtp(RemoteInboundRtpStats {
            rtc,
            stream: stream(),
            received: received(),
            remote_inbound: RemoteInbound {
                round_trip_time: number("roundTripTime"),
            },
        }),
        "media-source" => RtcStats::MediaSource(MediaSourceStats {
            rtc,
            source: Source {
                track_identifier: text("trackIdentifier"),
            },
        }),
        "transport" => RtcStats::Transport(TransportStats {
            rtc,
            transport: Transport {
                selected_candidate_pair_id: text("selectedCandidatePairId"),
            },
        }),
        "candidate-pair" => RtcStats::CandidatePair(CandidatePairStats {
            rtc,
            candidate_pair: CandidatePair {
                local_candidate_id: text("localCandidateId"),
                current_round_trip_time: number("currentRoundTripTime"),
            },
        }),
        "local-candidate" => RtcStats::LocalCandidate(LocalCandidateStats {
            rtc,
            local_candidate: LocalCandidate {
                protocol: text("protocol"),
                candidate_type: match v["candidateType"].as_str() {
                    Some("host") => Some(IceCandidateType::Host),
                    Some("srflx") => Some(IceCandidateType::Srflx),
                    Some("prflx") => Some(IceCandidateType::Prflx),
                    Some("relay") => Some(IceCandidateType::Relay),
                    _ => None,
                },
                relay_protocol: match v["relayProtocol"].as_str() {
                    Some("udp") => Some(IceServerTransportProtocol::Udp),
                    Some("tcp") => Some(IceServerTransportProtocol::Tcp),
                    Some("tls") => Some(IceServerTransportProtocol::Tls),
                    _ => None,
                },
            },
        }),
        _ => return None,
    })
}
