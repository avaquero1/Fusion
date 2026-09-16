// Time + id helpers. The request-id format is part of the observable contract
// (parity P3): "req-{conversation_id}-{unix_ms}".

use std::time::{SystemTime, UNIX_EPOCH};

pub fn now_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

pub fn request_id(conversation_id: i64) -> String {
    format!("req-{}-{}", conversation_id, now_ms())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn request_id_format() {
        let id = request_id(42);
        assert!(id.starts_with("req-42-"));
        let ms: i64 = id.trim_start_matches("req-42-").parse().unwrap();
        assert!(ms > 1_600_000_000_000);
    }
}
