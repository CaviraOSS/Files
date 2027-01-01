# Files

<img width="1278" height="627" alt="screenshot-2026-12-30_14 34 27" src="https://github.com/user-attachments/assets/94d617b2-a3cb-4d1d-aeb7-67feac7f57d0" />

Files ships in two variants—a browser-based **web app** and a **desktop app**. A fully native app is still a work in progress (WIP).

> **Testing status:** The Linux build works on most distributions. Other platforms are largely untested.

## Platform support

| Platform | Status | Notes |
| :--- | :--- | :--- |
| **Linux** | Supported | Tested across most distros |
| **Windows** | Experimental | Use at your own risk |
| **Other OSes** | Untested | Tauri/web variants only for now |

## Installation

```bash
curl -fsSL [https://cavira.app/files.sh](https://cavira.app/files.sh) | bash
```

Or manually download a prebuilt package from [Releases](https://github.com/CaviraOSS/Files/releases).

## Features

See [features.txt](https://github.com/CaviraOSS/Files/blob/main/features.txt) or visit the [website](https://cavira.app/projects/files).

## Building the desktop app

Prerequisites: **Node.js** and **Rust**.

From the project root (Tauri configuration and source files live in `tauri/`):

* **Development:** `npm run tauri:dev`
* **Release:** `npm run tauri:build`

## Custom themes

1. Edit source files in `./views` and run `npm run dev` for fast iteration.
2. Compile the frontend to `./build`:

   ```bash
   npm run views:build
   ```

3. Move `./build` to `./app/themes/<yourThemeName>`.

## Known issues & notes

* **PWA in dev mode:** Progressive Web App features may not work as expected.
* **ADB/MTP deletions:** Files deleted over ADB or MTP may still appear in the device's built-in file manager until refreshed.
* **Scope:** Only the Tauri and web builds are currently supported; the native app remains WIP.

## Bug reports

Found a bug? Please [open an issue](https://github.com/CaviraOSS/Files/issues/new) with steps to reproduce it, your OS/variant (web or desktop), and any relevant logs or screenshots.

## Disclaimer

This software is provided **as is**, without warranty of any kind, express or implied.

## Acknowledgements

* Icons and visual inspiration: [vscode-material-icon-theme](https://github.com/material-extensions/vscode-material-icon-theme)