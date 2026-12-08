use serde::Serialize;
use sha2::{Digest, Sha256};
use std::{collections::HashMap, fs::{self, File, OpenOptions}, io::{Read, Write}, path::{Path, PathBuf}};
use tauri::Emitter;

#[derive(Serialize, Clone)]
struct FileItem { path: String, name: String, category: String, bytes: u64, modified: String, hash: String }
#[derive(Serialize)]
struct ScanResult { root: String, files: Vec<FileItem>, folders: usize, inaccessible: usize, duplicate_groups: Vec<Vec<String>> }
#[derive(Serialize, Clone)]
struct ScanProgress { root: String, index: usize, total: usize }
#[derive(Serialize)]
struct MoveResult { moved: usize, failures: Vec<String> }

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

fn visit(dir: &Path, files: &mut Vec<FileItem>, folders: &mut usize, inaccessible: &mut usize) {
    let entries = match fs::read_dir(dir) { Ok(v) => v, Err(_) => { *inaccessible += 1; return; } };
    for entry in entries {
        let entry = match entry { Ok(v) => v, Err(_) => { *inaccessible += 1; continue; } };
        let path = entry.path();
        let ty = match entry.file_type() { Ok(v) => v, Err(_) => { *inaccessible += 1; continue; } };
        if ty.is_symlink() { continue; }
        if ty.is_dir() { *folders += 1; visit(&path, files, folders, inaccessible); continue; }
        if !ty.is_file() { continue; }
        let meta = match entry.metadata() { Ok(v) => v, Err(_) => { *inaccessible += 1; continue; } };
        let mut digest = Sha256::new();
        let mut hash_file = match File::open(&path) { Ok(v) => v, Err(_) => { *inaccessible += 1; continue; } };
        let mut buffer = [0u8; 64 * 1024];
        let mut hash_failed = false;
        loop { match hash_file.read(&mut buffer) { Ok(0) => break, Ok(n) => digest.update(&buffer[..n]), Err(_) => { hash_failed = true; break; } } }
        if hash_failed { *inaccessible += 1; continue; }
        let name = path.file_name().and_then(|v| v.to_str()).unwrap_or("(unnamed)").to_string();
        let modified = meta.modified().ok().and_then(|v| v.duration_since(std::time::UNIX_EPOCH).ok()).map(|v| v.as_secs().to_string()).unwrap_or_default();
        files.push(FileItem { path: path.to_string_lossy().into_owned(), name, category: categorize(&path).to_string(), bytes: meta.len(), modified, hash: format!("{:x}", digest.finalize()) });
    }
}

#[tauri::command]
async fn scan_folders(app: tauri::AppHandle, paths: Vec<String>) -> Result<Vec<ScanResult>, String> {
    tauri::async_runtime::spawn_blocking(move || scan_folders_sync(paths, app)).await.map_err(|e| e.to_string())?
}

fn scan_folders_sync(paths: Vec<String>, app: tauri::AppHandle) -> Result<Vec<ScanResult>, String> {
    let mut output = Vec::new();
    let total = paths.len();
    for (index, raw) in paths.into_iter().enumerate() {
        let _ = app.emit("scan-progress", ScanProgress { root: raw.clone(), index: index + 1, total });
        let root = PathBuf::from(&raw);
        let meta = fs::symlink_metadata(&root).map_err(|e| format!("{raw}: {e}"))?;
        if !meta.is_dir() || meta.file_type().is_symlink() { return Err(format!("Not a regular folder: {raw}")); }
        let mut files = Vec::new(); let mut folders = 0; let mut inaccessible = 0;
        visit(&root, &mut files, &mut folders, &mut inaccessible);
        let mut by_hash: HashMap<String, Vec<String>> = HashMap::new();
        for item in &files { by_hash.entry(item.hash.clone()).or_default().push(item.path.clone()); }
        let duplicate_groups = by_hash.into_values().filter(|v| v.len() > 1).collect();
        output.push(ScanResult { root: raw, files, folders, inaccessible, duplicate_groups });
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
            parts.len() == 2
                && parts[0].as_os_str().to_str().map(|name| allowed.contains(&name)).unwrap_or(false)
                && src.file_name() == dst.file_name()
        }).unwrap_or(false);
        let valid_dst = if valid_shape {
            let parent = dst.parent().unwrap();
            if fs::create_dir_all(parent).is_err() {
                false
            } else {
                fs::canonicalize(parent).ok()
                    .and_then(|canonical_parent| canonical_parent.strip_prefix(&root_path).ok().map(Path::to_path_buf))
                    .map(|relative_parent| {
                        let mut parts = relative_parent.components();
                        parts.next().and_then(|part| part.as_os_str().to_str())
                            .map(|category| allowed.contains(&category) && parts.next().is_none())
                            .unwrap_or(false)
                    })
                    .unwrap_or(false)
            }
        } else { false };
        if !valid_src || !valid_dst { result.failures.push(format!("Path is outside the selected folder: {source}")); continue; }
        if fs::symlink_metadata(&src).map(|m| !m.is_file() || m.file_type().is_symlink()).unwrap_or(true) { result.failures.push(format!("Source changed or is not a regular file: {source}")); continue; }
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
    tauri::Builder::default().plugin(tauri_plugin_dialog::init()).invoke_handler(tauri::generate_handler![scan_folders, apply_moves]).run(tauri::generate_context!()).expect("error while running DropZone");
}
