import { PUBLIC_APP_HOST, isTauri, tauriInvoke, tauriListen, fileUrl, mediaUrl, thumbUrl } from "#lib/utils/api.js";
import { finishOperation, restoreOperations, setOperationControls, startOperation, updateOperationProgress } from "./operations.js";
export { formatSize, formatDate } from "./format.js";

export const CHROME_IMAGE_EXTS = new Set([
	"png", "jpg", "jpeg", "jfif", "pjpeg", "pjp", "webp", "avif",
	"gif", "svg", "svgz", "apng", "bmp", "ico", "cur", "tif", "tiff"
]);
const ARCHIVE_SUFFIXES = [".tar.gz", ".tgz", ".tar.xz", ".txz", ".tar.bz2", ".tbz2", ".tar", ".gz", ".gzip", ".iso", ".zip", ".apk", ".jar", ".7z", ".rar", ".vhd", ".vhdx", ".vmdk", ".vdi", ".qcow2", ".qcow", ".ova", ".ovf", ".img", ".raw", ".box"];

export const isMtpPath = (val) => typeof val === "string" && /^\/mtp(?:\/|$)/.test(val);
export const isAdbPath = (val) => typeof val === "string" && /^\/adb(?:\/|$)/.test(val);
export const isDockerPath = (val) => typeof val === "string" && /^\/docker(?:\/|$)/.test(val);
export const isVhdPath = (val) => typeof val === "string" && /^\/vhd(?:\/|$)/.test(val);
export const isNetPath = (val) => typeof val === "string" && /^(?:(?:sftp|ftps|ftp|scp|smb|s3|webdavs|webdav):\/\/|\/net(?:\/|$))/i.test(val.trim());
export const isRemotePath = (val) => isMtpPath(val) || isAdbPath(val) || isDockerPath(val) || isVhdPath(val) || isNetPath(val);

export async function apiOpenMtpFile(filePath, app = null) {
	await apiFsAction({ action: "copy-temp", paths: [filePath] });
	return apiOpenWithApp(filePath, app);
}

export const isWinPath = (val) => typeof val === "string" && /^[a-zA-Z]:(?:[\\/]|$)/.test(val.trim());

export function normalizeDirPath(raw) {
	let clean = (raw || "/").trim().replace(/\\/g, "/");
	const netMatch = /^(sftp|ftps|ftp|scp|smb|s3|webdavs|webdav):\/{0,2}([^/]+)(\/.*)?$/i.exec(clean);
	if (netMatch) {
		const proto = netMatch[1].toLowerCase();
		const hostId = netMatch[2];
		let rest = (netMatch[3] || "/").replace(/\/+/g, "/");
		if (!rest.startsWith("/")) rest = `/${rest}`;
		if (rest.length > 1 && rest.endsWith("/")) rest = rest.slice(0, -1);
		return `${proto}://${hostId}${rest}`;
	}
	if (/^docker:/i.test(clean)) clean = `/docker/${clean.replace(/^docker:\/*/i, "")}`;
	else if (/^vhd:/i.test(clean)) clean = `/vhd/${clean.replace(/^vhd:\/*/i, "")}`;
	else if (/^adb:/i.test(clean)) clean = `/adb/${clean.replace(/^adb:\/*/i, "")}`;
	else if (/^mtp:/i.test(clean)) clean = `/mtp/${clean.replace(/^mtp:\/*/i, "")}`;
	clean = clean.replace(/\/+/g, "/");
	if (isWinPath(clean)) {
		if (/^[a-zA-Z]:\/?$/.test(clean)) return `${clean[0].toUpperCase()}:/`;
		return clean.endsWith("/") ? clean.slice(0, -1) : clean;
	}
	if (!clean.startsWith("/")) clean = "/" + clean;
	if (clean.length > 1 && clean.endsWith("/")) clean = clean.slice(0, -1);
	return clean;
}

export function getItemFullPath(item, directory) {
	if (!item) return "";
	return item.path || (directory === "/" ? `/${item.name}` : `${directory}/${item.name}`);
}

const FILES_API = `${PUBLIC_APP_HOST}/api/v1/files`;

export function getRawFileUrl(item, directory) {
	if (item.url || item.previewUrl) return item.url || item.previewUrl;
	return fileUrl(getItemFullPath(item, directory));
}

export function getMediaUrl(item, directory) {
	if (item.url || item.previewUrl) return item.url || item.previewUrl;
	return mediaUrl(getItemFullPath(item, directory));
}

export function getThumbnailUrl(item, directory) {
	const base = thumbUrl(getItemFullPath(item, directory));
	const ver = `${item?.size ?? 0}-${item?.modifiedAt || ""}`;
	return `${base}&v=${encodeURIComponent(ver)}`;
}

export async function apiSearchFiles({ dir, query, recursive = false, names = true, content = false, hidden = true }, signal) {
	if (isTauri) {
		const data = await tauriInvoke("files_search", { dir, query, recursive, names, content, hidden });
		return Array.isArray(data.files) ? data.files : [];
	}
	const res = await fetch(FILES_API, {
		method: "POST",
		headers: { "Content-Type": "application/json" },
		body: JSON.stringify({ action: "search", dir, query, recursive, names, content, hidden }),
		signal,
	});
	const data = await res.json().catch(() => ({}));
	if (!res.ok) throw new Error(data.error || `Search failed (${res.status})`);
	return Array.isArray(data.files) ? data.files : [];
}

export async function apiGetGitInfo(dir, signal, extra = {}) {
	if (isTauri) {
		return tauriInvoke("files_git", { dir, cmd: extra.cmd ?? null, branch: extra.branch ?? null });
	}
	const res = await fetch(FILES_API, {
		method: "POST",
		headers: { "Content-Type": "application/json" },
		body: JSON.stringify({ action: "git", dir, ...extra }),
		signal,
	});
	const data = await res.json().catch(() => ({ isRepo: false }));
	if (!res.ok) throw new Error(data.error || `Git action failed (${res.status})`);
	return data;
}

export function getFileExtension(item) {
	if (!item?.name || !item.name.includes(".")) return "";
	return (item.extension || item.name.split(".").pop() || "").toLowerCase().replace(/^\./, "");
}

export function isArchiveFile(item) {
	if (!item || item.isDirectory) return false;
	const name = item?.name?.toLowerCase() || "";
	if (name.endsWith(".img")) {
		const mime = (item.mime || item.mimeType || "").toLowerCase();
		if (mime.startsWith("image/")) return false;
		return true;
	}
	return ARCHIVE_SUFFIXES.some((suffix) => name.endsWith(suffix));
}

export function getArchiveVirtualPath(filePath) {
	const suffix = ARCHIVE_SUFFIXES.map((item) => item.replace(/\./g, "\\.")).join("|");
	const match = new RegExp(`^(.*?(?:${suffix}))!(?:/(.*))?$`, "i").exec(filePath || "");
	if (!match) return null;
	return { archivePath: match[1], entryPath: (match[2] || "").replace(/^\/+|\/+$/g, "") };
}

export async function apiArchiveExport(archivePath, entries, destPath) {
	if (isTauri) {
		return tauriInvoke("files_export", { archivePath, entries, destPath });
	}
	const response = await fetch(FILES_API, {
		method: "POST",
		headers: { "Content-Type": "application/json" },
		body: JSON.stringify({ action: "export", archivePath, entries, destPath }),
	});
	const data = await response.json().catch(() => ({}));
	if (!response.ok) throw new Error(data.error || `Archive export failed (${response.status})`);
	return data;
}

export function isSupportedImage(item) {
	if (!item || item.isDirectory) return false;
	const mime = (item.mime || item.mimeType || "").toLowerCase();
	if (mime.startsWith("image/")) return true;
	if (getFileExtension(item) === "img") return false;
	return CHROME_IMAGE_EXTS.has(getFileExtension(item));
}

export function getFileType(item) {
	if (item.isDirectory) return "Folder";
	if (item.isSymbolicLink) return "Symlink";
	if (item.mime || item.mimeType) return item.mime || item.mimeType;
	const ext = getFileExtension(item);
	return ext ? `${ext.toUpperCase()} File` : "File";
}

const naturalCollator = new Intl.Collator(undefined, { numeric: true, sensitivity: "base" });
const plainCollator = new Intl.Collator(undefined, { sensitivity: "base" });
const timeCache = new Map();

function compareStrings(a, b, naturalSort) {
	return naturalSort ? naturalCollator.compare(a, b) : plainCollator.compare(a, b);
}

function toTimeMs(val) {
	if (!val) return 0;
	if (typeof val === "number") return Number.isFinite(val) ? val : 0;
	let ms = timeCache.get(val);
	if (ms === undefined) {
		ms = new Date(val).getTime();
		if (!Number.isFinite(ms)) ms = 0;
		if (timeCache.size >= 8192) timeCache.clear();
		timeCache.set(val, ms);
	}
	return ms;
}

export function compareItems(a, b, sortKey = "name", sortDir = 1, { naturalSort = true, hiddenLast = false } = {}) {
	if (hiddenLast) {
		const aHidden = Boolean(a.isHidden || a.name?.startsWith("."));
		const bHidden = Boolean(b.isHidden || b.name?.startsWith("."));
		if (aHidden !== bHidden) return aHidden ? 1 : -1;
	}

	let diff = 0;
	if (sortKey === "size") {
		diff = (Number(a.size) || 0) - (Number(b.size) || 0);
	} else if (sortKey === "modified") {
		diff = toTimeMs(a.mtime || a.modifiedAt || a.updatedAt) - toTimeMs(b.mtime || b.modifiedAt || b.updatedAt);
	} else if (sortKey === "created") {
		diff = toTimeMs(a.birthtime || a.createdAt || a.ctime) - toTimeMs(b.birthtime || b.createdAt || b.ctime);
	} else if (sortKey === "accessed") {
		diff = toTimeMs(a.atime || a.accessedAt) - toTimeMs(b.atime || b.accessedAt);
	} else if (sortKey === "type") {
		diff = compareStrings(getFileType(a), getFileType(b), naturalSort);
	} else if (sortKey === "extension") {
		diff = compareStrings(getFileExtension(a), getFileExtension(b), naturalSort);
	} else if (sortKey === "permissions") {
		diff = compareStrings(String(a.permissions || a.mode || ""), String(b.permissions || b.mode || ""), true);
	} else if (sortKey === "owner") {
		diff = compareStrings(String(a.owner ?? a.uid ?? ""), String(b.owner ?? b.uid ?? ""), true);
	}

	if (diff === 0) {
		diff = compareStrings(a.name || "", b.name || "", naturalSort);
	}
	return diff < 0 ? -1 * sortDir : diff > 0 ? 1 * sortDir : 0;
}

export async function apiFetchFiles(dir, signal) {
	if (isTauri) {
		const data = await tauriInvoke("files_list", { dir });
		return Array.isArray(data) ? data : (data.files ?? []);
	}
	const res = await fetch(`${FILES_API}?dir=${encodeURIComponent(dir)}`, { signal });
	if (!res.ok) throw new Error(`HTTP error! status: ${res.status}`);
	const data = await res.json();
	return Array.isArray(data) ? data : (data.files ?? []);
}

export async function apiFsAction(payload) {
	const operationId = startOperation(payload.action, payload.paths ?? (payload.path ? [payload.path] : []), payload.name);
	const control = async (action) => {
		if (isTauri) {
			await tauriInvoke("fs_control", { id: operationId, action });
			return;
		}
		const res = await fetch(`${PUBLIC_APP_HOST}/api/v1/fs/control`, {
			method: "POST",
			headers: { "Content-Type": "application/json" },
			body: JSON.stringify({ id: operationId, action }),
		});
		const data = await res.json().catch(() => ({}));
		if (!res.ok) throw new Error(data.error || `Unable to ${action} operation (${res.status})`);
	};
	const controls = { cancel: () => control("cancel") };
	if (!["compress", "extract"].includes(payload.action)) {
		controls.pause = () => control("pause");
		controls.resume = () => control("resume");
	}

	setOperationControls(operationId, controls);
	let unlisten = null;
	let progressSource = null;
	if (isTauri) {
		unlisten = await tauriListen(`fs-progress:${operationId}`, (ev) => {
			updateOperationProgress(operationId, ev.payload);
		});
	} else {
		progressSource = typeof EventSource === "undefined"
			? null
			: new EventSource(`${PUBLIC_APP_HOST}/api/v1/fs/progress?id=${encodeURIComponent(operationId)}`);
		if (progressSource) {
			progressSource.addEventListener("progress", (event) => {
				updateOperationProgress(operationId, JSON.parse(event.data));
			});
			await new Promise((resolve) => {
				let settled = false;
				const finish = () => {
					if (settled) return;
					settled = true;
					clearTimeout(timeout);
					resolve();
				};
				const timeout = setTimeout(finish, 1000);
				progressSource.addEventListener("open", finish, { once: true });
			});
		}
	}
	try {
		let data;
		if (isTauri) {
			try {
				data = await tauriInvoke("fs_action", { body: { ...payload, operationId } });
			} catch (err) {
				const msg = typeof err === "string" ? err : err?.message || "Operation failed";
				if (msg.startsWith("{")) {
					try {
						const parsed = JSON.parse(msg);
						const error = new Error(parsed.error || "Operation failed");
						error.status = parsed.status || 500;
						error.data = parsed;
						throw error;
					} catch (e) {
						if (e.status) throw e;
					}
				}
				throw new Error(msg);
			}
		} else {
			const res = await fetch(`${PUBLIC_APP_HOST}/api/v1/fs`, {
				method: "POST",
				headers: { "Content-Type": "application/json" },
				body: JSON.stringify({ ...payload, operationId }),
			});
			data = await res.json().catch(() => ({}));
			if (!res.ok) {
				const error = new Error(data.error || `Operation failed (${res.status})`);
				error.status = res.status;
				error.data = data;
				throw error;
			}
		}
		finishOperation(operationId);
		return data;
	} catch (error) {
		finishOperation(operationId, error);
		throw error;
	} finally {
		progressSource?.close();
		unlisten?.();
	}
}

export async function apiGetOperations() {
	let data;
	if (isTauri) {
		data = await tauriInvoke("fs_operations_get");
	} else {
		const response = await fetch(`${PUBLIC_APP_HOST}/api/v1/fs/operations`);
		data = await response.json().catch(() => ({}));
		if (!response.ok) throw new Error(data.error || `Unable to load file operations (${response.status})`);
	}
	const items = Array.isArray(data.operations) ? data.operations : [];
	restoreOperations(items);
	for (const item of items) {
		if (!["running", "paused", "pausing", "resuming", "cancelling"].includes(item.status)) continue;
		const control = async (action) => {
			if (isTauri) {
				await tauriInvoke("fs_control", { id: item.id, action });
				return;
			}
			const result = await fetch(`${PUBLIC_APP_HOST}/api/v1/fs/control`, {
				method: "POST",
				headers: { "Content-Type": "application/json" },
				body: JSON.stringify({ id: item.id, action }),
			});
			const responseData = await result.json().catch(() => ({}));
			if (!result.ok) throw new Error(responseData.error || `Unable to ${action} operation (${result.status})`);
		};
		const controls = { cancel: () => control("cancel") };
		if (!["compress", "extract", "upload"].includes(item.action)) {
			controls.pause = () => control("pause");
			controls.resume = () => control("resume");
		}
		setOperationControls(item.id, controls);
		if (isTauri) {
			tauriListen(`fs-progress:${item.id}`, (ev) => {
				const progress = ev.payload;
				updateOperationProgress(item.id, progress);
				if (!progress?.complete) return;
				const error = progress.status === "failed"
					? Object.assign(new Error(progress.error || "Operation failed"), { status: 500 })
					: progress.status === "waiting"
						? Object.assign(new Error(progress.error || "Operation needs attention"), { status: 409 })
						: progress.status === "cancelled" ? { cancelled: true } : null;
				finishOperation(item.id, error);
			});
			continue;
		}
		if (typeof EventSource === "undefined") continue;
		const source = new EventSource(`${PUBLIC_APP_HOST}/api/v1/fs/progress?id=${encodeURIComponent(item.id)}`);
		source.addEventListener("progress", (event) => {
			const progress = JSON.parse(event.data);
			updateOperationProgress(item.id, progress);
			if (!progress.complete) return;
			const error = progress.status === "failed"
				? Object.assign(new Error(progress.error || "Operation failed"), { status: 500 })
				: progress.status === "waiting"
					? Object.assign(new Error(progress.error || "Operation needs attention"), { status: 409 })
					: progress.status === "cancelled" ? { cancelled: true } : null;
			finishOperation(item.id, error);
			source.close();
		});
	}
	return items;
}

export async function apiSuggestConflictName(directory, name, isDirectory = false) {
	if (isTauri) {
		const data = await tauriInvoke("fs_suggest", { dir: directory, name, directory: isDirectory });
		return data.name;
	}
	const query = `dir=${encodeURIComponent(directory)}&name=${encodeURIComponent(name)}&directory=${isDirectory}`;
	const response = await fetch(`${PUBLIC_APP_HOST}/api/v1/fs/suggest?${query}`);
	const data = await response.json().catch(() => ({}));
	if (!response.ok) throw new Error(data.error || `Unable to suggest a name (${response.status})`);
	return data.name;
}

export async function apiFetchOpenWithApps(filePath, signal) {
	if (isTauri) {
		const data = await tauriInvoke("open_with_list", { path: filePath });
		return data.apps ?? [];
	}
	const res = await fetch(`${PUBLIC_APP_HOST}/api/v1/open/with?path=${encodeURIComponent(filePath)}`, { signal });
	if (!res.ok) return [];
	const data = await res.json();
	return data.apps ?? [];
}

const activeUploads = new Map();

function xhrUpload(url, body, onProgress, operationId = null) {
	return new Promise((resolve, reject) => {
		const xhr = new XMLHttpRequest();
		const abort = () => xhr.abort();
		const cleanup = () => {
			if (operationId && activeUploads.get(operationId) === abort) activeUploads.delete(operationId);
		};
		xhr.open("POST", url);
		xhr.upload.addEventListener("progress", (event) => onProgress(event.loaded, event.lengthComputable ? event.total : null));
		xhr.addEventListener("load", () => {
			cleanup();
			let data;
			try {
				data = JSON.parse(xhr.responseText || "{}");
			} catch (error) {
				reject(error);
				return;
			}
			if (xhr.status >= 200 && xhr.status < 300) {
				resolve(data);
				return;
			}
			const error = new Error(data.error || `Upload failed (${xhr.status})`);
			error.status = xhr.status;
			error.data = data;
			reject(error);
		});
		xhr.addEventListener("error", () => {
			cleanup();
			reject(new Error("Upload network error"));
		});
		xhr.addEventListener("abort", () => {
			cleanup();
			const error = new Error("Operation cancelled");
			error.cancelled = true;
			reject(error);
		});
		if (operationId) activeUploads.set(operationId, abort);
		xhr.send(body);
	});
}

async function uploadFile(dir, filename, body, track = true, onProgress = null, parentOperationId = null) {
	const fileSize = typeof body?.size === "number" ? body.size : null;
	const operationId = track
		? startOperation("upload", [dir === "/" ? `/${filename}` : `${dir}/${filename}`], "", { totalBytes: fileSize, totalItems: 1 })
		: null;
	const requestOperationId = operationId ?? parentOperationId;
	if (operationId) {
		setOperationControls(operationId, {
			cancel: () => {
				activeUploads.get(operationId)?.();
			},
		});
	}
	try {
		if (isTauri) {
			const buf = typeof body === "string"
				? Array.from(new TextEncoder().encode(body))
				: body instanceof Blob
					? Array.from(new Uint8Array(await body.arrayBuffer()))
					: [];
			await tauriInvoke("upload_file", { dir, name: filename, data: buf });
			if (operationId) updateOperationProgress(operationId, { bytesTransferred: fileSize ?? buf.length, totalBytes: fileSize ?? buf.length, completedItems: 1, totalItems: 1 });
			onProgress?.(fileSize ?? buf.length, fileSize ?? buf.length);
		} else {
			await xhrUpload(
				`${PUBLIC_APP_HOST}/api/v1/upload?dir=${encodeURIComponent(dir)}&name=${encodeURIComponent(filename)}`,
				body,
				(loaded, total) => {
					if (operationId) updateOperationProgress(operationId, { bytesTransferred: loaded, totalBytes: total ?? fileSize, totalItems: 1 });
					onProgress?.(loaded, total ?? fileSize);
				},
				requestOperationId,
			);
			if (operationId) {
				updateOperationProgress(operationId, { bytesTransferred: fileSize ?? 0, totalBytes: fileSize, completedItems: 1, totalItems: 1 });
			}
		}
		if (operationId) finishOperation(operationId);
	} catch (error) {
		if (operationId) finishOperation(operationId, error);
		throw error;
	}
}

export async function apiGetFileInfo(filePath, calcSize = false, signal) {
	if (isTauri) {
		return tauriInvoke("files_info", { path: filePath, calcSize });
	}
	const res = await fetch(`${FILES_API}?path=${encodeURIComponent(filePath)}&info=1${calcSize ? "&calcSize=1" : ""}`, { signal });
	const data = await res.json().catch(() => ({}));
	if (!res.ok) throw new Error(data.error || `Failed to load info (${res.status})`);
	return data;
}

export async function apiDirSizeControl(id, action) {
	if (isTauri) {
		return tauriInvoke("dirsize_control", { id, action });
	}
	const res = await fetch(`${FILES_API}/dirsize`, {
		method: "POST",
		headers: { "Content-Type": "application/json" },
		body: JSON.stringify({ id, action }),
	});
	return res.json().catch(() => ({}));
}

export function apiDirSizeStart(id, dirPath, onProgress) {
	if (isTauri) {
		let unlisten = null;
		let stopped = false;
		tauriListen(`dirsize:${id}`, (ev) => {
			if (!stopped && ev.payload) onProgress(ev.payload);
		}).then((fn) => {
			if (stopped) {
				fn();
				return;
			}
			unlisten = fn;
			tauriInvoke("dirsize_start", { id, path: dirPath }).catch((err) => {
				if (!stopped) onProgress({ id, status: "failed", error: typeof err === "string" ? err : err?.message || "Failed to calculate size" });
			});
		}).catch((err) => {
			if (!stopped) onProgress({ id, status: "failed", error: typeof err === "string" ? err : err?.message || "Failed to listen for progress" });
		});
		return () => {
			stopped = true;
			unlisten?.();
			tauriInvoke("dirsize_control", { id, action: "cancel" }).catch(() => {});
		};
	}
	const src = new EventSource(`${FILES_API}/dirsize?id=${encodeURIComponent(id)}&path=${encodeURIComponent(dirPath)}`);
	src.addEventListener("progress", (ev) => {
		try {
			const data = JSON.parse(ev.data);
			onProgress(data);
			if (["completed", "cancelled", "failed"].includes(data.status)) src.close();
		} catch {}
	});
	src.addEventListener("error", () => {
		src.close();
	});
	return () => {
		src.close();
		fetch(`${FILES_API}/dirsize`, {
			method: "POST",
			headers: { "Content-Type": "application/json" },
			body: JSON.stringify({ id, action: "cancel" }),
		}).catch(() => {});
	};
}

export async function apiGetFsSummary(paths, signal) {
	if (isTauri) {
		const data = await tauriInvoke("files_summary", { paths });
		return data.summaries ?? [];
	}
	const res = await fetch(FILES_API, {
		method: "POST",
		headers: { "Content-Type": "application/json" },
		body: JSON.stringify({ action: "summary", paths }),
		signal,
	});
	const data = await res.json().catch(() => ({}));
	if (!res.ok) throw new Error(data.error || `Summary request failed (${res.status})`);
	return data.summaries ?? [];
}

export async function apiUploadFiles(dir, fileList) {
	const files = Array.from(fileList);
	if (!files.length) return;
	const totalBytes = files.reduce((total, file) => total + file.size, 0);
	const operationId = startOperation(
		"upload",
		files.map((file) => dir === "/" ? `/${file.name}` : `${dir}/${file.name}`),
		"",
		{ totalBytes, totalItems: files.length },
	);
	let cancelled = false;
	setOperationControls(operationId, {
		cancel: () => {
			cancelled = true;
			activeUploads.get(operationId)?.();
		},
	});
	let completedBytes = 0;
	try {
		for (let index = 0; index < files.length; index++) {
			if (cancelled) {
				const error = new Error("Operation cancelled");
				error.cancelled = true;
				throw error;
			}
			const file = files[index];
			await uploadFile(dir, file.name, file, false, (loaded) => {
				updateOperationProgress(operationId, {
					bytesTransferred: completedBytes + loaded,
					totalBytes,
					completedItems: index,
					totalItems: files.length,
				}, operationId);
			});
			completedBytes += file.size;
			updateOperationProgress(operationId, {
				bytesTransferred: completedBytes,
				totalBytes,
				completedItems: index + 1,
				totalItems: files.length,
			});
		}
		finishOperation(operationId);
	} catch (error) {
		finishOperation(operationId, error);
		throw error;
	}
}

export function getUniqueFilename(existingFiles, baseName, ext) {
	const existing = new Set(existingFiles.map((f) => f.name.toLowerCase()));
	const first = `${baseName}.${ext}`;
	if (!existing.has(first.toLowerCase())) return first;

	let i = 0;
	while (existing.has(`${baseName}_${i}.${ext}`.toLowerCase())) i++;
	return `${baseName}_${i}.${ext}`;
}

export async function apiSaveFileContent(dir, filename, body) {
	await uploadFile(dir, filename, body);
}

export async function apiCopyToOsClipboard(paths) {
	if (isTauri) {
		await tauriInvoke("clipboard_copy", { paths });
		return;
	}
	const res = await fetch(`${PUBLIC_APP_HOST}/api/v1/clipboard/copy`, {
		method: "POST",
		headers: { "Content-Type": "application/json" },
		body: JSON.stringify({ paths }),
	});
	if (!res.ok) {
		const data = await res.json().catch(() => ({}));
		throw new Error(data.error || `Clipboard copy failed (${res.status})`);
	}
}

export async function apiGetDefaults() {
	if (isTauri) return tauriInvoke("defaults_get");
	const res = await fetch(`${PUBLIC_APP_HOST}/api/v1/defaults`);
	return res.ok ? res.json() : {};
}

export async function apiSetDefaultApp(ext, appEntry) {
	if (isTauri) return tauriInvoke("defaults_post", { body: { ext, app: appEntry } });
	const res = await fetch(`${PUBLIC_APP_HOST}/api/v1/defaults`, {
		method: "POST",
		headers: { "Content-Type": "application/json" },
		body: JSON.stringify({ ext, app: appEntry }),
	});
	if (!res.ok) throw new Error("Failed to save default app");
	return res.json();
}

export function isAudioFile(item) {
	if (!item || item.isDirectory) return false;
	const mime = (item.mime || item.mimeType || "").toLowerCase();
	if (mime.startsWith("audio/")) return true;
	return new Set(["mp3", "wav", "ogg", "flac", "m4a", "aac", "opus"]).has(getFileExtension(item));
}

export function isApkFile(item) {
	return Boolean(item && !item.isDirectory && getFileExtension(item) === "apk");
}

const EXEC_EXTS = new Set(["appimage", "exe", "sh", "bash", "run", "bin", "bat", "cmd", "msi", "deb", "elf"]);

export function isExecutableFile(item) {
	if (!item || item.isDirectory) return false;
	const ext = getFileExtension(item);
	if (EXEC_EXTS.has(ext)) return true;
	const perm = String(item.permissions || item.mode || "");
	if (/^[-l][rwxstST-]{2}x/.test(perm)) return true;
	if (typeof item.mode === "number" && (item.mode & 0o111) !== 0) return true;
	return false;
}

export function getAudioCoverUrl(item, directory) {
	return getThumbnailUrl(item, directory);
}

export async function apiFetchAllApps() {
	if (isTauri) {
		const data = await tauriInvoke("apps_list");
		return data.apps ?? [];
	}
	const res = await fetch(`${PUBLIC_APP_HOST}/api/v1/apps`);
	if (!res.ok) return [];
	const data = await res.json();
	return data.apps ?? [];
}

export async function apiSetDefaultAppsList(ext, apps) {
	if (isTauri) return tauriInvoke("defaults_post", { body: { ext, apps } });
	const res = await fetch(`${PUBLIC_APP_HOST}/api/v1/defaults`, {
		method: "POST",
		headers: { "Content-Type": "application/json" },
		body: JSON.stringify({ ext, apps }),
	});
	if (!res.ok) throw new Error("Failed to save app associations");
	return res.json();
}

export async function apiOpenWithApp(filePath, app = null) {
	if (isTauri) return tauriInvoke("open_item", { path: filePath, app });
	const res = await fetch(`${PUBLIC_APP_HOST}/api/v1/open`, {
		method: "POST",
		headers: { "Content-Type": "application/json" },
		body: JSON.stringify({ path: filePath, app }),
	});
	const data = await res.json().catch(() => ({}));
	if (!res.ok) throw new Error(data.error || "Failed to open file");
	return data;
}

export async function apiRunExecutable(filePath) {
	if (!isTauri) throw new Error("Running executables is only supported in the desktop app");
	return tauriInvoke("run_executable", { path: filePath });
}

export async function apiListPackages() {
	if (isTauri) return tauriInvoke("packages_list");
	const res = await fetch(`${PUBLIC_APP_HOST}/api/v1/packages`);
	const data = await res.json().catch(() => ({}));
	if (!res.ok) throw new Error(data.error || "Failed to load plugins");
	return data;
}

export async function apiInstallPackage(id, manager = null) {
	if (isTauri) return tauriInvoke("packages_install", { id, manager });
	const res = await fetch(`${PUBLIC_APP_HOST}/api/v1/packages/install`, {
		method: "POST",
		headers: { "Content-Type": "application/json" },
		body: JSON.stringify({ id, manager }),
	});
	const data = await res.json().catch(() => ({}));
	if (!res.ok) throw new Error(data.error || "Failed to install plugin");
	return data;
}

export const INTERNAL_DRAG_TYPE = "application/x-files-items";

let activeDragPaths = [];

export function setActiveDrag(paths) {
	activeDragPaths = Array.isArray(paths) ? paths.filter((p) => typeof p === "string" && p) : [];
}

export function getActiveDrag() {
	return activeDragPaths;
}

export function clearActiveDrag() {
	activeDragPaths = [];
}

export function canAcceptDrop(e) {
	if (activeDragPaths.length > 0) return true;
	const types = Array.from(e?.dataTransfer?.types ?? []);
	return types.includes(INTERNAL_DRAG_TYPE) || types.includes("text/uri-list") || types.includes("Files");
}

function decodeFileUri(raw) {
	const trimmed = String(raw || "").trim();
	if (!trimmed || trimmed.startsWith("#") || !/^file:\/\//i.test(trimmed)) return "";
	let pathPart = trimmed.replace(/^file:\/\/(?:localhost)?/i, "");
	try {
		pathPart = decodeURIComponent(pathPart);
	} catch {}
	if (/^\/[a-zA-Z]:/.test(pathPart)) pathPart = pathPart.slice(1);
	if (!pathPart) return "";
	return pathPart;
}

export function extractDropPaths(e) {
	const dt = e?.dataTransfer;
	if (dt) {
		try {
			const raw = dt.getData(INTERNAL_DRAG_TYPE);
			if (raw) {
				const parsed = JSON.parse(raw);
				if (Array.isArray(parsed) && parsed.length) return parsed.filter((p) => typeof p === "string" && p);
			}
		} catch {}
		const uriList = dt.getData("text/uri-list") || "";
		if (uriList) {
			const paths = uriList.split(/\r?\n/).map(decodeFileUri).filter(Boolean);
			if (paths.length) return paths;
		}
		const plain = dt.getData("text/plain") || "";
		if (plain) {
			const paths = plain.split(/\r?\n/).map(decodeFileUri).filter(Boolean);
			if (paths.length) return paths;
		}
	}
	return activeDragPaths.length > 0 ? [...activeDragPaths] : [];
}

export function extractDropUrls(e) {
	const dt = e?.dataTransfer;
	if (!dt) return [];
	const seen = new Set();
	const out = [];
	const addLine = (raw) => {
		const trimmed = String(raw || "").trim();
		if (!trimmed || trimmed.startsWith("#")) return;
		if (!/^https?:\/\//i.test(trimmed)) return;
		try {
			const u = new URL(trimmed);
			if (u.protocol !== "http:" && u.protocol !== "https:") return;
			const href = u.href;
			if (!seen.has(href)) {
				seen.add(href);
				out.push(href);
			}
		} catch {}
	};
	const uriList = dt.getData("text/uri-list") || "";
	if (uriList) uriList.split(/\r?\n/).forEach(addLine);
	if (!out.length) {
		const plain = dt.getData("text/plain") || "";
		if (plain) plain.split(/\r?\n/).forEach(addLine);
	}
	return out;
}

export async function apiDownloadUrls({ urls, destPath }) {
	if (!isTauri) throw new Error("Downloading URLs is only supported in the desktop app");
	const list = Array.isArray(urls) ? urls.filter(Boolean) : [];
	if (!list.length) return { ok: false, files: [] };
	const opId = startOperation("download", list, "", { totalItems: list.length });
	setOperationControls(opId, {
		cancel: async () => {
			await tauriInvoke("fs_control", { body: { id: opId, action: "cancel" } });
		},
	});
	const unlisten = await tauriListen("ops:progress", (ev) => {
		const p = ev?.payload;
		if (p?.id === opId) updateOperationProgress(opId, p);
	}).catch(() => null);
	try {
		const res = await tauriInvoke("download_urls", { urls: list, destPath, operationId: opId });
		finishOperation(opId);
		return res;
	} catch (err) {
		finishOperation(opId, err);
		throw err;
	} finally {
		if (typeof unlisten === "function") unlisten();
	}
}

export async function dropToPath(e, destPath) {
	const target = normalizeDirPath(destPath);
	if (!target || target.includes("!/")) return false;
	const paths = extractDropPaths(e);
	if (!paths.length) return false;
	const filtered = paths.filter((src) => {
		const clean = normalizeDirPath(src);
		if (clean === target) return false;
		const sep = clean.includes("\\") && !clean.includes("/") ? "\\" : "/";
		const normT = target.endsWith(sep) ? target : `${target}${sep}`;
		return !normT.startsWith(clean.endsWith(sep) ? clean : `${clean}${sep}`);
	});
	if (!filtered.length) return false;
	const action = e.ctrlKey || e.metaKey ? "move" : e.shiftKey ? "copy" : "copy";
	await apiFsAction({ action, paths: filtered, destPath: target });
	return true;
}

export async function apiListTerminals() {
	if (isTauri) return tauriInvoke("list_terminals");
	const res = await fetch(`${PUBLIC_APP_HOST}/api/v1/terminals`);
	const data = await res.json().catch(() => ({}));
	if (!res.ok) throw new Error(data.error || "Failed to list terminals");
	return data;
}

export async function apiGetFileMetadata(filePath, signal) {
	if (isTauri) return tauriInvoke("file_metadata", { path: filePath });
	const res = await fetch(`${PUBLIC_APP_HOST}/api/v1/files/metadata?path=${encodeURIComponent(filePath)}`, { signal });
	const data = await res.json().catch(() => ({}));
	if (!res.ok) throw new Error(data.error || "Failed to read metadata");
	return data;
}

export async function apiCleanMetadata(filePath) {
	if (isTauri) return tauriInvoke("clean_metadata", { path: filePath });
	const res = await fetch(`${PUBLIC_APP_HOST}/api/v1/metadata/clean`, {
		method: "POST",
		headers: { "Content-Type": "application/json" },
		body: JSON.stringify({ path: filePath }),
	});
	const data = await res.json().catch(() => ({}));
	if (!res.ok) throw new Error(data.error || "Failed to clean metadata");
	return data;
}

export async function apiOpenWithTerminal(filePath, preferred = "") {
	if (isTauri) return tauriInvoke("open_terminal", { path: filePath, preferred: preferred || null });
	const res = await fetch(`${PUBLIC_APP_HOST}/api/v1/open/terminal`, {
		method: "POST",
		headers: { "Content-Type": "application/json" },
		body: JSON.stringify({ path: filePath, preferred: preferred || undefined }),
	});
	const data = await res.json().catch(() => ({}));
	if (!res.ok) throw new Error(data.error || "Failed to open terminal");
	return data;
}