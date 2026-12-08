use serde::Serialize;
use sha2::{Digest, Sha256};
use std::{collections::HashMap, fs::{self, File, OpenOptions}, io::{Read, Write}, path::{Path, PathBuf}, sync::{atomic::{AtomicBool, Ordering}, Arc, Mutex}, time::{Duration, Instant}};
use tauri::Emitter;

#[derive(Serialize, Clone)]
struct FileItem { path: String, name: String, category: String, bytes: u64, modified: String, hash: String }
#[derive(Serialize)]
struct ScanResult { root: String, files: Vec<FileItem>, folders: usize, directories: Vec<String>, inaccessible: usize, duplicate_groups: Vec<Vec<String>> }
#[derive(Serialize, Clone)]
struct ScanProgress { scan_id: String, root: String, index: usize, total: usize, files: usize, folders: usize, bytes: u64, current_path: String }
#[derive(Serialize)]
struct ScanComplete { scan_id: String, scans: Vec<ScanResult> }
#[derive(Serialize)]
struct ScanStopped { scan_id: String, root: String }
#[derive(Serialize)]
struct ScanFailure { scan_id: String, message: String }
#[derive(Serialize)]
struct MoveResult { moved: usize, failures: Vec<String> }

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
        "exe"|"msi"|"dmg"|"pkg"|"deb"|"rpm"|"appimage" => "Installers",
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

#[tauri::command]
async fn apply_moves(root: String, operations: Vec<(String, String, String)>) -> MoveResult {
    tauri::async_runtime::spawn_blocking(move || apply_moves_sync(root, operations)).await.unwrap_or_else(|e| MoveResult { moved: 0, failures: vec![e.to_string()] })
}

fn apply_moves_sync(root: String, operations: Vec<(String, String, String)>) -> MoveResult {
    let root_path = match fs::canonicalize(&root) { Ok(v) => v, Err(e) => return MoveResult { moved: 0, failures: vec![e.to_string()] } };
    let mut result = MoveResult { moved: 0, failures: Vec::new() };
    for (source, destination, expected_hash) in operations {
        let src = PathBuf::from(&source); let dst = PathBuf::from(&destination);
        let valid_src = fs::canonicalize(&src).map(|p| p.starts_with(&root_path)).unwrap_or(false);
        let relative = dst.strip_prefix(Path::new(&root)).ok();
        let allowed = ["Documents", "Images", "Videos", "Audio", "Archives", "Installers", "Code", "Fonts", "Spreadsheets & slides", "Other"];
        let valid_shape = relative.map(|path| {
            let parts: Vec<_> = path.components().collect();
            parts.len() >= 2
                && parts.iter().all(|part| matches!(part, std::path::Component::Normal(_)))
                && parts.last().map(|name| name.as_os_str()) == src.file_name()
                && parts[parts.len() - 2].as_os_str().to_str().map(|category| allowed.contains(&category)).unwrap_or(false)
        }).unwrap_or(false);
        let valid_dst = if valid_shape {
            let parent = dst.parent().unwrap();
            if fs::create_dir_all(parent).is_err() {
                false
            } else {
                fs::canonicalize(parent).ok()
                    .and_then(|canonical_parent| canonical_parent.strip_prefix(&root_path).ok().map(Path::to_path_buf))
                    .map(|relative_parent| {
                        relative_parent.components().last()
                            .and_then(|part| part.as_os_str().to_str())
                            .map(|category| allowed.contains(&category))
                    })
                    .unwrap_or(false)
            }
        } else { false };
        if !valid_src || !valid_dst { result.failures.push(format!("Path is outside the selected folder: {source}")); continue; }
        if fs::symlink_metadata(&src).map(|m| !m.is_file() || m.file_type().is_symlink()).unwrap_or(true) { result.failures.push(format!("Source changed or is not a regular file: {source}")); continue; }
        if src == dst { result.failures.push(format!("File is already in its category folder: {source}")); continue; }
        if dst.exists() { result.failures.push(format!("Destination already exists: {}", dst.display())); continue; }
        let mut file = match File::open(&src) { Ok(v) => v, Err(e) => { result.failures.push(format!("Could not recheck {source}: {e}")); continue; } };
        let mut digest = Sha256::new(); let mut buffer = [0u8; 64 * 1024]; let mut failed = false;
        loop { match file.read(&mut buffer) { Ok(0) => break, Ok(n) => digest.update(&buffer[..n]), Err(e) => { result.failures.push(format!("Could not recheck {source}: {e}")); failed = true; break; } } }
        if failed { continue; }
        if format!("{:x}", digest.finalize()) != expected_hash { result.failures.push(format!("Source changed since the scan: {source}")); continue; }
        match fs::hard_link(&src, &dst) {
            Ok(()) => {
                if let Err(e) = fs::remove_file(&src) {
                    let _ = fs::remove_file(&dst);
                    result.failures.push(format!("Could not safely finish moving {source}: {e}"));
                    continue;
                }
                result.moved += 1;
            }
            Err(link_error) => match copy_verified_and_remove(&src, &dst, &expected_hash) {
                Ok(()) => result.moved += 1,
                Err(copy_error) => result.failures.push(format!("Could not safely move {source}: {link_error}; copy fallback: {copy_error}")),
            }
        }
    }
    result
}

#[cfg(test)]
mod tests {
    use super::categorize;
    use std::path::Path;

    #[test]
    fn categorizes_common_file_types() {
        assert_eq!(categorize(Path::new("invoice.pdf")), "Documents");
        assert_eq!(categorize(Path::new("photo.webp")), "Images");
        assert_eq!(categorize(Path::new("archive.7z")), "Archives");
        assert_eq!(categorize(Path::new("table.csv")), "Spreadsheets & slides");
    }

    #[test]
    fn keeps_unknown_extensions_in_other() {
        assert_eq!(categorize(Path::new("mystery.filetype")), "Other");
        assert_eq!(categorize(Path::new("no-extension")), "Other");
    }
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        .manage(ScanTasks::default())
        .plugin(tauri_plugin_dialog::init())
        .invoke_handler(tauri::generate_handler![start_scan, cancel_scan, apply_moves])
        .run(tauri::generate_context!())
        .expect("error while running DropZone");
}
