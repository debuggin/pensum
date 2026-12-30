//! The Pensum server: speaks MCP over HTTP to everyone who has a token.

mod health;

use anyhow::{Context, Result, bail};
use axum::Router;
use axum::body::{Body, to_bytes};
use axum::extract::{Request, State};
use axum::http::header::{AUTHORIZATION, WWW_AUTHENTICATE};
use axum::http::{HeaderMap, Method, StatusCode, request};
use axum::response::{IntoResponse, Response};
use pensum::author::Notes;
use pensum::config::Config;
use pensum::embed::Embedder;
use pensum::error::no_answer;
use pensum::meaning::Meaning;
use pensum::store::Store;
use pensum::tools::{Access, INSTRUCTIONS, ToolHandler};
use rmcp::model::{
    CallToolRequestParams, CallToolResponse, CallToolResult, ContentBlock, Implementation,
    ListToolsResult, PaginatedRequestParams, ServerCapabilities, ServerConfig, Tool,
};
use rmcp::service::RequestContext;
use rmcp::transport::streamable_http_server::session::never::NeverSessionManager;
use rmcp::transport::streamable_http_server::{StreamableHttpServerConfig, StreamableHttpService};
use rmcp::{ErrorData, RoleServer, ServerHandler};
use serde_json::Value;
use std::sync::Arc;
use subtle::ConstantTimeEq;
use tokio::net::TcpListener;
use tracing::{Level, info, warn};
use tracing_subscriber::filter::Targets;
use tracing_subscriber::prelude::*;

/// The environment variables with the two tokens: who has the first may do everything, who has the second only read.
const TOKEN_VAR: &str = "PENSUM_TOKEN";
const READ_ONLY_TOKEN_VAR: &str = "PENSUM_READ_ONLY_TOKEN";

/// The server as a caller with this access sees it.
#[derive(Clone)]
struct PensumServer {
    tools: Arc<ToolHandler>,
    notes: Notes,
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
        let none = HeaderMap::new();
        let caller = self
            .notes
            .caller(headers.unwrap_or(&none), &context.meta)
            .await;
        let called = self.tools.call(self.access, caller, &request.name, args);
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
                warn!(tool = %request.name, error = %e, "Tool call without an answer");
                no_answer(&e)?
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
    fn new(
        token_var: &str,
        tools: &Arc<ToolHandler>,
        notes: &Notes,
        access: Access,
    ) -> Result<Self> {
        let token = std::env::var(token_var).with_context(|| token_var.to_string())?;
        if token.is_empty() {
            bail!("{token_var} is empty");
        }
        let server = PensumServer {
            tools: tools.clone(),
            notes: notes.clone(),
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

/// The longest note of a hook that is read. It has the arguments of the call in it, and a call may have 4 MB.
const LONGEST_NOTE: usize = 8 * 1024 * 1024;

struct App {
    doors: [Door; 2],
    notes: Notes,
}

async fn answer(State(app): State<Arc<App>>, request: Request) -> Response {
    let Some(door) = app
        .doors
        .iter()
        .find(|door| door.opens_to(request.headers()))
    else {
        return (StatusCode::UNAUTHORIZED, [(WWW_AUTHENTICATE, "Bearer")]).into_response();
    };
    match (request.method(), request.uri().path()) {
        (_, "/mcp") => door.service.handle(request).await.map(Body::new),
        (&Method::POST, "/caller") => told(&app.notes, request.into_body()).await,
        _ => StatusCode::NOT_FOUND.into_response(),
    }
}

/// Takes the note of a hook, which says who is about to call.
async fn told(notes: &Notes, body: Body) -> Response {
    let kept = match to_bytes(body, LONGEST_NOTE).await {
        Ok(body) => notes.keep(&body),
        Err(e) => Err(e.into()),
    };
    match kept {
        Ok(()) => StatusCode::NO_CONTENT.into_response(),
        Err(e) => {
            warn!(error = format!("{e:#}"), "Note refused");
            (StatusCode::BAD_REQUEST, format!("{e:#}")).into_response()
        }
    }
}

fn main() -> Result<()> {
    let config = Config::load()?;
    if std::env::args_os().nth(1).as_deref() == Some("health".as_ref()) {
        return health::check(config.listen).map_err(anyhow::Error::msg);
    }
    run(Arc::new(config))
}

#[tokio::main]
async fn run(config: Arc<Config>) -> Result<()> {
    // The library behind the protocol tells of every request; here only what went wrong in it counts.
    let wanted = Targets::new()
        .with_default(Level::INFO)
        .with_target("rmcp", Level::WARN);
    tracing_subscriber::registry()
        .with(tracing_subscriber::fmt::layer().with_ansi(false))
        .with(wanted)
        .init();

    // First of all, so that a wish to stop also counts while the model loads.
    let stop = told_to_stop().context("the signal to stop")?;
    let listen = config.listen;
    let listener = TcpListener::bind(listen)
        .await
        .with_context(|| format!("address {listen}"))?;
    let mut problem = "store unavailable";
    let (app, store) = match prepare(&config, &mut problem).await {
        Ok(ready) => ready,
        Err(error) => {
            warn!("{problem}: {error:#}");
            health::failed(listener, problem, stop).await;
            return Err(error);
        }
    };
    info!(
        "Pensum {} serves the store {} on http://{listen}/mcp",
        env!("CARGO_PKG_VERSION"),
        config.db_path.display()
    );
    let routes = Router::new()
        .fallback(answer)
        .with_state(Arc::new(app))
        .merge(health::routes(None));
    axum::serve(listener, routes)
        .with_graceful_shutdown(stop)
        .await?;
    store.close().await.context("closing the store")?;
    info!("Pensum stopped");
    Ok(())
}

async fn prepare(config: &Arc<Config>, problem: &mut &'static str) -> Result<(App, Store)> {
    let db_path = &config.db_path;
    if let Some(folder) = db_path.parent() {
        std::fs::create_dir_all(folder)
            .with_context(|| format!("folder for the store: {}", folder.display()))?;
    }
    let store =
        Store::open(db_path, config).with_context(|| format!("store {}", db_path.display()))?;
    *problem = "model unavailable";
    let embedder = Embedder::load(&config.model).await.context("model")?;
    *problem = "search index unavailable";
    let meaning = Meaning::start(&store, embedder).await?;
    let tools = Arc::new(ToolHandler::new(store.clone(), meaning, config));
    *problem = "server credentials unavailable";
    let notes = Notes::new();
    let doors = [
        Door::new(TOKEN_VAR, &tools, &notes, Access::Write)?,
        Door::new(READ_ONLY_TOKEN_VAR, &tools, &notes, Access::Read)?,
    ];
    if doors[0].token == doors[1].token {
        bail!("{TOKEN_VAR} and {READ_ONLY_TOKEN_VAR} are the same");
    }

    Ok((App { doors, notes }, store))
}

/// What ends when the server is asked to stop. What is under way is then still answered. The first process of a container
/// gets only the signals it listens for.
#[cfg(unix)]
fn told_to_stop() -> std::io::Result<impl Future<Output = ()>> {
    use tokio::signal::unix::{SignalKind, signal};
    let mut terminate = signal(SignalKind::terminate())?;
    let mut ctrl_c = signal(SignalKind::interrupt())?;
    Ok(async move {
        tokio::select! {
            _ = terminate.recv() => {}
            _ = ctrl_c.recv() => {}
        }
    })
}

#[cfg(windows)]
fn told_to_stop() -> std::io::Result<impl Future<Output = ()>> {
    use tokio::signal::windows;
    let (mut ctrl_c, mut ctrl_break) = (windows::ctrl_c()?, windows::ctrl_break()?);
    let (mut close, mut shutdown) = (windows::ctrl_close()?, windows::ctrl_shutdown()?);
    Ok(async move {
        tokio::select! {
            _ = ctrl_c.recv() => {}
            _ = ctrl_break.recv() => {}
            _ = close.recv() => {}
            _ = shutdown.recv() => {}
        }
    })
}
