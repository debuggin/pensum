//! Unified configuration system.
//!
//! Consolidates configuration from three tiers with field-by-field YAML merging:
//! 1. **Defaults** - Embedded at build time from `./config/`
//! 2. **Project** - `$CWD/pensum/` (with `.pensum/` backward compat)
//! 3. **User** - `~/.pensum/` and environment variables
//!
//! ## Merge Strategy
//! - YAML files (`config.yaml`, `prompts.yaml`): Deep merge field-by-field
//! - Other files (skills, templates): First-found-wins from highest tier
//!
//! ## Environment Variables
//! - `PENSUM_CONFIG_PATH` - Explicit config file (overrides all)
//! - `PENSUM_DB_PATH` - Database path
//! - `PENSUM_MEDIA_DIR` - Media directory
//! - `PENSUM_LOG_DIR` - Log directory
//! - `PENSUM_SKILLS_DIR` - Skills directory
//! - `PENSUM_USER_DIR` - User config dir (default: `~/.pensum`)
//! - `PENSUM_PROJECT_DIR` - Project config dir (default: `./pensum`)

pub mod embedded;
mod files;
mod loader;
mod merge;
mod types;
pub mod watcher;
pub mod workflows;

pub use files::{FileSource, ResolvedFile};
pub use loader::{ConfigLoader, ConfigPaths, ConfigTier};
pub use merge::deep_merge;
pub use types::*;
// AppConfig is re-exported via the glob above.
