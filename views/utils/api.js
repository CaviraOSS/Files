import { PUBLIC_APP_HOST as configuredHost } from "$app/env/public";

const APP_PORT = typeof __NATIVE_APP_PORT__ !== "undefined" ? Number(__NATIVE_APP_PORT__) || 2000 : 2000;
const isBrowser = typeof window !== "undefined";

const isTauri = isBrowser && Boolean(window.__TAURI_INTERNALS__);
const isLan = isBrowser && window.location.origin.includes("192.168");
const host = !isTauri && isLan ? "192.168.1.11" : "localhost";
const PUBLIC_APP_HOST = isTauri ? "" : configuredHost || `http://${host}:${APP_PORT}`;
const FILE_PROTO = isBrowser && /Windows|Android/i.test(navigator.userAgent) ? "http://files.localhost" : "files://localhost";

async function tauriInvoke(cmd, args = {}) {
	try {
		return await window.__TAURI__.core.invoke(cmd, args);
	} catch (err) {
		throw typeof err === "string" ? new Error(err) : err;
	}
}

async function tauriListen(event, handler) {
	return window.__TAURI__.event.listen(event, handler);
}

let mediaStreamInfo = null;
let mediaStreamPromise = null;

function isMediaStreamReady() {
	return !isTauri || Boolean(mediaStreamInfo?.port && mediaStreamInfo?.token);
}

function ensureMediaStream() {
	if (!isTauri) return Promise.resolve(null);
	if (mediaStreamInfo?.port && mediaStreamInfo?.token) return Promise.resolve(mediaStreamInfo);
	if (mediaStreamPromise) return mediaStreamPromise;
	mediaStreamPromise = tauriInvoke("media_stream_info")
		.then((info) => {
			if (info?.port && info?.token) mediaStreamInfo = info;
			return mediaStreamInfo;
		})
		.catch(() => null)
		.finally(() => {
			mediaStreamPromise = null;
		});
	return mediaStreamPromise;
}

if (isTauri) ensureMediaStream();

function mediaUrl(filePath) {
	if (!isTauri) return fileUrl(filePath);
	const raw = String(filePath || "");
	if (/^\/(?:mtp|adb|docker|vhd)(?:\/|$)/.test(raw)) return fileUrl(raw);
	if (mediaStreamInfo?.port && mediaStreamInfo?.token) {
		return `http://127.0.0.1:${mediaStreamInfo.port}/media?token=${encodeURIComponent(mediaStreamInfo.token)}&path=${encodeURIComponent(raw)}`;
	}
	ensureMediaStream();
	return "";
}

async function resolveMediaUrl(filePath) {
	if (isTauri && !/^\/(?:mtp|adb|docker|vhd)(?:\/|$)/.test(String(filePath || ""))) {
		await ensureMediaStream();
	}
	return mediaUrl(filePath);
}

function fileUrl(filePath, extra = "") {
	const encoded = encodeURIComponent(filePath);
	if (isTauri) return `${FILE_PROTO}/file?path=${encoded}${extra}`;
	return `${PUBLIC_APP_HOST}/api/v1/files?path=${encoded}${extra}`;
}

function thumbUrl(filePath) {
	return fileUrl(filePath, "&thumb=1");
}

function coverUrl(filePath) {
	const encoded = encodeURIComponent(filePath);
	if (isTauri) return `${FILE_PROTO}/audio/cover?path=${encoded}`;
	return `${PUBLIC_APP_HOST}/api/v1/audio/cover?path=${encoded}`;
}

async function apiPlacesGet() {
	if (isTauri) return tauriInvoke("places_get");
	const res = await fetch(`${PUBLIC_APP_HOST}/api/v1/places`);
	if (!res.ok) throw new Error(`Places request failed (${res.status})`);
	return res.json();
}

async function apiPlacesPost(body) {
	if (isTauri) return tauriInvoke("places_post", { body });
	const res = await fetch(`${PUBLIC_APP_HOST}/api/v1/places`, {
		method: "POST",
		headers: { "Content-Type": "application/json" },
		body: JSON.stringify(body),
	});
	const data = await res.json().catch(() => ({}));
	if (!res.ok) throw new Error(data.error || `Request failed (${res.status})`);
	return data;
}

export { PUBLIC_APP_HOST, isTauri, tauriInvoke, tauriListen, fileUrl, mediaUrl, resolveMediaUrl, isMediaStreamReady, ensureMediaStream, thumbUrl, coverUrl, apiPlacesGet, apiPlacesPost };
