#![forbid(unsafe_code)]

mod cc;
mod channel;
mod config;
mod fec;
mod feedback;
mod fragment;
mod network;
mod pacer;
mod rate;
mod reassembly;
mod serial;
mod timesync;
mod tls;
mod window;

pub use cc::{CongestionLink, congestion_link};
pub use channel::{
    Channel, ChannelError, MessageReceiver, MessageSender, accept_bi, accept_uni, open_bi, open_uni,
};
pub use config::{
    ACCEPTED_MAJORS, Alpn, ConnectError, MAJOR, client_config, connect, endpoint_config, handshake,
    negotiated_alpn, server_config, server_tls,
};
pub use fragment::OutgoingFrame;
pub use network::{Network, ResolveFuture, SystemNetwork, endpoint};
pub use pacer::{Pacer, PacerAction, PacerConfig, PacerEvent};
pub use rate::{Quality, RateAction, RateConfig, RateController, RateEvent, Scale, start_bitrate};
pub use reassembly::{ReceivedFrame, Receiver, ReceiverAction, ReceiverEvent};
pub use timesync::{TimeSync, TimeSyncAction, TimeSyncEvent, time_reply};
pub use tls::{EXPORTER_LEN, Identity, PinCheck, ServerTls, TlsError, biometric_exporter, peer_certificate};
