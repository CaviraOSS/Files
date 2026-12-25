import { PUBLIC_APP_HOST as configuredHost } from "$app/env/public";

const APP_PORT = typeof __NATIVE_APP_PORT__ !== "undefined" ? Number(__NATIVE_APP_PORT__) || 2000 : 2000;
const isBrowser = typeof window !== "undefined";

const isTauri = isBrowser && Boolean(window.__TAURI_INTERNALS__);
const isLan = isBrowser && window.location.origin.includes("192.168");

const host = !isTauri && isLan ? "192.168.1.11" : "localhost";
const port = isTauri && Number(window.__FILES_PORT__) > 0 ? Number(window.__FILES_PORT__) : APP_PORT;
const PUBLIC_APP_HOST = isTauri ? `http://127.0.0.1:${port}` : configuredHost || `http://${host}:${port}`;

export { PUBLIC_APP_HOST, isTauri };