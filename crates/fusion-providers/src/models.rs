// Model options for the Settings dropdowns. NVIDIA's list is fetched live
// with the stored key — the two NVIDIA slots run whatever the operator picks
// from it, and picking from what the key can actually see is the authoritative
// fix for "model not found" when NIM retires a model. The rest are curated
// (decision Q5: hard-coded stays; forks extend). The live fetch has its own
// 30 s timeout and the response is capped at MAX_RESPONSE_BYTES.

use fusion_core::limits::MAX_RESPONSE_BYTES;
use std::time::Duration;

const MODEL_LIST_TIMEOUT: Duration = Duration::from_secs(30);

pub async fn list_models(http: &reqwest::Client, provider: &str) -> Result<Vec<String>, String> {
    match provider {
        "nvidia" => {
            let key = fusion_secrets::get("nvidia").ok_or("no NVIDIA key saved")?;
            let request = http
                .get("https://integrate.api.nvidia.com/v1/models")
                .header("authorization", format!("Bearer {}", key));
            let resp = tokio::time::timeout(MODEL_LIST_TIMEOUT, request.send())
                .await
                .map_err(|_| "model list timed out".to_string())?
                .map_err(|e| e.to_string())?;
            if !resp.status().is_success() {
                return Err(format!("model list failed: {}", resp.status()));
            }
            let bytes = resp.bytes().await.map_err(|e| e.to_string())?;
            if bytes.len() > MAX_RESPONSE_BYTES {
                return Err("model list response was too large".into());
            }
            let v: serde_json::Value = serde_json::from_slice(&bytes).map_err(|e| e.to_string())?;
            let mut ids: Vec<String> = v["data"]
                .as_array()
                .map(|arr| {
                    arr.iter()
                        .filter_map(|m| m["id"].as_str().map(|s| s.to_string()))
                        .collect()
                })
                .unwrap_or_default();
            ids.sort();
            Ok(ids)
        }
        "claude" => Ok(vec![
            "claude-sonnet-5".into(),
            "claude-opus-4-8".into(),
            "claude-haiku-4-5-20251001".into(),
        ]),
        "minimax" => Ok(vec!["MiniMax-M3".into(), "MiniMax-M2".into()]),
        other => Err(format!("no model list for '{}'", other)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn curated_lists_match_original() {
        let http = reqwest::Client::new();
        assert_eq!(
            list_models(&http, "claude").await.expect("claude"),
            vec![
                "claude-sonnet-5",
                "claude-opus-4-8",
                "claude-haiku-4-5-20251001"
            ]
        );
        assert_eq!(
            list_models(&http, "minimax").await.expect("minimax"),
            vec!["MiniMax-M3", "MiniMax-M2"]
        );
        assert_eq!(
            list_models(&http, "bogus").await.expect_err("err"),
            "no model list for 'bogus'"
        );
    }
}
