//! Backend services for PoE2 Holder: networking, secret storage and platform APIs.

pub mod base_stats;
pub mod cache;
pub mod live_search;
pub mod live_search_store;
pub mod logger;
pub mod net;
pub mod paths;
pub mod platform;
pub mod price_estimator;
pub mod scout;
pub mod secrets;
pub mod store;
pub mod trade;
pub mod trade_query;
pub mod trade_tab_query;

pub use live_search::{
    secret_store_session_provider, LiveRequest, LiveSearchEvent, LiveSearchManager,
    LiveSearchProtocol, LiveSearchStatus, SessionProvider,
};
pub use live_search_store::{
    live_searches_path, make_item_trade_config, requires_mod_selection, ItemSearchConfig,
    LiveSearchConfig, LiveSearchEntry, LiveSearchHooks, LiveSearchStore, LiveStatSummary,
    TradeSearchConfig,
};
pub use secrets::{default_store, SecretError, SecretStore, POESESSID_ACCOUNT};
