# DropZone

DropZone is an open-source desktop organizer for folders you choose. It scans files locally, including files inside nested and extracted folders, groups files and child folders into a fixed set of categories, identifies byte-identical files with streaming SHA-256, and proposes destinations for review.

## Safety

- Scanning reads files only. Symbolic links are skipped.
- A move is available only after you select rows and approve the batch in the app.
- The backend revalidates the selected root and source immediately before moving.
- Suggested categories can be changed per file before approval.
- Direct child folders are classified from their contents and moved as intact units into a category folder. Files inside games, extracted projects, and other folders are never moved individually.
- Loose files directly inside the selected folder can be organized individually into category folders.
- Existing destinations are never overwritten. When a hard link is unavailable, DropZone copies and verifies the file before removing the original. Failed operations are reported individually.
- Scan progress and cancellation are available while a scan runs.
- Activity is stored locally in SQLite. A completed file move can be undone only when the moved file still matches its recorded hash; a moved folder is restored as an intact unit. Undo never overwrites an occupied original path.
- Duplicate detection is informational; DropZone never deletes duplicates.

DropZone does not replace a backup. Review each destination and keep your usual backups before large organizing runs.

## Run locally

Install Node.js 20+, Rust stable, and the platform prerequisites listed in the [Tauri prerequisites guide](https://v2.tauri.app/start/prerequisites/).

```sh
npm ci
npm run tauri -- dev
```

Build the desktop bundle with `npm run tauri -- build`. Run the frontend alone with `npm run dev` and `npm run build`.

## Releases

Pushing a `v*.*.*` tag builds Windows and Linux bundles with GitHub Actions and attaches them to a GitHub Release. A macOS build job is prepared but disabled; enable the repository variable `ENABLE_MACOS_RELEASE=true` when macOS build and release requirements are ready. Unsigned macOS builds may be blocked by Gatekeeper.

## Website and search indexing

The separate [DropZone website repository](https://github.com/YaserZarifi/Dropzone) deploys this static landing page through GitHub Pages. To connect Google Search Console:

1. Add `https://yaserzarifi.github.io/Dropzone/` as a URL-prefix property.
2. Choose the HTML tag verification method, then add the provided `google-site-verification` meta tag to the website's `index.html` `<head>`.
3. Commit and push the change, wait for the Pages deployment, and click Verify in Search Console.
4. Submit `https://yaserzarifi.github.io/Dropzone/sitemap.xml` in the Sitemaps section.

No verification token is included until Google supplies one.

## Project layout

- `src/`: React and TypeScript desktop interface
- `src-tauri/src/`: Rust scanning, categorization, hashing, approved file and folder moves, and SQLite activity history
- `src-tauri/`: Tauri application configuration
- `.github/workflows/`: build checks and tagged platform releases

## Contributing

See [CONTRIBUTING.md](CONTRIBUTING.md). Please include the behavior tested and the operating system used in bug reports.

## License

MIT. See [LICENSE](LICENSE).
