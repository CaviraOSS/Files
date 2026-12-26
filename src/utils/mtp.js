import crypto from 'node:crypto';
import fs from 'node:fs/promises';
import os from 'node:os';
import path from 'node:path';
import { execFile, spawn } from 'node:child_process';
import { promisify } from 'node:util';
import { fmtShort, sha256 } from './shared.js';

const exec = promisify(execFile);
const LINUX = process.platform === 'linux';
const KMTP_DEST = 'org.kde.kmtpd5';
const KMTP_ROOT = '/modules/kmtpd';
const SUFFIXES = ['B', 'K', 'M', 'G', 'T', 'P'];
const CACHE_ROOT = path.join(os.tmpdir(), 'files-mtp_cache');
const BUS_OPTS = { timeout: 2500, maxBuffer: 16 * 1024 * 1024 };

// Tracks successful MTP -> /tmp transfers so subsequent opens/copies/moves reuse /tmp.
const tempCache = new Map();

function fmt(val) {
	return fmtShort(val);
}

const norm = (val) => {
	const clean = String(val || '').replace(/\/+/g, '/');
	return clean.length > 1 && clean.endsWith('/') ? clean.slice(0, -1) : clean;
};

const gvfsRoot = () => {
	const uid = typeof process.getuid === 'function' ? process.getuid() : 1000;
	return path.join(process.env.XDG_RUNTIME_DIR || `/run/user/${uid}`, 'gvfs');
};

const hostKey = (uri) => {
	try {
		return decodeURIComponent(uri.replace(/^mtp:\/\//i, '').replace(/\/+$/, '')).toLowerCase();
	} catch {
		return uri.replace(/^mtp:\/\//i, '').replace(/\/+$/, '').toLowerCase();
	}
};

export const isMtpPath = (val) => typeof val === 'string' && /^\/mtp(?:\/|$)/.test(val);

export function parseMtpPath(val) {
	if (!isMtpPath(val)) return null;
	const parts = val.slice('/mtp'.length).split('/').filter(Boolean);
	if (!parts.length) return { deviceId: null, storage: null, relPath: '/', parts: [] };
	const [deviceId, storage = null, ...rest] = parts;
	return { deviceId, storage, relPath: rest.length ? `/${rest.join('/')}` : '/', parts: rest };
}

async function busCall(objPath, iface, method, args = []) {
	const { stdout } = await exec('busctl', ['--user', '--timeout=2', '--json=short', 'call', KMTP_DEST, objPath, iface, method, ...args], BUS_OPTS);
	return stdout.trim() ? JSON.parse(stdout) : null;
}

async function busProp(objPath, iface, prop) {
	const { stdout } = await exec('busctl', ['--user', '--timeout=2', '--json=short', 'get-property', KMTP_DEST, objPath, iface, prop], BUS_OPTS);
	return stdout.trim() ? JSON.parse(stdout)?.data ?? null : null;
}

async function listKmtpDevices() {
	try {
		const res = await busCall(KMTP_ROOT, 'org.kde.kmtp.Daemon', 'listDevices');
		const devPaths = Array.isArray(res?.data?.[0]) ? res.data[0] : [];
		if (!devPaths.length) return [];

		return await Promise.all(devPaths.map(async (objPath) => {
			const id = path.basename(objPath);
			const virtualPath = `/mtp/${id}`;
			const [friendly, udi, storagesRes] = await Promise.all([
				busProp(objPath, 'org.kde.kmtp.Device', 'friendlyName').catch(() => null),
				busProp(objPath, 'org.kde.kmtp.Device', 'udi').catch(() => null),
				busCall(objPath, 'org.kde.kmtp.Device', 'listStorages').catch(() => null),
			]);
			const stPaths = Array.isArray(storagesRes?.data?.[0]) ? storagesRes.data[0] : [];
			const storages = await Promise.all(stPaths.map(async (stPath) => {
				const [desc, maxRaw, freeRaw] = await Promise.all([
					busProp(stPath, 'org.kde.kmtp.Storage', 'description').catch(() => null),
					busProp(stPath, 'org.kde.kmtp.Storage', 'maxCapacity').catch(() => 0),
					busProp(stPath, 'org.kde.kmtp.Storage', 'freeSpaceInBytes').catch(() => 0),
				]);
				const name = String(desc || path.basename(stPath)).trim();
				const max = Number(maxRaw) || 0;
				const free = Number(freeRaw) || 0;
				const used = Math.max(0, max - free);
				return {
					id: stPath,
					name,
					path: `${virtualPath}/${name}`,
					sizeBytes: max,
					availBytes: free,
					usedBytes: used,
					size: max > 0 ? fmt(max) : null,
					avail: max > 0 ? fmt(free) : null,
					used: max > 0 ? fmt(used) : null,
					usePercent: max > 0 ? `${Math.round((used / max) * 100)}%` : null,
				};
			}));

			const display = friendly?.trim() || `MTP Device (${id})`;
			return {
				id,
				uri: `kmtp://${objPath}`,
				name: display,
				display,
				path: virtualPath,
				isMounted: true,
				canMount: false,
				canUnmount: false,
				backend: 'kmtpd',
				deviceNode: udi ? path.basename(udi) : null,
				usbPath: udi ? path.basename(udi) : null,
				vendor: null,
				model: friendly?.trim() || null,
				serial: null,
				objPath,
				storages,
			};
		}));
	} catch (err) {
		if (err.code !== 'ENOENT' && !/ServiceUnknown|was not provided|not found/i.test(err.stderr || err.message || '')) {
			console.error('kmtpd mtp error:', err.message);
		}
		return [];
	}
}

async function resolveKmtpTarget(mtpPath) {
	const parsed = parseMtpPath(norm(mtpPath));
	if (!parsed?.deviceId) return { parsed, device: null, storage: null };
	const list = await listKmtpDevices();
	const device = list.find((d) => d.id === parsed.deviceId);
	if (!device) throw Object.assign(new Error(`MTP device not found: ${parsed.deviceId}`), { code: 'ENOENT' });
	if (!parsed.storage) return { parsed, device, storage: null };
	const storage = device.storages.find((s) => s.name === parsed.storage);
	if (!storage) throw Object.assign(new Error(`MTP storage not found: ${parsed.storage}`), { code: 'ENOENT' });
	return { parsed, device, storage };
}

export async function statMtp(mtpPath) {
	const clean = norm(mtpPath);
	const parsed = parseMtpPath(clean);
	if (!parsed) return null;
	if (!parsed.deviceId) return { name: 'mtp:', path: '/mtp', isDirectory: true, isFile: false, size: 0, mtime: null };

	let device, storage;
	try {
		({ device, storage } = await resolveKmtpTarget(clean));
	} catch {
		return null;
	}
	if (!storage) return { name: device.display, path: device.path, isDirectory: true, isFile: false, size: 0, mtime: null };
	if (parsed.relPath === '/') return { name: storage.name, path: storage.path, isDirectory: true, isFile: false, size: 0, mtime: null };

	try {
		const res = await busCall(storage.id, 'org.kde.kmtp.Storage', 'getFileMetadata', ['s', parsed.relPath]);
		const entry = res?.data?.[0];
		if (!Array.isArray(entry) || !entry[3]) return null;
		const [itemId, , , name, size, mtime, mime] = entry;
		const isDir = mime === 'inode/directory';
		return {
			id: Number(itemId) || null,
			name,
			path: clean,
			storage,
			relPath: parsed.relPath,
			isDirectory: isDir,
			isFile: !isDir,
			size: isDir ? 0 : Number(size) || 0,
			mtime: mtime ? Number(mtime) * 1000 : null,
			mime: mime || null,
		};
	} catch {
		return null;
	}
}

export async function listMtpDir(mtpPath) {
	const clean = norm(mtpPath);
	const { parsed, device, storage } = await resolveKmtpTarget(clean);
	if (!parsed.deviceId) {
		const devices = await listKmtpDevices();
		return devices.map((d) => ({
			name: d.display, path: d.path, isDirectory: true, isFile: false, isSymbolicLink: false,
			size: 0, extension: '', isHidden: false, createdAt: null, modifiedAt: null, accessedAt: null,
			permissions: null, uid: null, gid: null, inode: null,
		}));
	}
	if (!storage) {
		return device.storages.map((s) => ({
			name: s.name, path: s.path, isDirectory: true, isFile: false, isSymbolicLink: false,
			size: 0, extension: '', isHidden: false, createdAt: null, modifiedAt: null, accessedAt: null,
			permissions: null, uid: null, gid: null, inode: null,
		}));
	}

	const res = await busCall(storage.id, 'org.kde.kmtp.Storage', 'getFilesAndFolders', ['s', parsed.relPath]);
	const rows = Array.isArray(res?.data?.[0]) ? res.data[0] : [];
	const base = parsed.relPath === '/' ? storage.path : `${storage.path}${parsed.relPath}`;
	return rows.map(([itemId, _parentId, _storageId, name, size, mtime, mime]) => {
		const isDir = mime === 'inode/directory';
		const date = mtime ? new Date(Number(mtime) * 1000) : null;
		return {
			name,
			path: `${base}/${name}`,
			isDirectory: isDir,
			isFile: !isDir,
			isSymbolicLink: false,
			size: isDir ? 0 : Number(size) || 0,
			extension: isDir ? '' : path.extname(name).toLowerCase(),
			...(mime && !isDir ? { mime } : {}),
			isHidden: name.startsWith('.'),
			createdAt: date,
			modifiedAt: date,
			accessedAt: date,
			permissions: null,
			uid: null,
			gid: null,
			inode: Number(itemId) || null,
		};
	});
}

export async function summarizeMtp(mtpPath) {
	const st = await statMtp(mtpPath);
	if (!st) throw Object.assign(new Error(`ENOENT: no such file or directory, stat '${mtpPath}'`), { code: 'ENOENT' });
	if (!st.isDirectory) return { path: mtpPath, contents: 0, isDirectory: false };

	let contents = 0;
	const stack = [norm(mtpPath)];
	while (stack.length) {
		const cur = stack.pop();
		const rows = await listMtpDir(cur).catch(() => []);
		contents += rows.length;
		for (const row of rows) if (row.isDirectory) stack.push(row.path);
	}
	return { path: mtpPath, contents, isDirectory: true };
}

export async function measureMtp(mtpPath, totals, onCheck = null) {
	if (onCheck) await onCheck();
	const st = await statMtp(mtpPath);
	if (!st) throw Object.assign(new Error(`ENOENT: no such file or directory, stat '${mtpPath}'`), { code: 'ENOENT' });
	totals.totalItems++;
	if (!st.isDirectory) {
		totals.totalBytes += st.size || 0;
		return;
	}
	const rows = await listMtpDir(mtpPath);
	for (const row of rows) await measureMtp(row.path, totals, onCheck);
}

export async function uniqueMtpName(dir, name, isDir = false) {
	const ext = isDir ? '' : path.extname(name);
	const stem = isDir ? name : path.basename(name, ext);
	const m = stem.match(/ \((\d+)\)$/);
	const base = m ? stem.slice(0, m.index) : stem;
	const existing = new Set((await listMtpDir(dir)).map((e) => e.name));
	for (let i = m ? Number(m[1]) + 1 : 1; ; i++) {
		const candidate = `${base} (${i})${ext}`;
		if (!existing.has(candidate)) return candidate;
	}
}

export async function getCachedMtpFile(mtpPath, knownMeta = null) {
	const clean = norm(mtpPath);
	const mem = tempCache.get(clean);
	if (mem) {
		const st = await fs.stat(mem.tmpPath).catch(() => null);
		if (st?.isFile() && st.size === mem.size && (!knownMeta || (st.size === knownMeta.size && mem.mtime === knownMeta.mtime))) {
			return mem.tmpPath;
		}
		if (!st) tempCache.delete(clean);
	}
	if (knownMeta) {
		const dest = cacheFilePath(knownMeta.storage.id, knownMeta.relPath, knownMeta.size, knownMeta.mtime, knownMeta.name);
		const st = await fs.stat(dest).catch(() => null);
		if (st?.isFile() && st.size === knownMeta.size) {
			tempCache.set(clean, { tmpPath: dest, size: knownMeta.size, mtime: knownMeta.mtime });
			return dest;
		}
	}
	return null;
}

export function rememberMtpFile(mtpPath, tmpPath, size, mtime = null) {
	tempCache.set(norm(mtpPath), { tmpPath, size: Number(size) || 0, mtime });
}

export function invalidateMtpCache(mtpPath) {
	const clean = norm(mtpPath);
	tempCache.delete(clean);
	for (const key of tempCache.keys()) {
		if (key.startsWith(`${clean}/`)) tempCache.delete(key);
	}
}

const cacheFilePath = (storageId, relPath, size, mtime, name) => {
	const key = sha256(`${storageId}|${relPath}|${size}|${mtime}`, 20);
	return path.join(CACHE_ROOT, key, path.basename(name || relPath));
};

const PY_FETCH = `
import json, os, sys
from gi.repository import Gio, GLib
storage_path, rel_path, dest = sys.argv[1], sys.argv[2], sys.argv[3]
bus = Gio.bus_get_sync(Gio.BusType.SESSION, None)
loop = GLib.MainLoop()
state = {"rc": None, "err": None}

def on_progress(_conn, _sender, _path, _iface, _sig, params):
    sent, total = params.unpack()
    print(json.dumps({"sent": sent, "total": total}), flush=True)

sub = bus.signal_subscribe(
    "org.kde.kmtpd5", "org.kde.kmtp.Storage", "copyProgress", storage_path,
    None, Gio.DBusSignalFlags.NONE, on_progress
)
fd = os.open(dest, os.O_WRONLY | os.O_CREAT | os.O_TRUNC, 0o600)
try:
    fd_list = Gio.UnixFDList.new_from_array([fd])
    def on_done(proxy, res):
        try:
            out, _ = bus.call_with_unix_fd_list_finish(res)
            state["rc"] = out.unpack()[0]
        except Exception as e:
            state["err"] = str(e)
        finally:
            loop.quit()
    bus.call_with_unix_fd_list(
        "org.kde.kmtpd5", storage_path, "org.kde.kmtp.Storage",
        "getFileToFileDescriptor", GLib.Variant("(hs)", (0, rel_path)),
        GLib.VariantType("(i)"), Gio.DBusCallFlags.NONE, -1, fd_list, None, on_done
    )
    loop.run()
finally:
    bus.signal_unsubscribe(sub)
    os.close(fd)
if state["err"]:
    raise SystemExit(state["err"])
if state["rc"] != 0:
    raise SystemExit(f"MTP transfer failed (code {state['rc']})")
`;

const PY_SEND = `
import json, os, sys
from gi.repository import Gio, GLib
storage_path, rel_path, src = sys.argv[1], sys.argv[2], sys.argv[3]
bus = Gio.bus_get_sync(Gio.BusType.SESSION, None)
loop = GLib.MainLoop()
state = {"rc": None, "err": None}

def on_progress(_conn, _sender, _path, _iface, _sig, params):
    sent, total = params.unpack()
    print(json.dumps({"sent": sent, "total": total}), flush=True)

sub = bus.signal_subscribe(
    "org.kde.kmtpd5", "org.kde.kmtp.Storage", "copyProgress", storage_path,
    None, Gio.DBusSignalFlags.NONE, on_progress
)
fd = os.open(src, os.O_RDONLY)
try:
    fd_list = Gio.UnixFDList.new_from_array([fd])
    def on_done(proxy, res):
        try:
            out, _ = bus.call_with_unix_fd_list_finish(res)
            state["rc"] = out.unpack()[0]
        except Exception as e:
            state["err"] = str(e)
        finally:
            loop.quit()
    bus.call_with_unix_fd_list(
        "org.kde.kmtpd5", storage_path, "org.kde.kmtp.Storage",
        "sendFileFromFileDescriptor", GLib.Variant("(hs)", (0, rel_path)),
        GLib.VariantType("(i)"), Gio.DBusCallFlags.NONE, -1, fd_list, None, on_done
    )
    loop.run()
finally:
    bus.signal_unsubscribe(sub)
    os.close(fd)
if state["err"]:
    raise SystemExit(state["err"])
if state["rc"] != 0:
    raise SystemExit(f"MTP upload failed (code {state['rc']})")
`;

function runPyTransfer(script, args, { onProgress, signal, pollPath = null, total = 0 } = {}) {
	return new Promise((resolve, reject) => {
		const child = spawn('python3', ['-c', script, ...args], { stdio: ['ignore', 'pipe', 'pipe'] });
		let buf = '';
		let stderr = '';
		let sawSignalProgress = false;
		let aborted = false;

		const onAbort = () => {
			aborted = true;
			child.kill('SIGTERM');
		};
		signal?.addEventListener('abort', onAbort, { once: true });

		const poller = pollPath && onProgress ? setInterval(async () => {
			if (sawSignalProgress) return;
			const st = await fs.stat(pollPath).catch(() => null);
			if (st) onProgress(st.size, total);
		}, 120) : null;
		poller?.unref?.();

		child.stdout.setEncoding('utf8');
		child.stdout.on('data', (chunk) => {
			buf += chunk;
			let idx;
			while ((idx = buf.indexOf('\n')) !== -1) {
				const line = buf.slice(0, idx).trim();
				buf = buf.slice(idx + 1);
				if (!line) continue;
				try {
					const msg = JSON.parse(line);
					if (Number.isFinite(msg.sent)) {
						sawSignalProgress = true;
						onProgress?.(msg.sent, msg.total || total);
					}
				} catch {}
			}
		});
		child.stderr.setEncoding('utf8');
		child.stderr.on('data', (chunk) => { stderr += chunk; });

		const cleanup = () => {
			clearInterval(poller);
			signal?.removeEventListener('abort', onAbort);
		};
		child.on('error', (err) => { cleanup(); reject(err); });
		child.on('close', (code) => {
			cleanup();
			if (aborted) return reject(Object.assign(new Error('Operation cancelled'), { code: 'OPERATION_CANCELLED' }));
			if (code !== 0) return reject(new Error(stderr.trim() || `MTP transfer failed (exit ${code})`));
			resolve();
		});
	});
}

export async function fetchMtpFile(mtpPath, { onProgress, signal } = {}) {
	const clean = norm(mtpPath);
	const st = await statMtp(clean);
	if (!st) throw Object.assign(new Error(`MTP file not found: ${clean}`), { code: 'ENOENT' });
	if (st.isDirectory) throw new Error('Cannot read an MTP folder as a file');

	const cached = await getCachedMtpFile(clean, st);
	if (cached) {
		onProgress?.(st.size, st.size);
		return cached;
	}

	const dest = cacheFilePath(st.storage.id, st.relPath, st.size, st.mtime, st.name);
	await fs.mkdir(path.dirname(dest), { recursive: true });
	const part = `${dest}.${process.pid}.${Date.now()}.part`;
	try {
		await runPyTransfer(PY_FETCH, [st.storage.id, st.relPath, part], { onProgress, signal, pollPath: part, total: st.size });
		await fs.rename(part, dest);
		rememberMtpFile(clean, dest, st.size, st.mtime);
		onProgress?.(st.size, st.size);
		return dest;
	} catch (err) {
		await fs.rm(part, { force: true }).catch(() => {});
		throw err;
	}
}

export async function sendMtpFile(localPath, destMtpPath, { onProgress, signal } = {}) {
	const clean = norm(destMtpPath);
	const st = await fs.stat(localPath);
	if (!st.isFile()) throw new Error('Source is not a regular file');
	const { parsed, storage } = await resolveKmtpTarget(clean);
	if (!storage || parsed.relPath === '/') throw new Error('Invalid MTP destination file path');

	invalidateMtpCache(clean);
	await runPyTransfer(PY_SEND, [storage.id, parsed.relPath, localPath], { onProgress, signal, total: st.size });
	onProgress?.(st.size, st.size);
}

export async function mkdirMtp(parentPath, name) {
	const clean = norm(parentPath);
	const { parsed, storage } = await resolveKmtpTarget(clean);
	if (!storage) throw new Error('Cannot create folder at MTP device root');
	const target = parsed.relPath === '/' ? `/${name}` : `${parsed.relPath}/${name}`;
	const res = await busCall(storage.id, 'org.kde.kmtp.Storage', 'createFolder', ['s', target]);
	const rc = res?.data?.[0] ?? 0;
	if (rc !== 0) throw new Error(`Failed to create folder on MTP device (code ${rc})`);
}

export async function newFileMtp(parentPath, name) {
	const tmp = path.join(os.tmpdir(), `files-mtp_empty-${process.pid}-${Date.now()}`);
	await fs.writeFile(tmp, '');
	try {
		await sendMtpFile(tmp, `${norm(parentPath)}/${name}`);
	} finally {
		await fs.rm(tmp, { force: true }).catch(() => {});
	}
}

export async function trashMtpDevice(mtpPath) {
	const clean = norm(mtpPath);
	const { parsed, storage } = await resolveKmtpTarget(clean);
	if (!storage || parsed.relPath === '/') throw new Error('Cannot trash an MTP storage root');
	if (parsed.relPath === '/.Trash' || parsed.relPath.startsWith('/.Trash/')) return deleteMtp(clean);
	const trashRoot = `${storage.path}/.Trash`;
	if (!(await statMtp(trashRoot))) await mkdirMtp(storage.path, '.Trash');
	const st = await statMtp(clean);
	const base = path.basename(clean);
	const expiry = Math.floor(Date.now() / 1000) + 30 * 86400;
	const trashedBase = base.startsWith('.trashed-') ? base : `.trashed-${expiry}-${base}`;
	const dstName = await uniqueMtpName(trashRoot, trashedBase, Boolean(st?.isDirectory));
	const dst = `${trashRoot}/${dstName}`;
	const moveRec = async (src, target) => {
		const info = await statMtp(src);
		if (!info) throw new Error(`ENOENT: ${src}`);
		if (info.isDirectory) {
			if (!(await statMtp(target))) await mkdirMtp(path.dirname(target), path.basename(target));
			for (const row of await listMtpDir(src)) await moveRec(row.path, `${target}/${row.name}`);
		} else {
			const tmp = await fetchMtpFile(src);
			await sendMtpFile(tmp, target);
		}
	};
	await moveRec(clean, dst);
	await deleteMtp(clean);
}

export async function deleteMtp(mtpPath) {
	const clean = norm(mtpPath);
	const { parsed, storage } = await resolveKmtpTarget(clean);
	if (!storage || parsed.relPath === '/') throw new Error('Cannot delete an MTP storage root');
	const res = await busCall(storage.id, 'org.kde.kmtp.Storage', 'deleteObject', ['s', parsed.relPath]);
	const rc = res?.data?.[0] ?? 0;
	if (rc !== 0) throw new Error(`Failed to delete item on MTP device (code ${rc})`);
	invalidateMtpCache(clean);
}

export async function renameMtp(mtpPath, name) {
	const clean = norm(mtpPath);
	const { parsed, storage } = await resolveKmtpTarget(clean);
	if (!storage || parsed.relPath === '/') throw new Error('Cannot rename an MTP storage root');
	const res = await busCall(storage.id, 'org.kde.kmtp.Storage', 'setFileName', ['ss', parsed.relPath, name]);
	const rc = res?.data?.[0] ?? 0;
	if (rc !== 0) throw new Error(`Failed to rename item on MTP device (code ${rc})`);
	invalidateMtpCache(clean);
}

export function parseGioMounts(output, gvfsEntries = [], root = gvfsRoot()) {
	const blocks = [];
	let cur = null;

	for (const raw of String(output || '').split(/\r?\n/)) {
		const head = /^(Volume|Mount)\(\d+\):\s*(.+)$/.exec(raw);
		if (head) {
			if (cur) blocks.push(cur);
			const [, kind, rest] = head;
			const arrow = rest.split(/\s+->\s+/);
			cur = {
				kind: kind.toLowerCase(),
				name: arrow[0].trim(),
				uri: arrow[1]?.trim() || null,
				activation: null,
				defaultLoc: null,
				device: null,
				canMount: false,
				canUnmount: false,
			};
			continue;
		}
		if (!cur) continue;
		const line = raw.trim();
		let m;
		if ((m = /^activation_root=(.+)$/.exec(line))) cur.activation = m[1].trim();
		else if ((m = /^default_location=(.+)$/.exec(line))) cur.defaultLoc = m[1].trim();
		else if ((m = /^unix-device:\s*'([^']+)'/.exec(line))) cur.device = m[1].trim();
		else if ((m = /^can_mount=(\d)/.exec(line))) cur.canMount = m[1] === '1';
		else if ((m = /^can_unmount=(\d)/.exec(line))) cur.canUnmount = m[1] === '1';
	}
	if (cur) blocks.push(cur);

	const mounts = new Map();
	const devices = new Map();

	const findMountPath = (uri) => {
		if (!uri || !gvfsEntries.length) return null;
		const key = hostKey(uri);
		const hit = gvfsEntries.find((name) => {
			if (!name.startsWith('mtp:')) return false;
			const part = name.replace(/^mtp:(?:host=)?/i, '');
			try {
				return decodeURIComponent(part).toLowerCase() === key || part.toLowerCase() === key;
			} catch {
				return part.toLowerCase() === key;
			}
		});
		return hit ? path.join(root, hit) : null;
	};

	for (const b of blocks) {
		const uri = [b.uri, b.activation, b.defaultLoc].find((u) => u && /^mtp:\/\//i.test(u));
		if (!uri) continue;
		const key = hostKey(uri);
		if (b.kind === 'mount') mounts.set(key, { ...b, uri });
	}

	for (const b of blocks) {
		const uri = [b.activation, b.uri, b.defaultLoc].find((u) => u && /^mtp:\/\//i.test(u));
		if (!uri) continue;
		const key = hostKey(uri);
		if (devices.has(key)) continue;
		const mnt = mounts.get(key);
		const mountPath = findMountPath(mnt?.uri || uri);
		const isMounted = Boolean(mnt || mountPath);
		devices.set(key, {
			id: uri,
			uri,
			name: mnt?.name || b.name || 'MTP Device',
			display: mnt?.name || b.name || 'MTP Device',
			path: mountPath,
			isMounted,
			canMount: !isMounted && Boolean(b.canMount || b.activation || uri),
			canUnmount: isMounted && Boolean(mnt?.canUnmount ?? true),
			backend: 'gvfs',
			deviceNode: b.device || null,
			vendor: null,
			model: null,
			serial: null,
			storages: [],
		});
	}

	return [...devices.values()];
}

export function parseMtpDetect(output) {
	const text = String(output || '');
	if (!text.trim() || /No raw devices found/i.test(text)) return [];

	const sections = text.split(/(?=^USB low-level info:)/m).filter((s) => /Device info:|USB low-level info:/i.test(s));
	const list = [];
	for (let i = 0; i < sections.length; i++) {
		const sec = sections[i];
		const field = (re) => re.exec(sec)?.[1]?.trim() || null;
		const bus = field(/(?:Bus location|Bus number|busnum):[ \t]*(\d+)/i);
		const dev = field(/(?:Device number|devnum):[ \t]*(\d+)/i);
		const vendor = field(/Manufacturer:[ \t]*([^\r\n]+)/i);
		const model = field(/Model:[ \t]*([^\r\n]+)/i);
		const serial = field(/Serial number:[ \t]*([^\r\n]+)/i);
		const friendly = field(/Friendly name:[ \t]*([^\r\n]+)/i);
		const name = friendly || [vendor, model].filter(Boolean).join(' ') || `MTP Device ${i + 1}`;
		const node = bus && dev ? `/dev/bus/usb/${String(bus).padStart(3, '0')}/${String(dev).padStart(3, '0')}` : null;
		const id = `libmtp:${node || serial || i}`;

		const storages = [];
		const storageRe = /StorageID:\s*(0x[\da-f]+|\d+)([\s\S]*?)(?=StorageID:|OK\.|$)/gi;
		let sm;
		while ((sm = storageRe.exec(sec))) {
			const block = sm[2];
			const desc = /StorageDescription:[ \t]*([^\r\n]+)/i.exec(block)?.[1]?.trim() || 'Storage';
			const max = Number(/MaxCapacity:[ \t]*(\d+)/i.exec(block)?.[1] || 0);
			const free = Number(/FreeSpaceInBytes:[ \t]*(\d+)/i.exec(block)?.[1] || 0);
			const used = Math.max(0, max - free);
			storages.push({
				name: desc,
				path: null,
				sizeBytes: max,
				availBytes: free,
				usedBytes: used,
				size: fmt(max),
				avail: fmt(free),
				used: fmt(used),
				usePercent: max > 0 ? `${Math.round((used / max) * 100)}%` : null,
			});
		}

		list.push({
			id, uri: null, name, display: name, path: null,
			isMounted: false, canMount: false, canUnmount: false,
			backend: 'libmtp', deviceNode: node, vendor, model, serial, storages,
		});
	}
	return list;
}

async function readStorages(mountPath) {
	if (!mountPath) return [];
	try {
		const entries = await fs.readdir(mountPath, { withFileTypes: true });
		return await Promise.all(entries.filter((e) => e.isDirectory()).map(async (d) => {
			const full = path.join(mountPath, d.name);
			const st = await fs.statfs(full).catch(() => null);
			const max = st ? st.blocks * st.bsize : 0;
			const free = st ? st.bavail * st.bsize : 0;
			const used = Math.max(0, max - free);
			return {
				name: d.name, path: full, sizeBytes: max, availBytes: free, usedBytes: used,
				size: max > 0 ? fmt(max) : null, avail: max > 0 ? fmt(free) : null,
				used: max > 0 ? fmt(used) : null, usePercent: max > 0 ? `${Math.round((used / max) * 100)}%` : null,
			};
		}));
	} catch {
		return [];
	}
}

export async function listMtpDevices() {
	if (!LINUX) return [];
	const kmtp = await listKmtpDevices();
	if (kmtp.length) return kmtp;

	const root = gvfsRoot();
	try {
		const [{ stdout }, entries] = await Promise.all([
			exec('gio', ['mount', '-li'], { timeout: 3000, maxBuffer: 2097152 }),
			fs.readdir(root).catch(() => []),
		]);
		const gvfs = parseGioMounts(stdout, entries, root);
		if (gvfs.length) {
			await Promise.all(gvfs.map(async (dev) => {
				if (dev.path) dev.storages = await readStorages(dev.path);
			}));
			return gvfs;
		}
	} catch (err) {
		if (err.code !== 'ENOENT') console.error('gio mtp error:', err.message);
	}
	return [];
}

export async function mountMtp(uri) {
	if (!LINUX) throw new Error('MTP mounting is only supported on Linux');
	if (typeof uri !== 'string' || !/^mtp:\/\//i.test(uri) || /[\0-\x1f]/.test(uri)) throw new Error('Invalid MTP device URI');
	try {
		await exec('gio', ['mount', uri], { timeout: 15000 });
	} catch (err) {
		throw new Error(err.stderr?.trim() || err.message || 'Failed to mount MTP device');
	}
	const list = await listMtpDevices();
	const key = hostKey(uri);
	return { device: list.find((d) => d.uri && hostKey(d.uri) === key) || null, mtp: list };
}

export async function unmountMtp(target) {
	if (!LINUX) throw new Error('MTP unmounting is only supported on Linux');
	if (typeof target !== 'string' || !target || /[\0-\x1f]/.test(target)) throw new Error('Invalid MTP device target');
	const root = path.resolve(gvfsRoot());
	const isUri = /^mtp:\/\//i.test(target);
	const isGvfsPath = !isUri && path.resolve(target).startsWith(`${root}${path.sep}`);
	if (!isUri && !isGvfsPath) throw new Error('Target is not an MTP device');
	try {
		await exec('gio', ['mount', '-u', target], { timeout: 10000 });
	} catch (err) {
		throw new Error(err.stderr?.trim() || err.message || 'Failed to unmount MTP device');
	}
	return { mtp: await listMtpDevices() };
}
