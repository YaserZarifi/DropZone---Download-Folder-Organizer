use rusqlite::{params, Connection};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{collections::HashMap, fs::{self, File, OpenOptions}, io::{Read, Write}, path::{Path, PathBuf}, sync::{atomic::{AtomicBool, Ordering}, Arc, Mutex}, time::{Duration, Instant}};
use tauri::{Emitter, Manager};

#[derive(Serialize, Clone)]
struct FileItem { path: String, name: String, category: String, bytes: u64, modified: String, hash: String }
#[derive(Serialize, Clone)]
struct ScanResult { root: String, files: Vec<FileItem>, folders: usize, directories: Vec<String>, inaccessible: usize, duplicate_groups: Vec<Vec<String>> }
#[derive(Serialize, Clone)]
struct ScanProgress { scan_id: String, root: String, index: usize, total: usize, files: usize, folders: usize, bytes: u64, current_path: String }
#[derive(Serialize, Clone)]
struct ScanComplete { scan_id: String, scans: Vec<ScanResult> }
#[derive(Serialize, Clone)]
struct ScanStopped { scan_id: String, root: String }
#[derive(Serialize, Clone)]
struct ScanFailure { scan_id: String, message: String }
#[derive(Serialize)]
struct MoveResult { batch_id: String, moved: usize, failures: Vec<String> }
#[derive(Serialize, Deserialize)]
struct ApprovedOperation { root: String, source: String, destination: String, expected_hash: String, #[serde(default)] is_directory: bool }
#[derive(Serialize)]
struct ActivityRecord {
    id: i64,
    batch_id: Option<String>,
    kind: String,
    title: String,
    detail: String,
    status: String,
    source_path: Option<String>,
    destination_path: Option<String>,
    created_at: String,
    can_undo: bool,
}

#[derive(Default)]
struct ScanTasks(Arc<Mutex<HashMap<String, Arc<AtomicBool>>>>);

struct ScanContext {
    app: tauri::AppHandle,
    scan_id: String,
    cancellation: Arc<AtomicBool>,
    total: usize,
    files: usize,
    folders: usize,
    bytes: u64,
    root_index: usize,
    root: String,
    last_progress: Instant,
}

impl ScanContext {
    fn emit_progress(&mut self, path: &Path, force: bool) {
        if force || self.last_progress.elapsed() >= Duration::from_millis(150) {
            let _ = self.app.emit("scan-progress", ScanProgress {
                scan_id: self.scan_id.clone(),
                root: self.root.clone(),
                index: self.root_index,
                total: self.total,
                files: self.files,
                folders: self.folders,
                bytes: self.bytes,
                current_path: path.to_string_lossy().into_owned(),
            });
            self.last_progress = Instant::now();
        }
    }
}

fn copy_verified_and_remove(source: &Path, destination: &Path, expected_hash: &str) -> Result<(), String> {
    let mut input = File::open(source).map_err(|e| format!("Could not open source: {e}"))?;
    let mut output = OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(destination)
        .map_err(|e| format!("Could not safely create destination: {e}"))?;

    let copied = (|| -> Result<(), String> {
        let mut digest = Sha256::new();
        let mut buffer = [0u8; 64 * 1024];
        loop {
            let count = input.read(&mut buffer).map_err(|e| format!("Could not read source: {e}"))?;
            if count == 0 { break; }
            output.write_all(&buffer[..count]).map_err(|e| format!("Could not write destination: {e}"))?;
            digest.update(&buffer[..count]);
        }
        output.sync_all().map_err(|e| format!("Could not finish writing destination: {e}"))?;
        if format!("{:x}", digest.finalize()) != expected_hash {
            return Err("Source changed while it was being copied; the original was kept.".to_string());
        }
        Ok(())
    })();
    drop(output);

    if let Err(error) = copied {
        let _ = fs::remove_file(destination);
        return Err(error);
    }
    if let Err(error) = fs::remove_file(source) {
        let _ = fs::remove_file(destination);
        return Err(format!("Could not remove the original, so the copy was removed too: {error}"));
    }
    Ok(())
}

fn categorize(path: &Path) -> &'static str {
    let ext = path.extension().and_then(|v| v.to_str()).unwrap_or("").to_ascii_lowercase();
    match ext.as_str() {
        "pdf"|"doc"|"docx"|"txt"|"odt"|"rtf" => "Documents",
        "png"|"jpg"|"jpeg"|"svg"|"gif"|"webp"|"bmp"|"heic" => "Images",
        "mp4"|"mkv"|"mov"|"avi"|"webm" => "Videos",
        "mp3"|"wav"|"flac"|"aac"|"ogg"|"m4a" => "Audio",
        "zip"|"rar"|"7z"|"tar"|"gz" => "Archives",
        "msi"|"dmg"|"pkg"|"deb"|"rpm"|"appimage" => "Installers",
        "exe"|"dll"|"pak"|"bin"|"dat"|"so"|"dylib"|"xex"|"obb"|"wad" => "Programs & games",
        "rs"|"js"|"ts"|"tsx"|"jsx"|"py"|"java"|"c"|"cpp"|"go"|"html"|"css"|"json"|"yml"|"yaml" => "Code",
        "ttf"|"otf"|"woff"|"woff2" => "Fonts",
        "xls"|"xlsx"|"csv"|"ppt"|"pptx"|"ods" => "Spreadsheets & slides",
        _ => "Other",
    }
}

fn visit(dir: &Path, files: &mut Vec<FileItem>, directories: &mut Vec<String>, inaccessible: &mut usize, context: &mut ScanContext) -> bool {
    if context.cancellation.load(Ordering::Relaxed) { return true; }
    context.emit_progress(dir, false);
    let entries = match fs::read_dir(dir) { Ok(v) => v, Err(_) => { *inaccessible += 1; return false; } };
    for entry in entries {
        if context.cancellation.load(Ordering::Relaxed) { return true; }
        let entry = match entry { Ok(v) => v, Err(_) => { *inaccessible += 1; continue; } };
        let path = entry.path();
        let ty = match entry.file_type() { Ok(v) => v, Err(_) => { *inaccessible += 1; continue; } };
        if ty.is_symlink() { continue; }
        if ty.is_dir() {
            context.folders += 1;
            directories.push(path.to_string_lossy().into_owned());
            if visit(&path, files, directories, inaccessible, context) { return true; }
            continue;
        }
        if !ty.is_file() { continue; }
        let meta = match entry.metadata() { Ok(v) => v, Err(_) => { *inaccessible += 1; continue; } };
        let mut digest = Sha256::new();
        let mut hash_file = match File::open(&path) { Ok(v) => v, Err(_) => { *inaccessible += 1; continue; } };
        let mut buffer = [0u8; 64 * 1024];
        let mut hash_failed = false;
        loop {
            if context.cancellation.load(Ordering::Relaxed) { return true; }
            match hash_file.read(&mut buffer) { Ok(0) => break, Ok(n) => digest.update(&buffer[..n]), Err(_) => { hash_failed = true; break; } }
        }
        if hash_failed { *inaccessible += 1; continue; }
        let name = path.file_name().and_then(|v| v.to_str()).unwrap_or("(unnamed)").to_string();
        let modified = meta.modified().ok().and_then(|v| v.duration_since(std::time::UNIX_EPOCH).ok()).map(|v| v.as_secs().to_string()).unwrap_or_default();
        files.push(FileItem { path: path.to_string_lossy().into_owned(), name, category: categorize(&path).to_string(), bytes: meta.len(), modified, hash: format!("{:x}", digest.finalize()) });
        context.files += 1;
        context.bytes += meta.len();
        context.emit_progress(&path, false);
    }
    false
}

#[tauri::command]
fn start_scan(app: tauri::AppHandle, tasks: tauri::State<'_, ScanTasks>, scan_id: String, paths: Vec<String>) -> Result<(), String> {
    let cancellation = Arc::new(AtomicBool::new(false));
    tasks.0.lock().map_err(|_| "Scan task registry is unavailable".to_string())?.insert(scan_id.clone(), cancellation.clone());
    let task_map = tasks.0.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let context = ScanContext {
            app: app.clone(), scan_id: scan_id.clone(), cancellation: cancellation.clone(),
            total: paths.len(), files: 0, folders: 0, bytes: 0, root_index: 0,
            root: String::new(), last_progress: Instant::now(),
        };
        match scan_folders_sync(paths, context) {
            Ok(scans) => { let _ = app.emit("scan-complete", ScanComplete { scan_id: scan_id.clone(), scans }); }
            Err(message) if cancellation.load(Ordering::Relaxed) => {
                let _ = app.emit("scan-cancelled", ScanStopped { scan_id: scan_id.clone(), root: message });
            }
            Err(message) => { let _ = app.emit("scan-failed", ScanFailure { scan_id: scan_id.clone(), message }); }
        }
        if let Ok(mut map) = task_map.lock() { map.remove(&scan_id); }
    });
    Ok(())
}

#[tauri::command]
fn cancel_scan(tasks: tauri::State<'_, ScanTasks>, scan_id: String) -> Result<bool, String> {
    let tasks = tasks.0.lock().map_err(|_| "Scan task registry is unavailable".to_string())?;
    if let Some(cancellation) = tasks.get(&scan_id) {
        cancellation.store(true, Ordering::Relaxed);
        Ok(true)
    } else {
        Ok(false)
    }
}

fn scan_folders_sync(paths: Vec<String>, mut context: ScanContext) -> Result<Vec<ScanResult>, String> {
    let mut output = Vec::new();
    for (index, raw) in paths.into_iter().enumerate() {
        if context.cancellation.load(Ordering::Relaxed) { return Err(raw); }
        context.root = raw.clone();
        context.root_index = index + 1;
        context.emit_progress(Path::new(&raw), true);
        let root = PathBuf::from(&raw);
        let meta = fs::symlink_metadata(&root).map_err(|e| format!("{raw}: {e}"))?;
        if !meta.is_dir() || meta.file_type().is_symlink() { return Err(format!("Not a regular folder: {raw}")); }
        let mut files = Vec::new(); let mut directories = Vec::new(); let mut inaccessible = 0;
        if visit(&root, &mut files, &mut directories, &mut inaccessible, &mut context) {
            return Err(raw);
        }
        let mut by_hash: HashMap<String, Vec<String>> = HashMap::new();
        for item in &files { by_hash.entry(item.hash.clone()).or_default().push(item.path.clone()); }
        let duplicate_groups = by_hash.into_values().filter(|v| v.len() > 1).collect();
        output.push(ScanResult { root: raw, folders: directories.len(), files, directories, inaccessible, duplicate_groups });
    }
    Ok(output)
}

fn activity_database_path(app: &tauri::AppHandle) -> Result<PathBuf, String> {
    app.path().app_data_dir().map_err(|error| format!("Could not locate the DropZone data folder: {error}"))
}

fn open_activity_database(path: &Path) -> Result<Connection, String> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).map_err(|error| format!("Could not create the DropZone data folder: {error}"))?;
    }
    let connection = Connection::open(path).map_err(|error| format!("Could not open DropZone activity history: {error}"))?;
    connection.execute_batch(
        "PRAGMA journal_mode=WAL;
         CREATE TABLE IF NOT EXISTS activity (
           id INTEGER PRIMARY KEY AUTOINCREMENT,
           batch_id TEXT,
           kind TEXT NOT NULL,
           title TEXT NOT NULL,
           detail TEXT NOT NULL,
           status TEXT NOT NULL,
           source_path TEXT,
           destination_path TEXT,
           expected_hash TEXT,
           created_at TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ','now'))
         );
         CREATE INDEX IF NOT EXISTS activity_created_at_idx ON activity(id DESC);
         CREATE INDEX IF NOT EXISTS activity_batch_idx ON activity(batch_id);"
    ).map_err(|error| format!("Could not prepare DropZone activity history: {error}"))?;
    Ok(connection)
}

fn activity_list_sync(database_path: PathBuf) -> Result<Vec<ActivityRecord>, String> {
    let connection = open_activity_database(&database_path)?;
    let mut statement = connection.prepare(
        "SELECT id, batch_id, kind, title, detail, status, source_path, destination_path, created_at,
                (kind IN ('move', 'folder_move') AND status = 'completed') AS can_undo
         FROM activity ORDER BY id DESC LIMIT 1000"
    ).map_err(|error| error.to_string())?;
    let rows = statement.query_map([], |row| Ok(ActivityRecord {
        id: row.get(0)?, batch_id: row.get(1)?, kind: row.get(2)?, title: row.get(3)?,
        detail: row.get(4)?, status: row.get(5)?, source_path: row.get(6)?,
        destination_path: row.get(7)?, created_at: row.get(8)?, can_undo: row.get(9)?,
    })).map_err(|error| error.to_string())?;
    rows.map(|row| row.map_err(|error| error.to_string())).collect()
}

#[tauri::command]
async fn get_activity(app: tauri::AppHandle) -> Result<Vec<ActivityRecord>, String> {
    let database_path = activity_database_path(&app)?;
    tauri::async_runtime::spawn_blocking(move || activity_list_sync(database_path)).await.map_err(|error| error.to_string())?
}

#[tauri::command]
async fn record_activity(app: tauri::AppHandle, kind: String, title: String, detail: String, status: String) -> Result<(), String> {
    let database_path = activity_database_path(&app)?;
    tauri::async_runtime::spawn_blocking(move || {
        let connection = open_activity_database(&database_path)?;
        connection.execute(
            "INSERT INTO activity (kind, title, detail, status) VALUES (?1, ?2, ?3, ?4)",
            params![kind, title, detail, status],
        ).map_err(|error| error.to_string())?;
        Ok(())
    }).await.map_err(|error| error.to_string())?
}

fn perform_move(operation: &ApprovedOperation) -> Result<(), String> {
    let root_path = fs::canonicalize(&operation.root).map_err(|error| format!("Selected folder is no longer available: {error}"))?;
    let source = PathBuf::from(&operation.source);
    let destination = PathBuf::from(&operation.destination);
    let metadata = fs::symlink_metadata(&source).map_err(|error| format!("Source is no longer available: {error}"))?;
    if metadata.file_type().is_symlink() || (operation.is_directory && !metadata.is_dir()) || (!operation.is_directory && !metadata.is_file()) {
        return Err(format!("Source is no longer the expected item: {}", operation.source));
    }
    let valid_source = source.parent().and_then(|parent| fs::canonicalize(parent).ok()).as_ref() == Some(&root_path);
    let relative = destination.strip_prefix(Path::new(&operation.root)).ok();
    let allowed = ["Documents", "Images", "Videos", "Audio", "Archives", "Installers", "Programs & games", "Code", "Fonts", "Spreadsheets & slides", "Other"];
    let valid_shape = relative.map(|path| {
        let parts: Vec<_> = path.components().collect();
        parts.len() == 2
            && parts.iter().all(|part| matches!(part, std::path::Component::Normal(_)))
            && parts.last().map(|name| name.as_os_str()) == source.file_name()
            && parts[0].as_os_str().to_str().map(|category| allowed.contains(&category)).unwrap_or(false)
    }).unwrap_or(false);
    if !valid_source || !valid_shape { return Err(format!("Path is outside the selected folder: {}", operation.source)); }
    if operation.is_directory && allowed.contains(&source.file_name().and_then(|name| name.to_str()).unwrap_or("")) {
        return Err("Existing category folders cannot be moved as items".to_string());
    }
    if source == destination { return Err(format!("File is already in its category folder: {}", operation.source)); }
    if fs::symlink_metadata(&destination).is_ok() { return Err(format!("Destination already exists: {}", destination.display())); }

    let parent = destination.parent().ok_or_else(|| "Destination has no parent folder".to_string())?;
    fs::create_dir_all(parent).map_err(|error| format!("Could not create destination folder: {error}"))?;
    let canonical_parent = fs::canonicalize(parent).map_err(|error| format!("Could not validate destination folder: {error}"))?;
    let relative_parent = canonical_parent.strip_prefix(&root_path).map_err(|_| "Destination is outside the selected folder".to_string())?;
    let category = relative_parent.components().next().and_then(|part| part.as_os_str().to_str());
    if relative_parent.components().count() != 1 || !category.map(|name| allowed.contains(&name)).unwrap_or(false) {
        return Err("Destination must be inside a category folder within the selected folder".to_string());
    }

    if operation.is_directory {
        return fs::rename(&source, &destination).map_err(|error| format!("Could not move folder {}: {error}", operation.source));
    }

    let mut file = File::open(&source).map_err(|error| format!("Could not recheck {}: {error}", operation.source))?;
    let mut digest = Sha256::new();
    let mut buffer = [0u8; 64 * 1024];
    loop {
        let count = file.read(&mut buffer).map_err(|error| format!("Could not recheck {}: {error}", operation.source))?;
        if count == 0 { break; }
        digest.update(&buffer[..count]);
    }
    if format!("{:x}", digest.finalize()) != operation.expected_hash {
        return Err(format!("Source changed since the scan: {}", operation.source));
    }
    match fs::hard_link(&source, &destination) {
        Ok(()) => {
            if let Err(error) = fs::remove_file(&source) {
                let _ = fs::remove_file(&destination);
                return Err(format!("Could not safely finish moving {}: {error}", operation.source));
            }
            Ok(())
        }
        Err(link_error) => copy_verified_and_remove(&source, &destination, &operation.expected_hash)
            .map_err(|copy_error| format!("Could not safely move {}: {link_error}; copy fallback: {copy_error}", operation.source)),
    }
}

fn apply_moves_sync(operations: Vec<ApprovedOperation>, database_path: PathBuf) -> Result<MoveResult, String> {
    let connection = open_activity_database(&database_path)?;
    let batch_id = uuid::Uuid::new_v4().to_string();
    connection.execute(
        "INSERT INTO activity (batch_id, kind, title, detail, status) VALUES (?1, 'batch', 'Approved organization batch', ?2, 'running')",
        params![batch_id, format!("{} file operation(s) approved", operations.len())],
    ).map_err(|error| format!("Could not record the approved batch: {error}"))?;
    let mut result = MoveResult { batch_id: batch_id.clone(), moved: 0, failures: Vec::new() };
    for operation in operations {
        let title = if operation.is_directory {
            format!("Move folder {}", Path::new(&operation.source).file_name().and_then(|name| name.to_str()).unwrap_or("folder"))
        } else {
            format!("Move {}", Path::new(&operation.source).file_name().and_then(|name| name.to_str()).unwrap_or("file"))
        };
        let activity_kind = if operation.is_directory { "folder_move" } else { "move" };
        connection.execute(
            "INSERT INTO activity (batch_id, kind, title, detail, status, source_path, destination_path, expected_hash)
             VALUES (?1, ?2, ?3, 'Approved and waiting to run', 'pending', ?4, ?5, ?6)",
            params![batch_id, activity_kind, title, operation.source, operation.destination, operation.expected_hash],
        ).map_err(|error| format!("Could not record a file operation before moving it: {error}"))?;
        let activity_id = connection.last_insert_rowid();
        match perform_move(&operation) {
            Ok(()) => {
                connection.execute("UPDATE activity SET status='completed', detail='File moved successfully' WHERE id=?1", [activity_id])
                    .map_err(|error| format!("File moved, but its history status could not be saved: {error}"))?;
                result.moved += 1;
            }
            Err(error) => {
                connection.execute("UPDATE activity SET status='failed', detail=?1 WHERE id=?2", params![error, activity_id])
                    .map_err(|db_error| format!("{error}; could not save the failure to history: {db_error}"))?;
                result.failures.push(error);
            }
        }
    }
    let status = if result.failures.is_empty() { "completed" } else if result.moved == 0 { "failed" } else { "partial" };
    connection.execute(
        "UPDATE activity SET status=?1, detail=?2 WHERE batch_id=?3 AND kind='batch'",
        params![status, format!("{} moved, {} failed", result.moved, result.failures.len()), batch_id],
    ).map_err(|error| format!("Could not finish saving the batch history: {error}"))?;
    Ok(result)
}

#[tauri::command]
async fn apply_moves(app: tauri::AppHandle, operations: Vec<ApprovedOperation>) -> Result<MoveResult, String> {
    let database_path = activity_database_path(&app)?;
    tauri::async_runtime::spawn_blocking(move || apply_moves_sync(operations, database_path)).await.map_err(|error| error.to_string())?
}

fn hash_path(path: &Path) -> Result<String, String> {
    let mut file = File::open(path).map_err(|error| error.to_string())?;
    let mut digest = Sha256::new();
    let mut buffer = [0u8; 64 * 1024];
    loop {
        let count = file.read(&mut buffer).map_err(|error| error.to_string())?;
        if count == 0 { break; }
        digest.update(&buffer[..count]);
    }
    Ok(format!("{:x}", digest.finalize()))
}

fn undo_move_sync(activity_id: i64, database_path: PathBuf) -> Result<(), String> {
    let connection = open_activity_database(&database_path)?;
    let (kind, source, destination, expected_hash, status): (String, String, String, String, String) = connection.query_row(
        "SELECT kind, source_path, destination_path, expected_hash, status FROM activity WHERE id=?1 AND kind IN ('move','folder_move')",
        [activity_id],
        |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?, row.get(4)?)),
    ).map_err(|error| format!("Could not find this file operation: {error}"))?;
    if status != "completed" { return Err("This operation is not in a completed state and cannot be undone.".to_string()); }
    let source_path = PathBuf::from(source);
    let destination_path = PathBuf::from(destination);
    if fs::symlink_metadata(&source_path).is_ok() { return Err(format!("Cannot undo because the original path already exists: {}", source_path.display())); }
    let destination_metadata = fs::symlink_metadata(&destination_path).map_err(|error| format!("Cannot undo because the moved file is missing: {error}"))?;
    if kind == "folder_move" {
        if !destination_metadata.is_dir() || destination_metadata.file_type().is_symlink() {
            return Err("Cannot undo because the moved folder is no longer a regular folder.".to_string());
        }
        if let Some(parent) = source_path.parent() {
            if !parent.is_dir() { return Err("Cannot undo because the original parent folder is unavailable.".to_string()); }
        }
        fs::rename(&destination_path, &source_path).map_err(|error| format!("Could not restore the folder: {error}"))?;
        connection.execute("UPDATE activity SET status='undone', detail='Restored folder with all contents intact' WHERE id=?1", [activity_id])
            .map_err(|error| format!("Folder restored, but its history status could not be saved: {error}"))?;
        return Ok(());
    }
    if !destination_metadata.is_file() || destination_metadata.file_type().is_symlink() {
        return Err("Cannot undo because the moved path is no longer a regular file.".to_string());
    }
    if hash_path(&destination_path)? != expected_hash {
        return Err("Cannot undo because the moved file has changed since DropZone organized it.".to_string());
    }
    if let Some(parent) = source_path.parent() {
        fs::create_dir_all(parent).map_err(|error| format!("Could not restore the original folder: {error}"))?;
    }
    match fs::hard_link(&destination_path, &source_path) {
        Ok(()) => {
            if let Err(error) = fs::remove_file(&destination_path) {
                let _ = fs::remove_file(&source_path);
                return Err(format!("Could not safely finish undoing this move: {error}"));
            }
        }
        Err(link_error) => copy_verified_and_remove(&destination_path, &source_path, &expected_hash)
            .map_err(|error| format!("Could not safely undo this move: {link_error}; copy fallback: {error}"))?,
    }
    connection.execute("UPDATE activity SET status='undone', detail='Restored to the original location' WHERE id=?1", [activity_id])
        .map_err(|error| format!("File restored, but its history status could not be saved: {error}"))?;
    Ok(())
}

#[tauri::command]
async fn undo_move(app: tauri::AppHandle, activity_id: i64) -> Result<(), String> {
    let database_path = activity_database_path(&app)?;
    tauri::async_runtime::spawn_blocking(move || undo_move_sync(activity_id, database_path)).await.map_err(|error| error.to_string())?
}

#[cfg(test)]
mod tests {
    use super::{activity_list_sync, apply_moves_sync, categorize, hash_path, undo_move_sync, ApprovedOperation};
    use std::{fs, path::Path, time::{SystemTime, UNIX_EPOCH}};

    fn temporary_workspace() -> std::path::PathBuf {
        let nonce = SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos();
        std::env::temp_dir().join(format!("dropzone-test-{}-{nonce}", std::process::id()))
    }

    #[test]
    fn categorizes_common_file_types() {
        assert_eq!(categorize(Path::new("invoice.pdf")), "Documents");
        assert_eq!(categorize(Path::new("photo.webp")), "Images");
        assert_eq!(categorize(Path::new("archive.7z")), "Archives");
        assert_eq!(categorize(Path::new("table.csv")), "Spreadsheets & slides");
        assert_eq!(categorize(Path::new("game.exe")), "Programs & games");
        assert_eq!(categorize(Path::new("content.pak")), "Programs & games");
    }

    #[test]
    fn keeps_unknown_extensions_in_other() {
        assert_eq!(categorize(Path::new("mystery.filetype")), "Other");
        assert_eq!(categorize(Path::new("no-extension")), "Other");
    }

    #[test]
    fn approved_move_is_saved_and_can_be_safely_undone() {
        let workspace = temporary_workspace();
        let root = workspace.join("Downloads");
        fs::create_dir_all(&root).unwrap();
        let source = root.join("photo.jpg");
        fs::write(&source, b"sample image bytes").unwrap();
        let hash = hash_path(&source).unwrap();
        let operation = ApprovedOperation {
            root: root.to_string_lossy().into_owned(),
            source: source.to_string_lossy().into_owned(),
            destination: root.join("Images/photo.jpg").to_string_lossy().into_owned(),
            expected_hash: hash,
            is_directory: false,
        };
        let database = workspace.join("activity.sqlite");

        let result = apply_moves_sync(vec![operation], database.clone()).unwrap();
        assert_eq!(result.moved, 1);
        assert!(!source.exists());
        let moved_path = root.join("Images/photo.jpg");
        assert_eq!(fs::read(&moved_path).unwrap(), b"sample image bytes");

        let move_record = activity_list_sync(database.clone()).unwrap().into_iter().find(|item| item.kind == "move").unwrap();
        assert!(move_record.can_undo);
        undo_move_sync(move_record.id, database.clone()).unwrap();
        assert!(source.exists());
        assert!(!moved_path.exists());
        let restored = activity_list_sync(database).unwrap().into_iter().find(|item| item.id == move_record.id).unwrap();
        assert_eq!(restored.status, "undone");
        assert!(!restored.can_undo);

        fs::remove_dir_all(workspace).unwrap();
    }

    #[test]
    fn approved_folder_move_keeps_all_contents_intact_and_can_be_undone() {
        let workspace = temporary_workspace();
        let root = workspace.join("Downloads");
        let game = root.join("Example Game");
        let nested = game.join("data").join("assets.pak");
        fs::create_dir_all(nested.parent().unwrap()).unwrap();
        fs::write(&nested, b"game data stays in place").unwrap();
        let database = workspace.join("activity.sqlite");
        let operation = ApprovedOperation {
            root: root.to_string_lossy().into_owned(),
            source: game.to_string_lossy().into_owned(),
            destination: root.join("Programs & games/Example Game").to_string_lossy().into_owned(),
            expected_hash: String::new(),
            is_directory: true,
        };

        let result = apply_moves_sync(vec![operation], database.clone()).unwrap();
        assert_eq!(result.moved, 1);
        let moved_folder = root.join("Programs & games/Example Game");
        assert!(!game.exists());
        assert_eq!(fs::read(moved_folder.join("data/assets.pak")).unwrap(), b"game data stays in place");

        let move_record = activity_list_sync(database.clone()).unwrap().into_iter().find(|item| item.kind == "folder_move").unwrap();
        assert!(move_record.can_undo);
        undo_move_sync(move_record.id, database.clone()).unwrap();
        assert!(game.is_dir());
        assert_eq!(fs::read(nested).unwrap(), b"game data stays in place");
        let restored = activity_list_sync(database).unwrap().into_iter().find(|item| item.id == move_record.id).unwrap();
        assert_eq!(restored.status, "undone");
        assert!(!restored.can_undo);

        fs::remove_dir_all(workspace).unwrap();
    }
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        .manage(ScanTasks::default())
        .plugin(tauri_plugin_dialog::init())
        .invoke_handler(tauri::generate_handler![start_scan, cancel_scan, apply_moves, get_activity, record_activity, undo_move])
        .run(tauri::generate_context!())
        .expect("error while running DropZone");
}
