//! Tauri commands for Recorder - Steps. Anything that reads or writes the session folder, opens
//! a window, or waits for the worker runs on a blocking thread.

use tauri::{AppHandle, State};

use super::{
    ExportRequest, SessionEntry, SessionPatch, SessionView, StartRequest, Steps, StepsFile,
    StepsState, StepsStatus,
};

async fn blocking<T: Send + 'static>(
    task: impl FnOnce() -> Result<T, String> + Send + 'static,
) -> Result<T, String> {
    tauri::async_runtime::spawn_blocking(task)
        .await
        .map_err(|error| error.to_string())?
}

#[tauri::command]
pub fn steps_state(steps: State<'_, Steps>) -> StepsState {
    steps.state()
}

#[tauri::command]
pub fn steps_save(steps: State<'_, Steps>, settings: StepsFile) -> Result<StepsState, String> {
    steps.save(settings)
}

#[tauri::command]
pub async fn steps_start(app: AppHandle, request: StartRequest) -> Result<StepsStatus, String> {
    blocking(move || super::start(&app, request)).await
}

#[tauri::command]
pub async fn steps_stop(app: AppHandle) -> Result<SessionEntry, String> {
    blocking(move || super::stop_and_open(&app)).await
}

#[tauri::command]
pub fn steps_pause(app: AppHandle) -> Result<StepsStatus, String> {
    super::pause(&app)
}

#[tauri::command]
pub fn steps_resume(app: AppHandle) -> Result<StepsStatus, String> {
    super::resume(&app)
}

#[tauri::command]
pub fn steps_status() -> StepsStatus {
    super::status()
}

#[tauri::command]
pub fn steps_set_mask(app: AppHandle, masked: bool) -> Result<StepsStatus, String> {
    super::set_masked(&app, masked)
}

#[tauri::command]
pub fn steps_add_comment(text: String) -> Result<(), String> {
    super::add_comment(text)
}

#[tauri::command]
pub fn steps_add_screenshot() -> Result<(), String> {
    super::add_screenshot()
}

#[tauri::command]
pub async fn steps_controls_mode(app: AppHandle, mode: String) -> Result<(), String> {
    blocking(move || super::set_controls_mode(&app, &mode)).await
}

#[tauri::command]
pub async fn steps_library() -> Result<Vec<SessionEntry>, String> {
    blocking(|| Ok(super::library_list())).await
}

#[tauri::command]
pub async fn steps_session(id: String) -> Result<SessionView, String> {
    blocking(move || super::library_session(&id)).await
}

#[tauri::command]
pub async fn steps_update_session(patch: SessionPatch) -> Result<SessionView, String> {
    blocking(move || super::library_update(patch)).await
}

#[tauri::command]
pub async fn steps_rename(id: String, title: String) -> Result<SessionView, String> {
    blocking(move || {
        super::library_update(SessionPatch {
            id,
            title: Some(title),
            steps: None,
        })
    })
    .await
}

#[tauri::command]
pub async fn steps_insert_comment(
    id: String,
    index: usize,
    text: String,
) -> Result<SessionView, String> {
    blocking(move || super::library_insert_comment(&id, index, &text)).await
}

#[tauri::command]
pub async fn steps_delete(id: String) -> Result<(), String> {
    blocking(move || super::library_delete(&id)).await
}

#[tauri::command]
pub async fn steps_image(id: String, file: String) -> Result<String, String> {
    blocking(move || super::library_image(&id, &file)).await
}

#[tauri::command]
pub fn steps_targets() -> Vec<super::targets::RecordingTarget> {
    super::targets::list()
}

#[tauri::command]
pub async fn steps_export(app: AppHandle, request: ExportRequest) -> Result<String, String> {
    blocking(move || super::library_export(&app, request)).await
}

#[tauri::command]
pub async fn steps_copy_text(id: String) -> Result<(), String> {
    blocking(move || super::library_copy_text(&id)).await
}
