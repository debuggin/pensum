//! The Pensum server: speaks MCP over HTTP to everyone who has a token.

use anyhow::{Context, Result, bail};
use axum::Router;
use axum::body::Body;
use axum::extract::{Request, State};
use axum::http::header::{AUTHORIZATION, WWW_AUTHENTICATE};
use axum::http::{HeaderMap, StatusCode, request};
use axum::response::{IntoResponse, Response};
use pensum::author;
use pensum::config::Config;
use pensum::error::ToolError;
use pensum::store::Store;
use pensum::tools::{Access, ToolHandler};
use rmcp::model::{
    CallToolRequestParams, CallToolResponse, CallToolResult, ContentBlock, Implementation,
    ListToolsResult, PaginatedRequestParams, ServerCapabilities, ServerConfig, Tool,
};
use rmcp::service::RequestContext;
use rmcp::transport::streamable_http_server::session::never::NeverSessionManager;
use rmcp::transport::streamable_http_server::{StreamableHttpServerConfig, StreamableHttpService};
use rmcp::{ErrorData, RoleServer, ServerHandler};
use serde_json::{Value, json};
use std::sync::Arc;
use subtle::ConstantTimeEq;
use tokio::net::TcpListener;
use tracing::{Level, info, warn};
use tracing_subscriber::filter::Targets;
use tracing_subscriber::prelude::*;

const INSTRUCTIONS: &str = "\
Pensum keeps the work of a project and the links in it. list(ready=true) shows what can start, the first one first. \
claim(id) takes an item and returns all there is to know about it; comment() says what you find or ask; update() \
changes it and finishes it. create() makes a new one. A call that is refused says what is missing.";

/// The environment variables with the two tokens: who has the first may do everything, who has the second only read.
const TOKEN_VAR: &str = "PENSUM_TOKEN";
const READ_ONLY_TOKEN_VAR: &str = "PENSUM_READ_ONLY_TOKEN";

/// The server as a caller with this access sees it.
#[derive(Clone)]
struct PensumServer {
    tools: Arc<ToolHandler>,
    access: Access,
}

impl ServerHandler for PensumServer {
    fn get_info(&self) -> ServerConfig {
        ServerConfig::new(ServerCapabilities::builder().enable_tools().build())
            .with_server_info(Implementation::new("pensum", env!("CARGO_PKG_VERSION")))
            .with_instructions(INSTRUCTIONS)
    }

    async fn list_tools(
        &self,
        _request: Option<PaginatedRequestParams>,
        _context: RequestContext<RoleServer>,
    ) -> Result<ListToolsResult, ErrorData> {
        Ok(ListToolsResult::with_all_items(
            self.tools.tools(self.access),
        ))
    }

    fn get_tool(&self, name: &str) -> Option<Tool> {
        self.tools
            .tools(self.access)
            .into_iter()
            .find(|tool| tool.name == name)
    }

    async fn call_tool(
        &self,
        request: CallToolRequestParams,
        context: RequestContext<RoleServer>,
    ) -> Result<CallToolResponse, ErrorData> {
        let args = Value::Object(request.arguments.unwrap_or_default());
        let headers = context
            .extensions
            .get::<request::Parts>()
            .map(|parts| &parts.headers);
        let author = author::from_headers(headers.unwrap_or(&HeaderMap::new()));
        let called = self.tools.call(self.access, author, &request.name, args);
        let called = tokio::select! {
            called = called => called,
            // The caller is gone. A change that was handed in is still made; a question ends.
            () = context.ct.cancelled(), if self.tools.only_reads(&request.name) => {
                return Err(ErrorData::internal_error("the caller is gone", None));
            }
        };
        let result = match called {
            Ok(answer) => CallToolResult::success(vec![ContentBlock::text(answer)]),
            Err(e) => {
                warn!(tool = %request.name, error = %e, "Tool call refused");
                let answer = match e.downcast::<ToolError>() {
                    Ok(e) => json!(e),
                    Err(e) => json!({ "code": "INTERNAL_ERROR", "message": format!("{e:#}") }),
                };
                CallToolResult::error(vec![ContentBlock::text(format!("{answer:#}"))])
            }
        };
        Ok(result.into())
    }
}

/// One way in: a token, and what is behind it. Every request stands for itself, so a restart of the server cuts off
/// only what is under way.
struct Door {
    token: String,
    service: StreamableHttpService<PensumServer, NeverSessionManager>,
}

impl Door {
    fn new(token_var: &str, tools: &Arc<ToolHandler>, access: Access) -> Result<Self> {
        let token = std::env::var(token_var).with_context(|| token_var.to_string())?;
        if token.is_empty() {
            bail!("{token_var} is empty");
        }
        let server = PensumServer {
            tools: tools.clone(),
            access,
        };
        let mut config = StreamableHttpServerConfig::default();
        config.legacy_session_mode = false;
        config.json_response = true;
        let service =
            StreamableHttpService::new(move || Ok(server.clone()), Arc::default(), config);
        Ok(Self { token, service })
    }

    fn opens_to(&self, headers: &HeaderMap) -> bool {
        headers
            .get(AUTHORIZATION)
            .and_then(|value| value.as_bytes().strip_prefix(b"Bearer "))
            .is_some_and(|token| token.ct_eq(self.token.as_bytes()).into())
    }
}

async fn answer(State(doors): State<Arc<[Door; 2]>>, request: Request) -> Response {
    let Some(door) = doors.iter().find(|door| door.opens_to(request.headers())) else {
        return (StatusCode::UNAUTHORIZED, [(WWW_AUTHENTICATE, "Bearer")]).into_response();
    };
    if request.uri().path() != "/mcp" {
        return StatusCode::NOT_FOUND.into_response();
    }
    door.service.handle(request).await.map(Body::new)
}

#[tokio::main]
async fn main() -> Result<()> {
    // The library behind the protocol tells of every request; here only what went wrong in it counts.
    let wanted = Targets::new()
        .with_default(Level::INFO)
        .with_target("rmcp", Level::WARN);
    tracing_subscriber::registry()
        .with(tracing_subscriber::fmt::layer().with_ansi(false))
        .with(wanted)
        .init();

    let config = Arc::new(Config::load()?);
    let (listen, db_path) = (config.listen, config.db_path.clone());
    if let Some(folder) = db_path.parent() {
        std::fs::create_dir_all(folder)
            .with_context(|| format!("folder for the store: {}", folder.display()))?;
    }
    let store =
        Store::open(&db_path, &config).with_context(|| format!("store {}", db_path.display()))?;
    let tools = Arc::new(ToolHandler::new(store, &config));
    let doors = [
        Door::new(TOKEN_VAR, &tools, Access::Write)?,
        Door::new(READ_ONLY_TOKEN_VAR, &tools, Access::Read)?,
    ];
    if doors[0].token == doors[1].token {
        bail!("{TOKEN_VAR} and {READ_ONLY_TOKEN_VAR} are the same");
    }

    let listener = TcpListener::bind(listen)
        .await
        .with_context(|| format!("address {listen}"))?;
    info!(
        "Pensum {} serves the store {} on http://{listen}/mcp",
        env!("CARGO_PKG_VERSION"),
        db_path.display()
    );
    let app = Router::new().fallback(answer).with_state(Arc::new(doors));
    axum::serve(listener, app)
        .with_graceful_shutdown(told_to_stop())
        .await?;
    info!("Pensum stopped");
    Ok(())
}

/// Returns when the server is told to stop. What is under way is then still answered.
async fn told_to_stop() {
    #[cfg(unix)]
    {
        use tokio::signal::unix::{SignalKind, signal};
        let mut stop = signal(SignalKind::terminate()).expect("the signal can be waited for");
        tokio::select! {
            _ = stop.recv() => {}
            _ = tokio::signal::ctrl_c() => {}
        }
    }
    #[cfg(not(unix))]
    tokio::signal::ctrl_c()
        .await
        .expect("the signal can be waited for");
}
