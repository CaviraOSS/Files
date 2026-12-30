import fs from "node:fs/promises";
import { createReadStream, createWriteStream } from "node:fs";
import path from "node:path";
import os from "node:os";
import { Readable, Transform, Writable } from "node:stream";
import { createDeflateRaw } from "node:zlib";
import { execFile, spawn, execSync } from "node:child_process";
import { promisify } from "node:util";
import { pipeline } from "node:stream/promises";
import crypto from "node:crypto";
import moveToTrash, { moveToHostTrashWithMeta, moveToTrashWithMode, restoreFromTrash } from "../utils/trash.js";
import { extractArchiveEntries, isArchivePath, listArchiveEntries, parseArchivePath, validateArchiveEntries } from "../utils/archive.js";
import { deleteMtp, fetchMtpFile, getCachedMtpFile, isMtpPath, listMtpDir, measureMtp, mkdirMtp, newFileMtp, renameMtp, sendMtpFile, statMtp, trashMtpDevice, uniqueMtpName } from "../utils/mtp.js";
import { deleteAdb, fetchAdbFile, getCachedAdbFile, isAdbPath, listAdbDir, measureAdb, mkdirAdb, newFileAdb, pullAdbAny, renameAdb, sendAdbFile, statAdb, trashAdbDevice, uniqueAdbName } from "../utils/adb.js";
const isRemote = (val) => isMtpPath(val) || isAdbPath(val);
const sameRemote = (a, b) => (isAdbPath(a) ? "adb" : isMtpPath(a) ? "mtp" : "fs") === (isAdbPath(b) ? "adb" : isMtpPath(b) ? "mtp" : "fs");
const fetchRemote = (val, opts) => (isAdbPath(val) ? fetchAdbFile(val, opts) : fetchMtpFile(val, opts));
const sendRemote = (local, dst, opts) => (isAdbPath(dst) ? sendAdbFile(local, dst, opts) : sendMtpFile(local, dst, opts));
const cachedRemote = (val, st) => (isAdbPath(val) ? getCachedAdbFile(val, st) : getCachedMtpFile(val, st));
const mkdirRemote = (p, name) => (isAdbPath(p) ? mkdirAdb(p, name) : mkdirMtp(p, name));
const newFileRemote = (p, name) => (isAdbPath(p) ? newFileAdb(p, name) : newFileMtp(p, name));
const renameRemote = (p, name) => (isAdbPath(p) ? renameAdb(p, name) : renameMtp(p, name));
const deleteRemote = (p) => (isAdbPath(p) ? deleteAdb(p) : deleteMtp(p));
const listRemote = (p) => (isAdbPath(p) ? listAdbDir(p) : listMtpDir(p));
import { SSE } from "../utils/shared.js";

const exec = promisify(execFile);
const DEFAULTS = path.join(os.homedir(), ".explorer-defaults.json");
const ACTIONS = new Set(["copy", "move", "link"]);
const RESOLUTIONS = new Set(["rename", "write", "replace", "skip"]);
const SIGS = { local: 0x04034b50, central: 0x02014b50, z64End: 0x06064b50, z64Loc: 0x07064b50, end: 0x06054b50 };
const CRC = Uint32Array.from({ length: 256 }, (_, v) => {
	for (let i = 0; i < 8; i++) v = v & 1 ? 0xedb88320 ^ (v >>> 1) : v >>> 1;
	return v >>> 0;
});
const TABLE = "file_operations";
const KEY = "history";
const ACTIVE = new Set(["running", "paused", "pausing", "resuming", "cancelling"]);
const STATUSES = new Set([...ACTIVE, "completed", "failed", "cancelled", "waiting"]);
const METRICS = ["bytesTransferred", "completedItems", "totalBytes", "totalItems", "percent"];
const LABELS = {
	copy: "Copying", "copy-temp": "Copying to temp", move: "Moving", link: "Creating links", trash: "Moving to Trash", restore: "Restoring",
	"delete-permanent": "Deleting permanently", compress: "Compressing", extract: "Extracting",
	duplicate: "Duplicating", rename: "Renaming", "new-folder": "Creating folder",
	"new-file": "Creating file", upload: "Uploading",
};
const progressMap = new Map();

for (const item of history()) {
	if (!ACTIVE.has(item.status)) continue;
	saveRecord({ ...item, status: "failed", error: "Operation interrupted when the server stopped", finishedAt: Date.now(), updatedAt: Date.now() });
}

app.get("/api/v1/fs/operations", async (_req, res) => {
	let changed = false;
	for (const item of history()) {
		if (!ACTIVE.has(item.status)) continue;
		const p = progressMap.get(item.id);
		if (p && !p.completed) continue;
		saveRecord({ ...item, status: "failed", error: "Operation was interrupted", finishedAt: Date.now(), updatedAt: Date.now() });
		changed = true;
	}
	if (changed) await db.flush();
	const sorted = history().sort((a, b) => b.startedAt - a.startedAt);
	res.json({ operations: [...sorted.filter((x) => ACTIVE.has(x.status)), ...sorted.filter((x) => !ACTIVE.has(x.status)).slice(0, 12)] });
});

app.post("/api/v1/fs/operations", async (req, res) => {
	if (req.body?.clearFinished === true) {
		db.set(TABLE, KEY, history().filter((x) => ACTIVE.has(x.status)));
		await db.flush();
		return res.json({ ok: true });
	}
	const list = req.body?.operations;
	if (!Array.isArray(list)) return res.status(400).json({ error: "Invalid operation list" });
	let flush = false;
	for (const raw of list) {
		const op = sanitize(raw);
		if (!op) continue;
		const cur = history().find((x) => x.id === op.id);
		const p = progressMap.get(op.id);
		if (p?.completed) {
			op.status = p.data?.status ?? "completed";
			op.error = p.data?.error ?? op.error;
			op.finishedAt = cur?.finishedAt ?? Date.now();
		} else if (cur && !ACTIVE.has(cur.status) && ACTIVE.has(op.status)) {
			Object.assign(op, { status: cur.status, error: cur.error, finishedAt: cur.finishedAt });
		} else if (cur && !ACTIVE.has(op.status) && ACTIVE.has(cur.status)) {
			flush = true;
		}
		if (cur) mergeMetrics(op, cur, false);
		if (!cur || cur.status !== op.status || !ACTIVE.has(op.status)) flush = true;
		saveRecord({ ...cur, ...op });
	}
	if (flush) await db.flush();
	res.json({ ok: true });
});

app.get("/api/v1/fs/suggest", async (req, res) => {
	const { dir, name, directory } = req.query;
	if (!dir || !name || !validName(name)) return res.status(400).json({ error: "Invalid destination or name" });
	try {
		if (isRemote(dir)) {
			const st = await statAny(dir);
			if (!st?.isDirectory) return res.status(400).json({ error: "Destination is not a directory" });
			return res.json({ name: isAdbPath(dir) ? await uniqueAdbName(dir, name, directory === "true") : await uniqueMtpName(dir, name, directory === "true") });
		}
		if (!(await fs.stat(dir)).isDirectory()) return res.status(400).json({ error: "Destination is not a directory" });
		res.json({ name: path.basename(await uniquePath(dir, name, directory === "true")) });
	} catch (e) { res.status(e.code === "ENOENT" ? 404 : 500).json({ error: e.message }); }
});

app.post("/api/v1/fs/control", (req, res) => {
	const { id, action } = req.body || {};
	if (typeof id !== "string" || !id || id.length > 128) return res.status(400).json({ error: "Invalid operation id" });
	const p = progressMap.get(id);
	if (!p) return res.status(404).json({ error: "Operation not found" });
	if (p.completed) return res.status(409).json({ error: "Operation has already finished" });
	if (action === "pause") {
		if (p.cancelled) return res.status(409).json({ error: "Operation is being cancelled" });
		p.paused = true;
		emit(id, { status: "paused" });
	} else if (action === "resume") {
		if (p.cancelled) return res.status(409).json({ error: "Operation is being cancelled" });
		p.paused = false; wake(p); emit(id, { status: "running" });
	} else if (action === "cancel") {
		p.cancelled = true; p.paused = false; wake(p); p.abort?.abort(); emit(id, { status: "cancelling" });
	} else return res.status(400).json({ error: "Invalid operation control" });
	res.json({ ok: true });
});

app.get("/api/v1/fs/progress", (req, res) => {
	const id = req.query.id;
	if (typeof id !== "string" || !id || id.length > 128) return res.status(400).end();
	const p = ctrl(id);
	res.writeHead(200, SSE);
	res.write(": connected\n\n");
	p.clients.add(res);
	if (p.data) res.write(`event: progress\ndata: ${JSON.stringify(p.data)}\n\n`);
	const hb = p.completed ? null : setInterval(() => { if (!res.destroyed) res.write(": keep-alive\n\n"); }, 5000);
	hb?.unref?.();
	res.on("close", () => { clearInterval(hb); p.clients.delete(res); if (!p.started && !p.clients.size) progressMap.delete(id); });
	if (p.completed) res.end();
});

app.get("/api/v1/apps", async (_req, res) => {
	const plat = process.platform;
	const home = os.homedir();
	let apps = [];
	try {
		if (plat === "darwin") apps = await desktopApps(["/Applications", path.join(home, "Applications")], ".app");
		else if (plat === "linux") {
			apps = await desktopApps(["/usr/share/applications", path.join(home, ".local/share/applications")], ".desktop");
			try {
				const cmd = (await exec("which", ["nvim"])).stdout.trim();
				if (cmd && !apps.some((a) => a.name === "Neovim")) apps.push({ id: "nvim", name: "Neovim", command: cmd });
			} catch (e) { if (e.code !== 1) throw e; }
		} else if (plat === "win32") {
			const { stdout } = await exec("powershell", ["-NoProfile", "-Command", "Get-StartApps | Select-Object Name, AppID | ConvertTo-Json"]).catch(() => ({ stdout: "[]" }));
			const items = JSON.parse(stdout || "[]");
			apps = (Array.isArray(items) ? items : [items]).filter((i) => i?.Name && i?.AppID).map((i) => ({ id: i.AppID, name: i.Name, command: `shell:AppsFolder\\${i.AppID}` }));
		}
	} catch (e) { console.error("Failed to list installed apps:", e); }
	res.json({ apps: apps.sort((a, b) => a.name.localeCompare(b.name)) });
});

app.get("/api/v1/open/with", async (req, res) => {
	const file = req.query.path;
	if (!file) return res.status(400).json({ error: "Missing path" });
	const archive = parseArchivePath(file);
	const lookup = archive?.entryPath || file;
	const plat = process.platform;
	let apps = [];
	try {
		if (plat === "darwin") {
			const ls = (await exec("/System/Library/Frameworks/CoreServices.framework/Frameworks/LaunchServices.framework/Support/lsregister", ["-dump"]).catch(() => ({ stdout: "" }))).stdout;
			const seen = new Set();
			for (const m of ls.matchAll(/path:\s+([^\n]+\.app)\b/g)) {
				const p = m[1].trim();
				const name = path.basename(p, ".app");
				if (!seen.has(name) && !p.includes("/Library/CoreServices/")) { seen.add(name); apps.push({ id: p, name, command: p }); }
				if (apps.length >= 12) break;
			}
		} else if (plat === "linux") {
			let mime = "";
			if (archive) {
				const ext = path.extname(lookup).toLowerCase();
				mime = app.mime.all[ext] || "";
			} else {
				mime = (await exec("xdg-mime", ["query", "filetype", file]).catch(() => ({ stdout: "" }))).stdout.trim();
			}
			apps = await desktopApps(["/usr/share/applications", path.join(process.env.HOME || "", ".local/share/applications")], ".desktop", mime || null);
		} else if (plat === "win32") {
			const ext = path.extname(lookup).toLowerCase().replace(/^\./, "");
			const prog = ext ? (await exec("cmd", ["/c", "assoc", `.${ext}`]).catch(() => ({ stdout: "" }))).stdout.split("=")[1]?.trim() : "";
			const exe = prog ? (await exec("cmd", ["/c", "ftype", prog]).catch(() => ({ stdout: "" }))).stdout.split("=")[1]?.trim() : "";
			if (exe) apps.push({ id: prog, name: prog, command: exe });
		}
	} catch (e) { console.error("open-with lookup error:", e); }
	res.json({ apps });
});

app.get("/api/v1/defaults", async (_req, res) => {
	try {
		res.json(await readDefaults());
	} catch (e) {
		console.error("Defaults API error:", e.message);
		res.status(500).json({ error: e.message });
	}
});

app.post("/api/v1/defaults", async (req, res) => {
	const { ext, apps, app: one } = req.body || {};
	if (!ext) return res.status(400).json({ error: "Missing extension" });
	const key = String(ext).toLowerCase().replace(/^\./, "");
	const defs = await readDefaults();
	if (Array.isArray(apps)) apps.length ? (defs[key] = apps) : delete defs[key];
	else if (one) defs[key] = [one, ...(Array.isArray(defs[key]) ? defs[key] : []).filter((a) => a.id !== one.id)];
	else delete defs[key];
	await fs.writeFile(DEFAULTS, JSON.stringify(defs, null, 2));
	res.json(defs);
});

app.post("/api/v1/open", async (req, res) => {
	const { path: rawTarget, app: input } = req.body || {};
	if (!rawTarget) return res.status(400).json({ error: "Missing path" });
	let target = rawTarget;
	try {
		if (archive) {
			if (!archive.entryPath) return res.status(400).json({ error: "Cannot open an archive root directly" });
			validateArchiveEntries([archive.entryPath]);
			const localArc = isRemote(archive.archivePath) ? await fetchRemote(archive.archivePath) : archive.archivePath;
			const archStat = await fs.stat(localArc);
			if (!archStat.isFile()) return res.status(400).json({ error: "Archive path is not a file" });
			const key = crypto.createHash("sha256").update(`${archive.archivePath}|${archStat.size}|${archStat.mtimeMs}|${archive.entryPath}`).digest("hex").slice(0, 20);
			const tempDir = path.join(os.tmpdir(), "files-idkMan-someRandomArchiveFile", key);
			const extracted = path.resolve(tempDir, ...archive.entryPath.split("/"));
			const rel = path.relative(tempDir, extracted);
			if (!rel || rel.startsWith("..") || path.isAbsolute(rel)) {
				return res.status(400).json({ error: "Unsafe path in archive" });
			}
			const existing = await fs.stat(extracted).catch(() => null);
			if (!existing?.isFile()) {
				await fs.mkdir(tempDir, { recursive: true });
				await extractArchiveEntries(localArc, [archive.entryPath], tempDir);
			}
			const fileStat = await fs.stat(extracted);
			if (!fileStat.isFile()) return res.status(400).json({ error: "Cannot open a folder from an archive" });
			target = extracted;
		}
		if (!archive && isRemote(rawTarget)) {
			target = await fetchRemote(rawTarget);
		}
	} catch (e) {
		return res.status(500).json({ error: `Failed to open archived file: ${e.message}` });
	}
	let cfg = typeof input === "string" ? { command: input } : input;
	if (!cfg?.command && !cfg?.id) {
		const entry = (await readDefaults())[path.extname(target).toLowerCase().replace(/^\./, "")];
		cfg = Array.isArray(entry) ? entry[0] : entry;
	}
	const cmd = cfg?.command?.trim() || "";
	const id = cfg?.id?.trim() || "";
	const plat = process.platform;
	try {
		if (cfg?.binary && cmd) {
			const stat = await fs.stat(cmd);
			if (!stat.isFile() || (plat !== "win32" && !(stat.mode & 0o111))) {
				throw new Error("The selected application binary is not executable");
			}
			await spawnApplication(cmd, [target]);
		} else if (plat === "darwin") await exec("open", cmd ? ["-a", cmd, target] : [target]);
		else if (plat === "win32") {
			if (cmd.startsWith("shell:")) await exec("cmd", ["/c", "start", "", cmd, target]);
			else if (cmd) { const [bin, ...args] = tokenize(cmd); spawnDetached(bin, [...args, target]); }
			else await exec("cmd", ["/c", "start", "", target]);
		} else {
			const [bin, ...args] = (cmd ? tokenize(cmd) : []).filter((p) => !["%f", "%F", "%u", "%U", "%d", "%D", "%i", "%c", "%k"].includes(p));
			const editorBase = path.basename(bin || "").toLowerCase();
			const idBase = id.replace(/\.desktop$/i, "").toLowerCase();
			const isTermEditor = ["nvim", "neovim", "vim", "vi", "nano", "micro", "hx", "helix", "kak"].includes(editorBase) || ["nvim", "neovim", "vim", "nano", "micro", "helix"].includes(idBase);
			if (isTermEditor) {
				const gen = db.get("config", "general") || {};
				const pref = typeof gen.preferredTerminal === "string" ? gen.preferredTerminal.trim() : "";
				const order = Array.isArray(gen.terminalOrder) ? gen.terminalOrder : [];
				const term = terminal(pref, order);
				if (!term) throw new Error("No supported terminal emulator is installed to launch this editor");
				const dir = path.dirname(target);
				const launch = bin ? [bin, ...args, target] : [idBase, target];
				await spawnApplication(term, terminalArgs(term, dir, launch), { cwd: dir });
			} else if (id.endsWith(".desktop")) {
				const child = spawnDetached("gtk-launch", [id.replace(/\.desktop$/, ""), target]);
				child.on("error", () => { if (cmd) { const [b, ...a] = tokenize(cmd); spawnDetached(b, [...a, target]); } });
			} else if (cmd) spawnDetached(bin, [...args, target]);
			else spawnDetached("xdg-open", [target]);
		}
		res.json({ ok: true });
	} catch (e) { res.status(500).json({ error: e.message }); }
});

app.get("/api/v1/terminals", (_req, res) => {
	try {
		const gen = db.get("config", "general") || {};
		const pref = typeof gen.preferredTerminal === "string" ? gen.preferredTerminal.trim() : "";
		const order = Array.isArray(gen.terminalOrder) ? gen.terminalOrder : [];
		res.json({ terminals: listTerminals(order), preferred: pref });
	} catch (e) { res.status(500).json({ error: e.message }); }
});

app.post("/api/v1/open/terminal", async (req, res) => {
	const target = req.body?.path;
	if (!target) return res.status(400).json({ error: "Missing path" });
	try {
		const gen = db.get("config", "general") || {};
		const pref = typeof req.body?.preferred === "string" && req.body.preferred.trim() ? req.body.preferred.trim() : (typeof gen.preferredTerminal === "string" ? gen.preferredTerminal.trim() : "");
		const order = Array.isArray(gen.terminalOrder) ? gen.terminalOrder : [];
		const term = terminal(pref, order);
		if (!term) throw new Error("No supported terminal emulator is installed");
		if (!(await fs.stat(target)).isDirectory()) throw new Error("Not a directory");
		const args = process.platform === "win32" ? terminalArgs(term, target) : process.platform === "darwin" ? ["-a", term, target] : terminalArgs(term, target);
		await spawnApplication(process.platform === "darwin" ? "open" : term, args, { cwd: target });
		res.json({ ok: true, terminal: term });
	} catch (e) { res.status(500).json({ error: e.message }); }
});

app.post("/api/v1/fs", async (req, res) => {
	req.setTimeout(0); res.setTimeout(0);
	const { action, path: single, paths, destPath: dest, name, conflictResolution: resMode, conflictChoices: choices, operationId: reqId } = req.body || {};
	const targets = Array.isArray(paths) ? paths : single ? [single] : [];
	const opId = typeof reqId === "string" && reqId.length <= 128 ? reqId : null;
	const gate = opId ? ctrl(opId) : null;
	if (opId) {
		gate.started = true;
		const cur = history().find((x) => x.id === opId);
		saveRecord({ ...(cur ?? makeRecord(opId, action, targets, name)), action, paths: targets, status: "running", error: null, updatedAt: Date.now() }, true);
		res.once("finish", () => finish(opId, res.statusCode === 410 ? "cancelled" : res.statusCode === 409 ? "waiting" : res.statusCode < 400 ? "completed" : "failed"));
	}
	const state = { bytesTransferred: 0, totalBytes: null, completedItems: 0, totalItems: targets.length };
	let lastAt = 0, lastBytes = 0, lastItems = 0;
	const report = (upd = {}, force = false) => {
		Object.assign(state, upd);
		const now = Date.now();
		if (!force && now - lastAt < 100 && state.bytesTransferred - lastBytes < 1024 * 1024 && state.completedItems === lastItems) return;
		lastAt = now; lastBytes = state.bytesTransferred; lastItems = state.completedItems;
		emit(opId, state);
	};
	report();
	if (!action || !targets.length) return res.status(400).json({ error: "Missing action or path" });
	const choice = (p) => choices?.[p] ?? (resMode ? { resolution: resMode } : null);

	try {
		await wait(gate);
		if (action === "copy-temp") {
			const p = targets[0];
			if (!isRemote(p)) return res.json({ ok: true, tempPath: p });
			const st = await statAny(p);
			if (!st?.isFile) return res.status(400).json({ error: "Item is not a file" });
			report({ totalBytes: st.size, totalItems: 1, bytesTransferred: 0, completedItems: 0 }, true);
			const cached = await cachedRemote(p, st);
			if (cached) {
				report({ bytesTransferred: st.size, completedItems: 1 }, true);
				return res.json({ ok: true, tempPath: cached, cached: true });
			}
			const ac = new AbortController();
			if (gate) gate.abort = ac;
			try {
				const tempPath = await fetchRemote(p, {
					signal: ac.signal,
					onProgress: (sent, total) => report({ bytesTransferred: sent, totalBytes: total || st.size }),
				});
				report({ bytesTransferred: st.size, completedItems: 1 }, true);
				return res.json({ ok: true, tempPath, cached: false });
			} finally {
				if (gate?.abort === ac) gate.abort = null;
			}
		}

		if (ACTIONS.has(action)) {
			if (!dest) return res.status(400).json({ error: "Missing destination path" });
			if (resMode && !RESOLUTIONS.has(resMode)) return res.status(400).json({ error: "Invalid conflict resolution" });
			if (choices !== undefined && (!choices || typeof choices !== "object" || Array.isArray(choices))) return res.status(400).json({ error: "Invalid conflict choices" });
			if (action === "link" && (isRemote(dest) || targets.some(isRemote))) return res.status(400).json({ error: "Links are not supported on remote devices" });
			if (action === "link" && resMode === "write") return res.status(400).json({ error: "Links cannot be merged" });
			for (const c of Object.values(choices ?? {})) {
				if (!c || !RESOLUTIONS.has(c.resolution)) return res.status(400).json({ error: "Invalid conflict choice" });
				if (action === "link" && c.resolution === "write") return res.status(400).json({ error: "Links cannot be merged" });
				if (c.resolution === "rename" && c.name !== undefined && !validName(c.name)) return res.status(400).json({ error: "Invalid rename name" });
			}
			const destStat = await statAny(dest);
			if (!destStat?.isDirectory) return res.status(400).json({ error: "Destination is not a directory" });

			const conflicts = [];
			for (const p of targets) {
				await wait(gate);
				if (sameRemote(p, dest)) {
					const rel = path.relative(path.resolve(p), path.resolve(dest));
					if (rel === "" || (rel !== ".." && !rel.startsWith(`..${path.sep}`) && !path.isAbsolute(rel))) return res.status(400).json({ error: "Cannot place an item inside itself" });
				}
				const dst = joinAny(dest, path.basename(p));
				if (action === "move" && path.resolve(p) === path.resolve(dst)) continue;
				const ex = await statAny(dst);
				if (ex) {
					const src = await statAny(p);
					if (!src) throw new Error(`ENOENT: no such file or directory, stat '${p}'`);
					const suggested = await uniqueAny(dest, path.basename(p), src.isDirectory);
					conflicts.push({ name: path.basename(p), sourcePath: p, destinationPath: dst, sourceIsDirectory: src.isDirectory, existingIsDirectory: ex.isDirectory, suggestedName: path.basename(suggested) });
				}
			}
			const open = conflicts.filter((c) => !choice(c.sourcePath));
			if (open.length) { if (gate) gate.error = "Destination name conflict"; return res.status(409).json({ error: "Destination name conflict", conflicts: open }); }
			if (action === "copy" || (action === "move" && (isRemote(dest) || targets.some(isRemote)))) {
				const totals = { totalBytes: 0, totalItems: 0 };
				for (const p of targets) if (choice(p)?.resolution !== "skip") await measureAny(p, totals, gate);
				report({ ...totals }, true);
			}
		}

		if (action === "compress") {
			const staged = [];
			for (const t of targets) staged.push(isRemote(t) ? await fetchRemote(t) : t);
			const parentDir = path.dirname(targets[0]);
			const outName = targets.length === 1 ? `${path.basename(targets[0])}.zip` : `Archive_${Date.now()}.zip`;
			const localOut = isRemote(parentDir) ? path.join(os.tmpdir(), `files-rem_zip-${Date.now()}-${outName}`) : path.join(parentDir, outName);
			try {
				await zipArchive(staged, localOut, state, report, gate);
				if (isRemote(parentDir)) {
					const finalDest = await availAny(parentDir, outName, false);
					await sendRemote(localOut, finalDest);
				}
			} catch (e) { await fs.rm(localOut, { force: true }); throw e; }
			finally { if (isRemote(parentDir)) await fs.rm(localOut, { force: true }).catch(() => {}); }
			report({ completedItems: state.totalItems }, true);
			return res.json({ ok: true });
		}

		if (action === "extract") {
			const archives = [];
			for (const src of targets) {
				if (!isArchivePath(src)) throw new Error(`Unsupported archive format: ${path.basename(src)}`);
				const localSrc = isRemote(src) ? await fetchRemote(src) : src;
				if (!(await fs.stat(localSrc)).isFile()) throw new Error(`Not a file: ${src}`);
				archives.push({ src, localSrc, entries: await listArchiveEntries(localSrc) });
			}
			report({ totalItems: archives.reduce((n, a) => n + Math.max(a.entries.length, 1), 0) }, true);
			for (const a of archives) {
				await wait(gate);
				const before = state.completedItems;
				const name = path.basename(a.src).replace(/\.(?:tar\.(?:gz|xz|bz2)|tgz|txz|tbz2|tar|gz|gzip|iso|zip|apk|jar|7z|rar)$/i, "") || "Extracted";
				const remOut = isRemote(a.src);
				const localDst = remOut ? path.join(os.tmpdir(), `files-rem_ext-${Date.now()}-${name}`) : await availPath(path.dirname(a.src), name, true);
				await fs.mkdir(localDst, { recursive: true });
				const ac = new AbortController();
				if (gate) gate.abort = ac;
				try {
					await extractArchiveEntries(a.localSrc, null, localDst, ac.signal);
					if (remOut) {
						const finalDst = await availAny(path.dirname(a.src), name, true);
						await copyAny(localDst, finalDst, state, report, true, gate);
					}
				} catch (e) { await fs.rm(localDst, { recursive: true, force: true }); throw e; }
				finally {
					if (gate?.abort === ac) gate.abort = null;
					if (remOut) await fs.rm(localDst, { recursive: true, force: true }).catch(() => {});
				}
				report({ completedItems: Math.min(state.totalItems, Math.max(state.completedItems, before + Math.max(a.entries.length, 1))) }, true);
			}
			return res.json({ ok: true });
		}

		if (action === "duplicate") {
			const totals = { totalBytes: 0, totalItems: 0 };
			for (const p of targets) await measureAny(p, totals, gate);
			report({ ...totals }, true);
		}

		const skipped = [];
		for (const p of targets) {
			await wait(gate);
			if (ACTIONS.has(action)) {
				const crossMtp = isRemote(p) || isRemote(dest);
				let dst = joinAny(dest, path.basename(p));
				if (action === "move" && path.resolve(p) === path.resolve(dst)) { skipped.push(p); continue; }
				const ex = await statAny(dst);
				if (ex) {
					const c = choice(p);
					if (!c?.resolution) {
						const isDir = Boolean((await statAny(p))?.isDirectory);
						const suggested = await uniqueAny(dest, path.basename(p), isDir);
						return res.status(409).json({ error: "Destination name conflict", conflicts: [{ name: path.basename(p), sourcePath: p, destinationPath: dst, sourceIsDirectory: isDir, existingIsDirectory: ex.isDirectory, suggestedName: path.basename(suggested) }] });
					}
					if (c.resolution === "skip") { skipped.push(p); if (action !== "copy" && !crossMtp) { state.completedItems++; report(); } continue; }
					if (c.resolution === "rename") {
						if (c.name !== undefined && !validName(c.name)) return res.status(400).json({ error: "Invalid rename name" });
						const isDir = Boolean((await statAny(p))?.isDirectory);
						dst = c.name ? await availAny(dest, c.name, isDir) : await uniqueAny(dest, path.basename(p), isDir);
					} else if (c.resolution === "replace") {
						await wait(gate); await rmAny(dst);
					} else if (c.resolution === "write") {
						const isDir = Boolean((await statAny(p))?.isDirectory);
						if (isDir && ex.isDirectory) {
							await copyAny(p, dst, state, report, true, gate);
							if (action === "move") { await wait(gate); await rmAny(p); }
							continue;
						}
						await wait(gate); await rmAny(dst);
					}
				}
				if (action === "copy") await copyAny(p, dst, state, report, false, gate);
				else if (action === "move") {
					if (crossMtp) {
						if (isRemote(p) && isRemote(dest) && sameRemote(p, dest) && path.dirname(p) === dest) {
							await renameRemote(p, path.basename(dst));
							state.completedItems++; report();
						} else {
							await copyAny(p, dst, state, report, false, gate);
							await wait(gate);
							await rmAny(p);
						}
					} else {
						await fs.rename(p, dst);
						state.completedItems++; report();
					}
				} else {
					const isDir = (await fs.stat(p)).isDirectory();
					await fs.symlink(p, dst, isDir ? (process.platform === "win32" ? "junction" : "dir") : "file");
					state.completedItems++; report();
				}
				continue;
			}
			switch (action) {
				case "new-folder": await (isRemote(p) ? mkdirRemote(p, name) : fs.mkdir(path.join(p, name), { recursive: false })); break;
				case "new-file": await (isRemote(p) ? newFileRemote(p, name) : fs.writeFile(path.join(p, name), "", { flag: "wx" })); break;
				case "rename": await (isRemote(p) ? renameRemote(p, name) : fs.rename(p, path.join(path.dirname(p), name))); break;
				case "trash": {
					const gen = db.get("config", "general") || {};
					if (isMtpPath(p)) {
						if (gen.trashModeMtp === "host") {
							const tmp = await fetchMtpFile(p);
							await moveToHostTrashWithMeta(tmp, p);
							await deleteMtp(p);
						} else await trashMtpDevice(p);
					} else if (isAdbPath(p)) {
						if (gen.trashModeAdb === "host") {
							const stage = path.join(os.tmpdir(), `files-adb-trash-${Date.now()}`);
							try {
								const pulled = await pullAdbAny(p, stage);
								await moveToHostTrashWithMeta(pulled, p);
							} finally {
								await fs.rm(stage, { recursive: true, force: true }).catch(() => {});
							}
							await deleteAdb(p);
						} else await trashAdbDevice(p);
					} else {
						await moveToTrashWithMode(p, gen.trashModeDrives || "device");
					}
					break;
				}
				case "restore": await restoreFromTrash(p); break;
				case "delete-permanent": await (isRemote(p) ? deleteRemote(p) : fs.rm(p, { recursive: true, force: true })); break;
				case "duplicate": {
					const ext = path.extname(p);
					const copyDst = joinAny(path.dirname(p), `${path.basename(p, ext)} (copy)${ext}`);
					await copyAny(p, copyDst, state, report, true, gate);
					break;
				}
				default: return res.status(400).json({ error: `Unknown action: ${action}` });
			}
			if (action !== "duplicate") { state.completedItems++; report(); }
		}
		res.json({ ok: true, skipped });
	} catch (e) {
		if (gate?.cancelled) return res.status(410).json({ error: "Operation cancelled", cancelled: true });
		if (gate) gate.error = e.message;
		res.status(500).json({ error: e.message });
	}
});

app.post("/api/v1/upload", async (req, res) => {
	req.setTimeout(0); res.setTimeout(0);
	const { dir, name } = req.query;
	if (!dir || !name || !validName(name)) return res.status(400).json({ error: "Invalid directory or filename" });
	if (isRemote(dir)) {
		const tmp = path.join(os.tmpdir(), `files-rem_up-${process.pid}-${Date.now()}`);
		try {
			const st = await statAny(dir);
			if (!st?.isDirectory) return res.status(400).json({ error: "Upload destination is not a directory" });
			const dest = joinAny(dir, name);
			if (await statAny(dest)) return res.status(409).json({ error: "A file with that name already exists" });
			const fh = await fs.open(tmp, "w");
			await pipeline(req, fh.createWriteStream());
			await sendRemote(tmp, dest);
			return res.status(201).json({ ok: true, name });
		} catch (e) {
			return res.status(500).json({ error: e.message || "Failed to upload file to device" });
		} finally {
			await fs.rm(tmp, { force: true }).catch(() => {});
		}
	}
	const root = path.resolve(dir);
	const target = path.join(root, name);
	try {
		if (!(await fs.stat(root)).isDirectory()) return res.status(400).json({ error: "Upload destination is not a directory" });
		const fh = await fs.open(target, "wx");
		try { await pipeline(req, fh.createWriteStream()); }
		catch (e) { await fs.unlink(target).catch((err) => { if (err.code !== "ENOENT") console.error("Failed to remove incomplete upload:", err); }); throw e; }
		res.status(201).json({ ok: true, name });
	} catch (e) {
		if (e.code === "EEXIST") return res.status(409).json({ error: "A file with that name already exists" });
		if (e.code === "ENOENT") return res.status(404).json({ error: "Upload directory not found" });
		console.error("Upload failed:", e);
		res.status(500).json({ error: "Failed to save uploaded file" });
	}
});

function stripJpegMetadata(buf) {
	if (buf.length < 4 || buf[0] !== 0xff || buf[1] !== 0xd8) return null;
	const chunks = [buf.subarray(0, 2)];
	let i = 2;
	while (i < buf.length) {
		if (buf[i] !== 0xff) return null;
		while (i < buf.length && buf[i] === 0xff) i++;
		if (i >= buf.length) break;
		const marker = buf[i++];
		if (marker === 0xd9) { chunks.push(Buffer.from([0xff, 0xd9])); break; }
		if (marker === 0xda) { chunks.push(Buffer.from([0xff, 0xda]), buf.subarray(i)); break; }
		if ((marker >= 0xd0 && marker <= 0xd7) || marker === 0x01) { chunks.push(Buffer.from([0xff, marker])); continue; }
		if (i + 2 > buf.length) return null;
		const len = buf.readUInt16BE(i);
		if (len < 2 || i + len > buf.length) return null;
		if (!((marker >= 0xe1 && marker <= 0xef) || marker === 0xfe)) {
			chunks.push(Buffer.from([0xff, marker]), buf.subarray(i, i + len));
		}
		i += len;
	}
	return Buffer.concat(chunks);
}

function stripPngMetadata(buf) {
	const sig = Buffer.from([0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a]);
	if (buf.length < 8 || !buf.subarray(0, 8).equals(sig)) return null;
	const keep = new Set(["IHDR", "PLTE", "IDAT", "IEND", "tRNS", "gAMA", "cHRM", "sRGB", "pHYs", "acTL", "fcTL", "fdAT"]);
	const chunks = [sig];
	let i = 8;
	while (i + 12 <= buf.length) {
		const len = buf.readUInt32BE(i);
		const type = buf.subarray(i + 4, i + 8).toString("ascii");
		const total = 12 + len;
		if (i + total > buf.length) return null;
		if (keep.has(type)) chunks.push(buf.subarray(i, i + total));
		i += total;
		if (type === "IEND") break;
	}
	return Buffer.concat(chunks);
}

app.post("/api/v1/metadata/clean", async (req, res) => {
	const raw = String(req.body?.path || "").trim();
	if (!raw || isRemote(raw) || raw.includes("!/")) return res.status(400).json({ error: "Metadata cleaning is only supported for local files" });
	try {
		const src = path.resolve(raw);
		const st = await fs.stat(src);
		if (!st.isFile()) return res.status(404).json({ error: "File not found" });
		const dir = path.dirname(src);
		const ext = path.extname(src);
		const stem = path.basename(src, ext);
		let dst = path.join(dir, `${stem}.cleaned${ext}`);
		for (let i = 1; i < 10000; i++) {
			try { await fs.access(dst); dst = path.join(dir, `${stem}.cleaned (${i})${ext}`); }
			catch { break; }
		}
		const lowExt = ext.slice(1).toLowerCase();
		const { execFile } = await import("node:child_process");
		const { promisify } = await import("node:util");
		const run = promisify(execFile);
		let method = "";
		try {
			await run("exiftool", ["-all=", "-o", dst, src]);
			method = "exiftool";
		} catch (e) {
			if (e?.code !== "ENOENT") {
				await fs.rm(dst, { force: true }).catch(() => {});
				throw new Error(e?.stderr?.trim() || "exiftool failed to clean metadata");
			}
			if (lowExt === "jpg" || lowExt === "jpeg" || lowExt === "jfif") {
				const out = stripJpegMetadata(await fs.readFile(src));
				if (!out) throw new Error("Unsupported or invalid JPEG file");
				await fs.writeFile(dst, out);
				method = "builtin-jpeg";
			} else if (lowExt === "png") {
				const out = stripPngMetadata(await fs.readFile(src));
				if (!out) throw new Error("Unsupported or invalid PNG file");
				await fs.writeFile(dst, out);
				method = "builtin-png";
			} else {
				try {
					await run("ffmpeg", ["-v", "error", "-y", "-i", src, "-map_metadata", "-1", "-c", "copy", dst]);
					method = "ffmpeg";
				} catch {
					await fs.rm(dst, { force: true }).catch(() => {});
					throw new Error(`No metadata cleaner available for ${ext || "this file"} — install exiftool or ffmpeg`);
				}
			}
		}
		res.json({ ok: true, path: dst, name: path.basename(dst), method });
	} catch (err) {
		res.status(500).json({ error: err.message || "Failed to clean metadata" });
	}
});

app.post("/api/v1/clipboard/copy", async (req, res) => {
	const paths = req.body?.paths;
	if (!Array.isArray(paths) || !paths.length) return res.status(400).json({ error: "No paths" });
	const abs = paths.map((p) => path.resolve(p));
	const plat = process.platform;
	try {
		if (plat === "linux") {
			const uri = `${abs.map((p) => `file://${encodeURI(p)}`).join("\r\n")}\r\n`;
			const child = spawnDetached(process.env.WAYLAND_DISPLAY ? "wl-copy" : "xclip", process.env.WAYLAND_DISPLAY ? ["--type", "text/uri-list"] : ["-selection", "clipboard", "-t", "text/uri-list"], { stdio: ["pipe", "ignore", "ignore"] });
			child.stdin.end(uri);
		} else if (plat === "darwin") {
			await exec("osascript", ["-e", `set the clipboard to {${abs.map((p) => `POSIX file "${p.replace(/"/g, '\\"')}"`).join(", ")}}`]);
		} else if (plat === "win32") {
			const list = abs.map((p) => `'${p.replace(/'/g, "''")}'`).join(",");
			await exec("powershell", ["-NoProfile", "-STA", "-Command", `Add-Type -AssemblyName System.Windows.Forms; $col = New-Object System.Collections.Specialized.StringCollection; @(${list}) | ForEach-Object { [void]$col.Add($_) }; [System.Windows.Forms.Clipboard]::SetFileDropList($col)`]);
		}
		res.json({ ok: true });
	} catch (e) { res.status(500).json({ error: e.message }); }
});

app.get("/api/v1/audio/cover", async (req, res) => {
	const file = req.query.path;
	if (!file) return res.status(400).end();
	let fh;
	try {
		fh = await fs.open(file, "r");
		const hdr = Buffer.alloc(10);
		await fh.read(hdr, 0, 10, 0);
		if (hdr.toString("ascii", 0, 3) !== "ID3") return res.status(404).end();
		const size = ((hdr[6] & 0x7f) << 21) | ((hdr[7] & 0x7f) << 14) | ((hdr[8] & 0x7f) << 7) | (hdr[9] & 0x7f);
		const buf = Buffer.alloc(Math.min(size, 5 * 1024 * 1024));
		await fh.read(buf, 0, buf.length, 10);
		const idx = buf.indexOf("APIC");
		if (idx === -1) return res.status(404).end();
		const len = hdr[3] === 4 ? ((buf[idx + 4] & 0x7f) << 21) | ((buf[idx + 5] & 0x7f) << 14) | ((buf[idx + 6] & 0x7f) << 7) | (buf[idx + 7] & 0x7f) : buf.readUInt32BE(idx + 4);
		const data = buf.subarray(idx + 10, idx + 10 + len);
		const jpg = data.indexOf(Buffer.from([0xff, 0xd8, 0xff]));
		const png = data.indexOf(Buffer.from([0x89, 0x50, 0x4e, 0x47]));
		if (jpg !== -1 && (png === -1 || jpg < png)) { res.setHeader("Content-Type", "image/jpeg"); return res.end(data.subarray(jpg)); }
		if (png !== -1) { res.setHeader("Content-Type", "image/png"); return res.end(data.subarray(png)); }
		res.status(404).end();
	} catch { res.status(404).end(); }
	finally { await fh?.close(); }
});

function history() {
	return Array.isArray(db.get(TABLE, KEY)) ? db.get(TABLE, KEY) : [];
}

const mergeMetrics = (dst, src, keepMax) => {
	for (const k of METRICS) {
		if (src[k] == null) dst[k] = dst[k] ?? null;
		else if (dst[k] != null && keepMax) dst[k] = Math.max(dst[k], src[k]);
	}
};

function saveRecord(rec, flush = false) {
	const rest = history().filter((x) => x.id !== rec.id);
	db.set(TABLE, KEY, [rec, ...rest].slice(0, 100));
	if (flush) return db.flush();
}

function patchRecord(id, patch, flush = false) {
	const cur = history().find((x) => x.id === id);
	if (!cur) return;
	const rec = { ...cur, ...patch, updatedAt: Date.now() };
	mergeMetrics(rec, cur, true);
	saveRecord(rec, flush);
}

function sanitize(item) {
	if (!item || typeof item.id !== "string" || !item.id || item.id.length > 128 || !STATUSES.has(item.status)) return null;
	const num = (v, fb = null) => (v != null && Number.isFinite(Number(v)) ? Number(v) : fb);
	const clamp = (v) => (v == null ? null : Math.max(0, Math.min(100, v)));
	return {
		id: item.id,
		action: typeof item.action === "string" ? item.action : "",
		paths: Array.isArray(item.paths) ? item.paths.filter((p) => typeof p === "string") : [],
		title: typeof item.title === "string" ? item.title : "File operation",
		details: typeof item.details === "string" ? item.details : "",
		status: item.status,
		startedAt: num(item.startedAt, Date.now()),
		bytesTransferred: Math.max(0, num(item.bytesTransferred, 0)),
		totalBytes: num(item.totalBytes),
		completedItems: Math.max(0, num(item.completedItems, 0)),
		totalItems: Math.max(0, num(item.totalItems, 0)),
		percent: clamp(num(item.percent)),
		speedBytesPerSecond: num(item.speedBytesPerSecond),
		speedItemsPerSecond: num(item.speedItemsPerSecond),
		etaSeconds: num(item.etaSeconds),
		error: typeof item.error === "string" ? item.error : null,
		controlError: typeof item.controlError === "string" ? item.controlError : null,
		finishedAt: num(item.finishedAt, 0) || null,
		updatedAt: Date.now(),
	};
}

function makeRecord(id, action, targets, name) {
	const label = LABELS[action] ?? action;
	const names = targets.map((t) => path.basename(t) || t);
	return {
		id, action, paths: targets, status: "running", startedAt: Date.now(),
		title: names.length > 1 ? `${label} ${names.length} items` : names.length ? `${label} ${names[0]}` : name ? `${label} ${name}` : label,
		details: names.length > 1 ? `${names.slice(0, 3).join(", ")}${names.length > 3 ? `, +${names.length - 3} more` : ""}` : "",
		bytesTransferred: 0, totalBytes: null, completedItems: 0, totalItems: targets.length,
		percent: null, speedBytesPerSecond: null, speedItemsPerSecond: null, etaSeconds: null,
		error: null, controlError: null,
	};
}

function ctrl(id) {
	let p = progressMap.get(id);
	if (!p) {
		p = { clients: new Set(), data: null, started: false, completed: false, paused: false, cancelled: false, error: null, waiters: new Set(), abort: null };
		progressMap.set(id, p);
	}
	return p;
}

function wake(p) {
	for (const fn of p.waiters) fn();
	p.waiters.clear();
}

async function wait(p) {
	if (!p) return;
	while (p.paused && !p.cancelled) await new Promise((r) => p.waiters.add(r));
	if (p.cancelled) throw Object.assign(new Error("Operation cancelled"), { code: "OPERATION_CANCELLED" });
}

function emit(id, data) {
	if (!id) return;
	const p = ctrl(id);
	p.data = { ...p.data, ...data };
	patchRecord(id, p.data, Boolean(data.status));
	const msg = `event: progress\ndata: ${JSON.stringify(p.data)}\n\n`;
	for (const c of p.clients) c.write(msg);
}

function finish(id, status) {
	if (!id) return;
	const p = ctrl(id);
	p.completed = true;
	p.paused = false;
	wake(p);
	emit(id, { status, complete: true, error: p.error ?? null });
	patchRecord(id, { status, error: p.error ?? null, finishedAt: Date.now() }, true);
	for (const c of p.clients) c.end();
	p.clients.clear();
	setTimeout(() => progressMap.delete(id), 60_000).unref?.();
}

async function measure(src, totals, gate = null, entries = null, name = null) {
	await wait(gate);
	const st = await fs.lstat(src);
	const dir = st.isDirectory();
	const sym = st.isSymbolicLink();
	if (entries && !dir && !st.isFile() && !sym) throw new Error(`Unsupported file type: ${src}`);
	const link = sym ? await fs.readlink(src) : null;
	entries?.push({ source: src, name: `${name.replace(/\\/g, "/")}${dir ? "/" : ""}`, stats: st, isDirectory: dir, isSymbolicLink: sym, linkTarget: link });
	totals.totalItems++;
	if (st.isFile()) totals.totalBytes += st.size;
	if (link) totals.totalBytes += Buffer.byteLength(link);
	if (dir) {
		for (const entry of await fs.readdir(src)) {
			await measure(path.join(src, entry), totals, gate, entries, name ? `${name}/${entry}` : null);
		}
	}
}

function zipTime(d) {
	const y = Math.min(2107, Math.max(1980, d.getFullYear()));
	return {
		time: (d.getHours() << 11) | (d.getMinutes() << 5) | Math.floor(d.getSeconds() / 2),
		date: ((y - 1980) << 9) | ((d.getMonth() + 1) << 5) | d.getDate(),
	};
}

async function zipArchive(targets, outPath, state, report, gate) {
	const totals = { totalBytes: 0, totalItems: 0 };
	const items = [];
	for (const t of targets) await measure(t, totals, gate, items, path.basename(t));
	Object.assign(state, totals);
	report({ ...state }, true);

	const fh = await fs.open(outPath, "w");
	let offset = 0;
	const entries = [];
	const write = async (buf) => {
		let off = 0;
		while (off < buf.length) off += (await fh.write(buf, off, buf.length - off, offset + off)).bytesWritten;
		offset += buf.length;
	};

	try {
		for (const e of items) {
			await wait(gate);
			const name = Buffer.from(e.name);
			if (name.length > 0xffff) throw new Error(`Archive path is too long: ${e.name}`);
			const ts = zipTime(e.stats.mtime);
			const local = offset;
			const hdr = Buffer.alloc(50 + name.length);
			hdr.writeUInt32LE(SIGS.local, 0);
			hdr.writeUInt16LE(45, 4); hdr.writeUInt16LE(0x0808, 6); hdr.writeUInt16LE(8, 8);
			hdr.writeUInt16LE(ts.time, 10); hdr.writeUInt16LE(ts.date, 12);
			hdr.writeUInt32LE(0xffffffff, 18); hdr.writeUInt32LE(0xffffffff, 22);
			hdr.writeUInt16LE(name.length, 26); hdr.writeUInt16LE(20, 28);
			name.copy(hdr, 30);
			hdr.writeUInt16LE(1, 30 + name.length); hdr.writeUInt16LE(16, 32 + name.length);
			await write(hdr);

			let crc = 0xffffffff;
			let raw = 0;
			const meter = new Transform({
				transform(chunk, _enc, cb) {
					wait(gate).then(() => {
						for (const b of chunk) crc = CRC[(crc ^ b) & 0xff] ^ (crc >>> 8);
						raw += chunk.length;
						state.bytesTransferred += chunk.length;
						report({ ...state });
						cb(null, chunk);
					}).catch(cb);
				},
			});
			const sink = new Writable({ write(chunk, _enc, cb) { write(chunk).then(() => cb(), cb); } });
			const src = e.isSymbolicLink ? Readable.from([Buffer.from(e.linkTarget)]) : e.isDirectory ? Readable.from([]) : createReadStream(e.source);
			const cStart = offset;
			await pipeline(src, meter, createDeflateRaw(), sink);
			const comp = offset - cStart;
			crc = (crc ^ 0xffffffff) >>> 0;

			const desc = Buffer.alloc(24);
			desc.writeUInt32LE(0x08074b50, 0);
			desc.writeUInt32LE(crc, 4);
			desc.writeBigUInt64LE(BigInt(comp), 8);
			desc.writeBigUInt64LE(BigInt(raw), 16);
			await write(desc);

			const mode = (e.isSymbolicLink ? 0o120000 : e.isDirectory ? 0o040000 : 0o100000) | (e.stats.mode & 0o777);
			entries.push({ name, crc, comp, raw, local, ts, mode });
			state.completedItems++;
			report({ ...state });
		}

		const cOffset = offset;
		for (const e of entries) {
			const hdr = Buffer.alloc(74 + e.name.length);
			hdr.writeUInt32LE(SIGS.central, 0);
			hdr.writeUInt16LE(0x032d, 4); hdr.writeUInt16LE(45, 6); hdr.writeUInt16LE(0x0808, 8); hdr.writeUInt16LE(8, 10);
			hdr.writeUInt16LE(e.ts.time, 12); hdr.writeUInt16LE(e.ts.date, 14);
			hdr.writeUInt32LE(e.crc, 16); hdr.writeUInt32LE(0xffffffff, 20); hdr.writeUInt32LE(0xffffffff, 24);
			hdr.writeUInt16LE(e.name.length, 28); hdr.writeUInt16LE(28, 30);
			hdr.writeUInt32LE(((e.mode << 16) | ((e.mode & 0o170000) === 0o040000 ? 0x10 : 0)) >>> 0, 38);
			hdr.writeUInt32LE(0xffffffff, 42);
			e.name.copy(hdr, 46);
			hdr.writeUInt16LE(1, 46 + e.name.length); hdr.writeUInt16LE(24, 48 + e.name.length);
			hdr.writeBigUInt64LE(BigInt(e.raw), 50 + e.name.length);
			hdr.writeBigUInt64LE(BigInt(e.comp), 58 + e.name.length);
			hdr.writeBigUInt64LE(BigInt(e.local), 66 + e.name.length);
			await write(hdr);
		}

		const cSize = offset - cOffset;
		const z64Off = offset;
		const z64 = Buffer.alloc(56);
		z64.writeUInt32LE(SIGS.z64End, 0); z64.writeBigUInt64LE(44n, 4); z64.writeUInt16LE(45, 12); z64.writeUInt16LE(45, 14);
		z64.writeBigUInt64LE(BigInt(entries.length), 24); z64.writeBigUInt64LE(BigInt(entries.length), 32);
		z64.writeBigUInt64LE(BigInt(cSize), 40); z64.writeBigUInt64LE(BigInt(cOffset), 48);
		await write(z64);

		const loc = Buffer.alloc(20);
		loc.writeUInt32LE(SIGS.z64Loc, 0); loc.writeBigUInt64LE(BigInt(z64Off), 8); loc.writeUInt32LE(1, 16);
		await write(loc);

		const end = Buffer.alloc(22);
		end.writeUInt32LE(SIGS.end, 0);
		end.writeUInt16LE(0xffff, 8); end.writeUInt16LE(0xffff, 10);
		end.writeUInt32LE(0xffffffff, 12); end.writeUInt32LE(0xffffffff, 16);
		await write(end);
	} finally {
		await fh.close();
	}
}

async function copyItem(src, dst, state, report, overwrite = false, gate = null) {
	await wait(gate);
	const st = await fs.lstat(src);
	const done = () => { state.completedItems++; report({ ...state }); };

	if (st.isSymbolicLink()) {
		if (overwrite) await fs.rm(dst, { recursive: true, force: true });
		await fs.mkdir(path.dirname(dst), { recursive: true });
		const target = await fs.readlink(src);
		const type = process.platform === "win32"
			? await fs.stat(src).then((t) => (t.isDirectory() ? "junction" : "file")).catch(() => "file")
			: undefined;
		try { await fs.symlink(target, dst, type); await wait(gate); }
		catch (e) { if (e.code === "OPERATION_CANCELLED" && !overwrite) await fs.rm(dst, { recursive: true, force: true }); throw e; }
		return done();
	}

	if (st.isDirectory()) {
		await fs.mkdir(dst, { recursive: overwrite, mode: 0o700 });
		try {
			for (const entry of await fs.readdir(src)) await copyItem(path.join(src, entry), path.join(dst, entry), state, report, overwrite, gate);
			await wait(gate);
		} catch (e) { if (e.code === "OPERATION_CANCELLED" && !overwrite) await fs.rm(dst, { recursive: true, force: true }); throw e; }
		await fs.chmod(dst, st.mode & 0o777);
		return done();
	}

	if (!st.isFile()) throw new Error(`Unsupported file type: ${src}`);
	if (overwrite) await fs.rm(dst, { recursive: true, force: true });
	await fs.mkdir(path.dirname(dst), { recursive: true });
	const meter = new Transform({
		transform(chunk, _enc, cb) {
			wait(gate).then(() => { state.bytesTransferred += chunk.length; report({ ...state }); cb(null, chunk); }).catch(cb);
		},
	});
	try {
		await pipeline(createReadStream(src), meter, createWriteStream(dst, { flags: overwrite ? "w" : "wx", mode: st.mode & 0o777 }));
		await wait(gate);
	} catch (e) { if (e.code === "OPERATION_CANCELLED") await fs.rm(dst, { recursive: true, force: true }); throw e; }
	await fs.utimes(dst, st.atime, st.mtime);
	done();
}

async function uniquePath(dir, name, isDir = false) {
	const ext = isDir ? "" : path.extname(name);
	const stem = isDir ? name : path.basename(name, ext);
	const m = stem.match(/ \((\d+)\)$/);
	const base = m ? stem.slice(0, m.index) : stem;
	for (let i = m ? Number(m[1]) + 1 : 1; ; i++) {
		const candidate = path.join(dir, `${base} (${i})${ext}`);
		try { await fs.lstat(candidate); }
		catch (e) { if (e.code === "ENOENT") return candidate; throw e; }
	}
}

async function availPath(dir, name, isDir = false) {
	const target = path.join(dir, name);
	try { await fs.lstat(target); return uniquePath(dir, name, isDir); }
	catch (e) { if (e.code === "ENOENT") return target; throw e; }
}

function validName(name) {
	return typeof name === "string" && name.trim() !== "" && name !== "." && name !== ".." && !/[\/\\\0]/.test(name) && path.basename(name) === name;
}

function hasCmd(cmd) {
	try { execSync(process.platform === "win32" ? `where ${cmd}` : `command -v ${cmd}`, { stdio: "ignore" }); return true; }
	catch { return false; }
}

const TERMINALS = [
	["wt", "Windows Terminal"],
	["pwsh", "PowerShell"],
	["powershell", "Windows PowerShell"],
	["cmd", "Command Prompt"],
	["kitty", "Kitty"],
	["ghostty", "Ghostty"],
	["alacritty", "Alacritty"],
	["wezterm", "WezTerm"],
	["foot", "Foot"],
	["rio", "Rio"],
	["warp-terminal", "Warp"],
	["ptyxis", "Ptyxis"],
	["gnome-terminal", "GNOME Terminal"],
	["konsole", "Konsole"],
	["xfce4-terminal", "Xfce Terminal"],
	["tilix", "Tilix"],
	["terminator", "Terminator"],
	["mate-terminal", "MATE Terminal"],
	["lxterminal", "LXTerminal"],
	["qterminal", "QTerminal"],
	["sakura", "Sakura"],
	["urxvt", "rxvt-unicode"],
	["rxvt-unicode", "rxvt-unicode"],
	["st", "st"],
	["xterm", "XTerm"],
	["xdg-terminal-exec", "System Default (xdg-terminal-exec)"],
];

function terminalArgs(term, dir, command = []) {
	const name = path.basename(term).toLowerCase().replace(/\.exe$/, "");
	if (name === "wt") return ["-d", dir, ...command];
	if (name === "pwsh" || name === "powershell") return ["-NoExit", "-WorkingDirectory", dir, ...(command.length ? ["-Command", command.join(" ")] : [])];
	if (name === "cmd") return ["/K", "cd", "/d", dir, ...(command.length ? ["&&", ...command] : [])];
	if (name === "kitty") return ["--directory", dir, ...command];
	if (name === "konsole") return ["--workdir", dir, ...(command.length ? ["-e", ...command] : [])];
	if (name === "wezterm") return ["start", "--cwd", dir, ...(command.length ? ["--", ...command] : [])];
	if (["ghostty", "gnome-terminal", "xfce4-terminal", "terminator", "mate-terminal", "lxterminal"].includes(name)) {
		return [`--working-directory=${dir}`, ...(command.length ? ["-e", ...command] : [])];
	}
	if (name === "ptyxis") return ["--new-window", "--working-directory", dir, ...(command.length ? ["-x", ...command] : [])];
	if (["alacritty", "foot", "tilix"].includes(name)) return ["--working-directory", dir, ...(command.length ? ["-e", ...command] : [])];
	if (name === "qterminal") return ["-w", dir, ...(command.length ? ["-e", ...command] : [])];
	if (name === "sakura") return ["-d", dir, ...(command.length ? ["-e", ...command] : [])];
	if (name === "rio") return ["--working-dir", dir, ...(command.length ? ["-e", ...command] : [])];
	if (["urxvt", "rxvt-unicode"].includes(name)) return ["-cd", dir, ...(command.length ? ["-e", ...command] : [])];
	return command.length ? ["-e", ...command] : [];
}

function listTerminals(order = []) {
	const out = [];
	const seen = new Set();
	for (const id of order) {
		if (id && hasCmd(id) && !seen.has(id)) {
			seen.add(id);
			const match = TERMINALS.find(([b]) => b === id);
			out.push({ id, name: match ? match[1] : id, bin: id });
		}
	}
	for (const [bin, name] of TERMINALS) {
		if (hasCmd(bin) && !seen.has(bin)) {
			seen.add(bin);
			out.push({ id: bin, name, bin });
		}
	}
	if (process.env.TERMINAL && hasCmd(process.env.TERMINAL) && !seen.has(process.env.TERMINAL)) {
		out.push({ id: process.env.TERMINAL, name: process.env.TERMINAL, bin: process.env.TERMINAL });
	}
	return out;
}

function terminal(preferred = "", order = []) {
	const p = process.platform;
	if (p === "win32") return hasCmd("wt") ? "wt" : hasCmd("pwsh") ? "pwsh" : process.env.ComSpec || "cmd.exe";
	if (p === "darwin") return process.env.TERM_PROGRAM || "Terminal.app";
	if (preferred && hasCmd(preferred)) return preferred;
	const list = listTerminals(order);
	if (list.length) return list[0].bin;
	if (process.env.TERMINAL && hasCmd(process.env.TERMINAL)) return process.env.TERMINAL;
	try {
		const gnome = execSync("gsettings get org.gnome.desktop.default-applications.terminal exec", { encoding: "utf8", stdio: ["ignore", "pipe", "ignore"] }).trim().replace(/^'|'$/g, "");
		if (gnome && hasCmd(gnome)) return gnome;
	} catch { }
	return hasCmd("x-terminal-emulator") ? "x-terminal-emulator" : null;
}

async function readDefaults() {
	return JSON.parse(await fs.readFile(DEFAULTS, "utf8"));
}

const joinAny = (dir, name) => (isRemote(dir) ? `${dir.replace(/\/+$/, "")}/${name}` : path.join(dir, name));

async function statAny(target) {
	if (isMtpPath(target)) return statMtp(target);
	if (isAdbPath(target)) return statAdb(target);
	const st = await fs.lstat(target).catch((e) => { if (e.code !== "ENOENT") throw e; return null; });
	return st ? { isDirectory: st.isDirectory(), isFile: st.isFile(), size: st.size } : null;
}

async function uniqueAny(dir, name, isDir = false) {
	if (isAdbPath(dir)) return joinAny(dir, await uniqueAdbName(dir, name, isDir));
	if (isMtpPath(dir)) return joinAny(dir, await uniqueMtpName(dir, name, isDir));
	return uniquePath(dir, name, isDir);
}

async function availAny(dir, name, isDir = false) {
	const target = joinAny(dir, name);
	const ex = await statAny(target);
	return ex ? uniqueAny(dir, name, isDir) : target;
}

async function rmAny(target) {
	if (isRemote(target)) return deleteRemote(target);
	return fs.rm(target, { recursive: true, force: true });
}

async function measureAny(src, totals, gate = null) {
	if (isMtpPath(src)) return measureMtp(src, totals, () => wait(gate));
	if (isAdbPath(src)) return measureAdb(src, totals, () => wait(gate));
	return measure(src, totals, gate);
}

async function copyAny(src, dst, state, report, overwrite = false, gate = null) {
	const srcRem = isRemote(src);
	const dstRem = isRemote(dst);
	if (!srcRem && !dstRem) return copyItem(src, dst, state, report, overwrite, gate);

	await wait(gate);
	const st = await statAny(src);
	if (!st) throw new Error(`ENOENT: no such file or directory, stat '${src}'`);
	const baseBytes = state.bytesTransferred;
	const done = () => { state.completedItems++; report({ ...state }); };

	if (st.isDirectory) {
		if (dstRem) {
			const ex = await statAny(dst);
			if (!ex) await mkdirRemote(path.dirname(dst), path.basename(dst));
		} else {
			await fs.mkdir(dst, { recursive: true });
		}
		const children = srcRem ? await listRemote(src) : (await fs.readdir(src)).map((name) => ({ name, path: path.join(src, name) }));
		for (const child of children) {
			await copyAny(child.path, joinAny(dst, child.name), state, report, overwrite, gate);
		}
		return done();
	}

	const ac = new AbortController();
	if (gate) gate.abort = ac;
	try {
		const onProgress = (sent) => {
			state.bytesTransferred = baseBytes + sent;
			report({ ...state });
		};
		if (srcRem && !dstRem) {
			const localTmp = await fetchRemote(src, { onProgress, signal: ac.signal });
			if (overwrite) await fs.rm(dst, { recursive: true, force: true });
			await fs.mkdir(path.dirname(dst), { recursive: true });
			await fs.copyFile(localTmp, dst);
			state.bytesTransferred = baseBytes + st.size;
			return done();
		}
		if (!srcRem && dstRem) {
			if (overwrite && (await statAny(dst))) await deleteRemote(dst);
			await sendRemote(src, dst, { onProgress, signal: ac.signal });
			state.bytesTransferred = baseBytes + st.size;
			return done();
		}
		const cached = await cachedRemote(src, st);
		const localTmp = cached || (await fetchRemote(src, {
			signal: ac.signal,
			onProgress: (sent) => { state.bytesTransferred = baseBytes + Math.floor(sent / 2); report({ ...state }); },
		}));
		if (overwrite && (await statAny(dst))) await deleteRemote(dst);
		await sendRemote(localTmp, dst, {
			signal: ac.signal,
			onProgress: (sent) => {
				const offset = cached ? 0 : Math.floor(st.size / 2);
				state.bytesTransferred = baseBytes + (cached ? sent : offset + Math.floor(sent / 2));
				report({ ...state });
			},
		});
		state.bytesTransferred = baseBytes + st.size;
		return done();
	} finally {
		if (gate?.abort === ac) gate.abort = null;
	}
}

function tokenize(cmd) {
	return [...cmd.matchAll(/"([^"]*)"|'([^']*)'|(\S+)/g)].map((m) => m[1] ?? m[2] ?? m[3]);
}

const spawnDetached = (bin, args, opts = {}) => {
	const child = spawn(bin, args, { stdio: "ignore", detached: true, ...opts });
	child.unref();
	return child;
};

function spawnApplication(bin, args, opts = {}) {
	return new Promise((resolve, reject) => {
		const child = spawn(bin, args, { stdio: "ignore", detached: true, ...opts });
		child.once("error", reject);
		child.once("spawn", () => { child.unref(); resolve(); });
	});
}

async function desktopApps(dirs, ext, filterMime = null) {
	const out = [];
	const seen = new Set();
	for (const dir of dirs) {
		for (const entry of await fs.readdir(dir).catch(() => [])) {
			if (!entry.endsWith(ext)) continue;
			const full = path.join(dir, entry);
			if (ext === ".app") {
				const name = entry.replace(/\.app$/, "");
				if (!seen.has(name)) { seen.add(name); out.push({ id: full, name, command: full }); }
				continue;
			}
			const txt = await fs.readFile(full, "utf8").catch(() => "");
			if (/^NoDisplay=true$/m.test(txt)) continue;
			if (filterMime && !txt.includes(filterMime)) continue;
			const name = txt.match(/^Name=(.+)$/m)?.[1]?.trim();
			const execCmd = txt.match(/^Exec=(.+)$/m)?.[1];
			if (name && execCmd && !seen.has(name)) {
				seen.add(name);
				out.push({ id: entry, name, command: execCmd.replace(/%[fFuUdDnNickvm]/g, "").trim() });
			}
		}
	}
	return out;
}