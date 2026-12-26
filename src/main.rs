//! Pensum Server
//!
//! A Rust MCP server providing atomic, token-efficient task management
//! for multi-agent coordination.

use anyhow::Result;
use arc_swap::ArcSwap;
use pensum::config::{
    AppConfig, Config, ConfigLoader, PhasesConfig, Prompts, ServerPaths, StatesConfig,
    watcher::{WatchPaths, WatcherConfig, start_config_watcher},
    workflows::WorkflowsConfig,
};
use pensum::db::Database;
use pensum::error::ToolError;
use pensum::format::OutputFormat;
use pensum::tools::ToolHandler;
use rmcp::{
    ErrorData, RoleServer, ServerHandler, ServiceExt,
    model::{
        CallToolRequestParams, CallToolResult, Content, InitializeResult, ListToolsResult,
        PaginatedRequestParams, ServerCapabilities,
    },
    service::RequestContext,
    transport::io::stdio,
};
use serde_json::{Value, json};
use std::sync::Arc;
use tracing::{Level, debug, info, warn};
use tracing_subscriber::FmtSubscriber;

/// MCP server handler.
///
/// Uses `ArcSwap` for `tool_handler` and `resource_handler` so that the config
/// file watcher can atomically swap in rebuilt handlers when config files change
/// on disk, without restarting the server.
#[derive(Clone)]
struct PensumServer {
    tool_handler: Arc<ArcSwap<ToolHandler>>,
    prompts: Arc<ArcSwap<Prompts>>,
}

impl PensumServer {
    #[allow(clippy::too_many_arguments)]
    fn new(
        db: Arc<Database>,
        media_dir: std::path::PathBuf,
        server_paths: Arc<ServerPaths>,
        prompts: Arc<Prompts>,
        app_config: AppConfig,
        default_format: OutputFormat,
        default_page_size: i32,
        path_mapper: Arc<pensum::paths::PathMapper>,
    ) -> Self {
        let tool_handler = Arc::new(ToolHandler::new(
            db,
            media_dir,
            server_paths,
            Arc::clone(&prompts),
            app_config,
            default_format,
            default_page_size,
            path_mapper,
        ));
        Self {
            tool_handler: Arc::new(ArcSwap::from(tool_handler)),
            prompts: Arc::new(ArcSwap::from(prompts)),
        }
    }
}

/// Default server instructions when no prompts.yaml is present.
const DEFAULT_INSTRUCTIONS: &str = "\
Tasks for multi-agent coordination. Start: connect() \u{2192} list_tasks(ready=true) \u{2192} claim() \u{2192} work \u{2192} update(state=\"completed\").
";

impl ServerHandler for PensumServer {
    fn get_info(&self) -> InitializeResult {
        let prompts = self.prompts.load();
        let instructions = prompts
            .instructions
            .clone()
            .unwrap_or_else(|| DEFAULT_INSTRUCTIONS.to_string());

        InitializeResult {
            protocol_version: Default::default(),
            server_info: rmcp::model::Implementation {
                name: "pensum".into(),
                version: env!("CARGO_PKG_VERSION").into(),
                ..Default::default()
            },
            capabilities: ServerCapabilities {
                tools: Some(rmcp::model::ToolsCapability::default()),
                ..Default::default()
            },
            instructions: Some(instructions),
        }
    }

    async fn list_tools(
        &self,
        _request: Option<PaginatedRequestParams>,
        _context: RequestContext<RoleServer>,
    ) -> std::result::Result<ListToolsResult, ErrorData> {
        let handler = self.tool_handler.load();
        Ok(ListToolsResult {
            tools: handler.get_tools(),
            next_cursor: None,
            meta: None,
        })
    }

    async fn call_tool(
        &self,
        request: CallToolRequestParams,
        _context: RequestContext<RoleServer>,
    ) -> std::result::Result<CallToolResult, ErrorData> {
        let tool_name = request.name.clone();
        let start = std::time::Instant::now();

        let handler = self.tool_handler.load();
        let args = Value::Object(request.arguments.unwrap_or_default());
        match handler.call_tool(&tool_name, args).await {
            Ok(result) => {
                let elapsed = start.elapsed();
                debug!(tool = %tool_name, duration_ms = elapsed.as_millis() as u64, "Tool call succeeded");

                Ok(CallToolResult {
                    content: vec![Content::text(result.into_string())],
                    is_error: None,
                    meta: None,
                    structured_content: None,
                })
            }
            Err(e) => {
                let elapsed = start.elapsed();
                // Try to downcast to ToolError for structured response
                let error_json = match e.downcast::<ToolError>() {
                    Ok(tool_err) => {
                        warn!(
                            tool = %tool_name,
                            error_code = ?tool_err.code,
                            error_message = %tool_err.message,
                            duration_ms = elapsed.as_millis() as u64,
                            "Tool call failed"
                        );
                        serde_json::to_string(&tool_err).unwrap_or_else(|_| {
                            json!({ "error": tool_err.to_string() }).to_string()
                        })
                    }
                    Err(e) => {
                        warn!(
                            tool = %tool_name,
                            error = %e,
                            duration_ms = elapsed.as_millis() as u64,
                            "Tool call failed with internal error"
                        );
                        json!({
                            "code": "INTERNAL_ERROR",
                            "message": e.to_string()
                        })
                        .to_string()
                    }
                };
                Ok(CallToolResult {
                    content: vec![Content::text(error_json)],
                    is_error: Some(true),
                    meta: None,
                    structured_content: None,
                })
            }
        }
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

    let loader = ConfigLoader::load()?;
    let config_path_used = loader
        .config_path()
        .map(|p| p.to_string_lossy().to_string());
    let prompts = loader.load_prompts();
    let workflows = load_workflows_with_cache(&loader);
    run_server(loader.into_config(), prompts, workflows, config_path_used).await
}

/// Load workflows config and pre-load named workflow configs into cache.
/// If default_workflow is configured, that workflow becomes the base config.
fn load_workflows_with_cache(loader: &ConfigLoader) -> WorkflowsConfig {
    let default_workflow_name = loader.config().server.default_workflow.clone();

    // If a default workflow is configured, load it as the base
    let mut workflows = if let Some(ref name) = default_workflow_name {
        match loader.load_workflow_by_name(name) {
            Ok(workflow_config) => {
                info!("Using '{}' as default workflow", name);
                workflow_config
            }
            Err(e) => {
                tracing::warn!(
                    "Failed to load default workflow '{}': {}. Using built-in defaults.",
                    name,
                    e
                );
                loader.load_workflows()
            }
        }
    } else {
        loader.load_workflows()
    };

    // List all available named workflows and load them into cache
    let workflow_names = loader.list_workflows();

    for name in workflow_names {
        match loader.load_workflow_by_name(&name) {
            Ok(workflow_config) => {
                info!("Loaded workflow '{}' for per-worker selection", name);
                workflows
                    .named_workflows
                    .insert(name, Arc::new(workflow_config));
            }
            Err(e) => {
                tracing::warn!("Failed to load workflow '{}': {}", name, e);
            }
        }
    }

    // If default workflow was set, store the key for lookup
    if let Some(ref name) = default_workflow_name
        && workflows.named_workflows.contains_key(name)
    {
        workflows.default_workflow_key = Some(name.clone());
    }

    if !workflows.named_workflows.is_empty() {
        info!(
            "Workflow cache: {} named workflows available",
            workflows.named_workflows.len()
        );
    }

    // Load overlay configs (raw deltas, not merged with defaults)
    let overlay_names = loader.list_overlays();
    for name in overlay_names {
        match loader.load_overlay_by_name(&name) {
            Ok(config) => {
                info!(
                    "Loaded overlay '{}' for composable workflow extension",
                    name
                );
                workflows.named_overlays.insert(name, Arc::new(config));
            }
            Err(e) => {
                warn!("Failed to load overlay '{}': {}", name, e);
            }
        }
    }

    if !workflows.named_overlays.is_empty() {
        info!(
            "Overlay cache: {} named overlays available",
            workflows.named_overlays.len()
        );
    }

    workflows
}

/// Rebuild config from disk using a fresh ConfigLoader, then rebuild the
/// ToolHandler and swap them into the server atomically.
///
/// Immutable state (db, server_paths, path_mapper, level_filter, media/skills dirs)
/// is carried over from the original server construction since those are not
/// expected to change via config file edits.
fn reload_config(server: &PensumServer, reload_ctx: &ReloadContext) {
    info!("Reloading configuration from disk...");

    // Re-load configuration from disk using a fresh ConfigLoader
    let loader = match ConfigLoader::load() {
        Ok(loader) => loader,
        Err(e) => {
            warn!(
                "Config reload failed during load: {}. Keeping current config.",
                e
            );
            return;
        }
    };

    // Reload prompts
    let prompts = loader.load_prompts();

    // Reload workflows with cache
    let workflows = load_workflows_with_cache(&loader);

    // Re-derive states and phases from the new workflows
    let states_config: StatesConfig = (&workflows).into();
    let phases_config: PhasesConfig = (&workflows).into();

    // Validate
    if let Err(e) = states_config.validate() {
        warn!(
            "Config reload failed validation (states): {}. Keeping current config.",
            e
        );
        return;
    }

    // Re-load the base config for dependencies, auto_advance, etc.
    let new_config = loader.into_config();
    if let Err(e) = new_config.dependencies.validate() {
        warn!(
            "Config reload failed validation (dependencies): {}. Keeping current config.",
            e
        );
        return;
    }

    // Wrap in Arc and build consolidated AppConfig
    let prompts = Arc::new(prompts);
    let workflows = Arc::new(workflows);
    let states_config = Arc::new(states_config);
    let phases_config = Arc::new(phases_config);
    let deps_config = Arc::new(new_config.dependencies.clone());
    let auto_advance = Arc::new(new_config.auto_advance.clone());
    let attachments_config = Arc::new(new_config.attachments.clone());
    let mut tags_config = new_config.tags.clone();
    tags_config.register_workflow_tags(&workflows.all_role_tags());
    let tags_config = Arc::new(tags_config);
    let ids_config = Arc::new(new_config.ids.clone());

    let feedback_config = Arc::new(new_config.feedback.clone());
    let app_config = AppConfig::new(
        Arc::clone(&states_config),
        Arc::clone(&phases_config),
        Arc::clone(&deps_config),
        Arc::clone(&auto_advance),
        Arc::clone(&attachments_config),
        Arc::clone(&tags_config),
        ids_config,
        Arc::clone(&workflows),
        feedback_config,
    );

    // Build new ToolHandler
    let new_tool_handler = Arc::new(ToolHandler::new(
        Arc::clone(&reload_ctx.db),
        reload_ctx.media_dir.clone(),
        Arc::clone(&reload_ctx.server_paths),
        Arc::clone(&prompts),
        app_config,
        reload_ctx.default_format,
        reload_ctx.default_page_size,
        Arc::clone(&reload_ctx.path_mapper),
    ));

    // Atomically swap in the new handlers
    server.tool_handler.store(new_tool_handler);
    server.prompts.store(prompts);

    info!("Configuration reloaded successfully");
}

/// Immutable context needed by the reload path -- values that do not change
/// when config files are edited on disk.
#[derive(Clone)]
struct ReloadContext {
    db: Arc<Database>,
    media_dir: std::path::PathBuf,
    server_paths: Arc<ServerPaths>,
    path_mapper: Arc<pensum::paths::PathMapper>,
    default_format: OutputFormat,
    default_page_size: i32,
}

/// Run the MCP server
async fn run_server(
    config: Config,
    prompts: Prompts,
    workflows: WorkflowsConfig,
    config_path_used: Option<String>,
) -> Result<()> {
    // Ensure directories exist
    config.ensure_db_dir()?;
    config.ensure_media_dir()?;
    config.ensure_log_dir()?;

    // Derive states and phases config from workflows
    let states_config: StatesConfig = (&workflows).into();
    let phases_config: PhasesConfig = (&workflows).into();

    // Validate configuration
    states_config.validate()?;
    config.dependencies.validate()?;

    // Wrap in Arc
    let prompts = Arc::new(prompts);
    let workflows = Arc::new(workflows);
    let states_config = Arc::new(states_config);
    let phases_config = Arc::new(phases_config);

    info!("Starting Pensum Server v{}", env!("CARGO_PKG_VERSION"));
    info!("Database: {:?}", config.server.db_path);
    info!("Media dir: {:?}", config.server.media_dir);
    info!("Log dir: {:?}", config.server.log_dir);
    // Open database
    let db = Database::open(&config.server.db_path)?;

    // Cleanup stale workers from previous sessions that may have crashed
    let disconnect_status = states_config.disconnect_state.clone();
    match db.cleanup_stale_workers(300, &disconnect_status) {
        Ok(summary) if summary.workers_evicted > 0 => {
            info!(
                "Startup cleanup: evicted {} stale worker(s): {} (released {} task(s), {} file(s))",
                summary.workers_evicted,
                summary.evicted_worker_ids.join(", "),
                summary.tasks_released,
                summary.files_released
            );
        }
        Ok(_) => {
            debug!("Startup cleanup: no stale workers found");
        }
        Err(e) => {
            warn!("Startup cleanup failed: {}", e);
        }
    }

    let db = Arc::new(db);

    info!("Database initialized successfully");

    // Create server paths for connect response
    let server_paths = Arc::new(ServerPaths {
        db_path: config.server.db_path.clone(),
        media_dir: config.server.media_dir.clone(),
        log_dir: config.server.log_dir.clone(),
        config_path: config_path_used.map(std::path::PathBuf::from),
    });

    // Create server handler -- build consolidated AppConfig
    let deps_config = Arc::new(config.dependencies.clone());
    let auto_advance = Arc::new(config.auto_advance.clone());
    let attachments_config = Arc::new(config.attachments.clone());
    let mut tags_config = config.tags.clone();
    tags_config.register_workflow_tags(&workflows.all_role_tags());
    let tags_config = Arc::new(tags_config);
    let ids_config = Arc::new(config.ids.clone());
    let feedback_config = Arc::new(config.feedback.clone());

    let app_config = AppConfig::new(
        Arc::clone(&states_config),
        Arc::clone(&phases_config),
        deps_config,
        auto_advance,
        attachments_config,
        tags_config,
        ids_config,
        Arc::clone(&workflows),
        feedback_config,
    );

    // Create path mapper from config
    let path_mapper = Arc::new(
        pensum::paths::PathMapper::from_config(&config.paths, Some(&config))
            .map_err(|e| anyhow::anyhow!("Failed to create path mapper from config: {}", e))?,
    );

    let server = PensumServer::new(
        Arc::clone(&db),
        config.server.media_dir.clone(),
        Arc::clone(&server_paths),
        prompts,
        app_config,
        config.server.default_format,
        config.server.default_page_size,
        Arc::clone(&path_mapper),
    );

    // Build the reload context with immutable state needed for config hot-reload
    let reload_ctx = ReloadContext {
        db: Arc::clone(&db),
        media_dir: config.server.media_dir.clone(),
        server_paths: Arc::clone(&server_paths),
        path_mapper,
        default_format: config.server.default_format,
        default_page_size: config.server.default_page_size,
    };

    // Start config file watcher for hot-reload
    start_config_file_watcher(&server, reload_ctx, &config);

    // Run the stdio server
    info!("Server ready, listening on stdio");
    let transport = stdio();
    let service = server.serve(transport).await?;
    service.waiting().await?;

    Ok(())
}

/// Start the config file watcher and spawn a background task that listens for
/// change events and triggers a config reload.
///
/// The watcher monitors:
/// - `config.yaml` and `prompts.yaml` in the project config directory
/// - `workflow-*.yaml` files in the project config directory
/// - The skills directory for added/modified/removed skill files
///
/// If the watcher fails to start (e.g., because the directories don't exist),
/// the server continues without hot-reload and a warning is logged.
fn start_config_file_watcher(server: &PensumServer, reload_ctx: ReloadContext, config: &Config) {
    // Determine the config directory to watch.
    // Prefer the project's pensum/ directory; fall back to .pensum/.
    let config_dir = if std::path::Path::new("pensum").exists() {
        Some(std::path::PathBuf::from("pensum"))
    } else if std::path::Path::new(".pensum").exists() {
        Some(std::path::PathBuf::from(".pensum"))
    } else {
        None
    };

    let skills_dir = if config.server.skills_dir.exists() {
        Some(config.server.skills_dir.clone())
    } else {
        None
    };

    // If there is nothing to watch, skip.
    if config_dir.is_none() && skills_dir.is_none() {
        info!("No config or skills directory found to watch; hot-reload disabled");
        return;
    }

    // Install dir: the config/ directory with built-in workflows and overlays
    let install_dir = if std::path::Path::new("config").exists() {
        Some(std::path::PathBuf::from("config"))
    } else {
        None
    };

    // User dir: ~/.pensum (if it exists)
    let user_dir = dirs::home_dir()
        .map(|h| h.join(".pensum"))
        .filter(|p| p.exists());

    let watch_paths = WatchPaths {
        config_dir,
        install_dir,
        user_dir,
        skills_dir,
    };

    let watcher_config = WatcherConfig::default();

    match start_config_watcher(watch_paths, watcher_config) {
        Ok(mut handle) => {
            info!("Config file watcher started for hot-reload");

            // Clone the server reference for the background task
            let server = server.clone();

            tokio::spawn(async move {
                loop {
                    match handle.wait_for_change().await {
                        Some(event) => {
                            if event.requires_reload() {
                                info!("Config change detected: {:?}", event);
                                reload_config(&server, &reload_ctx);
                            }
                        }
                        None => {
                            // Sender dropped -- watcher stopped
                            info!("Config file watcher stopped");
                            break;
                        }
                    }
                }
            });
        }
        Err(e) => {
            warn!(
                "Failed to start config file watcher: {}. \
                 Server will continue without hot-reload.",
                e
            );
        }
    }
}
