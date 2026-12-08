import React, { useEffect, useMemo, useState } from "react";
import { createRoot } from "react-dom/client";
import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { open } from "@tauri-apps/plugin-dialog";
import "./style.css";

type Item = { path: string; name: string; category: string; bytes: number; modified: string; hash: string };
type Scan = { root: string; files: Item[]; folders: number; directories: string[]; inaccessible: number; duplicate_groups: string[][] };
type ReviewItem = { path: string; root: string; name: string; category: string; bytes: number; kind: "file" | "folder"; hash?: string; contents?: string };
type Progress = { scan_id: string; root: string; index: number; total: number; files: number; folders: number; bytes: number; current_path: string };
type Flow = { kind: "scanning"; scanId: string; roots: string[]; index: number; activeRoot: string; files: number; folders: number; bytes: number; currentPath: string }
  | { kind: "done"; roots: string[]; files: number; inaccessible: number }
  | { kind: "error"; roots: string[]; message: string }
  | { kind: "cancelled"; roots: string[] };
type MoveFlow = { kind: "moving"; selected: number }
  | { kind: "refreshing"; selected: number; moved: number; failures: string[] }
  | { kind: "done"; moved: number; failures: string[] }
  | { kind: "error"; message: string };
type Activity = { id: number; batch_id: string | null; kind: string; title: string; detail: string; status: string; source_path: string | null; destination_path: string | null; created_at: string; can_undo: boolean };

const pretty = (n: number) => n < 1024 ? n + " B" : n < 1048576 ? (n / 1024).toFixed(1) + " KB" : n < 1073741824 ? (n / 1048576).toFixed(1) + " MB" : (n / 1073741824).toFixed(2) + " GB";
const folderName = (path: string) => path.split(/[\\/]/).filter(Boolean).pop() || path;
const categoryNames = ["Documents", "Images", "Videos", "Audio", "Archives", "Installers", "Programs & games", "Code", "Fonts", "Spreadsheets & slides", "Other"];
const pathParent = (path: string) => path.split(/[\\/]/).slice(0, -1).join("/");
const normalizedPath = (path: string) => path.replace(/\\/g, "/").replace(/\/+$/, "");
const icon = (category: string) => ({ Documents: "▤", Images: "▧", Videos: "▷", Audio: "♫", Archives: "▦", Installers: "⬇", "Programs & games": "⌘", Code: "⌘", Fonts: "Aa", "Spreadsheets & slides": "▥", Other: "◌" }[category] || "◌");

function buildReviewItems(scan: Scan): ReviewItem[] {
  const root = normalizedPath(scan.root);
  const masterCategories = new Set(categoryNames.map(name => name.toLocaleLowerCase()));
  const directFolders = scan.directories.filter(directory => normalizedPath(pathParent(directory)) === root);
  const folders: ReviewItem[] = directFolders.filter(directory => !masterCategories.has(folderName(directory).toLocaleLowerCase())).map(directory => {
    const prefix = directory + (directory.includes("\\") ? "\\" : "/");
    const contents = scan.files.filter(file => file.path.startsWith(prefix));
    const counts: Record<string, { files: number; bytes: number }> = {};
    for (const file of contents) {
      const count = counts[file.category] || (counts[file.category] = { files: 0, bytes: 0 });
      count.files += 1;
      count.bytes += file.bytes;
    }
    const category = Object.entries(counts).sort((a, b) => b[1].files - a[1].files || b[1].bytes - a[1].bytes)[0]?.[0] || "Other";
    const totalBytes = contents.reduce((total, file) => total + file.bytes, 0);
    const nestedFolders = scan.directories.filter(path => path.startsWith(prefix)).length;
    return { path: directory, root: scan.root, name: folderName(directory), category, bytes: totalBytes, kind: "folder", contents: `${contents.length} file${contents.length === 1 ? "" : "s"} · ${nestedFolders} subfolder${nestedFolders === 1 ? "" : "s"}` };
  });
  const looseFiles = scan.files.filter(file => normalizedPath(pathParent(file.path)) === root).map(file => ({
    path: file.path, root: scan.root, name: file.name, category: file.category, bytes: file.bytes, hash: file.hash, kind: "file" as const
  }));
  return [...folders, ...looseFiles];
}

function App() {
  const [scans, setScans] = useState<Scan[]>([]);
  const [selected, setSelected] = useState<string[]>([]);
  const [categoryOverrides, setCategoryOverrides] = useState<Record<string, string>>({});
  const [busy, setBusy] = useState(false);
  const [message, setMessage] = useState("");
  const [view, setView] = useState("Overview");
  const [flow, setFlow] = useState<Flow | null>(null);
  const [moveFlow, setMoveFlow] = useState<MoveFlow | null>(null);
  const [approveOpen, setApproveOpen] = useState(false);
  const [activity, setActivity] = useState<Activity[]>([]);
  const [undoingId, setUndoingId] = useState<number | null>(null);
  const [expandedDirs, setExpandedDirs] = useState<string[]>([]);
  const [autoScan, setAutoScan] = useState(() => localStorage.getItem("dropzone-auto-scan") !== "false");
  const [reduceMotion, setReduceMotion] = useState(() => localStorage.getItem("dropzone-reduce-motion") === "true");

  useEffect(() => { localStorage.setItem("dropzone-auto-scan", String(autoScan)); }, [autoScan]);
  useEffect(() => { void refreshActivity(); }, []);
  useEffect(() => {
    localStorage.setItem("dropzone-reduce-motion", String(reduceMotion));
    document.documentElement.classList.toggle("reduce-motion", reduceMotion);
  }, [reduceMotion]);

  const allFiles = scans.flatMap(scan => scan.files);
  const reviewItems = scans.flatMap(buildReviewItems);
  const duplicates = scans.flatMap(scan => scan.duplicate_groups.map(group => group.map(path => scan.files.find(file => file.path === path)).filter((file): file is Item => Boolean(file))));
  const totalBytes = allFiles.reduce((n, file) => n + file.bytes, 0);
  const categories = useMemo(() => Object.entries(allFiles.reduce<Record<string, number>>((result, file) => { result[file.category] = (result[file.category] || 0) + 1; return result; }, {})), [scans]);

  async function refreshActivity() {
    try {
      setActivity(await invoke<Activity[]>("get_activity"));
    } catch (error) {
      setMessage("Could not load saved activity: " + String(error));
    }
  }

  function addActivity(entry: { title: string; detail: string; kind: string; status?: string }) {
    const optimistic: Activity = {
      id: Date.now(), batch_id: null, kind: entry.kind, title: entry.title, detail: entry.detail,
      status: entry.status || "completed", source_path: null, destination_path: null,
      created_at: new Date().toISOString(), can_undo: false
    };
    setActivity(items => [optimistic, ...items]);
    void invoke("record_activity", { kind: entry.kind, title: entry.title, detail: entry.detail, status: entry.status || "completed" })
      .then(() => refreshActivity())
      .catch(error => setMessage("Could not save activity history: " + String(error)));
  }

  async function undoActivity(activityId: number) {
    const item = activity.find(entry => entry.id === activityId);
    if (!item || !window.confirm("Restore this file or folder to its original location? DropZone checks files for changes and never overwrites an occupied original path.")) return;
    setUndoingId(activityId);
    try {
      await invoke("undo_move", { activityId });
      await refreshActivity();
      addActivity({ kind: "undo", title: "File move undone", detail: item.source_path || item.title });
      if (scans.length) await runScan(scans.map(scan => scan.root), false);
      setView("Activity");
    } catch (error) {
      setMessage(String(error));
    } finally {
      setUndoingId(null);
    }
  }

  async function runScan(paths: string[], showDialog = true) {
    if (!paths.length) return;
    setBusy(true);
    setMessage("");
    setSelected([]);
    const scanId = crypto.randomUUID();
    if (showDialog) setFlow({ kind: "scanning", scanId, roots: paths, index: 1, activeRoot: paths[0], files: 0, folders: 0, bytes: 0, currentPath: paths[0] });
    const unlisten: Array<() => void> = [];
    let finishScan: () => void = () => {};
    const finished = new Promise<void>(resolve => { finishScan = resolve; });
    try {
      unlisten.push(await listen<Progress>("scan-progress", event => {
        if (event.payload.scan_id !== scanId) return;
        if (showDialog) setFlow(current => current?.kind === "scanning"
          ? { ...current, index: event.payload.index, activeRoot: event.payload.root, files: event.payload.files, folders: event.payload.folders, bytes: event.payload.bytes, currentPath: event.payload.current_path }
          : current);
      }));
      unlisten.push(await listen<{ scan_id: string; scans: Scan[] }>("scan-complete", event => {
        if (event.payload.scan_id !== scanId) return;
        const result = event.payload.scans;
        setScans(result);
        const inaccessible = result.reduce((count, folder) => count + folder.inaccessible, 0);
        const files = result.reduce((count, folder) => count + folder.files.length, 0);
        if (showDialog) setFlow({ kind: "done", roots: paths, files, inaccessible });
        addActivity({ title: "Folder scan complete", detail: files.toLocaleString() + " files across " + paths.length + " folder" + (paths.length === 1 ? "" : "s"), kind: "scan" });
        finishScan();
      }));
      unlisten.push(await listen<{ scan_id: string; message: string }>("scan-failed", event => {
        if (event.payload.scan_id !== scanId) return;
        if (showDialog) setFlow({ kind: "error", roots: paths, message: event.payload.message });
        else setMessage("Scan needs attention: " + event.payload.message);
        addActivity({ title: "Folder scan needs attention", detail: event.payload.message, kind: "scan" });
        finishScan();
      }));
      unlisten.push(await listen<{ scan_id: string; root: string }>("scan-cancelled", event => {
        if (event.payload.scan_id !== scanId) return;
        if (showDialog) setFlow({ kind: "cancelled", roots: paths });
        addActivity({ title: "Folder scan cancelled", detail: "No files were moved or changed.", kind: "scan" });
        finishScan();
      }));
      await invoke("start_scan", { scanId, paths });
      await finished;
    } catch (error) {
      const text = String(error);
      if (showDialog) setFlow({ kind: "error", roots: paths, message: text });
      else setMessage("Could not refresh the scan: " + text);
      addActivity({ title: "Folder scan needs attention", detail: text, kind: "scan" });
      finishScan();
    } finally {
      unlisten.forEach(stop => stop());
      setBusy(false);
    }
  }

  async function choose() {
    const result = await open({ directory: true, multiple: true, title: "Choose folders to scan" });
    if (!result) return;
    const paths = Array.isArray(result) ? result : [result];
    const unique = paths.filter(path => !scans.some(scan => scan.root === path));
    if (!unique.length) {
      setMessage("Those folders are already in your workspace.");
      return;
    }
    const combined = [...scans.map(scan => scan.root), ...unique];
    setScans(previous => [...previous, ...unique.map(root => ({ root, files: [], folders: 0, directories: [], inaccessible: 0, duplicate_groups: [] }))]);
    setView("Overview");
    setMessage("");
    addActivity({ title: unique.length + " folder" + (unique.length === 1 ? "" : "s") + " selected", detail: unique.map(folderName).join(", "), kind: "scan" });
    if (autoScan) {
      void runScan(combined);
    } else {
      setMessage(unique.length + " folder" + (unique.length === 1 ? "" : "s") + " added. Start a scan when you’re ready.");
    }
  }

  function toggle(path: string) {
    setSelected(current => current.includes(path) ? current.filter(item => item !== path) : [...current, path]);
  }

  async function organize() {
    if (!selected.length) return;
    setApproveOpen(false);
    setBusy(true);
    const selectedCount = selected.length;
    let moved = 0;
    let failures: string[] = [];
    setMoveFlow({ kind: "moving", selected: selectedCount });
    try {
      const operations = reviewItems.filter(item => selected.includes(item.path)).map(item => {
        const category = categoryOverrides[item.path] || item.category;
        return {
          root: item.root, source: item.path, destination: item.root + "/" + category + "/" + item.name,
          expected_hash: item.hash || "", is_directory: item.kind === "folder"
        };
      });
      const result = await invoke<{ batch_id: string; moved: number; failures: string[] }>("apply_moves", { operations });
      moved = result.moved;
      failures = result.failures;
      await refreshActivity();
      setSelected([]);
      setMoveFlow({ kind: "refreshing", selected: selectedCount, moved, failures });
      await runScan(scans.map(scan => scan.root), false);
      setMoveFlow({ kind: "done", moved, failures });
      setView("Organize");
    } catch (error) {
      if (moved > 0) {
        failures = [...failures, "Moves completed, but DropZone could not refresh the scan: " + String(error)];
        setMoveFlow({ kind: "done", moved, failures });
      } else {
        setMoveFlow({ kind: "error", message: String(error) });
      }
    } finally {
      setBusy(false);
    }
  }

  const nav = ["Overview", "Folders", "Organize", "Duplicates", "Activity", "Settings"];
  const heading: Record<string, [string, string, string]> = {
    Overview: ["YOUR WORKSPACE", "Make room for what matters.", "Choose a folder and DropZone will show you exactly what it finds."],
    Folders: ["DIRECTORY MAP", "Every folder, in view.", "Browse the contents of each selected directory, including extracted folders and their files."],
    Organize: ["STEP 3 · REVIEW", "Your folders, your call.", "Selected child folders move as intact units, classified from their contents. Loose files are organized separately."],
    Duplicates: ["CONTENT MATCHES", "A closer look at duplicates.", "These files have matching SHA-256 fingerprints. Nothing here is selected for deletion."],
    Activity: ["LOCAL HISTORY", "See what just happened.", "A transparent timeline of scans and file moves saved on this device."],
    Settings: ["YOUR PREFERENCES", "Make DropZone feel right.", "Choose how scans start and how motion appears across the app."]
  };
  const title = heading[view];

  return <div className="shell">
    <aside className="sidebar">
      <a className="brand" href="#" onClick={event => { event.preventDefault(); setView("Overview"); }}><span className="brandmark">d</span><span>dropzone<small>FILE ORGANIZER</small></span></a>
      <div className="nav-label">WORKSPACE</div>
      <nav className="side-nav" aria-label="Workspace">
        {nav.map((name, index) => <button key={name} className={"nav-item " + (view === name ? "active" : "")} aria-current={view === name ? "page" : undefined} onClick={() => setView(name)}>
          <span className="nav-icon">{["⌂", "▰", "↗", "⧉", "◷", "⚙"][index]}</span><span>{name}</span>
          {name === "Folders" && scans.reduce((count, scan) => count + scan.folders, 0) > 0 && <span className="nav-count">{scans.reduce((count, scan) => count + scan.folders, 0)}</span>}
          {name === "Organize" && reviewItems.length > 0 && <span className="nav-count">{reviewItems.length}</span>}
          {name === "Duplicates" && duplicates.length > 0 && <span className="nav-count">{duplicates.length}</span>}
        </button>)}
      </nav>
      <div className="sidebar-bottom"><div className="privacy"><span>●</span><div><b>Your files stay yours</b><p>Scans run on this device.</p></div></div><div className="profile"><span className="avatar">D</span><span>DropZone<small>Version 0.3.0</small></span></div></div>
    </aside>

    <main className="main">
      <header className="topbar"><div className="breadcrumbs">Workspace <span>/</span> <b>{view}</b></div><div className="top-actions"><span className="local-pill"><i/> Local only</span><span className="top-avatar" aria-hidden="true">D</span></div></header>
      <div className="content">
        <div className="heading"><div><div className="eyebrow">{title[0]}</div><h1>{title[1]}</h1><p>{title[2]}</p></div>{view === "Overview" && <button className="primary" onClick={choose} disabled={busy}><span>＋</span> Add folders</button>}</div>
        {message && <div className="notice" role="status">{message}</div>}
        {view === "Overview" && <Overview scans={scans} allFiles={allFiles} categories={categories} duplicates={duplicates.length} totalBytes={totalBytes} busy={busy} onChoose={choose} onBrowse={() => setView("Folders")} onScan={() => void runScan(scans.map(scan => scan.root))} />}
        {view === "Folders" && <FoldersPage scans={scans} expanded={expandedDirs} onToggle={path => setExpandedDirs(current => current.includes(path) ? current.filter(item => item !== path) : [...current, path])} onChoose={choose} onScan={() => void runScan(scans.map(scan => scan.root))} busy={busy} />}
        {view === "Organize" && <Organize files={reviewItems} selected={selected} busy={busy} onToggle={toggle} onCategoryChange={(path, category) => setCategoryOverrides(current => ({ ...current, [path]: category }))} categoryOverrides={categoryOverrides} onToggleAll={() => setSelected(selected.length === reviewItems.length ? [] : reviewItems.map(item => item.path))} onApprove={() => setApproveOpen(true)} totalBytes={reviewItems.reduce((total, item) => total + item.bytes, 0)} onChoose={choose} />}
        {view === "Duplicates" && <Duplicates groups={duplicates} scanned={scans.length > 0} onViewFiles={() => setView("Organize")} />}
        {view === "Activity" && <ActivityPage items={activity} onUndo={undoActivity} undoingId={undoingId} />}
        {view === "Settings" && <SettingsPage autoScan={autoScan} reduceMotion={reduceMotion} onAutoScan={setAutoScan} onReduceMotion={setReduceMotion} />}
        <footer>Made for a calmer desktop <span>·</span> Your files stay on your device</footer>
      </div>
    </main>

    {flow && <div className="dialog-backdrop" role="presentation"><section className="flow-dialog" role="dialog" aria-modal="true" aria-labelledby="flow-title">
      {flow.kind === "scanning" ? <>
        <div className="dialog-symbol scanning-symbol"><span>⌕</span></div><div className="dialog-eyebrow">FOLDER SELECTED · SCAN IN PROGRESS</div>
        <h2 id="flow-title">We’re looking inside.</h2><p className="dialog-copy">DropZone reads files inside nested and extracted folders on this device. Nothing moves during a scan.</p>
        <div className="flow-steps"><span className="flow-step complete"><i>✓</i> Selected</span><b className="flow-connector active"></b><span className="flow-step current"><i className="spinner"></i> Analyze</span><b className="flow-connector"></b><span className="flow-step"><i>3</i> Review</span></div>
        <div className="scan-progress-head"><span>Scanning folder {flow.index} of {flow.roots.length}</span><b>{folderName(flow.activeRoot)}</b></div>
        <div className="scan-progress-track" role="progressbar" aria-label="Folder scan in progress"><i /></div>
        <div className="live-scan-stats"><span>{flow.files.toLocaleString()} files · {flow.folders.toLocaleString()} subfolders</span><b>{pretty(flow.bytes)} read</b></div>
        <div className="live-scan-path" title={flow.currentPath}>{flow.currentPath}</div>
        <div className="selected-folder-list">{flow.roots.map((root, index) => <div className={"selected-folder " + (index + 1 < flow.index ? "scanned" : index + 1 === flow.index ? "scanning" : "")} key={root}><span>{index + 1 < flow.index ? "✓" : index + 1 === flow.index ? <i className="spinner small-spinner" /> : "○"}</span><div><b>{folderName(root)}</b><small>{root}</small></div>{index + 1 === flow.index && <em>Reading</em>}</div>)}</div>
        <div className="scan-cancel-row"><span>Scanning is read-only.</span><button className="secondary" onClick={() => void invoke("cancel_scan", { scanId: flow.scanId })}>Cancel scan</button></div>
      </> : flow.kind === "done" ? <>
        <div className="dialog-symbol success-symbol"><span>✓</span></div><div className="dialog-eyebrow">SCAN COMPLETE</div>
        <h2 id="flow-title">{flow.files.toLocaleString()} files ready to review.</h2><p className="dialog-copy">Your folders are still untouched. Check each suggestion before deciding what to move.</p>
        <div className="result-summary"><div><b>{flow.files.toLocaleString()}</b><span>Files found</span></div><div><b>{flow.roots.length}</b><span>Folders scanned</span></div>{flow.inaccessible > 0 && <div><b>{flow.inaccessible}</b><span>Items skipped</span></div>}</div>
        <div className="dialog-actions"><button className="secondary" onClick={() => setFlow(null)}>Stay on overview</button><button className="primary" onClick={() => { setFlow(null); setView("Organize"); }}>Review suggestions <span>→</span></button></div>
      </> : flow.kind === "error" ? <>
        <div className="dialog-symbol error-symbol"><span>!</span></div><div className="dialog-eyebrow">SCAN NEEDS ATTENTION</div><h2 id="flow-title">We couldn’t finish this scan.</h2><p className="dialog-copy error-copy">{flow.message}</p>
        <div className="dialog-actions"><button className="secondary" onClick={() => setFlow(null)}>Close</button><button className="primary" onClick={() => void runScan(flow.roots)}>Try again <span>↻</span></button></div>
      </> : <>
        <div className="dialog-symbol"><span>Ⅱ</span></div><div className="dialog-eyebrow">SCAN STOPPED</div><h2 id="flow-title">Your scan was cancelled.</h2><p className="dialog-copy">DropZone stopped reading files. No files were moved or changed. You can continue with earlier results or scan again.</p>
        <div className="dialog-actions"><button className="secondary" onClick={() => setFlow(null)}>Close</button><button className="primary" onClick={() => void runScan(flow.roots)}>Scan again <span>↻</span></button></div>
      </>}
    </section></div>}

    {approveOpen && <div className="dialog-backdrop" role="presentation"><section className="flow-dialog approval-dialog" role="dialog" aria-modal="true" aria-labelledby="approve-title">
      <div className="dialog-symbol success-symbol"><span>✓</span></div><div className="dialog-eyebrow">YOUR APPROVAL</div><h2 id="approve-title">Move {selected.length} selected item{selected.length === 1 ? "" : "s"}?</h2>
      <p className="dialog-copy">Loose files move individually. Each selected folder moves as one intact item based on the files it contains. Its contents stay untouched. Existing items are never overwritten.</p>
      <div className="approval-note"><span>✓</span><p><b>Nothing happens until you approve.</b><br/>Items that cannot be moved safely will stay where they are.</p></div>
      <div className="dialog-actions"><button className="secondary" onClick={() => setApproveOpen(false)}>Go back</button><button className="primary" onClick={() => void organize()} disabled={busy}>Approve and move <span>→</span></button></div>
    </section></div>}

    {moveFlow && <div className="dialog-backdrop" role="presentation"><section className="flow-dialog move-result-dialog" role="dialog" aria-modal="true" aria-labelledby="move-title">
      {moveFlow.kind === "moving" ? <>
        <div className="dialog-symbol scanning-symbol"><i className="spinner" /></div><div className="dialog-eyebrow">CHANGES APPROVED</div><h2 id="move-title">Moving your selected items.</h2><p className="dialog-copy">DropZone is placing {moveFlow.selected} item{moveFlow.selected === 1 ? "" : "s"} into the proposed category folders. Folder contents remain intact, and existing items won’t be overwritten.</p><div className="move-status"><span className="spinner" /> Working through your approved moves</div>
      </> : moveFlow.kind === "refreshing" ? <>
        <div className="dialog-symbol scanning-symbol"><i className="spinner" /></div><div className="dialog-eyebrow">UPDATING YOUR WORKSPACE</div><h2 id="move-title">{moveFlow.moved} item{moveFlow.moved === 1 ? "" : "s"} moved.</h2><p className="dialog-copy">Refreshing the results so the folder and file list reflects the changes.</p><div className="move-status"><span className="spinner" /> Checking the selected folders again</div>
      </> : moveFlow.kind === "done" ? <>
        <div className={"dialog-symbol " + (moveFlow.failures.length ? "error-symbol" : "success-symbol")}><span>{moveFlow.failures.length ? "!" : "✓"}</span></div><div className="dialog-eyebrow">MOVE RESULTS</div>
        <h2 id="move-title">{moveFlow.moved ? moveFlow.moved + " item" + (moveFlow.moved === 1 ? "" : "s") + " moved successfully." : "No items were moved."}</h2>
        <p className="dialog-copy">{moveFlow.failures.length ? moveFlow.failures.length + " item" + (moveFlow.failures.length === 1 ? "" : "s") + " could not be moved. Those originals were kept in place." : "Your updated file and folder list is ready. You can continue reviewing the remaining suggestions."}</p>
        {moveFlow.failures.length > 0 && <div className="move-failures"><b>What needs attention</b><ul>{moveFlow.failures.slice(0, 5).map((failure, index) => <li key={index}>{failure}</li>)}</ul>{moveFlow.failures.length > 5 && <small>And {moveFlow.failures.length - 5} more.</small>}</div>}
        <div className="dialog-actions"><button className="secondary" onClick={() => setMoveFlow(null)}>Close</button><button className="primary" onClick={() => { setMoveFlow(null); setView("Organize"); }}>Back to review <span>→</span></button></div>
      </> : <>
        <div className="dialog-symbol error-symbol"><span>!</span></div><div className="dialog-eyebrow">MOVE FAILED</div><h2 id="move-title">Your files were left in place.</h2><p className="dialog-copy error-copy">{moveFlow.message}</p><div className="dialog-actions"><button className="primary" onClick={() => setMoveFlow(null)}>Close</button></div>
      </>}
    </section></div>}
  </div>;
}

function Stepper({ active }: { active: number }) {
  const labels = ["Choose folders", "Scan contents", "Review moves"];
  return <div className="workspace-steps" aria-label={"Step " + active + " of 3"}>{labels.map((label, index) => <div className={"workspace-step " + (index + 1 < active ? "complete" : index + 1 === active ? "current" : "")} key={label}><span>{index + 1 < active ? "✓" : index + 1}</span><b>{label}</b>{index < 2 && <i />}</div>)}</div>;
}

function Overview({ scans, allFiles, categories, duplicates, totalBytes, busy, onChoose, onBrowse, onScan }: {
  scans: Scan[]; allFiles: Item[]; categories: [string, number][]; duplicates: number; totalBytes: number; busy: boolean; onChoose: () => void; onBrowse: () => void; onScan: () => void;
}) {
  return <div className="page-view overview-view">
    <Stepper active={scans.length ? allFiles.length ? 3 : 2 : 1} />
    <div className="metrics"><Stat label="FILES ANALYZED" value={allFiles.length.toLocaleString()} note={scans.length + " selected folder" + (scans.length === 1 ? "" : "s")} icon="▤" tone="mint" /><Stat label="SPACE REVIEWED" value={pretty(totalBytes)} note="Files stay in their original place" icon="◫" tone="lavender" /><Stat label="IDENTICAL FILES" value={duplicates} note="Informational, never auto-deleted" icon="⧉" tone="peach" /></div>
    <div className="columns">
      <section className="panel folders-panel"><div className="panel-head"><div><h2>Selected folders</h2><p>Choose the places you want to tidy up.</p></div><button className="text-button" onClick={onChoose} disabled={busy}>＋ Add folder</button></div>
        {scans.length === 0 ? <div className="empty"><div className="empty-art"><span>▤</span><span>▧</span><span>▦</span><i>＋</i></div><b>Your workspace starts here</b><p>Choose a folder to begin. You’ll see what DropZone finds before any files move.</p><button className="secondary" onClick={onChoose}>Choose folders <span>→</span></button></div> : <div className="folder-list">{scans.map(scan => <div className="folder-row" key={scan.root}><span className="folder-icon">▰</span><div className="folder-text"><b>{folderName(scan.root)}</b><small>{scan.root}</small></div><span className="folder-stat">{scan.files.length ? scan.files.length + " files · " + scan.folders + " subfolders" : "Selected"}</span></div>)}<div className="scan-row"><span className="scan-hint">Scans include files inside your extracted folders.</span><button className="text-button" onClick={onBrowse}>Browse folders</button><button className="secondary" onClick={onScan} disabled={busy}>{busy ? "Scanning…" : allFiles.length ? "Scan again" : "Start scan"} <span>→</span></button></div></div>}
      </section>
      <section className="panel category-panel"><div className="panel-head"><div><h2>File overview</h2><p>{categories.length ? "A quick look at your file mix." : "Categories appear after your scan."}</p></div><span className="subtle-link">{allFiles.length ? allFiles.length + " total" : ""}</span></div>
        {categories.length === 0 ? <div className="category-empty"><div className="ring"><span>◌</span></div><span>{scans.length ? "Waiting for scan results" : "Waiting for your first folder"}</span><small>Files are categorized on this device.</small></div> : <div className="categories">{categories.slice(0, 7).map(([category, count]) => <div className="category" key={category}><span className="cat-icon">{icon(category)}</span><span>{category}</span><b>{count}</b><div className="bar"><i style={{ width: Math.max(4, 100 * count / allFiles.length) + "%" }} /></div></div>)}</div>}
      </section>
    </div>
    <div className="privacy-strip"><span className="privacy-check">✓</span><div><b>Read-only while scanning</b><span>DropZone doesn’t upload, move, or delete anything during analysis.</span></div></div>
  </div>;
}

function Stat({ label, value, note, icon: glyph, tone }: { label: string; value: string | number; note: string; icon: string; tone: string }) {
  return <div className="metric"><div className="metric-top"><span>{label}</span><span className={"metric-icon " + tone}>{glyph}</span></div><strong>{value}</strong><small>{note}</small></div>;
}

type DirectoryNode = { path: string; name: string; files: Item[]; children: DirectoryNode[] };

function makeDirectoryTree(scan: Scan): DirectoryNode {
  const root: DirectoryNode = { path: scan.root, name: folderName(scan.root), files: [], children: [] };
  for (const directory of scan.directories) {
    const parts = directory.slice(scan.root.length).replace(/^[\\/]/, "").split(/[\\/]/).filter(Boolean);
    let current = root;
    for (const part of parts) {
      let child = current.children.find(node => node.name === part);
      if (!child) {
        child = { path: current.path + "/" + part, name: part, files: [], children: [] };
        current.children.push(child);
      }
      current = child;
    }
  }
  for (const file of scan.files) {
    const relative = file.path.slice(scan.root.length).replace(/^[\\/]/, "");
    const parts = relative.split(/[\\/]/).filter(Boolean);
    const fileName = parts.pop();
    let current = root;
    for (const part of parts) {
      const nextPath = current.path + "/" + part;
      let child = current.children.find(node => node.name === part);
      if (!child) {
        child = { path: nextPath, name: part, files: [], children: [] };
        current.children.push(child);
      }
      current = child;
    }
    if (fileName) current.files.push(file);
  }
  return root;
}

function countDirectoryFiles(node: DirectoryNode): number {
  return node.files.length + node.children.reduce((count, child) => count + countDirectoryFiles(child), 0);
}

function FoldersPage({ scans, expanded, onToggle, onChoose, onScan, busy }: { scans: Scan[]; expanded: string[]; onToggle: (path: string) => void; onChoose: () => void; onScan: () => void; busy: boolean }) {
  const trees = scans.map(makeDirectoryTree);
  const totalFolders = scans.reduce((count, scan) => count + scan.folders, 0);
  const renderNode = (node: DirectoryNode, level: number): React.ReactNode => {
    const isOpen = level === 0 ? !expanded.includes(node.path) : expanded.includes(node.path);
    const fileCount = countDirectoryFiles(node);
    const hasContent = node.files.length > 0 || node.children.length > 0;
    return <React.Fragment key={node.path}>
      <button className={"directory-row " + (level === 0 ? "directory-root" : "")} style={{ "--tree-level": level } as React.CSSProperties} onClick={() => onToggle(node.path)} aria-expanded={isOpen} disabled={!hasContent}>
        <span className={"directory-chevron " + (isOpen ? "open" : "")}>{hasContent ? "›" : "·"}</span><span className="folder-icon">▰</span><span className="directory-name"><b>{node.name}</b><small>{level === 0 ? node.path : node.files.length + " files directly inside"}</small></span><span className="directory-count">{fileCount} file{fileCount === 1 ? "" : "s"}<small>{node.children.length} subfolder{node.children.length === 1 ? "" : "s"}</small></span>
      </button>
      {isOpen && <div className="directory-content">
        {node.files.length > 0 && <div className="directory-files">{node.files.map(file => <div className="directory-file" key={file.path}><span className="cat-icon">{icon(file.category)}</span><span><b>{file.name}</b><small>{file.category} · {pretty(file.bytes)}</small></span></div>)}</div>}
        {node.children.map(child => renderNode(child, level + 1))}
      </div>}
    </React.Fragment>;
  };

  return <div className="page-view directories-view">
    <div className="directory-overview"><div className="directory-overview-icon">▰</div><div><b>{totalFolders.toLocaleString()} subfolder{totalFolders === 1 ? "" : "s"} scanned</b><p>Files inside extracted and nested folders are included in the scan and shown below.</p></div><div className="directory-overview-actions"><button className="secondary" onClick={onChoose} disabled={busy}>＋ Add folder</button><button className="primary" onClick={onScan} disabled={!scans.length || busy}>{busy ? "Scanning…" : "Scan again"} <span>→</span></button></div></div>
    {trees.length ? <div className="directory-trees">{trees.map(tree => <section className="panel directory-tree" key={tree.path}>{renderNode(tree, 0)}</section>)}</div> : <section className="panel directory-empty"><div className="duplicate-empty-art">▰</div><h2>Choose a folder to map its contents.</h2><p>DropZone scans inside nested and extracted folders, then lists them here so you can see where every file came from.</p><button className="primary" onClick={onChoose}>Choose folders <span>→</span></button></section>}
  </div>;
}

function Organize({ files, selected, busy, onToggle, onToggleAll, onApprove, totalBytes, onChoose, onCategoryChange, categoryOverrides }: { files: ReviewItem[]; selected: string[]; busy: boolean; onToggle: (path: string) => void; onToggleAll: () => void; onApprove: () => void; totalBytes: number; onChoose: () => void; onCategoryChange: (path: string, category: string) => void; categoryOverrides: Record<string, string> }) {
  return <div className="page-view organize-view"><Stepper active={3} />
    {files.length === 0 ? <section className="panel guided-empty"><div className="empty-art"><span>▤</span><span>▧</span><span>▦</span><i>＋</i></div><div className="eyebrow">REVIEW COMES AFTER SCANNING</div><h2>First, choose the folders you want to organize.</h2><p>DropZone will show loose files and intact child folders here. You decide what to move.</p><button className="primary" onClick={onChoose}>Choose folders <span>→</span></button></section> :
      <div className="organize-layout"><section className="panel recommendations"><div className="panel-head"><div><div className="eyebrow">REVIEW SUGGESTIONS</div><h2>Every move is yours to approve.</h2><p>Loose files move alone. Child folders move intact, classified from their contents.</p></div><button className="primary small" onClick={onApprove} disabled={!selected.length || busy}>Approve {selected.length} move{selected.length === 1 ? "" : "s"} <span>→</span></button></div><div className="selection-bar"><label><input type="checkbox" checked={selected.length === files.length && files.length > 0} onChange={onToggleAll} /> Select all {files.length} items</label><span>{selected.length} selected · {pretty(files.filter(file => selected.includes(file.path)).reduce((sum, file) => sum + file.bytes, 0))}</span></div><FileTable files={files} selected={selected} onToggle={onToggle} onCategoryChange={onCategoryChange} categoryOverrides={categoryOverrides} /></section>
        <aside className="panel organize-summary"><div className="summary-icon">✓</div><div className="eyebrow">YOUR REVIEW</div><h2>{selected.length ? selected.length + " item" + (selected.length === 1 ? "" : "s") + " selected" : "Choose what feels right."}</h2><p>Files inside each child folder stay together. Review or change the suggested category before moving each item.</p><div className="summary-line"><span>Review items</span><b>{files.length}</b></div><div className="summary-line"><span>Contents scanned</span><b>{pretty(totalBytes)}</b></div><div className="summary-line"><span>Moves selected</span><b>{selected.length}</b></div><button className="primary full-button" onClick={onApprove} disabled={!selected.length || busy}>Review and approve <span>→</span></button><small>You’ll confirm before anything moves.</small></aside></div>}
  </div>;
}

function FileTable({ files, selected, onToggle, onCategoryChange, categoryOverrides }: { files: ReviewItem[]; selected: string[]; onToggle: (path: string) => void; onCategoryChange: (path: string, category: string) => void; categoryOverrides: Record<string, string> }) {
  return <div className="table-wrap"><table><thead><tr><th>SELECT</th><th>ITEM</th><th>CATEGORY</th><th>SIZE</th><th>PROPOSED DESTINATION</th></tr></thead><tbody>{files.slice(0, 200).map(file => {
    const category = categoryOverrides[file.path] || file.category;
    const destination = file.root + "/" + category;
    return <tr key={file.path}><td><input type="checkbox" checked={selected.includes(file.path)} onChange={() => onToggle(file.path)} aria-label={"Select " + file.name} /></td><td><div className="file-name"><span className="cat-icon">{file.kind === "folder" ? "▰" : icon(category)}</span><span><b>{file.name}</b><small>{file.kind === "folder" ? file.contents + " · folder contents stay together" : file.path}</small></span></div></td><td><select className="category-select" aria-label={"Category for " + file.name} value={category} onChange={event => onCategoryChange(file.path, event.target.value)}>{categoryNames.map(name => <option key={name}>{name}</option>)}</select></td><td>{pretty(file.bytes)}</td><td><span className="destination">{destination}/</span></td></tr>;
  })}</tbody></table>{files.length > 200 && <div className="table-footer">Showing the first 200 of {files.length} files.</div>}</div>;
}

function Duplicates({ groups, scanned, onViewFiles }: { groups: Item[][]; scanned: boolean; onViewFiles: () => void }) {
  const copies = groups.reduce((count, group) => count + group.length, 0);
  return <div className="page-view duplicates-view">
    <div className="duplicate-summary"><div className="duplicate-icon">⧉</div><div><b>{groups.length ? groups.length + " matching group" + (groups.length === 1 ? "" : "s") + " found" : scanned ? "No identical files found" : "No scan results yet"}</b><p>{groups.length ? "Matching SHA-256 hashes confirm the file contents are identical." : scanned ? "Your scanned folders don’t contain files with matching content." : "Choose folders and run a scan to compare file contents."}</p></div><span className="duplicate-badge">{copies} files</span></div>
    {groups.length ? <div className="duplicate-groups">{groups.map((group, index) => <section className="panel duplicate-card" key={group.map(file => file.path).join("|")}><div className="duplicate-card-head"><span className="group-number">GROUP {String(index + 1).padStart(2, "0")}</span><span>{group.length} identical copies</span><span>{pretty(group[0]?.bytes || 0)} each</span></div>{group.map(file => <div className="duplicate-file" key={file.path}><span className="cat-icon">{icon(file.category)}</span><div><b>{file.name}</b><small>{file.path}</small></div><span className="type-pill">{file.category}</span></div>)}</section>)}</div> : <section className="panel duplicate-empty"><div className="duplicate-empty-art"><span>⧉</span><i>✓</i></div><h2>{scanned ? "Nothing to clean up here." : "See exact matches after a scan."}</h2><p>{scanned ? "No matching file contents were found in the selected folders. Your files remain untouched." : "Duplicate checks compare file contents, not just names. Matching files are listed here for your review."}</p>{!scanned && <div className="mini-flow"><span>Choose folders</span><i>→</i><span>Scan locally</span><i>→</i><span>Compare matches</span></div>}</section>}
    {groups.length > 0 && <div className="duplicate-footnote"><span>ⓘ</span><p>Duplicate results are informational. DropZone never selects a copy for deletion or removal.</p><button className="text-button" onClick={onViewFiles}>Review all files →</button></div>}
  </div>;
}

function ActivityPage({ items, onUndo, undoingId }: { items: Activity[]; onUndo: (id: number) => void; undoingId: number | null }) {
  return <div className="page-view activity-view"><div className="activity-intro"><div className="activity-icon">◷</div><div><b>Saved on this device</b><p>File and folder moves, scan results, failures, and cancellations stay in your local activity history.</p></div></div>
    {items.length ? <section className="panel activity-list">{items.map(item => <article className={"activity-item status-" + item.status} key={item.id}><span className={"activity-dot " + item.kind} /><div className="activity-copy"><div className="activity-title-row"><b>{item.title}</b><span className={"activity-status " + item.status}>{item.status}</span></div><p>{item.detail}</p>{item.source_path && <small className="activity-path">{item.source_path}</small>}{item.destination_path && <small className="activity-path">→ {item.destination_path}</small>}</div><div className="activity-trailing"><time>{new Date(item.created_at).toLocaleString()}</time>{item.can_undo && <button className="text-button undo-button" onClick={() => onUndo(item.id)} disabled={undoingId !== null}>{undoingId === item.id ? "Restoring…" : "Undo"}</button>}</div></article>)}</section> : <section className="panel activity-empty"><div className="timeline-art"><i /><i /><i /></div><h2>Your history starts here.</h2><p>Scans, approved file moves, and their outcomes will be saved here on this device.</p><div className="mini-flow"><span>Folder selected</span><i>→</i><span>Results reviewed</span><i>→</i><span>You approve</span></div></section>}
  </div>;
}

function SettingsPage({ autoScan, reduceMotion, onAutoScan, onReduceMotion }: { autoScan: boolean; reduceMotion: boolean; onAutoScan: (value: boolean) => void; onReduceMotion: (value: boolean) => void }) {
  return <div className="page-view settings-view"><div className="settings-grid">
    <section className="panel settings-card"><div className="settings-icon green">⌕</div><div className="eyebrow">SCAN FLOW</div><h2>Start scanning when folders are added</h2><p>After you choose folders, DropZone opens the scan progress panel automatically. Turn this off to choose when a scan begins.</p><button className={"switch-row " + (autoScan ? "on" : "")} role="switch" aria-checked={autoScan} onClick={() => onAutoScan(!autoScan)}><span className="switch"><i /></span><b>{autoScan ? "Auto-start is on" : "Auto-start is off"}</b></button></section>
    <section className="panel settings-card"><div className="settings-icon lavender">✳</div><div className="eyebrow">MOTION</div><h2>Keep transitions comfortable</h2><p>The folder scan handoff and page changes use short motion to clarify what changed. You can reduce those transitions here.</p><button className={"switch-row " + (reduceMotion ? "on" : "")} role="switch" aria-checked={reduceMotion} onClick={() => onReduceMotion(!reduceMotion)}><span className="switch"><i /></span><b>{reduceMotion ? "Reduced motion is on" : "Use gentle motion"}</b></button></section>
    <section className="panel settings-card privacy-settings"><div className="settings-icon peach">⌂</div><div className="eyebrow">PRIVACY & SAFETY</div><h2>Your files remain local.</h2><p>DropZone scans the folders you select on this device. Scanning does not change files, and each move requires your approval.</p><div className="safety-points"><span><i>✓</i> Local folder scan</span><span><i>✓</i> Review before moving</span><span><i>✓</i> No automatic deletion</span></div></section>
  </div></div>;
}

createRoot(document.getElementById("root")!).render(<React.StrictMode><App /></React.StrictMode>);
