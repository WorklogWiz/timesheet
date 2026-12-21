//! Domain services for the worklog application
//!
//! Services orchestrate business logic using repository traits and domain types.
//! They belong in the core because they implement domain rules and don't depend
//! on any infrastructure (no databases, no HTTP, no files).

pub mod issue;
pub mod sync;
pub mod user;
pub mod worklog;

// Re-export the services
pub use issue::IssueService;
pub use sync::SyncService;
pub use user::UserService;
pub use worklog::WorklogService;

use tokio::sync::{Mutex, MutexGuard};

/// Process-wide single-flight lock shared by `SyncService` operations and
/// `WorklogService` write paths (immediate uploads, timers, and local metadata
/// writes). Sharing one lock prevents concurrent draft uploads from creating
/// duplicate Jira worklogs and prevents refresh from overwriting a concurrent
/// local metadata edit with a stale snapshot.
static SERVICE_LOCK: Mutex<()> = Mutex::const_new(());

/// Acquire the shared in-process service lock.
pub(crate) async fn acquire_service_lock() -> MutexGuard<'static, ()> {
    SERVICE_LOCK.lock().await
}
