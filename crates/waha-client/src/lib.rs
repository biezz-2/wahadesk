pub mod backend;
pub mod client;
pub mod dto;
pub mod keyring_store;
pub mod ws;

pub use backend::WahaEngineBackend;
pub use client::{
    format_pairing_code, normalize_pairing_phone, BackendKind, DownloadedMedia, Page,
    PairingCode, SendOutcome, WahaClient, WahaClientError, MAX_JSON_BODY_BYTES,
    MAX_MEDIA_BODY_BYTES, MAX_PARALLEL_REQUESTS,
};
pub use dto::{
    parse_group_metadata, parse_presence_payload, parse_presence_response, parse_reaction_payload,
    ChannelDto, ChatOverviewDto, ContactDto, MessageDto, ReplyQuote, SessionSummaryDto, StatusDto,
    StickerCountsDto, StickerDto, StickerPackDto, StickerPageDto, StickerRefreshDto, WsEnvelopeDto,
};
pub use keyring_store::{KeyringError, KeyringStore};
pub use ws::{
    spawn_ws_listener, ws_dropped_event_count, WsAuthMode, WsClientEvent, WsConfig,
    WS_EVENT_QUEUE_CAPACITY,
};
