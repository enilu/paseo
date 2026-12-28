//! Diagnostic entry point for validating the installed application without UI automation.
use anyhow::{Context, Result, ensure};
use paseo_native_client::{ConnectionConfig, start};
use paseo_native_protocol::{json, text};
use std::{path::PathBuf, sync::Arc};

pub fn requested() -> bool {
    std::env::args().any(|s| s == "--verify-docx" || s == "--verification-workspaces")
}
pub fn run(runtime: Arc<tokio::runtime::Runtime>) -> Result<()> {
    let args = std::env::args().collect::<Vec<_>>();
    let get = |flag: &str| {
        args.iter()
            .position(|s| s == flag)
            .and_then(|i| args.get(i + 1))
            .cloned()
    };
    let output = PathBuf::from(get("--verify-output").context("--verify-output is required")?);
    ensure!(
        output.is_absolute(),
        "Verification output must be an absolute path"
    );
    if let Some(parent) = output.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let result: Result<_> = runtime.block_on(async {
        let settings = crate::config::Settings::load()?;
        let override_endpoint = get("--endpoint");
        let endpoint = override_endpoint
            .clone()
            .unwrap_or_else(|| settings.endpoint.clone());
        // Use the application's credential provider in place; never export credentials.
        let password = if override_endpoint.is_some() {
            std::env::var("PASEO_NATIVE_PASSWORD").unwrap_or_default()
        } else {
            settings.password()?
        };
        let worker = start(
            &runtime.handle().clone(),
            ConnectionConfig {
                endpoint,
                password,
                client_id: uuid::Uuid::new_v4().to_string(),
                active_agent: String::new(),
                open_tabs: Vec::new(),
                cache_dir: None,
            },
        );
        let state = paseo_native_client::verification::ready(&worker).await?;
        if args.iter().any(|s| s == "--verification-workspaces") {
            let workspaces = state
                .workspaces
                .iter()
                .map(|w| json!({"id":w["id"],"name":w["name"],"project":w["projectDisplayName"]}))
                .collect::<Vec<_>>();
            let current = settings.host().active_agent;
            let current_workspace = state
                .agents
                .iter()
                .find(|a| text(a, "id") == current)
                .map(|a| a["workspaceId"].clone());
            return Ok(json!({"workspaces":workspaces,"currentWorkspace":current_workspace}));
        }
        let workspace = get("--verify-workspace").context("--verify-workspace is required")?;
        let manifest =
            PathBuf::from(get("--verify-docx").context("--verify-docx manifest is required")?);
        paseo_native_client::verification::run_docx(
            &worker,
            &workspace,
            &manifest,
            "codex",
            &get("--verify-model").unwrap_or_default(),
        )
        .await
    });
    let report = match &result {
        Ok(value) => json!({"version":env!("CARGO_PKG_VERSION"),"success":true,"result":value}),
        Err(error) => {
            json!({"version":env!("CARGO_PKG_VERSION"),"success":false,"error":error.to_string()})
        }
    };
    std::fs::write(output, serde_json::to_vec_pretty(&report)?)?;
    result.map(|_| ())
}
