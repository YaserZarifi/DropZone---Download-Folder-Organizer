# DropZone

<div align="center">

  <h3>Organize your files. Keep control of every move.</h3>

  **A smart, privacy-first desktop file organizer that brings order to your folders — without taking control away from you.**

  <br/>

  <a href="https://github.com/YaserZarifi/DropZone---Download-Folder-Organizer/releases">
    <img src="https://img.shields.io/github/v/release/YaserZarifi/DropZone---Download-Folder-Organizer?style=flat-square&color=2563EB&label=Latest%20Release" />
  </a>
  <img src="https://img.shields.io/github/downloads/YaserZarifi/DropZone---Download-Folder-Organizer/total?style=flat-square&color=16A34A&label=Downloads" />
  <img src="https://img.shields.io/github/stars/YaserZarifi/DropZone---Download-Folder-Organizer?style=flat-square&color=EAB308&label=Stars" />
  <img src="https://img.shields.io/github/forks/YaserZarifi/DropZone---Download-Folder-Organizer?style=flat-square&color=64748B&label=Forks" />
  <img src="https://img.shields.io/github/watchers/YaserZarifi/DropZone---Download-Folder-Organizer?style=flat-square&color=8B5CF6&label=Watchers" />
  <img src="https://img.shields.io/github/issues/YaserZarifi/DropZone---Download-Folder-Organizer?style=flat-square&color=EF4444&label=Issues" />
  <img src="https://img.shields.io/github/license/YaserZarifi/DropZone---Download-Folder-Organizer?style=flat-square&color=16A34A" />

  <br/><br/>

  **[Website](https://yaserzarifi.github.io/Dropzone/) · [Releases](https://github.com/YaserZarifi/DropZone---Download-Folder-Organizer/releases) · [Report an Issue](https://github.com/YaserZarifi/DropZone---Download-Folder-Organizer/issues)**

</div>

---

## Overview

**DropZone** is an open-source desktop application designed to make file organization effortless, transparent, and safe.

Select a folder, let DropZone analyze its contents, and receive intelligent organization suggestions based on file types and folder contents. Review the proposed changes, adjust categories, and approve exactly what you want to move.

Unlike traditional file organizers, DropZone puts you in control. Nothing gets moved automatically, existing files are protected from accidental overwrites, and completed operations are recorded locally for potential recovery.

## Features

| Feature | Description |
|---|---|
| **Smart Categorization** | Automatically classifies files and child folders into predefined categories. |
| **Recursive Scanning** | Analyzes nested directories, including extracted archives and other folders. |
| **Duplicate Detection** | Identifies byte-identical files using streaming SHA-256 hashing. |
| **Review Before Moving** | Inspect destinations, change categories, and select exactly what to organize. |
| **Folder Integrity** | Classifies direct child folders by their contents and moves them as intact units. |
| **Safe File Operations** | Prevents overwrites and verifies copied files before removing originals. |
| **Undo Support** | Tracks completed operations and allows eligible moves to be restored. |
| **Activity History** | Maintains a local SQLite history of organization operations. |
| **Scan Progress & Cancellation** | Monitor scanning progress and cancel an ongoing scan. |
| **Privacy First** | Scanning and organization happen locally on your machine. |

## How It Works

1. **Select a Folder** — Choose the directory you want to organize.
2. **Analyze Contents** — DropZone scans files and nested folders, identifies categories, and detects duplicates.
3. **Review Suggestions** — Examine proposed destinations and adjust categories.
4. **Approve Changes** — Select the items you want to organize and explicitly approve the batch.
5. **Track & Recover** — Review activity history and undo eligible operations.

## Safety & Data Integrity

File organization should never come at the cost of losing control over your data.

- **Read-only scanning:** Scanning does not modify files. Symbolic links are skipped.
- **Explicit approval:** No file or folder is moved without user selection and batch approval.
- **Backend validation:** The backend revalidates the selected root and source immediately before moving.
- **Editable suggestions:** Categories and proposed destinations can be reviewed and adjusted.
- **Intact folder handling:** Direct child folders are classified based on their contents and moved as complete units.
- **Safe destinations:** Existing destinations are never overwritten.
- **Verified transfers:** When hard links are unavailable, files are copied and verified before their originals are removed.
- **Operation recovery:** Activity is recorded locally. File moves can be undone only when the moved file still matches its recorded hash. Moved folders are restored as intact units.
- **Protected restoration:** Undo never overwrites an occupied original path.
- **Non-destructive duplicate detection:** Duplicate identification is informational. DropZone never automatically deletes duplicates.

> **Important:** DropZone does not replace a backup strategy. Always maintain backups and review destinations before large organization operations.

## Technology Stack

| Technology | Purpose |
|---|---|
| React | Desktop user interface |
| TypeScript | Type-safe frontend development |
| Rust | Native backend and file operations |
| Tauri 2 | Cross-platform desktop framework |
| SQLite | Local activity history |
| Vite | Frontend development and build tooling |

## Getting Started

### Prerequisites

- Node.js 20+
- Rust Stable
- Platform-specific dependencies required by Tauri 2.

See the [Tauri Prerequisites Guide](https://v2.tauri.app/start/prerequisites/).

### Installation

```bash
git clone https://github.com/YaserZarifi/DropZone---Download-Folder-Organizer.git

cd DropZone---Download-Folder-Organizer

npm ci
```

### Development

```bash
npm run tauri -- dev
```

### Production Build

```bash
npm run tauri -- build
```

### Frontend Only

```bash
npm run dev
npm run build
```

## Releases

GitHub Actions automates desktop builds and releases.

Pushing a version tag matching `v*.*.*` triggers the release workflow, which builds Windows and Linux bundles and attaches them to a GitHub Release.

| Platform | Status |
|---|---|
| Windows | Automated builds |
| Linux | Automated builds |
| macOS | Prepared, currently disabled |

To enable the macOS release job when its requirements are ready, set the repository variable:

```text
ENABLE_MACOS_RELEASE=true
```

Unsigned macOS builds may be blocked by Gatekeeper.

**[Browse All Releases →](https://github.com/YaserZarifi/DropZone---Download-Folder-Organizer/releases)**

## GitHub Statistics

<div align="center">

  ### Repository Overview

  <a href="https://github.com/YaserZarifi/DropZone---Download-Folder-Organizer">
    <img src="https://github-readme-stats.vercel.app/api?username=YaserZarifi&show_icons=true&hide_border=true&theme=transparent&rank_icon=github" width="49%" />
  </a>
  <a href="https://github.com/YaserZarifi/DropZone---Download-Folder-Organizer">
    <img src="https://github-readme-stats.vercel.app/api/top-langs/?username=YaserZarifi&layout=compact&hide_border=true&theme=transparent" width="49%" />
  </a>

  ### Star History

  <a href="https://star-history.com/#YaserZarifi/DropZone---Download-Folder-Organizer&Date">
    <img src="https://api.star-history.com/svg?repos=YaserZarifi/DropZone---Download-Folder-Organizer&type=Date" width="100%" alt="DropZone GitHub Star History Chart" />
  </a>

</div>

## Project Structure

```text
DropZone/
│
├── .github/
│   └── workflows/        # CI and release workflows
│
├── src/                  # React + TypeScript frontend
│
├── src-tauri/
│   ├── src/              # Rust backend
│   └──                 # Tauri configuration
│
├── CONTRIBUTING.md
├── LICENSE
└── package.json
```

## Website

DropZone has a dedicated landing page deployed through GitHub Pages.

**[Visit the DropZone Website →](https://yaserzarifi.github.io/Dropzone/)**

Website repository: [YaserZarifi/Dropzone](https://github.com/YaserZarifi/Dropzone)

## Contributing

Contributions, suggestions, and bug reports are welcome!

1. Check existing [Issues](https://github.com/YaserZarifi/DropZone---Download-Folder-Organizer/issues).
2. Open an issue describing the problem or proposed improvement.
3. Review the [Contributing Guidelines](CONTRIBUTING.md).
4. Include your operating system and reproduction steps when reporting bugs.

## License

DropZone is released under the **MIT License**.

See [LICENSE](LICENSE) for details.

---

<div align="center">

  **DropZone**

  *Less clutter. More control.*

  Built with care using React, Rust, and Tauri.

  <br/>

  [GitHub Repository](https://github.com/YaserZarifi/DropZone---Download-Folder-Organizer)
  ·
  [Official Website](https://yaserzarifi.github.io/Dropzone/)

</div>
