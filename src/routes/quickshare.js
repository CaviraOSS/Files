import os from "node:os";
import fs from "node:fs/promises";
import path from "node:path";
import crypto from "node:crypto";
import { QuickShareReceiver, discoverReceivers, startQuickShareSend } from "../handlers/quickshare.js";
import { SSE } from "../utils/shared.js";

const outboundJobs = new Map();
const clients = new Set();
const pending = new Map();
const transfers = new Map();

const AVAILABILITY = new Set(["everyone", "ten-minutes", "while-active", "nobody"]);
const PORT = 45678;
const DOWNLOAD = path.join(os.homedir(), "Downloads", "Quickshare");

let receiver = null;
let error = null;
let active = false;
let timer = null;

function isActiveMode(mode) {
	return mode === "everyone" || mode === "ten-minutes";
}

app.get("/api/v1/quickshare", async (_req, res) => {
	try {
		res.json({ success: true, data: await loadConfig() });
	} catch (err) {
		return res.status(500).json({ error: err.message });
	}
});

app.get("/api/v1/quickshare/status", (_req, res) => res.json(snapshot()));

app.get("/api/v1/quickshare/events", (_req, res) => {
	res.writeHead(200, SSE);
	res.write(`event: snapshot\ndata: ${JSON.stringify(snapshot())}\n\n`);
	clients.add(res);
	const hb = setInterval(() => { if (!res.destroyed) res.write(": keep-alive\n\n"); }, 5000);
	hb.unref?.();
	res.on("close", () => { clearInterval(hb); clients.delete(res); });
});

app.post("/api/v1/quickshare", async (req, res) => {
	try {
		const updated = patchConfig(await loadConfig(), req.body || {});
		await fs.mkdir(updated.path, { recursive: true });
		if (!(await fs.stat(updated.path)).isDirectory()) return res.status(400).json({ error: "Download path must be a folder" });
		db.set("config", "quickshare", updated);
		await apply(updated);
		return res.json({ success: true, data: updated });
	} catch (err) {
		return res.status(400).json({ error: err.message });
	}
});

app.get("/api/v1/quickshare/peers", async (req, res) => {
	try {
		const timeoutMs = Math.min(Math.max(Number(req.query?.timeoutMs) || 3500, 500), 10000);
		const peers = await discoverReceivers({ timeoutMs });
		return res.json({ success: true, peers });
	} catch (err) {
		return res.status(500).json({ error: err.message });
	}
});

app.post("/api/v1/quickshare/send", async (req, res) => {
	const { filePath, host, port, timeoutMs } = req.body || {};
	if (typeof filePath !== "string" || !filePath.trim()) {
		return res.status(400).json({ error: "A filePath is required" });
	}
	const portNum = Number(port);
	if (typeof host !== "string" || !host.trim() || !Number.isInteger(portNum) || portNum <= 0) {
		return res.status(400).json({ error: "Choose a device from the scanned list first" });
	}

	const resolvedPath = path.resolve(filePath.trim());
	try {
		const stat = await fs.stat(resolvedPath);
		if (!stat.isFile()) return res.status(400).json({ error: "Path must point to a file" });
	} catch {
		return res.status(404).json({ error: "File not found" });
	}

	const cfg = await loadConfig();
	const jobId = crypto.randomUUID();
	const job = {
		id: jobId,
		filePath: resolvedPath,
		fileName: path.basename(resolvedPath),
		target: { host: host.trim(), port: portNum },
		status: "connecting",
		pin: null,
		sentBytes: 0,
		totalBytes: 0,
		error: null,
		startedAt: Date.now(),
		completedAt: null,
	};
	outboundJobs.set(jobId, job);
	broadcast({ type: "send-update", job });
	res.status(202).json({ success: true, job });

	startQuickShareSend({
		filePath: resolvedPath,
		host: job.target.host,
		port: job.target.port,
		deviceName: cfg.name,
		timeoutMs: Number(timeoutMs) || 60000,
		onPin: (pin) => {
			job.pin = pin;
			job.status = "awaiting-accept";
			broadcast({ type: "send-update", job });
		},
		onAccepted: () => {
			job.status = "sending";
			broadcast({ type: "send-update", job });
		},
		onProgress: ({ sent, total }) => {
			job.status = "sending";
			job.sentBytes = sent;
			job.totalBytes = total;
			broadcast({ type: "send-update", job });
		},
		onComplete: (result) => {
			job.status = "completed";
			job.sentBytes = result?.bytesSent ?? job.totalBytes;
			job.completedAt = Date.now();
			broadcast({ type: "send-update", job });
		},
		onError: (err) => {
			job.status = "failed";
			job.error = err.message;
			job.completedAt = Date.now();
			broadcast({ type: "send-update", job });
		},
	});
});

app.get("/api/v1/quickshare/send/:jobId", (req, res) => {
	const job = outboundJobs.get(req.params.jobId);
	if (!job) return res.status(404).json({ error: "Send job not found" });
	return res.json({ success: true, job });
});

app.post("/api/v1/quickshare/active", async (req, res) => {
	const cfg = await loadConfig();
	if (typeof req.body?.active !== "boolean") return res.status(400).json({ error: "An active boolean is required" });
	if (req.body.active && cfg.availability !== "while-active") return res.status(409).json({ error: "Quickshare visibility is not set to while active" });
	try {
		active = req.body.active;
		if (cfg.availability === "while-active") await apply(cfg);
		return res.json({ success: true, ...snapshot() });
	} catch (err) {
		return res.status(500).json({ error: err.message });
	}
});

app.post("/api/v1/quickshare/decision", (req, res) => {
	const { requestId, decision } = req.body || {};
	if (typeof requestId !== "string" || !requestId || requestId.length > 64 || !["accept", "decline"].includes(decision)) {
		return res.status(400).json({ error: "Invalid share decision" });
	}
	if (!receiver?.resolveRequest(requestId, decision === "accept")) {
		return res.status(404).json({ error: "This share request is no longer available" });
	}
	return res.json({ success: true });
});

app.get("/api/v1/quickshare/file", async (req, res) => {
	try {
		const file = req.query?.path;
		if (typeof file !== "string" || !file) return res.status(400).end();
		const cfg = await loadConfig();
		const base = path.resolve(receiver?.downloadDir || cfg.path);
		const target = path.resolve(file);
		if (!target.startsWith(base + path.sep)) return res.status(403).end();
		const data = await fs.readFile(target);
		const ext = path.extname(target).toLowerCase();
		res.setHeader("Access-Control-Allow-Origin", process.env.APP_FRONTEND_HOST?.trim() || "*");
		res.setHeader("Cross-Origin-Resource-Policy", "cross-origin");
		res.setHeader("Content-Type", app.mime.all[ext] || "application/octet-stream");
		return res.end(data);
	} catch {
		return res.status(404).end();
	}
});

const boot = await loadConfig();
expire(boot);
if (isActiveMode(boot.availability)) {
	start(boot).catch((err) => console.error("Quickshare receiver failed to start:", err.message));
}

async function loadConfig() {
	const stored = (await db.get("config", "quickshare")) || {};
	let mode = AVAILABILITY.has(stored.availability)
		? stored.availability
		: stored.enabled
			? Number(stored.listenUntil) > Date.now() ? "ten-minutes" : "everyone"
			: "nobody";
	const until = mode === "ten-minutes" ? Number(stored.listenUntil) : null;
	if (mode === "ten-minutes" && (!until || until <= Date.now())) mode = "nobody";

	const rawPort = Number(stored.port);
	const cfg = {
		...stored,
		name: typeof stored.name === "string" && stored.name.trim() ? stored.name.trim() : os.hostname(),
		port: Number.isInteger(rawPort) && rawPort >= 1 && rawPort <= 65535 ? rawPort : PORT,
		host: "0.0.0.0",
		path: typeof stored.path === "string" && stored.path.trim() ? path.resolve(stored.path) : DOWNLOAD,
		availability: mode,
		enabled: isActiveMode(mode),
		listenUntil: mode === "ten-minutes" ? until : null,
	};
	if (JSON.stringify(cfg) !== JSON.stringify(stored)) db.set("config", "quickshare", cfg);
	return cfg;
}

function patchConfig(cur, input) {
	const name = typeof input.name === "string" ? input.name.trim() : cur.name;
	if (!name || name.length > 64 || /[\u0000-\u001f]/.test(name)) throw new Error("Device name must be 1–64 printable characters");

	const port = Number(input.port ?? cur.port);
	if (!Number.isInteger(port) || port < 1 || port > 65535) throw new Error("Listen port must be between 1 and 65535");

	const raw = typeof input.path === "string" ? input.path.trim() : cur.path;
	if (!raw || /[\u0000-\u001f]/.test(raw)) throw new Error("Download folder path is required");
	const home = os.homedir();
	const expanded = raw === "~" ? home : raw.startsWith("~/") ? path.join(home, raw.slice(2)) : raw;

	const mode = input.availability ?? cur.availability;
	if (!AVAILABILITY.has(mode)) throw new Error("Choose a valid Quickshare visibility option");

	return {
		...cur,
		name,
		port,
		host: "0.0.0.0",
		path: path.resolve(expanded),
		availability: mode,
		enabled: isActiveMode(mode),
		listenUntil: mode === "ten-minutes" ? Date.now() + 600_000 : null,
	};
}

function snapshot() {
	return {
		running: Boolean(receiver),
		address: receiver?.address ?? null,
		downloadPath: receiver?.downloadDir ?? null,
		error,
		pending: [...pending.values()],
		transfers: [...transfers.values()].slice(-12).reverse(),
	};
}

function broadcast(ev) {
	const data = JSON.stringify({ ...ev, timestamp: Date.now() });
	for (const c of clients) {
		if (c.destroyed) { clients.delete(c); continue; }
		c.write(`event: update\ndata: ${data}\n\n`);
	}
}

function finalize(id, status, req, tx) {
	pending.delete(id);
	if (tx?.status === "completed" || tx?.status === "failed") return;
	if (tx?.status === "receiving") {
		if (status === "disconnected" && tx.totalBytes > 0 && tx.receivedBytes >= tx.totalBytes) {
			tx.status = "completed";
			tx.completedAt = Date.now();
			return;
		}
		tx.status = status;
	}
	if (!tx && req) {
		transfers.set(id, {
			id,
			sender: req.sender,
			status,
			totalBytes: req.totalBytes,
			receivedBytes: 0,
			savedFiles: [],
			startedAt: req.receivedAt,
			completedAt: Date.now(),
		});
	}
}


function onEvent(ev) {
	const tx = ev.id ? transfers.get(ev.id) : null;
	const req = ev.id ? pending.get(ev.id) : null;
	switch (ev.type) {
		case "request":
			pending.set(ev.request.id, { ...ev.request, receivedAt: Date.now() });
			break;
		case "accepted":
			pending.delete(ev.id);
			transfers.set(ev.id, { id: ev.id, sender: req?.sender || "Nearby device", status: "receiving", totalBytes: req?.totalBytes ?? 0, receivedBytes: 0, totalItems: ev.totalItems, savedFiles: [], fileProgress: {}, startedAt: Date.now() });
			ev = { ...ev, request: req };
			break;
		case "progress":
			if (tx) {
				tx.fileProgress = { ...tx.fileProgress, [ev.name]: { receivedBytes: ev.receivedBytes, totalBytes: ev.totalBytes } };
				tx.receivedBytes = Object.values(tx.fileProgress).reduce((sum, f) => sum + f.receivedBytes, 0);
			}
			break;
		case "file":
			if (tx) tx.savedFiles = [...tx.savedFiles, ev.file];
			break;
		case "complete":
			if (tx) { tx.status = "completed"; tx.savedFiles = ev.files; tx.completedAt = Date.now(); }
			break;
		case "declined":
		case "disconnected":
			finalize(ev.id, ev.type, req, tx);
			break;

		case "error":
			if (!ev.id) error = ev.message;
			else if (tx) { tx.status = "failed"; tx.error = ev.message; tx.completedAt = Date.now(); }
			break;
		case "service":
			if (ev.running) error = null;
			break;
	}
	broadcast(ev);
}

async function stop() {
	if (!receiver) return;
	const cur = receiver;
	receiver = null;
	await cur.stop();
}

async function start(cfg) {
	if (receiver) await stop();
	error = null;
	const inst = new QuickShareReceiver({ deviceName: cfg.name, port: cfg.port, downloadDir: cfg.path, onEvent });
	receiver = inst;
	try {
		await inst.start();
		return inst.address;
	} catch (err) {
		await inst.stop().catch((e) => console.error("Quickshare cleanup failed:", e.message));
		if (receiver === inst) receiver = null;
		error = err.message;
		broadcast({ type: "error", message: error });
		throw err;
	}
}

function expire(cfg) {
	clearTimeout(timer);
	timer = null;
	if (cfg.availability !== "ten-minutes" || !cfg.listenUntil) return;
	timer = setTimeout(async () => {
		const stored = (await db.get("config", "quickshare")) || {};
		if (stored.availability !== "ten-minutes" || Number(stored.listenUntil) > Date.now()) return;
		db.set("config", "quickshare", { ...stored, availability: "nobody", enabled: false, listenUntil: null });
		await stop();
		broadcast({ type: "expired" });
	}, Math.max(0, cfg.listenUntil - Date.now()));
	timer.unref?.();
}

async function apply(cfg) {
	expire(cfg);
	const run = isActiveMode(cfg.availability) || (cfg.availability === "while-active" && active);
	run ? await start(cfg) : await stop();
}