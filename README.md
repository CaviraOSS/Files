# Files

## Web app

Run: `npm start`

## Desktop app

Install the platform prerequisites for Tauri v2, Rust, and Node.js, then run `npm run tauri:dev` for desktop development or `npm run tauri:build` to create a native release build. Tauri sources and configuration are in `tauri/`, and the desktop and web app share the `build` output directory.

Builds target the current platform. Cross-compiling requires a Node.js executable for the target platform supplied through `NODE_SIDECAR_PATH`.

## Make your own theme

Edit the files in `./views` use `npm run dev` to develop fast via web, use `npm run views:build` to build the frontend files to `./build` directory, then move the build directory to `./app/themes/<yourThemeName>`.

## Idk

PWA won't function correctly on dev mode.

## Security holes

1. An unauthenticated full fs API is exposed to all devices on the LAN. (Feature?)
2. Arbitrary command execution over the LAN.
3. The static server follows and serves symlinks.

## Acknowledgements

https://github.com/material-extensions/vscode-material-icon-theme
