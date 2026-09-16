// Construction of the managed services: store actor, provider set, ambient
// environment, run service, shared HTTP client. Built once in setup().

use crate::events::TauriSink;
use fusion_core::run::RunService;
use fusion_providers::{ProviderSet, RealEnvironment};
use fusion_store::StoreHandle;
use std::path::Path;
use std::sync::Arc;
use tauri::AppHandle;

pub struct AppState {
    pub store: StoreHandle,
    pub runs: Arc<RunService>,
    pub http: reqwest::Client,
}

impl AppState {
    pub fn build(app: AppHandle, data_dir: &Path) -> Result<AppState, String> {
        let store = StoreHandle::open(data_dir)?;
        let http = reqwest::Client::builder()
            .connect_timeout(std::time::Duration::from_secs(20))
            // Overall cap on any single request so a stalled provider cannot
            // hold a run open forever; streaming transports additionally
            // enforce a per-chunk idle timeout.
            .timeout(std::time::Duration::from_secs(300))
            .build()
            .map_err(|e| format!("http client: {}", e))?;
        let runs = RunService::new(
            Arc::new(store.clone()),
            Arc::new(ProviderSet::new(http.clone())),
            Arc::new(RealEnvironment),
            Arc::new(TauriSink(app)),
        );
        Ok(AppState { store, runs, http })
    }
}
