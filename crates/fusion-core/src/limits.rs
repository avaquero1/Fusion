// Input limits shared by every crate. Each cap is a hard boundary enforced
// before a value reaches a provider, the database, or the OS keystore, so a
// pathological input fails loud and early instead of ballooning a request or
// a table row.

/// Longest user message accepted by `send_message`, in characters.
pub const MESSAGE_CHAR_CAP: usize = 50_000;
/// Running character budget for the history window sent to a worker.
pub const HISTORY_CHAR_CAP: usize = 120_000;
/// Longest secret value the keystore commands accept, in characters.
pub const SECRET_CHAR_CAP: usize = 16_384;
/// Longest model name a config may carry per worker, in characters.
pub const MODEL_NAME_CHAR_CAP: usize = 256;
/// Most workers a fusion panel may contain.
pub const MAX_PANELISTS: usize = 8;
/// Largest provider response body (streamed or whole) accepted, in bytes.
pub const MAX_RESPONSE_BYTES: usize = 1_000_000;
/// Longest client-generated request id accepted, in bytes.
pub const REQUEST_ID_MAX_LEN: usize = 128;
