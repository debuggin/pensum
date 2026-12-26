//! The Pensum server: speaks MCP on standard input and output.

use anyhow::{Context, Result};
use pensum::config::Config;
use pensum::db::Database;
use pensum::error::ToolError;
use pensum::tools::ToolHandler;
use rmcp::{
    ErrorData, RoleServer, ServerHandler, ServiceExt,
    model::{
        CallToolRequestParams, CallToolResult, Content, Implementation, InitializeResult,
        ListToolsResult, PaginatedRequestParams, ServerCapabilities,
    },
    service::RequestContext,
    transport::io::stdio,
};
use serde_json::{Value, json};
use std::sync::Arc;
use tracing::{Level, info, warn};
use tracing_subscriber::FmtSubscriber;

const INSTRUCTIONS: &str = "\
Pensum keeps tasks and the links between them. Start with connect() and keep the worker_id it returns. Then \
list_tasks(ready=true) shows what can start, claim() takes a task, attach() keeps notes and results with it, and \
update(status=\"completed\") finishes it. disconnect() lets go of what you still hold.";

#[derive(Clone)]
struct PensumServer {
    tools: Arc<ToolHandler>,
}

impl ServerHandler for PensumServer {
    fn get_info(&self) -> InitializeResult {
        InitializeResult {
            server_info: Implementation {
                name: "pensum".into(),
                version: env!("CARGO_PKG_VERSION").into(),
                ..Default::default()
            },
            capabilities: ServerCapabilities::builder().enable_tools().build(),
            instructions: Some(INSTRUCTIONS.into()),
            ..Default::default()
        }
    }

    async fn list_tools(
        &self,
        _request: Option<PaginatedRequestParams>,
        _context: RequestContext<RoleServer>,
    ) -> std::result::Result<ListToolsResult, ErrorData> {
        Ok(ListToolsResult {
            tools: self.tools.tools(),
            next_cursor: None,
            meta: None,
        })
    }

    async fn call_tool(
        &self,
        request: CallToolRequestParams,
        _context: RequestContext<RoleServer>,
    ) -> std::result::Result<CallToolResult, ErrorData> {
        let args = Value::Object(request.arguments.unwrap_or_default());
        let (answer, failed) = match self.tools.call(&request.name, args) {
            Ok(answer) => (answer, false),
            Err(e) => {
                warn!(tool = %request.name, error = %e, "Tool call refused");
                let answer = match e.downcast::<ToolError>() {
                    Ok(e) => json!(e),
                    Err(e) => json!({ "code": "INTERNAL_ERROR", "message": format!("{e:#}") }),
                };
                (answer, true)
            }
        };
        Ok(CallToolResult {
            content: vec![Content::text(format!("{answer:#}"))],
            is_error: failed.then_some(true),
            meta: None,
            structured_content: None,
        })
    }
}

#[tokio::main]
async fn main() -> Result<()> {
    // Standard output carries the protocol, so the log goes to standard error.
    tracing::subscriber::set_global_default(
        FmtSubscriber::builder()
            .with_max_level(Level::INFO)
            .with_writer(std::io::stderr)
            .with_ansi(false)
            .finish(),
    )?;

    let config = Config::load()?;
    if let Some(folder) = config.db_path.parent() {
        std::fs::create_dir_all(folder)
            .with_context(|| format!("folder for the store: {}", folder.display()))?;
    }
    let db = Database::open(&config.db_path)
        .with_context(|| format!("store {}", config.db_path.display()))?;
    info!(
        "Pensum {} serves the store {}",
        env!("CARGO_PKG_VERSION"),
        config.db_path.display()
    );

    let server = PensumServer {
        tools: Arc::new(ToolHandler::new(db, config)),
    };
    server.serve(stdio()).await?.waiting().await?;
    Ok(())
}
