#![forbid(unsafe_code)]

mod convert;
pub mod datagram;
pub mod frame;
mod machine;

#[allow(unreachable_pub, clippy::all, clippy::pedantic)]
mod openremote {
    pub mod wire {
        pub mod v1 {
            include!("generated/openremote.wire.v1.rs");
        }
    }
    pub mod ipc {
        pub mod v1 {
            include!("generated/openremote.ipc.v1.rs");
        }
    }
    pub mod ui {
        pub mod v1 {
            include!("generated/openremote.ui.v1.rs");
        }
    }
}

pub use convert::{ConvertError, WireEnum, known, to_wire};
pub use machine::StateMachine;
pub use openremote::{ipc::v1 as ipc, ui::v1 as ui, wire::v1 as wire};
pub use prost::Message;
