# Files

<img width="1278" height="627" alt="screenshot-2026-12-30_14 34 27" src="https://github.com/user-attachments/assets/94d617b2-a3cb-4d1d-aeb7-67feac7f57d0" />

> **Alpha / experimental:** There are no stable releases yet — use at your own risk.

Files ships in two variants: a browser-based **web app** and a **desktop app** (Tauri v2). Both share the `build` output directory.

## Platform support

* **Linux:** Supported.
* **Windows:** Experimental — use at your own risk.

## Web app

```bash
npm start
```

## Desktop app

1. Install the platform prerequisites for **Tauri v2**, **Rust**, and **Node.js**.
2. Run a command from the project root (Tauri config and sources live in `tauri/`):
   * Dev mode: `npm run tauri:dev`
   * Release build: `npm run tauri:build`

## Custom themes

1. Edit files in `./views` and run `npm run dev` for fast iteration.
2. Build the frontend to `./build`:
   ```bash
   npm run views:build
   ```
3. Move `./build` to `./app/themes/<yourThemeName>`.

## Notes

* PWA features do not work properly in dev mode.
* Deleted files in ADB/MTP doesn't show up in device's file manager.

## Disclaimer

This software is provided **as is**, without warranty of any kind. Use it at your own risk, we are not responsible for any damage, data loss, or unintended system changes resulting from its use (including but not limited to self-updates overwriting existing binaries such as `/usr/bin/files`).

## Acknowledgements

* Icon inspiration/assets: [vscode-material-icon-theme](https://github.com/material-extensions/vscode-material-icon-theme)
