# Contributing

Thanks for helping improve DropZone. Keep changes focused, explain user-visible behavior, and preserve the approval-first file safety model.

## Development

1. Install Node.js 20+, Rust stable, and Tauri's platform prerequisites.
2. Run `npm ci`.
3. Start the app with `npm run tauri -- dev`.
4. Run `npm run build` and `cargo check --manifest-path src-tauri/Cargo.toml` before opening a pull request.

Use generated temporary folders for filesystem checks. Never test moves against personal folders. Include clear reproduction steps and platform details in issues.
