#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod models;
mod monitors;
mod services;
mod timesheet_integration;
mod window_ext;

use chrono::{DateTime, Utc};
use models::WorkSession;
use monitors::SystemMonitors;
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Instant;
use tauri::image::Image;
use tauri::menu::{IconMenuItem, Menu, MenuItem, PredefinedMenuItem};
use tauri::tray::{TrayIcon, TrayIconBuilder, TrayIconEvent};
use tauri::{AppHandle, Emitter, Listener, Manager, WindowEvent};
use timesheet_integration::TimesheetIntegration;

#[derive(Clone, serde::Serialize)]
struct TimerUpdatePayload {
    time: String,
    in_progress: bool,
}

// Last-known sync state, updated by background refresh/upload operations
#[derive(Default)]
struct SyncStatusState {
    last_success_at: Option<DateTime<Utc>>,
    last_error: Option<String>,
    syncing: bool,
}

#[derive(Clone, serde::Serialize, Default)]
struct SyncStatus {
    last_success_at: Option<DateTime<Utc>>,
    last_error: Option<String>,
    draft_count: usize,
    hidden_count: usize,
    syncing: bool,
}

#[derive(serde::Serialize)]
struct JiraProjectInfo {
    key: String,
    name: String,
}

#[derive(serde::Serialize)]
struct AppInfo {
    version: String,
    database_path: String,
    config_path: String,
}

// Simple timer state for UI updates
struct TimerState {
    start_time: Option<Instant>,
    start_date: Option<DateTime<Utc>>,
}

// Sleep wake state to track pending user response
struct SleepWakeState {
    awaiting_response: bool,
    sleep_duration: String,
    sleep_start_time: Option<DateTime<Utc>>,
    sleep_duration_seconds: i64,
}

impl SleepWakeState {
    fn new() -> Self {
        Self {
            awaiting_response: false,
            sleep_duration: String::new(),
            sleep_start_time: None,
            sleep_duration_seconds: 0,
        }
    }

    fn set_awaiting_response(
        &mut self,
        duration: String,
        start_time: DateTime<Utc>,
        duration_secs: i64,
    ) {
        self.awaiting_response = true;
        self.sleep_duration = duration;
        self.sleep_start_time = Some(start_time);
        self.sleep_duration_seconds = duration_secs;
    }

    fn clear(&mut self) {
        self.awaiting_response = false;
        self.sleep_duration.clear();
        self.sleep_start_time = None;
        self.sleep_duration_seconds = 0;
    }
}

impl TimerState {
    fn new() -> Self {
        Self {
            start_time: None,
            start_date: None,
        }
    }

    fn start(&mut self) {
        self.start_time = Some(Instant::now());
        self.start_date = Some(Utc::now());
    }

    fn restore_from(&mut self, start_date: DateTime<Utc>) {
        // Calculate how much time has elapsed since the original start
        let elapsed = Utc::now().signed_duration_since(start_date);
        let elapsed_secs = u64::try_from(elapsed.num_seconds().max(0)).unwrap_or(0);

        // Set start_time to an instant in the past
        self.start_time = Instant::now().checked_sub(std::time::Duration::from_secs(elapsed_secs));
        self.start_date = Some(start_date);
    }

    fn stop(&mut self) {
        self.start_time = None;
        self.start_date = None;
    }

    fn is_running(&self) -> bool {
        self.start_time.is_some()
    }

    fn get_elapsed_time(&self) -> String {
        if let Some(start) = self.start_time {
            let elapsed = start.elapsed().as_secs();
            let hours = elapsed / 3600;
            let minutes = (elapsed % 3600) / 60;
            let seconds = elapsed % 60;
            format!("{hours:02}:{minutes:02}:{seconds:02}")
        } else {
            "00:00:00".to_string()
        }
    }
}

// Tauri commands
#[tauri::command]
#[allow(clippy::needless_pass_by_value)]
async fn start_timer(
    timesheet: tauri::State<'_, Arc<TimesheetIntegration>>,
    timer_state: tauri::State<'_, Arc<Mutex<TimerState>>>,
    app: AppHandle,
    issue_key: Option<String>,
    comment: Option<String>,
) -> Result<String, String> {
    // Start timer - issue_key is optional
    timesheet
        .start_timer(issue_key.as_deref(), comment)
        .await
        .map_err(|e| e.to_string())?;

    // Update UI timer state
    timer_state
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .start();

    // Update tray icon
    update_tray_menu(&app, true);

    // Emit event to refresh views
    let _ = app.emit("timer-started", ());

    Ok("started".to_string())
}

#[tauri::command]
#[allow(clippy::needless_pass_by_value)]
async fn get_active_timer(
    timesheet: tauri::State<'_, Arc<TimesheetIntegration>>,
) -> Result<Option<WorkSession>, String> {
    timesheet
        .get_active_timer()
        .await
        .map_err(|e| format!("Failed to get active timer: {e}"))
}

#[tauri::command]
async fn stop_timer(
    timesheet: tauri::State<'_, Arc<TimesheetIntegration>>,
    timer_state: tauri::State<'_, Arc<Mutex<TimerState>>>,
    app: AppHandle,
    comment: Option<String>,
) -> Result<WorkSession, String> {
    // Stop timer in worklog library
    let session = timesheet
        .stop_timer(comment)
        .await
        .ok_or_else(|| "No active timer".to_string())?;

    // Update UI timer state
    timer_state
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .stop();

    // Update tray icon
    update_tray_menu(&app, false);

    // Emit event to refresh views
    let _ = app.emit("session-updated", ());

    Ok(session)
}

#[tauri::command]
#[allow(clippy::needless_pass_by_value)]
async fn update_active_timer(
    timesheet: tauri::State<'_, Arc<TimesheetIntegration>>,
    app: AppHandle,
    issue_key: Option<String>,
    comment: Option<String>,
) -> Result<WorkSession, String> {
    let session = timesheet
        .update_active_timer(issue_key, comment)
        .await
        .map_err(|e| e.to_string())?;

    let _ = app.emit("session-updated", ());

    Ok(session)
}

#[tauri::command]
#[allow(clippy::needless_pass_by_value)]
async fn discard_active_timer(
    timesheet: tauri::State<'_, Arc<TimesheetIntegration>>,
    timer_state: tauri::State<'_, Arc<Mutex<TimerState>>>,
    app: AppHandle,
) -> Result<(), String> {
    timesheet
        .discard_active_timer()
        .await
        .map_err(|e| e.to_string())?;

    timer_state
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .stop();
    update_tray_menu(&app, false);
    let _ = app.emit("session-updated", ());

    Ok(())
}

#[tauri::command]
async fn handle_sleep_stop(
    timesheet: tauri::State<'_, Arc<TimesheetIntegration>>,
    timer_state: tauri::State<'_, Arc<Mutex<TimerState>>>,
    app: AppHandle,
) -> Result<Option<WorkSession>, String> {
    // Stop the timer - user did not work during sleep
    match timesheet
        .stop_timer(Some("Stopped due to system sleep".to_string()))
        .await
    {
        Some(session) => {
            timer_state
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .stop();
            update_tray_menu(&app, false);
            let _ = app.emit("session-updated", ());
            let _ = app.emit("sleep-handled", "stop");
            Ok(Some(session))
        }
        None => Ok(None),
    }
}

#[tauri::command]
async fn handle_sleep_continue(app: AppHandle) -> Result<(), String> {
    // Continue the timer - user was working
    // No action needed, timer continues running
    let _ = app.emit("sleep-handled", "continue");
    Ok(())
}

fn clear_sleep_state(sleep_wake_state: &Arc<Mutex<SleepWakeState>>) {
    sleep_wake_state
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .clear();
}

fn sleep_start_time(sleep_wake_state: &Arc<Mutex<SleepWakeState>>) -> Option<DateTime<Utc>> {
    sleep_wake_state
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .sleep_start_time
}

fn stop_timer_state(timer_state: &Arc<Mutex<TimerState>>) {
    timer_state
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .stop();
}

/// Stop the active timer at the moment the computer went to sleep.
///
/// Returns whether a timer was stopped. Callers clear the sleep state and
/// refresh the tray themselves.
async fn stop_timer_at_sleep(
    app: &AppHandle,
    timesheet: &Arc<TimesheetIntegration>,
    timer_state: &Arc<Mutex<TimerState>>,
    sleep_wake_state: &Arc<Mutex<SleepWakeState>>,
) -> bool {
    let stop_time = sleep_start_time(sleep_wake_state);
    if timesheet.stop_timer_at(stop_time, None).await.is_some() {
        stop_timer_state(timer_state);
        let _ = app.emit("session-updated", ());
        true
    } else {
        false
    }
}

fn sleep_continue_action(app: &AppHandle, sleep_wake_state: &Arc<Mutex<SleepWakeState>>) {
    // User was working during sleep - keep timer running with sleep time counted
    clear_sleep_state(sleep_wake_state);
    update_tray_menu(app, true);
    eprintln!("✓ User chose to continue timer (count sleep time)");
}

async fn sleep_stop_action(
    app: &AppHandle,
    timesheet: &Arc<TimesheetIntegration>,
    timer_state: &Arc<Mutex<TimerState>>,
    sleep_wake_state: &Arc<Mutex<SleepWakeState>>,
) -> Result<(), String> {
    // Stop the timer now - user did not work during sleep
    if timesheet
        .stop_timer(Some("Stopped due to system sleep".to_string()))
        .await
        .is_some()
    {
        stop_timer_state(timer_state);
        let _ = app.emit("session-updated", ());
    }
    clear_sleep_state(sleep_wake_state);
    update_tray_menu(app, false);
    Ok(())
}

async fn sleep_stop_at_sleep_action(
    app: &AppHandle,
    timesheet: &Arc<TimesheetIntegration>,
    timer_state: &Arc<Mutex<TimerState>>,
    sleep_wake_state: &Arc<Mutex<SleepWakeState>>,
) -> Result<(), String> {
    // User took a break - stop timer at the moment computer went to sleep
    if stop_timer_at_sleep(app, timesheet, timer_state, sleep_wake_state).await {
        eprintln!("✓ User chose to stop timer at sleep time (break)");
    } else {
        eprintln!("No active timer to stop");
    }
    clear_sleep_state(sleep_wake_state);
    update_tray_menu(app, false);
    Ok(())
}

async fn sleep_worked_other_action(
    app: &AppHandle,
    timesheet: &Arc<TimesheetIntegration>,
    timer_state: &Arc<Mutex<TimerState>>,
    sleep_wake_state: &Arc<Mutex<SleepWakeState>>,
) -> Result<(), String> {
    // User worked on something else during sleep — stop the current timer at the
    // moment the computer slept, then open the sessions view so they can manually
    // add the backfill entry for the sleep period.
    let _ = stop_timer_at_sleep(app, timesheet, timer_state, sleep_wake_state).await;
    clear_sleep_state(sleep_wake_state);
    update_tray_menu(app, false);

    // Navigate the main window to sessions so user can add the missing worklog entry
    show_main_window(app, "/sessions");
    let _ = app.emit("open-add-session", ());
    Ok(())
}

async fn sleep_stop_start_new_action(
    app: &AppHandle,
    timesheet: &Arc<TimesheetIntegration>,
    timer_state: &Arc<Mutex<TimerState>>,
    sleep_wake_state: &Arc<Mutex<SleepWakeState>>,
) -> Result<(), String> {
    // Stop current timer at sleep time, then immediately start a fresh timer.
    let _ = stop_timer_at_sleep(app, timesheet, timer_state, sleep_wake_state).await;
    clear_sleep_state(sleep_wake_state);

    // Start a new timer immediately (no issue key — user can assign later)
    if let Err(e) = timesheet.start_timer(None, None).await {
        eprintln!("Failed to start new timer after sleep: {e}");
    } else {
        timer_state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .start();
        let _ = app.emit("timer-started", ());
    }

    update_tray_menu(
        app,
        timer_state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .is_running(),
    );
    Ok(())
}

/// Apply a sleep-wake user choice.
///
/// Shared by the tray sleep menu and the `sleep_action` Tauri command so both
/// paths behave identically.
async fn execute_sleep_action(
    app: &AppHandle,
    action: &str,
    timesheet: &Arc<TimesheetIntegration>,
    timer_state: &Arc<Mutex<TimerState>>,
    sleep_wake_state: &Arc<Mutex<SleepWakeState>>,
) -> Result<(), String> {
    let result = match action {
        "continue" => {
            sleep_continue_action(app, sleep_wake_state);
            Ok(())
        }
        "stop" => sleep_stop_action(app, timesheet, timer_state, sleep_wake_state).await,
        "stop_at_sleep" => {
            sleep_stop_at_sleep_action(app, timesheet, timer_state, sleep_wake_state).await
        }
        "worked_other" => {
            sleep_worked_other_action(app, timesheet, timer_state, sleep_wake_state).await
        }
        "stop_start_new" => {
            sleep_stop_start_new_action(app, timesheet, timer_state, sleep_wake_state).await
        }
        other => Err(format!("Unknown sleep action: {other}")),
    };
    if result.is_ok() {
        // Clear any pending sleep prompt in the UI regardless of whether the
        // action came from the tray menu or the sleep_action command.
        let _ = app.emit("sleep-handled", action);
    }
    result
}

#[tauri::command]
#[allow(clippy::needless_pass_by_value)]
async fn sleep_action(
    action: String,
    timesheet: tauri::State<'_, Arc<TimesheetIntegration>>,
    timer_state: tauri::State<'_, Arc<Mutex<TimerState>>>,
    sleep_wake_state: tauri::State<'_, Arc<Mutex<SleepWakeState>>>,
    app: AppHandle,
) -> Result<(), String> {
    execute_sleep_action(&app, &action, &timesheet, &timer_state, &sleep_wake_state).await
}

#[tauri::command]
async fn test_sleep_notification(app: AppHandle) -> Result<(), String> {
    use tauri_plugin_notification::NotificationExt;

    eprintln!("🧪 Testing sleep notification...");

    // Show notification
    app.notification()
        .builder()
        .title("💤 System Wake - Timer Active")
        .body("Your computer was asleep for 15m.\n\nCheck the menubar to continue or stop your timer.")
        .sound("default")
        .show()
        .map_err(|e| format!("Failed to show notification: {e}"))?;

    eprintln!("✅ Test notification sent");

    // Simulate sleep 15 minutes ago
    let sleep_start = Utc::now() - chrono::Duration::minutes(15);

    // Emit the sleep-wake-detected event to update the menu
    let _ = app.emit(
        "sleep-wake-detected",
        serde_json::json!({
            "sleepDuration": "15m",
            "sleepStartTime": sleep_start.to_rfc3339(),
            "sleepDurationSeconds": 900
        }),
    );

    eprintln!("✅ Sleep-wake event emitted");

    Ok(())
}

#[tauri::command]
#[allow(clippy::needless_pass_by_value)]
fn get_current_time(timer_state: tauri::State<Arc<Mutex<TimerState>>>) -> String {
    timer_state
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .get_elapsed_time()
}

#[tauri::command]
#[allow(clippy::needless_pass_by_value)]
fn is_in_progress(timer_state: tauri::State<Arc<Mutex<TimerState>>>) -> bool {
    timer_state
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .is_running()
}

#[tauri::command]
#[allow(clippy::needless_pass_by_value)]
async fn get_all_sessions(
    timesheet: tauri::State<'_, Arc<TimesheetIntegration>>,
) -> Result<Vec<WorkSession>, String> {
    timesheet.get_all_timers().await.map_err(|e| e.to_string())
}

#[tauri::command]
#[allow(clippy::needless_pass_by_value)]
async fn get_session(
    timesheet: tauri::State<'_, Arc<TimesheetIntegration>>,
    id: String,
) -> Result<Option<WorkSession>, String> {
    // Get all timers and find the one with matching ID
    let all_sessions = timesheet
        .get_all_timers()
        .await
        .map_err(|e| e.to_string())?;

    Ok(all_sessions.into_iter().find(|s| s.id == id))
}

#[tauri::command]
#[allow(clippy::needless_pass_by_value)]
async fn add_session(
    timesheet: tauri::State<'_, Arc<TimesheetIntegration>>,
    start_date: String,
    end_date: Option<String>,
    issue_key: Option<String>,
    comment: Option<String>,
) -> Result<String, String> {
    use chrono::DateTime;

    // Parse dates
    let started_at: DateTime<chrono::Utc> = start_date
        .parse()
        .map_err(|e| format!("Invalid start date: {e}"))?;
    let stopped_at: DateTime<chrono::Utc> = end_date
        .ok_or_else(|| {
            "New sessions require an end time; use the timer to track active work.".to_string()
        })?
        .parse()
        .map_err(|e| format!("Invalid end date: {e}"))?;
    if stopped_at <= started_at {
        return Err("End time must be after start time".to_string());
    }

    // Create worklog entry and stop it so manual sessions are always completed.
    let mut entry = worklog_core::WorklogEntry::start_at(
        started_at.with_timezone(&chrono::Local),
        issue_key,
        comment,
    );
    entry.stop(stopped_at.with_timezone(&chrono::Local));

    // Add to database
    let id = timesheet
        .add_worklog_entry(&entry)
        .await
        .map_err(|e| e.to_string())?;

    Ok(id)
}

#[tauri::command]
#[allow(clippy::needless_pass_by_value)]
async fn update_session(
    timesheet: tauri::State<'_, Arc<TimesheetIntegration>>,
    id: String,
    start_date: String,
    end_date: Option<String>,
    issue_key: Option<String>,
    comment: Option<String>,
) -> Result<Vec<String>, String> {
    use chrono::DateTime;

    // Parse dates
    let started_at: DateTime<chrono::Utc> = start_date
        .parse()
        .map_err(|e| format!("Invalid start date: {e}"))?;
    let stopped_at: Option<DateTime<chrono::Utc>> = end_date
        .map(|s| s.parse().map_err(|e| format!("Invalid end date: {e}")))
        .transpose()?;

    timesheet
        .update_session(&id, started_at, stopped_at, issue_key, comment)
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
#[allow(clippy::needless_pass_by_value)]
async fn delete_session(
    timesheet: tauri::State<'_, Arc<TimesheetIntegration>>,
    timer_state: tauri::State<'_, Arc<Mutex<TimerState>>>,
    app: AppHandle,
    id: String,
    scope: Option<String>,
) -> Result<(), String> {
    let was_active = timesheet
        .get_active_timer()
        .await
        .ok()
        .flatten()
        .is_some_and(|active| active.id == id);

    timesheet
        .delete_session(&id, scope.as_deref())
        .await
        .map_err(|e| e.to_string())?;

    // Hiding/removing the active row must not leave the tray ticking or the
    // backend timer running with no matching database row.
    if was_active {
        stop_timer_state(&timer_state);
        update_tray_menu(&app, false);
        let _ = app.emit("session-updated", ());
    }
    Ok(())
}

#[tauri::command]
#[allow(clippy::needless_pass_by_value)]
async fn refresh_from_jira(
    timesheet: tauri::State<'_, Arc<TimesheetIntegration>>,
    sync_state: tauri::State<'_, Arc<Mutex<SyncStatusState>>>,
    app: AppHandle,
    days_back: Option<i64>,
) -> Result<worklog_core::RefreshResult, String> {
    sync_begin(&app, &sync_state, "fetch", "Fetching issues…");
    match timesheet.refresh(days_back).await {
        Ok(result) => {
            if let Some(message) = summarize_sync_errors(&result.fetch_errors, &[]) {
                sync_failed(&app, &sync_state, &message);
            } else {
                sync_succeeded(&app, &sync_state);
            }
            Ok(result)
        }
        Err(e) => {
            let message = e.to_string();
            sync_failed(&app, &sync_state, &message);
            Err(message)
        }
    }
}

#[tauri::command]
#[allow(clippy::needless_pass_by_value)]
async fn refresh_all_from_jira(
    timesheet: tauri::State<'_, Arc<TimesheetIntegration>>,
    sync_state: tauri::State<'_, Arc<Mutex<SyncStatusState>>>,
    app: AppHandle,
) -> Result<worklog_core::RefreshResult, String> {
    sync_begin(&app, &sync_state, "fetch", "Fetching issues…");
    match timesheet.refresh_all().await {
        Ok(result) => {
            if let Some(message) = summarize_sync_errors(&result.fetch_errors, &[]) {
                sync_failed(&app, &sync_state, &message);
            } else {
                sync_succeeded(&app, &sync_state);
            }
            Ok(result)
        }
        Err(e) => {
            let message = e.to_string();
            sync_failed(&app, &sync_state, &message);
            Err(message)
        }
    }
}

#[tauri::command]
#[allow(clippy::needless_pass_by_value)]
async fn push_drafts(
    timesheet: tauri::State<'_, Arc<TimesheetIntegration>>,
    sync_state: tauri::State<'_, Arc<Mutex<SyncStatusState>>>,
    app: AppHandle,
    force_draft_ids: Option<Vec<String>>,
) -> Result<worklog_core::PushResult, String> {
    let force_draft_ids = force_draft_ids.unwrap_or_default();
    sync_begin(&app, &sync_state, "upload", "Uploading drafts…");
    match timesheet.push_drafts(&force_draft_ids).await {
        Ok(result) => {
            if let Some(message) =
                summarize_sync_errors(&result.fetch_errors, &result.upload_errors)
            {
                sync_failed(&app, &sync_state, &message);
            } else {
                sync_succeeded(&app, &sync_state);
            }
            Ok(result)
        }
        Err(e) => {
            let message = e.to_string();
            sync_failed(&app, &sync_state, &message);
            Err(message)
        }
    }
}

#[tauri::command]
#[allow(clippy::needless_pass_by_value)]
async fn get_sync_status(
    timesheet: tauri::State<'_, Arc<TimesheetIntegration>>,
    sync_state: tauri::State<'_, Arc<Mutex<SyncStatusState>>>,
) -> Result<SyncStatus, String> {
    let (last_success_at, last_error, syncing) = {
        let state = sync_state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        (
            state.last_success_at,
            state.last_error.clone(),
            state.syncing,
        )
    };

    let draft_count = timesheet
        .count_unsynced_drafts()
        .await
        .map_err(|e| e.to_string())?;
    let hidden_count = timesheet
        .get_hidden_timers()
        .await
        .map_err(|e| e.to_string())?
        .len();

    Ok(SyncStatus {
        last_success_at,
        last_error,
        draft_count,
        hidden_count,
        syncing,
    })
}

#[tauri::command]
#[allow(clippy::needless_pass_by_value)]
async fn get_hidden_sessions(
    timesheet: tauri::State<'_, Arc<TimesheetIntegration>>,
) -> Result<Vec<WorkSession>, String> {
    timesheet
        .get_hidden_timers()
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
#[allow(clippy::needless_pass_by_value)]
async fn restore_session(
    timesheet: tauri::State<'_, Arc<TimesheetIntegration>>,
    timer_state: tauri::State<'_, Arc<Mutex<TimerState>>>,
    app: AppHandle,
    id: String,
) -> Result<(), String> {
    timesheet
        .unhide_worklog(&id)
        .await
        .map_err(|e| e.to_string())?;

    // Restoring a hidden active row must restore the backend timer/tray too.
    let restored = timesheet
        .get_active_timer()
        .await
        .ok()
        .flatten()
        .filter(|active| active.id == id);
    if let Some(session) = restored {
        timer_state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .restore_from(session.start_date);
        update_tray_menu(&app, true);
        let _ = app.emit("timer-started", ());
    }
    Ok(())
}

#[tauri::command]
#[allow(clippy::needless_pass_by_value)]
async fn link_draft(
    timesheet: tauri::State<'_, Arc<TimesheetIntegration>>,
    local_id: String,
    provider_worklog_id: String,
) -> Result<worklog_core::WorklogEntry, String> {
    timesheet
        .link_draft(&local_id, &provider_worklog_id)
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
#[allow(clippy::needless_pass_by_value)]
async fn update_session_tags(
    timesheet: tauri::State<'_, Arc<TimesheetIntegration>>,
    id: String,
    tags: Vec<String>,
) -> Result<(), String> {
    timesheet
        .update_tags(&id, &tags)
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
#[allow(clippy::needless_pass_by_value)]
async fn assign_issue_to_session(
    timesheet: tauri::State<'_, Arc<TimesheetIntegration>>,
    session_id: String,
    issue_key: String,
) -> Result<Vec<String>, String> {
    timesheet
        .assign_issue_to_session(&session_id, &issue_key)
        .await
        .map_err(|e| e.to_string())
}

#[derive(serde::Serialize, serde::Deserialize)]
struct JiraIssue {
    key: String,
    summary: String,
    from_cache: bool,
}

#[tauri::command]
async fn get_all_jira_issues(
    timesheet: tauri::State<'_, Arc<TimesheetIntegration>>,
) -> Result<Vec<JiraIssue>, String> {
    if timesheet.is_local_only() {
        return Err(
            "Jira not configured. Please configure Jira in Settings to see issues.".to_string(),
        );
    }

    let issues = timesheet
        .get_all_issues()
        .await
        .map_err(|e| e.to_string())?;

    Ok(issues
        .into_iter()
        .map(|i| JiraIssue {
            key: i.key,
            summary: i.summary,
            from_cache: i.from_cache,
        })
        .collect())
}

#[derive(serde::Serialize, serde::Deserialize)]
struct JiraConfig {
    url: String,
    user: String,
    auth_type: String, // "token" or "oauth"
    token: String,
    #[serde(default)]
    projects: Vec<String>,
}

#[derive(serde::Serialize, serde::Deserialize)]
struct OAuthConfig {
    client_id: String,
    client_secret: String,
}

#[derive(serde::Serialize, serde::Deserialize)]
struct OAuthTokenResponse {
    access_token: String,
    refresh_token: Option<String>,
    expires_in: u64,
}

#[derive(serde::Serialize)]
struct OAuthFlowResult {
    code: String,
    redirect_uri: String,
}

#[tauri::command]
#[allow(clippy::unnecessary_wraps)]
fn get_jira_config() -> Result<Option<JiraConfig>, String> {
    use worklog_config::config;

    match config::load_with_keychain_lookup() {
        Ok(cfg) => {
            let url = cfg
                .issue_tracker
                .url
                .trim_start_matches("jira://")
                .to_string();
            let url = if url.starts_with("http") {
                url
            } else {
                format!("https://{url}")
            };

            Ok(Some(JiraConfig {
                url,
                user: cfg.issue_tracker.get_username().unwrap_or("").to_string(),
                // Don't send the actual token back for security
                token: if cfg.issue_tracker.get_token().unwrap_or("").is_empty() {
                    String::new()
                } else {
                    "***".to_string()
                },
                auth_type: "token".to_string(), // Currently only token auth is used
                projects: cfg.issue_tracker.get_projects(),
            }))
        }
        Err(_) => Ok(None),
    }
}

#[tauri::command]
async fn save_jira_config(config: JiraConfig) -> Result<(), String> {
    use worklog_config::config::{self, AppConfiguration, IssueTrackerConfiguration};

    // Load existing config or create default. Preserve existing issue tracker
    // settings (notably the real token when the UI sends the "***" placeholder).
    let existing = config::load_with_keychain_lookup().ok();
    let storage = existing.as_ref().map_or_default(|cfg| cfg.storage.clone());
    let mut tracker_config = existing
        .as_ref()
        .map_or_default(|cfg| cfg.issue_tracker.config.clone());

    let url = config
        .url
        .trim_start_matches("https://")
        .trim_start_matches("http://");

    tracker_config.insert("username".to_string(), config.user);
    if !config.token.is_empty() && config.token != "***" {
        tracker_config.insert("token".to_string(), config.token);
    }
    tracker_config.entry("token".to_string()).or_default();

    let projects = config::IssueTrackerConfiguration::parse_projects(&config.projects.join(","));
    if projects.is_empty() {
        tracker_config.remove("projects");
    } else {
        tracker_config.insert("projects".to_string(), projects.join(","));
    }

    let mut issue_tracker = IssueTrackerConfiguration {
        url: format!("jira://{url}"),
        config: tracker_config,
    };
    issue_tracker.set_projects(&projects);

    let app_config = AppConfiguration {
        storage,
        issue_tracker,
        jira: None,
        application_data: None,
    };

    config::save(&app_config).map_err(|e| e.to_string())?;
    Ok(())
}

#[tauri::command]
async fn test_jira_connection(config: JiraConfig) -> Result<String, String> {
    use std::collections::HashMap;
    use worklog_core::IssueTrackerClient;
    use worklog_jira_adapter::JiraAdapter;

    // Create temporary tracker client to test connection
    let url = config
        .url
        .trim_start_matches("https://")
        .trim_start_matches("http://");

    let mut tracker_config = HashMap::new();
    tracker_config.insert("username".to_string(), config.user);
    tracker_config.insert("token".to_string(), config.token);

    let tracker = JiraAdapter::from_url(&format!("jira://{url}"), &tracker_config)
        .map_err(|e| e.to_string())?;

    // Test connection by getting current user
    let user = tracker
        .get_current_user()
        .await
        .map_err(|e| e.to_string())?;

    Ok(format!("Connected successfully as: {}", user.display_name))
}

#[tauri::command]
fn remove_jira_config() -> Result<(), String> {
    use worklog_config::config;
    config::remove().map_err(|e| e.to_string())
}

#[tauri::command]
async fn start_oauth_flow(oauth_config: OAuthConfig) -> Result<OAuthFlowResult, String> {
    use tiny_http::{Response, Server};
    use url::Url;

    // Generate random state for CSRF protection
    let state = uuid::Uuid::new_v4().to_string();
    let state_clone = state.clone();

    // Bind to port 0 so the OS picks a free port
    let server =
        Server::http("127.0.0.1:0").map_err(|e| format!("Failed to start callback server: {e}"))?;

    let port = server
        .server_addr()
        .to_ip()
        .ok_or_else(|| "Failed to determine callback server port".to_string())?
        .port();

    let redirect_uri = format!("http://127.0.0.1:{port}/callback");
    let redirect_uri_clone = redirect_uri.clone();

    // Build authorization URL (static string — parse always succeeds)
    let mut auth_url = Url::parse("https://auth.atlassian.com/authorize")
        .expect("static Atlassian auth URL is always valid");
    auth_url
        .query_pairs_mut()
        .append_pair("audience", "api.atlassian.com")
        .append_pair("client_id", &oauth_config.client_id)
        .append_pair(
            "scope",
            "read:jira-work read:jira-user write:jira-work offline_access",
        )
        .append_pair("redirect_uri", &redirect_uri)
        .append_pair("state", &state)
        .append_pair("response_type", "code")
        .append_pair("prompt", "consent");

    let auth_url_string = auth_url.to_string();

    // Open browser to authorization URL
    if let Err(e) = open::that(&auth_url_string) {
        return Err(format!("Failed to open browser: {e}"));
    }

    // Channel to receive the authorization code from the blocking HTTP handler
    let (tx, rx) = tokio::sync::oneshot::channel::<String>();

    // Run the blocking HTTP server on a dedicated thread
    tokio::task::spawn_blocking(move || {
        if let Some(request) = server.incoming_requests().next() {
            let url = format!("http://127.0.0.1:{port}{}", request.url());
            if let Ok(parsed_url) = Url::parse(&url) {
                let params: std::collections::HashMap<_, _> = parsed_url.query_pairs().collect();

                // Verify state to prevent CSRF
                if params.get("state") == Some(&state_clone.as_str().into()) {
                    if let Some(code) = params.get("code") {
                        let _ = tx.send(code.to_string());
                        let _ = request.respond(Response::from_string(
                            "Authorization successful! You can close this window and return to the app.",
                        ));
                        return;
                    }
                }
            }
            let _ = request.respond(Response::from_string(
                "Authorization failed. Please try again.",
            ));
        }
    });

    // Wait up to 60 seconds for the authorization code
    match tokio::time::timeout(tokio::time::Duration::from_secs(60), rx).await {
        Ok(Ok(code)) => Ok(OAuthFlowResult {
            code,
            redirect_uri: redirect_uri_clone,
        }),
        _ => Err("Authorization timeout. Please try again.".to_string()),
    }
}

#[tauri::command]
async fn exchange_oauth_code(
    code: String,
    redirect_uri: String,
    oauth_config: OAuthConfig,
) -> Result<OAuthTokenResponse, String> {
    let client = reqwest::Client::new();

    let params = [
        ("grant_type", "authorization_code"),
        ("client_id", &oauth_config.client_id),
        ("client_secret", &oauth_config.client_secret),
        ("code", &code),
        ("redirect_uri", redirect_uri.as_str()),
    ];

    let response = client
        .post("https://auth.atlassian.com/oauth/token")
        .form(&params)
        .send()
        .await
        .map_err(|e| format!("Failed to exchange code: {e}"))?;

    if !response.status().is_success() {
        let error_text = response
            .text()
            .await
            .unwrap_or_else(|_| "Unknown error".to_string());
        return Err(format!("Token exchange failed: {error_text}"));
    }

    response
        .json::<OAuthTokenResponse>()
        .await
        .map_err(|e| format!("Failed to parse token response: {e}"))
}

#[derive(serde::Deserialize)]
struct Resource {
    url: String,
}

#[derive(serde::Deserialize)]
struct JiraUser {
    #[serde(rename = "displayName")]
    display_name: String,
    #[serde(rename = "emailAddress")]
    email_address: String,
}

// ============== Connection Health ==============

#[tauri::command]
async fn verify_jira_connection(
    timesheet: tauri::State<'_, Arc<TimesheetIntegration>>,
) -> Result<(), String> {
    timesheet
        .verify_jira_connection()
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
#[allow(clippy::needless_pass_by_value)]
async fn list_jira_projects(
    timesheet: tauri::State<'_, Arc<TimesheetIntegration>>,
) -> Result<Vec<JiraProjectInfo>, String> {
    use worklog_core::IssueTrackerClient;
    use worklog_jira_adapter::JiraAdapter;

    if timesheet.is_local_only() {
        return Err(
            "Jira not configured. Please configure Jira in Settings to list projects.".to_string(),
        );
    }

    let cfg = worklog_config::config::load_with_keychain_lookup()
        .map_err(|e| format!("Failed to load Jira configuration: {e}"))?;
    let username = cfg.issue_tracker.get_username().unwrap_or("");
    let token = cfg.issue_tracker.get_token().unwrap_or("");
    if username.trim().is_empty() || token.trim().is_empty() {
        return Err("Jira credentials are missing. Please configure Jira in Settings.".to_string());
    }

    let adapter = JiraAdapter::from_url(&cfg.issue_tracker.url, &cfg.issue_tracker.config)
        .map_err(|e| e.to_string())?;
    let mut projects: Vec<JiraProjectInfo> = adapter
        .list_projects()
        .await
        .map_err(|e| e.to_string())?
        .into_iter()
        .map(|(key, name)| JiraProjectInfo { key, name })
        .collect();
    projects.sort_by(|a, b| a.key.cmp(&b.key));
    Ok(projects)
}

// ============== App Info & Data Recovery ==============

#[tauri::command]
#[allow(clippy::unnecessary_wraps)]
fn get_app_info() -> Result<AppInfo, String> {
    use worklog_config::config;

    Ok(AppInfo {
        version: env!("CARGO_PKG_VERSION").to_string(),
        database_path: config::worklog_file().to_string_lossy().into_owned(),
        config_path: config::configuration_file().to_string_lossy().into_owned(),
    })
}

#[tauri::command]
fn backup_database_now() -> Result<Option<String>, String> {
    use worklog_config::config;

    worklog_sqlite_storage::create_backup(&config::worklog_file())
        .map(|path| path.map(|path| path.to_string_lossy().into_owned()))
        .map_err(|e| e.to_string())
}

#[tauri::command]
fn open_backup_folder() -> Result<(), String> {
    use worklog_config::config;

    let db_path = config::worklog_file();
    let parent = db_path
        .parent()
        .ok_or_else(|| "Unable to determine the backup folder".to_string())?;
    std::fs::create_dir_all(parent).map_err(|e| format!("Failed to create backup folder: {e}"))?;
    open::that(parent).map_err(|e| format!("Failed to open backup folder: {e}"))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ExportFormat {
    Csv,
    Json,
}

impl ExportFormat {
    fn parse(raw: &str) -> Result<Self, String> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "csv" => Ok(Self::Csv),
            "json" => Ok(Self::Json),
            _ => Err(format!(
                "Unsupported export format \"{raw}\". Use \"csv\" or \"json\"."
            )),
        }
    }

    fn extension(self) -> &'static str {
        match self {
            Self::Csv => "csv",
            Self::Json => "json",
        }
    }
}

fn csv_escape(value: &str) -> String {
    if value.chars().any(|c| matches!(c, ',' | '"' | '\n' | '\r')) {
        format!("\"{}\"", value.replace('"', "\"\""))
    } else {
        value.to_string()
    }
}

fn sessions_to_csv(sessions: &[WorkSession]) -> String {
    use std::fmt::Write as _;

    let mut out = String::from(
        "id,issue_key,start_date,end_date,comment,duration_seconds,synced_to_tracker\n",
    );
    for session in sessions {
        let id = csv_escape(&session.id);
        let issue_key = csv_escape(session.issue_key.as_deref().unwrap_or(""));
        let start = csv_escape(&session.start_date.to_rfc3339());
        let end = session
            .end_date
            .map_or_else(String::new, |end| csv_escape(&end.to_rfc3339()));
        let comment = csv_escape(session.comment.as_deref().unwrap_or(""));
        let duration_seconds = session.get_duration().num_seconds().max(0);
        let synced = session.synced_to_tracker;
        let _ = writeln!(
            out,
            "{id},{issue_key},{start},{end},{comment},{duration_seconds},{synced}"
        );
    }
    out
}

fn export_filename<Tz: chrono::TimeZone>(format: ExportFormat, now: &DateTime<Tz>) -> String
where
    Tz::Offset: std::fmt::Display,
{
    let timestamp = now.format("%Y%m%d-%H%M%S-%3f");
    format!("timesheet-export-{timestamp}.{}", format.extension())
}

#[tauri::command]
#[allow(clippy::needless_pass_by_value)]
async fn export_sessions(
    timesheet: tauri::State<'_, Arc<TimesheetIntegration>>,
    format: String,
) -> Result<String, String> {
    use worklog_config::config;

    let export_format = ExportFormat::parse(&format)?;
    let sessions = timesheet
        .get_all_timers()
        .await
        .map_err(|e| e.to_string())?;

    let db_path = config::worklog_file();
    let data_dir = db_path
        .parent()
        .ok_or_else(|| "Unable to determine the data directory".to_string())?;
    let exports_dir = data_dir.join("exports");
    std::fs::create_dir_all(&exports_dir)
        .map_err(|e| format!("Failed to create exports folder: {e}"))?;

    let filename = export_filename(export_format, &chrono::Local::now());
    let path = exports_dir.join(filename);

    let content = match export_format {
        ExportFormat::Csv => sessions_to_csv(&sessions),
        ExportFormat::Json => serde_json::to_string_pretty(&sessions)
            .map_err(|e| format!("Failed to serialize sessions: {e}"))?,
    };
    std::fs::write(&path, content).map_err(|e| format!("Failed to write export file: {e}"))?;

    Ok(path.to_string_lossy().into_owned())
}

// ============== OAuth Commands ==============

#[tauri::command]
async fn get_oauth_user_info(access_token: String) -> Result<String, String> {
    let client = reqwest::Client::new();

    // First, get accessible resources (Jira sites)
    let resources_response = client
        .get("https://api.atlassian.com/oauth/token/accessible-resources")
        .bearer_auth(&access_token)
        .send()
        .await
        .map_err(|e| format!("Failed to get resources: {e}"))?;

    let resources: Vec<Resource> = resources_response
        .json()
        .await
        .map_err(|e| format!("Failed to parse resources: {e}"))?;

    if resources.is_empty() {
        return Err("No Jira sites found for this account".to_string());
    }

    // Use the first site
    let site = &resources[0];

    // Get user info from Jira
    let user_response = client
        .get(format!("{}/rest/api/3/myself", site.url))
        .bearer_auth(&access_token)
        .send()
        .await
        .map_err(|e| format!("Failed to get user info: {e}"))?;

    let user: JiraUser = user_response
        .json()
        .await
        .map_err(|e| format!("Failed to parse user: {e}"))?;

    Ok(serde_json::json!({
        "email": user.email_address,
        "displayName": user.display_name,
        "jiraUrl": site.url,
    })
    .to_string())
}

fn sync_begin(
    app: &AppHandle,
    sync_state: &Arc<Mutex<SyncStatusState>>,
    phase: &str,
    message: &str,
) {
    {
        let mut state = sync_state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        state.syncing = true;
    }
    let _ = app.emit(
        "sync-progress",
        serde_json::json!({ "phase": phase, "message": message }),
    );
    let _ = app.emit("sync-status-changed", ());
    update_tray_menu(app, false);
}

const MAX_SYNC_ERRORS_LISTED: usize = 3;

fn describe_sync_errors(errors: &[String]) -> String {
    let listed = errors
        .iter()
        .take(MAX_SYNC_ERRORS_LISTED)
        .cloned()
        .collect::<Vec<_>>()
        .join("; ");
    if errors.len() > MAX_SYNC_ERRORS_LISTED {
        format!("{listed}; +{} more", errors.len() - MAX_SYNC_ERRORS_LISTED)
    } else {
        listed
    }
}

fn summarize_sync_errors(fetch_errors: &[String], upload_errors: &[String]) -> Option<String> {
    let mut parts = Vec::new();
    if !fetch_errors.is_empty() {
        parts.push(format!(
            "Jira fetch errors ({}): {}",
            fetch_errors.len(),
            describe_sync_errors(fetch_errors)
        ));
    }
    if !upload_errors.is_empty() {
        parts.push(format!(
            "Draft upload errors ({}): {}",
            upload_errors.len(),
            describe_sync_errors(upload_errors)
        ));
    }
    if parts.is_empty() {
        None
    } else {
        Some(parts.join("; "))
    }
}

fn mark_sync_succeeded(state: &mut SyncStatusState, completed_at: DateTime<Utc>) {
    state.syncing = false;
    state.last_success_at = Some(completed_at);
    state.last_error = None;
}

fn mark_sync_error(state: &mut SyncStatusState, error: &str) {
    state.syncing = false;
    state.last_error = Some(error.to_string());
}

fn sync_succeeded(app: &AppHandle, sync_state: &Arc<Mutex<SyncStatusState>>) {
    {
        let mut state = sync_state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        mark_sync_succeeded(&mut state, Utc::now());
    }
    let _ = app.emit("sync-status-changed", ());
    update_tray_menu(app, false);
}

fn sync_failed(app: &AppHandle, sync_state: &Arc<Mutex<SyncStatusState>>, error: &str) {
    {
        let mut state = sync_state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        mark_sync_error(&mut state, error);
    }
    let _ = app.emit("sync-status-changed", ());
    update_tray_menu(app, false);
}

const MAIN_WINDOW_LABEL: &str = "main";

/// Closing the main window hides it to the tray instead of exiting the app.
fn should_hide_window_on_close(label: &str) -> bool {
    label == MAIN_WINDOW_LABEL
}

/// Show, unminimize, and focus the single main window without changing route.
fn focus_main_window(app: &AppHandle) {
    match app.get_webview_window(MAIN_WINDOW_LABEL) {
        Some(window) => {
            let _ = window.show();
            let _ = window.unminimize();
            let _ = window.set_focus();
        }
        None => eprintln!("⚠ Main window is not available; cannot show it"),
    }
}

/// Show, unminimize, and focus the single main window, then tell the frontend
/// to navigate to `route`.
fn show_main_window(app: &AppHandle, route: &str) {
    focus_main_window(app);
    let _ = app.emit("navigate", route);
}

#[derive(Clone, Copy)]
enum SyncMenuStatus {
    Disabled,
    Syncing,
    NeedsAttention {
        draft_count: usize,
        local_only_count: usize,
    },
    Drafts {
        draft_count: usize,
        local_only_count: usize,
    },
    NotSynced {
        local_only_count: usize,
    },
    UpToDate {
        local_only_count: usize,
    },
}

struct SyncMenuDisplay {
    subtext: String,
    marker: Option<[u8; 4]>,
}

const SYNC_MARKER_ORANGE: [u8; 4] = [255, 159, 10, 255];
const SYNC_MARKER_RED: [u8; 4] = [255, 69, 58, 255];

fn plural_drafts(count: usize) -> String {
    match count {
        1 => "1 draft".to_string(),
        other => format!("{other} drafts"),
    }
}

fn local_only_suffix(count: usize) -> String {
    match count {
        0 => String::new(),
        1 => " · 1 without issue key".to_string(),
        other => format!(" · {other} without issue key"),
    }
}

/// Primary tray item stays "Sync"; status is rendered as a disabled subtext
/// line beneath it, plus an optional colored dot marker.
fn sync_menu_display(status: SyncMenuStatus) -> SyncMenuDisplay {
    let make = |subtext: String, marker: Option<[u8; 4]>| SyncMenuDisplay { subtext, marker };
    match status {
        SyncMenuStatus::Disabled => make("Jira not configured".to_string(), None),
        SyncMenuStatus::Syncing => make("Syncing…".to_string(), None),
        SyncMenuStatus::NeedsAttention {
            draft_count,
            local_only_count,
        } => {
            let draft_part = if draft_count > 0 {
                format!(" · {} to upload", plural_drafts(draft_count))
            } else {
                String::new()
            };
            make(
                format!(
                    "Needs attention{draft_part}{}",
                    local_only_suffix(local_only_count)
                ),
                Some(SYNC_MARKER_RED),
            )
        }
        SyncMenuStatus::Drafts {
            draft_count,
            local_only_count,
        } => make(
            format!(
                "{} to upload{}",
                plural_drafts(draft_count),
                local_only_suffix(local_only_count)
            ),
            Some(SYNC_MARKER_ORANGE),
        ),
        SyncMenuStatus::NotSynced { local_only_count } => make(
            format!("Not synced yet{}", local_only_suffix(local_only_count)),
            Some(SYNC_MARKER_ORANGE),
        ),
        SyncMenuStatus::UpToDate { local_only_count } => make(
            format!("Up to date{}", local_only_suffix(local_only_count)),
            None,
        ),
    }
}

fn sync_marker_icon(marker: Option<[u8; 4]>) -> Option<Image<'static>> {
    const SIZE: u32 = 16;
    let [red, green, blue, alpha] = marker?;
    let mut rgba = vec![0_u8; (SIZE * SIZE * 4) as usize];
    // Center at (7.5, 7.5), radius 4.5 — doubled integer coordinates avoid float casts.
    for y in 0..SIZE {
        for x in 0..SIZE {
            let dx = 2 * i32::try_from(x).ok()? + 1 - 15;
            let dy = 2 * i32::try_from(y).ok()? + 1 - 15;
            if dx * dx + dy * dy <= 81 {
                let idx = usize::try_from((y * SIZE + x) * 4).ok()?;
                rgba[idx] = red;
                rgba[idx + 1] = green;
                rgba[idx + 2] = blue;
                rgba[idx + 3] = alpha;
            }
        }
    }
    Some(Image::new_owned(rgba, SIZE, SIZE))
}

struct SyncMenuItems {
    item: IconMenuItem<tauri::Wry>,
    subtext: Option<MenuItem<tauri::Wry>>,
}

fn create_sync_menu_items(
    app: &AppHandle,
    sync_enabled: bool,
) -> Result<SyncMenuItems, Box<dyn std::error::Error>> {
    let (syncing, has_error, has_success) =
        app.try_state::<Arc<Mutex<SyncStatusState>>>()
            .map_or((false, false, false), |state| {
                let state = state
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner);
                (
                    state.syncing,
                    state.last_error.is_some(),
                    state.last_success_at.is_some(),
                )
            });
    let (draft_count, local_only_count) = if sync_enabled {
        app.try_state::<Arc<TimesheetIntegration>>()
            .map_or((0, 0), |integration| {
                tauri::async_runtime::block_on(async {
                    (
                        integration.count_unsynced_drafts().await.unwrap_or(0),
                        integration.count_local_only_sessions().await.unwrap_or(0),
                    )
                })
            })
    } else {
        (0, 0)
    };
    let status = if !sync_enabled {
        SyncMenuStatus::Disabled
    } else if syncing {
        SyncMenuStatus::Syncing
    } else if has_error {
        SyncMenuStatus::NeedsAttention {
            draft_count,
            local_only_count,
        }
    } else if draft_count > 0 {
        SyncMenuStatus::Drafts {
            draft_count,
            local_only_count,
        }
    } else if has_success {
        SyncMenuStatus::UpToDate { local_only_count }
    } else {
        SyncMenuStatus::NotSynced { local_only_count }
    };
    let display = sync_menu_display(status);
    let icon = sync_marker_icon(display.marker);
    let sync_item = IconMenuItem::with_id(
        app,
        "refresh",
        "Sync",
        sync_enabled && !syncing,
        icon,
        None::<&str>,
    )?;
    let subtext_item = if display.subtext.is_empty() {
        None
    } else {
        Some(MenuItem::with_id(
            app,
            "sync_status",
            display.subtext,
            false,
            None::<&str>,
        )?)
    };
    Ok(SyncMenuItems {
        item: sync_item,
        subtext: subtext_item,
    })
}

fn update_tray_menu(app: &AppHandle, _in_progress: bool) {
    // Rebuild the tray menu off the async runtime thread. `create_tray_menu`
    // performs an async repository query via `block_on`, which panics/hangs
    // when called directly from an async Tauri command.
    let app = app.clone();
    std::thread::spawn(move || {
        if let Ok(menu) = create_tray_menu(&app) {
            if let Some(tray) = app.tray_by_id("main-tray") {
                let _ = tray.set_menu(Some(menu));
            }
        }
    });
}

fn create_tray_menu(app: &AppHandle) -> Result<Menu<tauri::Wry>, Box<dyn std::error::Error>> {
    let mut menu_items: Vec<Box<dyn tauri::menu::IsMenuItem<tauri::Wry>>> = vec![];

    // Check if there's an active timer using the TimerState (no async needed)
    let timer_state = app.try_state::<Arc<Mutex<TimerState>>>();
    let has_active_timer = timer_state.as_ref().is_some_and(|state| {
        state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .is_running()
    });

    // Check if we're awaiting a sleep wake response
    let sleep_wake_state = app.try_state::<Arc<Mutex<SleepWakeState>>>();
    let awaiting_response = sleep_wake_state.as_ref().is_some_and(|state| {
        state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .awaiting_response
    });

    if awaiting_response {
        // Show sleep wake response options
        let sleep_duration = sleep_wake_state.as_ref().map_or_default(|state| {
            state
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .sleep_duration
                .clone()
        });

        let title = MenuItem::with_id(
            app,
            "sleep_title",
            format!("💤 Computer slept for {sleep_duration}"),
            false,
            None::<&str>,
        )?;
        menu_items.push(Box::new(title));

        let subtitle = MenuItem::with_id(
            app,
            "sleep_subtitle",
            "What were you doing?",
            false,
            None::<&str>,
        )?;
        menu_items.push(Box::new(subtitle));
        menu_items.push(Box::new(PredefinedMenuItem::separator(app)?));

        // Option 1: Continue (include sleep time)
        let continue_timer = MenuItem::with_id(
            app,
            "sleep_continue",
            "▸ Keep Working (count sleep time)",
            true,
            None::<&str>,
        )?;
        menu_items.push(Box::new(continue_timer));

        // Option 2: Stop at sleep time (break)
        let stop_at_sleep = MenuItem::with_id(
            app,
            "sleep_stop_at_sleep",
            "▸ I Took a Break (stop at sleep)",
            true,
            None::<&str>,
        )?;
        menu_items.push(Box::new(stop_at_sleep));

        // Option 3: Worked on something else (backfill to different code)
        let worked_other = MenuItem::with_id(
            app,
            "sleep_worked_other",
            "▸ I Worked on Something Else...",
            true,
            None::<&str>,
        )?;
        menu_items.push(Box::new(worked_other));

        // Option 4: Stop and start fresh
        let stop_start_new = MenuItem::with_id(
            app,
            "sleep_stop_start_new",
            "▸ Stop & Start New Timer...",
            true,
            None::<&str>,
        )?;
        menu_items.push(Box::new(stop_start_new));

        menu_items.push(Box::new(PredefinedMenuItem::separator(app)?));
    } else {
        // Show normal menu
        let start_submenu = create_start_submenu(app, !has_active_timer)?;
        let stop = MenuItem::with_id(app, "stop", "Stop", has_active_timer, None::<&str>)?;

        menu_items.push(Box::new(start_submenu));
        menu_items.push(Box::new(stop));
    }

    // Common items
    // Disable sync if in local-only mode (no issue tracker)
    let sync_enabled = app
        .try_state::<Arc<TimesheetIntegration>>()
        .is_some_and(|integration| !integration.is_local_only());
    let sync_items = create_sync_menu_items(app, sync_enabled)?;
    let week_view = MenuItem::with_id(app, "week_view", "Week View", true, None::<&str>)?;
    let sessions = MenuItem::with_id(app, "sessions", "Sessions", true, None::<&str>)?;
    let settings = MenuItem::with_id(app, "settings", "Settings", true, None::<&str>)?;
    let quit = MenuItem::with_id(app, "quit", "Quit", true, None::<&str>)?;

    menu_items.push(Box::new(sync_items.item));
    if let Some(subtext) = sync_items.subtext {
        menu_items.push(Box::new(subtext));
    }
    menu_items.push(Box::new(PredefinedMenuItem::separator(app)?));
    menu_items.push(Box::new(week_view));
    menu_items.push(Box::new(sessions));
    menu_items.push(Box::new(PredefinedMenuItem::separator(app)?));
    menu_items.push(Box::new(settings));
    menu_items.push(Box::new(quit));

    let items_refs: Vec<&dyn tauri::menu::IsMenuItem<tauri::Wry>> =
        menu_items.iter().map(std::convert::AsRef::as_ref).collect();

    Ok(Menu::with_items(app, &items_refs)?)
}

fn create_start_submenu(
    app: &AppHandle,
    enabled: bool,
) -> Result<tauri::menu::Submenu<tauri::Wry>, Box<dyn std::error::Error>> {
    use tauri::menu::Submenu;

    let timesheet = app.state::<Arc<TimesheetIntegration>>();

    // Get recent issues from the database
    let recent_issues =
        match tauri::async_runtime::block_on(async { timesheet.get_cached_issues().await }) {
            Ok(issues) => {
                // Get unique issues by key, limit to most recent 10
                let mut seen_keys = std::collections::HashSet::new();
                let mut unique_issues = Vec::new();

                for issue in issues {
                    if seen_keys.insert(issue.key.clone()) {
                        unique_issues.push((issue.key, issue.summary));
                        if unique_issues.len() >= 10 {
                            break;
                        }
                    }
                }

                unique_issues.sort_by(|a, b| a.0.cmp(&b.0));
                unique_issues
            }
            Err(e) => {
                eprintln!("Failed to load recent issues: {e}");
                vec![]
            }
        };

    // Create menu items - start with "No Issue" option
    let mut menu_items: Vec<Box<dyn tauri::menu::IsMenuItem<tauri::Wry>>> = vec![];

    // Add "No Issue" as first option
    let no_issue = MenuItem::with_id(app, "start", "(No Issue)", enabled, None::<&str>)?;
    menu_items.push(Box::new(no_issue));

    // Add separator if there are issues
    if !recent_issues.is_empty() {
        menu_items.push(Box::new(PredefinedMenuItem::separator(app)?));

        // Add recent issues with summaries
        for (issue_key, summary) in recent_issues {
            let id = format!("start_with:{issue_key}");

            // Truncate summary if too long for menu display
            let truncated_summary = if summary.len() > 50 {
                format!("{}...", &summary[..47])
            } else {
                summary
            };

            let label = format!("{issue_key} – {truncated_summary}");
            let item = MenuItem::with_id(app, id, &label, enabled, None::<&str>)?;
            menu_items.push(Box::new(item));
        }
    }

    let items_refs: Vec<&dyn tauri::menu::IsMenuItem<tauri::Wry>> =
        menu_items.iter().map(std::convert::AsRef::as_ref).collect();

    Ok(Submenu::with_items(app, "Start", enabled, &items_refs)?)
}

fn handle_tray_event(_tray: &TrayIcon, _event: TrayIconEvent) {
    // Handle tray icon events if needed
}

#[allow(clippy::needless_pass_by_value)]
#[allow(clippy::too_many_lines)] // Menu has many event types to handle
fn handle_menu_event(app: &AppHandle, event: tauri::menu::MenuEvent) {
    let event_id = event.id().as_ref();

    // Handle "start_with:ISSUE-KEY" menu items
    if let Some(issue_key) = event_id.strip_prefix("start_with:") {
        let timesheet = app.state::<Arc<TimesheetIntegration>>();
        let timer_state = app.state::<Arc<Mutex<TimerState>>>();

        let issue_key_owned = issue_key.to_string();

        if let Err(e) = tauri::async_runtime::block_on(async {
            timesheet.start_timer(Some(&issue_key_owned), None).await
        }) {
            eprintln!("Failed to start timer for {issue_key_owned}: {e}");
        } else {
            println!("Started timer for issue: {issue_key_owned}");
            timer_state
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .start();
            update_tray_menu(app, true);
            let _ = app.emit("timer-started", ());
        }
        return;
    }

    match event_id {
        "sleep_continue"
        | "sleep_stop_at_sleep"
        | "sleep_worked_other"
        | "sleep_stop_start_new" => {
            let timesheet = app.state::<Arc<TimesheetIntegration>>();
            let timer_state = app.state::<Arc<Mutex<TimerState>>>();
            let sleep_wake_state = app.state::<Arc<Mutex<SleepWakeState>>>();
            let action = event_id.strip_prefix("sleep_").unwrap_or(event_id);
            if let Err(e) = tauri::async_runtime::block_on(execute_sleep_action(
                app,
                action,
                &timesheet,
                &timer_state,
                &sleep_wake_state,
            )) {
                eprintln!("Failed to handle sleep action {action}: {e}");
            }
        }
        "start" => {
            let timesheet = app.state::<Arc<TimesheetIntegration>>();
            let timer_state = app.state::<Arc<Mutex<TimerState>>>();

            // Start timer without issue key from menu
            if let Err(e) =
                tauri::async_runtime::block_on(async { timesheet.start_timer(None, None).await })
            {
                eprintln!("Failed to start timer: {e}");
            } else {
                timer_state
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner)
                    .start();
                update_tray_menu(app, true);
                let _ = app.emit("timer-started", ());
            }
        }
        "stop" => {
            let timesheet = app.state::<Arc<TimesheetIntegration>>();
            let timer_state = app.state::<Arc<Mutex<TimerState>>>();

            if let Some(_session) =
                tauri::async_runtime::block_on(async { timesheet.stop_timer(None).await })
            {
                timer_state
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner)
                    .stop();
                update_tray_menu(app, false);
                let _ = app.emit("session-updated", ());
            } else {
                eprintln!("No active timer to stop");
            }
        }
        "refresh" => {
            // Open the same Sync with Jira dialog used by the in-app sync controls.
            focus_main_window(app);
            let _ = app.emit("open-sync-dialog", ());
        }
        "week_view" => {
            show_main_window(app, "/week");
        }
        "sessions" => {
            show_main_window(app, "/sessions");
        }
        "settings" => {
            show_main_window(app, "/settings");
        }
        "quit" => {
            let timesheet = app.state::<Arc<TimesheetIntegration>>();
            let timer_state = app.state::<Arc<Mutex<TimerState>>>();

            if timer_state
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .is_running()
            {
                let _ = tauri::async_runtime::block_on(async { timesheet.stop_timer(None).await });
            }
            app.exit(0);
        }
        _ => {}
    }
}

#[allow(clippy::too_many_lines)] // Main function contains app setup
fn main() {
    env_logger::Builder::from_env(env_logger::Env::default().default_filter_or("info")).init();

    tauri::Builder::default()
        .plugin(tauri_plugin_shell::init())
        .plugin(tauri_plugin_notification::init())
        .setup(|app| {
            // Initialize timesheet integration - try with Jira first, fall back to local-only
            let timesheet_integration = match TimesheetIntegration::new() {
                Ok(integration) => {
                    eprintln!("✓ Timesheet integration initialized with Jira support");
                    Arc::new(integration)
                }
                Err(e) => {
                    eprintln!("⚠ Jira integration unavailable: {e}");
                    eprintln!("  Falling back to local-only mode (no Jira sync)");
                    eprintln!("  To enable Jira sync:");
                    eprintln!("  1. Create config: ~/Library/Preferences/com.norn.timesheet");
                    eprintln!("  2. Or run: cd ~/timesheet && cargo run --bin timesheet init");

                    // Fall back to local-only mode
                    Arc::new(
                        TimesheetIntegration::new_local_only()
                            .expect("Failed to initialize in local-only mode"),
                    )
                }
            };

            // Check if there's an active timer and restore the UI state
            let timer_state = Arc::new(Mutex::new(TimerState::new()));
            if let Ok(Some(active_timer)) = tauri::async_runtime::block_on(async {
                timesheet_integration.get_active_timer().await
            }) {
                eprintln!("✓ Restoring active timer from {}", active_timer.start_date);
                timer_state
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner)
                    .restore_from(active_timer.start_date);
            }

            // Initialize system monitors
            let monitors = SystemMonitors::new();
            monitors.start(app.handle());

            // Initialize sleep wake state
            let sleep_wake_state = Arc::new(Mutex::new(SleepWakeState::new()));

            // Track sync status for UI reporting
            let sync_status_state = Arc::new(Mutex::new(SyncStatusState::default()));

            // Set up state management
            app.manage(timesheet_integration);
            app.manage(timer_state.clone());
            app.manage(sleep_wake_state.clone());
            app.manage(sync_status_state);

            // Listen for sleep-wake-detected events
            let app_for_sleep = app.handle().clone();
            let sleep_state_clone = sleep_wake_state.clone();
            app.listen("sleep-wake-detected", move |event| {
                eprintln!("💤 Sleep-wake detected event received");

                // Parse the JSON payload
                if let Ok(payload) = serde_json::from_str::<serde_json::Value>(event.payload()) {
                    let duration = payload
                        .get("sleepDuration")
                        .and_then(|v| v.as_str())
                        .unwrap_or("unknown");
                    let sleep_start_str = payload
                        .get("sleepStartTime")
                        .and_then(|v| v.as_str())
                        .unwrap_or("");
                    let duration_secs = payload
                        .get("sleepDurationSeconds")
                        .and_then(serde_json::Value::as_i64)
                        .unwrap_or(0);

                    if let Ok(sleep_start) = DateTime::parse_from_rfc3339(sleep_start_str) {
                        eprintln!(
                            "💤 Setting sleep wake state: duration={duration}, start={sleep_start}"
                        );
                        sleep_state_clone
                            .lock()
                            .unwrap_or_else(std::sync::PoisonError::into_inner)
                            .set_awaiting_response(
                                duration.to_string(),
                                sleep_start.with_timezone(&Utc),
                                duration_secs,
                            );

                        // Update menu on a separate thread to avoid runtime conflicts
                        let app_clone = app_for_sleep.clone();
                        thread::spawn(move || {
                            update_tray_menu(&app_clone, true);
                        });
                    } else {
                        eprintln!("❌ Failed to parse sleep start time");
                    }
                } else {
                    eprintln!("❌ Failed to parse sleep-wake-detected payload");
                }
            });

            // Listen for notification click events
            let app_for_notification = app.handle().clone();
            app.listen("notification", move |event| {
                eprintln!("🔔 Notification event received: {:?}", event.payload());

                // When a notification is clicked, focus the main window
                show_main_window(&app_for_notification, "/sessions");
                eprintln!("✅ Focused main window");
            });

            // Create tray menu
            let tray_menu = create_tray_menu(app.handle())?;

            // Load the SF Symbol icon exported from macOS
            let icon_bytes = include_bytes!("../icons/tray_icon.png");
            let img = image::load_from_memory(icon_bytes)?;
            let rgba = img.to_rgba8();
            let (width, height) = rgba.dimensions();
            let icon = Image::new_owned(rgba.into_raw(), width, height);

            // Create tray icon with template mode for macOS (auto light/dark mode)
            let _tray_icon = TrayIconBuilder::with_id("main-tray")
                .icon_templated(icon) // Template icon for automatic light/dark inversion
                .title("00:00:00") // Initial time display
                .tooltip("Timesheet")
                .menu(&tray_menu)
                .show_menu_on_left_click(true)
                .on_menu_event(handle_menu_event)
                .on_tray_icon_event(handle_tray_event)
                .build(app)?;

            // Start timer update loop
            let app_handle = app.handle().clone();
            let timer_state_clone = timer_state.clone();
            std::thread::spawn(move || loop {
                std::thread::sleep(std::time::Duration::from_secs(1));
                let state = timer_state_clone
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner);
                let time = state.get_elapsed_time();
                let in_progress = state.is_running();
                drop(state);

                // Always update the tray title so it reflects live elapsed time
                if let Some(tray) = app_handle.tray_by_id("main-tray") {
                    let _ = tray.set_title(Some(&time));
                }

                // Only emit the event to the UI when a timer is actually running —
                // no need to wake the webview every second when nothing is changing.
                if in_progress {
                    let _ =
                        app_handle.emit("timer-update", TimerUpdatePayload { time, in_progress });
                }
            });

            Ok(())
        })
        .on_window_event(|window, event| {
            if let WindowEvent::CloseRequested { api, .. } = event {
                if should_hide_window_on_close(window.label()) {
                    // Keep the tray app alive; Quit in the tray menu calls
                    // `app.exit(0)` explicitly.
                    api.prevent_close();
                    let _ = window.hide();
                }
            }
        })
        .invoke_handler(tauri::generate_handler![
            start_timer,
            stop_timer,
            update_active_timer,
            discard_active_timer,
            get_active_timer,
            get_current_time,
            is_in_progress,
            handle_sleep_stop,
            handle_sleep_continue,
            sleep_action,
            test_sleep_notification,
            get_all_sessions,
            get_session,
            add_session,
            update_session,
            delete_session,
            update_session_tags,
            refresh_from_jira,
            refresh_all_from_jira,
            push_drafts,
            get_sync_status,
            get_hidden_sessions,
            restore_session,
            link_draft,
            assign_issue_to_session,
            get_all_jira_issues,
            list_jira_projects,
            get_app_info,
            backup_database_now,
            open_backup_folder,
            export_sessions,
            get_jira_config,
            save_jira_config,
            test_jira_connection,
            remove_jira_config,
            start_oauth_flow,
            exchange_oauth_code,
            get_oauth_user_info,
            // Connection health
            verify_jira_connection,
        ])
        .run(tauri::generate_context!())
        .expect("error while running tauri application");
}

#[cfg(test)]
mod tests {
    #[test]
    fn sync_menu_display_reflects_sync_state_and_drafts() {
        let disabled = sync_menu_display(SyncMenuStatus::Disabled);
        assert_eq!(disabled.subtext, "Jira not configured");
        assert!(disabled.marker.is_none());

        let syncing = sync_menu_display(SyncMenuStatus::Syncing);
        assert_eq!(syncing.subtext, "Syncing…");

        let drafts = sync_menu_display(SyncMenuStatus::Drafts {
            draft_count: 1,
            local_only_count: 2,
        });
        assert_eq!(drafts.subtext, "1 draft to upload · 2 without issue key");
        assert_eq!(drafts.marker, Some(SYNC_MARKER_ORANGE));

        let attention = sync_menu_display(SyncMenuStatus::NeedsAttention {
            draft_count: 1,
            local_only_count: 0,
        });
        assert_eq!(attention.subtext, "Needs attention · 1 draft to upload");
        assert_eq!(attention.marker, Some(SYNC_MARKER_RED));

        let never = sync_menu_display(SyncMenuStatus::NotSynced {
            local_only_count: 0,
        });
        assert_eq!(never.subtext, "Not synced yet");
        assert_eq!(never.marker, Some(SYNC_MARKER_ORANGE));

        let up_to_date = sync_menu_display(SyncMenuStatus::UpToDate {
            local_only_count: 0,
        });
        assert_eq!(up_to_date.subtext, "Up to date");
        assert!(up_to_date.marker.is_none());
    }

    #[test]
    fn sync_menu_display_handles_plurals_and_local_only_counts() {
        let drafts = sync_menu_display(SyncMenuStatus::Drafts {
            draft_count: 3,
            local_only_count: 2,
        });
        assert_eq!(drafts.subtext, "3 drafts to upload · 2 without issue key");
        assert_eq!(drafts.marker, Some(SYNC_MARKER_ORANGE));

        let attention = sync_menu_display(SyncMenuStatus::NeedsAttention {
            draft_count: 0,
            local_only_count: 1,
        });
        assert_eq!(attention.subtext, "Needs attention · 1 without issue key");
        assert_eq!(attention.marker, Some(SYNC_MARKER_RED));

        let up_to_date = sync_menu_display(SyncMenuStatus::UpToDate {
            local_only_count: 1,
        });
        assert_eq!(up_to_date.subtext, "Up to date · 1 without issue key");
        assert!(up_to_date.marker.is_none());
    }

    #[test]
    fn sync_marker_icon_draws_a_centered_dot() {
        assert!(sync_marker_icon(None).is_none());

        let image = sync_marker_icon(Some(SYNC_MARKER_ORANGE)).expect("marker icon");
        assert_eq!(image.width(), 16);
        assert_eq!(image.height(), 16);
        let rgba = image.rgba();
        assert_eq!(&rgba[0..4], &[0, 0, 0, 0]);

        let center = (8 * 16 + 8) * 4;
        assert_eq!(&rgba[center..center + 4], &SYNC_MARKER_ORANGE[..]);
    }

    use super::*;

    fn utc(value: &str) -> DateTime<Utc> {
        DateTime::parse_from_rfc3339(value)
            .expect("valid rfc3339")
            .with_timezone(&Utc)
    }

    #[test]
    fn summarize_sync_errors_returns_none_when_clean() {
        assert_eq!(summarize_sync_errors(&[], &[]), None);
    }

    #[test]
    fn summarize_sync_errors_reports_fetch_and_upload_errors() {
        let fetch = vec!["ABC-1: timeout".to_string(), "ABC-2: 500".to_string()];
        let upload = vec!["Draft draft-1: rejected".to_string()];
        let summary = summarize_sync_errors(&fetch, &upload).expect("summary");
        assert!(summary.contains("Jira fetch errors (2): ABC-1: timeout; ABC-2: 500"));
        assert!(summary.contains("Draft upload errors (1): Draft draft-1: rejected"));
    }

    #[test]
    fn summarize_sync_errors_caps_long_lists() {
        let fetch = vec![
            "a".to_string(),
            "b".to_string(),
            "c".to_string(),
            "d".to_string(),
        ];
        let summary = summarize_sync_errors(&fetch, &[]).expect("summary");
        assert_eq!(summary, "Jira fetch errors (4): a; b; c; +1 more");
    }

    #[test]
    fn mark_sync_error_preserves_last_success_timestamp() {
        let previous = utc("2026-12-20T09:00:00Z");
        let mut state = SyncStatusState {
            last_success_at: Some(previous),
            last_error: None,
            syncing: true,
        };
        mark_sync_error(&mut state, "Jira fetch errors (1): ABC-1: timeout");
        assert_eq!(state.last_success_at, Some(previous));
        assert_eq!(
            state.last_error.as_deref(),
            Some("Jira fetch errors (1): ABC-1: timeout")
        );
        assert!(!state.syncing);
    }

    #[test]
    fn mark_sync_succeeded_clears_previous_error() {
        let completed = utc("2026-12-22T12:00:00Z");
        let mut state = SyncStatusState {
            last_success_at: None,
            last_error: Some("old error".to_string()),
            syncing: true,
        };
        mark_sync_succeeded(&mut state, completed);
        assert_eq!(state.last_success_at, Some(completed));
        assert_eq!(state.last_error, None);
        assert!(!state.syncing);
    }

    #[test]
    fn main_window_close_is_intercepted_to_hide_to_tray() {
        assert!(should_hide_window_on_close("main"));
        assert!(!should_hide_window_on_close("other"));
    }

    #[test]
    fn export_format_parse_accepts_csv_and_json_only() {
        assert_eq!(ExportFormat::parse("csv").unwrap(), ExportFormat::Csv);
        assert_eq!(ExportFormat::parse(" JSON ").unwrap(), ExportFormat::Json);
        assert!(ExportFormat::parse("xml").is_err());
    }

    #[test]
    fn export_filename_includes_milliseconds_and_extension() {
        let first = utc("2026-12-22T09:05:07.123Z");
        let second = utc("2026-12-22T09:05:07.124Z");
        assert_eq!(
            export_filename(ExportFormat::Csv, &first),
            "timesheet-export-20261222-090507-123.csv"
        );
        assert_eq!(
            export_filename(ExportFormat::Json, &first),
            "timesheet-export-20261222-090507-123.json"
        );
        assert_ne!(
            export_filename(ExportFormat::Csv, &first),
            export_filename(ExportFormat::Csv, &second)
        );
    }

    #[test]
    fn csv_escape_quotes_separators_and_doubles_quotes() {
        assert_eq!(csv_escape("plain"), "plain");
        assert_eq!(csv_escape("a,b"), "\"a,b\"");
        assert_eq!(csv_escape("say \"hi\""), "\"say \"\"hi\"\"\"");
        assert_eq!(csv_escape("line1\nline2"), "\"line1\nline2\"");
    }

    #[test]
    fn sessions_to_csv_writes_header_and_escapes_fields() {
        let start = utc("2026-12-22T09:00:00Z");
        let end = utc("2026-12-22T10:30:00Z");
        let mut session = WorkSession::new(start, Some(end));
        session.id = "s1".to_string();
        session.issue_key = Some("ABC-1".to_string());
        session.comment = Some("Worked, with \"quotes\"".to_string());
        session.synced_to_tracker = true;

        let csv = sessions_to_csv(&[session]);
        let mut lines = csv.lines();
        assert_eq!(
            lines.next(),
            Some("id,issue_key,start_date,end_date,comment,duration_seconds,synced_to_tracker")
        );
        assert_eq!(
            lines.next(),
            Some(
                "s1,ABC-1,2026-12-22T09:00:00+00:00,2026-12-22T10:30:00+00:00,\"Worked, with \"\"quotes\"\"\",5400,true"
            )
        );
    }
}
