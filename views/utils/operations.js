import { derived, get, writable } from "svelte/store";
import { PUBLIC_APP_HOST, isTauri, tauriInvoke } from "#lib/utils/api.js";

export const operations = writable([]);
export const latestOperationId = writable(null);
const ACTIVE_STATUSES = new Set(["running", "paused", "pausing", "resuming", "cancelling"]);
export const activeOperationCount = derived(operations, (items) => items.filter((item) => ACTIVE_STATUSES.has(item.status)).length);

let operationId = 0;
let persistTimer = null;
let isPersisting = false;
const pendingOperations = new Map();
const knownOperations = new Map();

const ACTION_LABELS = {
	copy: "Copying",
	"copy-temp": "Copying to temp",
	move: "Moving",
	link: "Creating links",
	trash: "Moving to Trash",
	restore: "Restoring",
	"delete-permanent": "Deleting permanently",
	compress: "Compressing",
	extract: "Extracting",
	duplicate: "Duplicating",
	rename: "Renaming",
	"new-folder": "Creating folder",
	"new-file": "Creating file",
	upload: "Uploading",
	download: "Downloading",
	"quickshare-send": "Sending via Quick Share",
	"quickshare-receive": "Receiving via Quick Share",
};

function getOperationTitle(action, paths, name) {
	const label = ACTION_LABELS[action] ?? action;
	const count = paths.length;
	if (count > 1) return `${label} ${count} items`;
	if (count === 1) return `${label} ${paths[0].split(/[\\/]/).filter(Boolean).at(-1) || paths[0]}`;
	return name ? `${label} ${name}` : label;
}

export function startOperation(action, paths = [], name = "", progress = {}) {
	const id = `${Date.now()}-${++operationId}`;
	const operation = {
		id,
		action,
		paths,
		title: getOperationTitle(action, paths, name),
		details: paths.length > 1
			? `${paths.slice(0, 3).map((item) => item.split(/[\\/]/).filter(Boolean).at(-1) || item).join(", ")}${paths.length > 3 ? `, +${paths.length - 3} more` : ""}`
			: "",
		status: "running",
		controls: null,
		controlError: null,
		startedAt: Date.now(),
		bytesTransferred: 0,
		totalBytes: progress.totalBytes ?? null,
		completedItems: 0,
		totalItems: progress.totalItems ?? paths.length,
		percent: null,
		speedBytesPerSecond: null,
		speedItemsPerSecond: null,
		etaSeconds: null,
	};
	operations.update((items) => [operation, ...items]);
	if (action !== "copy-temp") latestOperationId.set(id);
	return id;
}

export function restoreOperations(items) {
	for (const item of items) {
		const { controls, speedSamples, ...snapshot } = item;
		knownOperations.set(item.id, JSON.stringify(snapshot));
	}
	operations.set(items);
}

operations.subscribe((items) => {
	if (typeof window === "undefined") return;
	let hasNewOperation = false;
	for (const item of items) {
		const { controls, speedSamples, ...snapshot } = item;
		const serialized = JSON.stringify(snapshot);
		if (knownOperations.get(item.id) === serialized) continue;
		if (!knownOperations.has(item.id)) hasNewOperation = true;
		knownOperations.set(item.id, serialized);
		pendingOperations.set(item.id, snapshot);
	}
	if (!pendingOperations.size) return;
	clearTimeout(persistTimer);
	if (hasNewOperation) {
		void persistOperations();
		return;
	}
	persistTimer = setTimeout(persistOperations, 400);
});

async function persistOperations() {
	if (isPersisting || !pendingOperations.size) return;
	isPersisting = true;
	const snapshots = [...pendingOperations.values()];
	pendingOperations.clear();
	try {
		if (isTauri) {
			await tauriInvoke("fs_operations_post", { body: { operations: snapshots } });
		} else {
			const response = await fetch(`${PUBLIC_APP_HOST}/api/v1/fs/operations`, {
				method: "POST",
				headers: { "Content-Type": "application/json" },
				body: JSON.stringify({ operations: snapshots }),
			});
			if (!response.ok) throw new Error(`Unable to persist file operations (${response.status})`);
		}
	} catch (error) {
		for (const item of snapshots) {
			if (!pendingOperations.has(item.id)) pendingOperations.set(item.id, item);
		}
		console.error("Failed to persist file operations:", error);
	} finally {
		isPersisting = false;
		if (pendingOperations.size) persistTimer = setTimeout(persistOperations, 2000);
	}
}

export function setOperationControls(id, controls) {
	operations.update((items) => items.map((item) => item.id === id ? { ...item, controls } : item));
}

export async function controlOperation(id, action) {
	const operation = get(operations).find((item) => item.id === id);
	const handler = operation?.controls?.[action];
	if (!handler) return;

	const pendingStatus = action === "pause" ? "pausing" : action === "resume" ? "resuming" : "cancelling";
	operations.update((items) => items.map((item) => item.id === id ? { ...item, status: pendingStatus, controlError: null } : item));
	try {
		await handler();
		if (action !== "cancel") {
			operations.update((items) => items.map((item) => item.id === id
				? {
					...item,
					status: action === "pause" ? "paused" : "running",
					speedSamples: [],
					speedBytesPerSecond: null,
					speedItemsPerSecond: null,
					etaSeconds: null,
				}
				: item));
		}
	} catch (error) {
		operations.update((items) => items.map((item) => item.id === id
			? { ...item, status: operation.status, controlError: error.message }
			: item));
	}
}

export function updateOperationProgress(id, progress) {
	operations.update((items) => items.map((item) => {
		if (item.id !== id || !ACTIVE_STATUSES.has(item.status)) return item;

		const now = Date.now();
		const bytesTransferred = Math.max(item.bytesTransferred ?? 0, progress.bytesTransferred ?? 0);
		const totalBytes = progress.totalBytes == null
			? item.totalBytes
			: item.totalBytes == null ? progress.totalBytes : Math.max(item.totalBytes, progress.totalBytes);
		const completedItems = Math.max(item.completedItems ?? 0, progress.completedItems ?? 0);
		const totalItems = progress.totalItems == null
			? item.totalItems
			: item.totalItems == null ? progress.totalItems : Math.max(item.totalItems, progress.totalItems);
		const samples = [...(item.speedSamples ?? []), { time: now, bytes: bytesTransferred, items: completedItems }]
			.filter((sample) => now - sample.time <= 5000);
		const first = samples[0];
		const elapsed = first ? (now - first.time) / 1000 : 0;
		const speedBytesPerSecond = elapsed > 0 ? (bytesTransferred - first.bytes) / elapsed : item.speedBytesPerSecond;
		const speedItemsPerSecond = elapsed > 0 ? (completedItems - first.items) / elapsed : item.speedItemsPerSecond;
		const byteProgress = totalBytes > 0;
		const measuredPercent = byteProgress
			? Math.min(99, Math.floor((bytesTransferred / totalBytes) * 100))
			: totalItems > 0 ? Math.min(99, Math.floor((completedItems / totalItems) * 100)) : null;
		const percent = measuredPercent === null
			? item.percent
			: item.percent === null ? measuredPercent : Math.max(item.percent, measuredPercent);
		const remaining = byteProgress ? totalBytes - bytesTransferred : totalItems - completedItems;
		const speed = byteProgress ? speedBytesPerSecond : speedItemsPerSecond;

		return {
			...item,
			status: ["running", "paused", "cancelling"].includes(progress.status) ? progress.status : item.status,
			bytesTransferred,
			totalBytes,
			completedItems,
			totalItems,
			percent,
			speedBytesPerSecond: byteProgress ? speedBytesPerSecond : null,
			speedItemsPerSecond: byteProgress ? null : speedItemsPerSecond,
			etaSeconds: speed > 0 ? Math.max(0, remaining / speed) : null,
			speedSamples: samples,
		};
	}));
}

export function finishOperation(id, error = null) {
	operations.update((items) => {
		const updated = items.map((item) => item.id === id
			? {
				...item,
				status: error?.cancelled || error?.data?.cancelled ? "cancelled" : error?.status === 409 ? "waiting" : error ? "failed" : "completed",
				controls: null,
				controlError: null,
				error: error?.cancelled || error?.data?.cancelled ? null : error?.message ?? null,
				percent: error ? item.percent : 100,
				etaSeconds: error ? item.etaSeconds : 0,
				finishedAt: Date.now(),
			}
			: item);
		const active = updated.filter((item) => ACTIVE_STATUSES.has(item.status));
		const finished = updated.filter((item) => !ACTIVE_STATUSES.has(item.status)).slice(0, 12);
		return [...active, ...finished];
	});
}

export function clearFinishedOperations() {
	operations.update((items) => items.filter((item) => ACTIVE_STATUSES.has(item.status)));
	if (typeof window !== "undefined") {
		if (isTauri) {
			tauriInvoke("fs_operations_post", { body: { clearFinished: true } })
				.catch((error) => console.error("Failed to clear finished operations:", error));
		} else {
			fetch(`${PUBLIC_APP_HOST}/api/v1/fs/operations`, {
				method: "POST",
				headers: { "Content-Type": "application/json" },
				body: JSON.stringify({ clearFinished: true }),
			}).then((response) => {
				if (!response.ok) throw new Error(`Unable to clear finished operations (${response.status})`);
			}).catch((error) => console.error("Failed to clear finished operations:", error));
		}
	}
}
