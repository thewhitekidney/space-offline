//! machoNet packet envelopes: the objects the client exchanges, on top of the
//! marshal codec in `eve-marshal`.
//!
//! Every packet is an old-style Python instance serialized by
//! `__getstate__`/`__setstate__`, so on the wire it is `(guid-object, state)`
//! wrapped in a marshal *object* tag (`0x17`; the wrapper codes are in
//! `docs/reference/object-wrapper.md`). This crate builds and parses the state
//! tuples and the whole packet: [`MachoPacket::to_payload`] gives a complete
//! payload. It also frames payloads for TCP ([`write_frame`],
//! [`try_split_frame`]).
//!
//! Sources for the field orders: `carbon/common/script/net/machoNetPacket.py`,
//! `machoNetAddress.py`, `ObjectCallGPCS.py`, `ServiceCallGPCS.py`, and
//! `cluster/__init__.py` for the command ids. Written up in
//! `docs/archive/wire-format.md` and `docs/reference/bound-objects.md`.

#![forbid(unsafe_code)]

mod address;
mod call;
mod frame;
mod packet;

pub use address::MachoAddress;
pub use call::{
    CallPayload, object_reference, response_payload, user_error, wrapped_exception_payload,
};
pub use frame::{
    Frame, FrameError, Header as FrameHeader, MAX_FRAME, MAX_PAYLOAD, try_split_frame, write_frame,
};
pub use packet::{MachoPacket, ProtoError};
