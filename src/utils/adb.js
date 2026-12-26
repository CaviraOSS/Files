import fs from 'node:fs/promises';
import os from 'node:os';
import path from 'node:path';
import { execFile, spawn } from 'node:child_process';
import { promisify } from 'node:util';
import { fmtShort, sha256 } from './shared.js';

const exec = promisify(execFile);
const LINUX = process.platform === 'linux';
const CACHE = path.join(os.tmpdir(), 'files-adb_cache');
const LS_RE = /^([ldrwxstSTcbps-]{10})\+?\s+\d+\s+\S+\s+\S+\s+(\d+)\s+(\d{4}-\d{2}-\d{2}\s+\d{2}:\d{2}(?::\d{2})?(?:\.\d+)?(?:\s+[+-]\d{4})?)\s+(.+)$/;
const LS_ALT_RE = /^([ldrwxstSTcbps-]{10})\+?\s+\d+\s+\S+\s+\S+\s+(\d+)\s+([A-Za-z]{3}\s+\d+\s+[\d:]+)\s+(.+)$/;

let devCache = { at: 0, list: [] };

export function isAdbPath(val) {
	return typeof val === 'string' && /^\/adb(?:\/|$)/.test(val);
}

function norm(val) {
	const clean = String(val || '').replace(/\/+/g, '/');
	return clean.length > 1 && clean.endsWith('/') ? clean.slice(0, -1) : clean;
}

function quote(val) {
	return `'${String(val).replaceAll("'", "'\\''")}'`;
}

function cachePath(raw) {
	return path.join(CACHE, sha256(norm(raw)));
}

function joinRemote(base, rel) {
	const b = String(base || '').replace(/\/+$/, '');
	const r = String(rel || '').replace(/^\/+|\/+$/g, '');
	return r ? `${b}/${r}` : (b || '/');
}

function mapErr(err) {
	const text = (err.stderr || err.message || '').trim();
	const low = text.toLowerCase();
	if (low.includes('unauthorized')) return new Error('ADB device is unauthorized — unlock your device and allow USB debugging');
	if (low.includes('offline')) return new Error('ADB device is offline — reconnect the cable or toggle USB debugging');
	return new Error(text || 'ADB command failed');
}

async function run(args, timeout = 10000) {
	try {
		const { stdout } = await exec('adb', args, { timeout, maxBuffer: 16 * 1024 * 1024 });
		return stdout;
	} catch (err) {
		throw mapErr(err);
	}
}

async function shell(serial, cmd, timeout = 10000) {
	return run(['-s', serial, 'shell', cmd], timeout);
}

function parseDf(text) {
	const map = new Map();
	for (const line of String(text || '').split(/\r?\n/)) {
		const cols = line.trim().split(/\s+/);
		if (cols.length < 6 || cols[0] === 'Filesystem') continue;
		const mount = cols[cols.length - 1].replace(/\/+$/, '');
		map.set(mount, {
			total: (Number(cols[1]) || 0) * 1024,
			used: (Number(cols[2]) || 0) * 1024,
			free: (Number(cols[3]) || 0) * 1024,
		});
	}
	return map;
}

function probeStorages(lsText, dfText) {
	const df = parseDf(dfText);
	const intSt = df.get('/storage/emulated') || df.get('/storage/emulated/0') || df.get('/sdcard') || { total: 0, used: 0, free: 0 };
	const out = [{ name: 'Internal storage', remote: '/storage/emulated/0', ...intSt }];
	const extras = [];
	for (const raw of String(lsText || '').split(/\r?\n/)) {
		const entry = raw.trim().replace(/\/+$/, '');
		if (!entry || entry === 'emulated' || entry === 'self' || entry === 'enc_emulated' || entry.startsWith('.') || entry.includes('/')) continue;
		extras.push(entry);
	}
	const multi = extras.length > 1;
	for (const vol of extras) {
		const remote = `/storage/${vol}`;
		const st = df.get(remote) || { total: 0, used: 0, free: 0 };
		out.push({ name: multi ? `SD card (${vol})` : 'SD card', remote, ...st });
	}
	out.push({ name: 'root', remote: '/', total: 0, used: 0, free: 0 });
	return out;
}

async function readDevices(fresh = false) {
	if (!LINUX && process.platform !== 'win32' && process.platform !== 'darwin') return [];
	if (!fresh && Date.now() - devCache.at < 4000) return devCache.list;
	let out = '';
	try {
		out = await run(['devices', '-l'], 4000);
	} catch {
		devCache = { at: Date.now(), list: [] };
		return [];
	}
	const rows = [];
	for (const raw of out.split(/\r?\n/).slice(1)) {
		const line = raw.trim();
		if (!line || line.startsWith('*')) continue;
		const parts = line.split(/\s+/);
		const serial = parts[0];
		const state = parts[1];
		if (!serial || !state) continue;
		let model = '';
		let product = '';
		let usbPath = '';
		let transport = '';
		for (const tok of parts.slice(2)) {
			if (tok.startsWith('model:')) model = tok.slice(6).replaceAll('_', ' ');
			else if (tok.startsWith('product:')) product = tok.slice(8);
			else if (tok.startsWith('usb:')) usbPath = tok.slice(4);
			else if (tok.startsWith('transport_id:')) transport = tok.slice(13);
		}
		let manufacturer = '';
		let storages = [];
		const ready = state === 'device';
		if (ready) {
			try {
				const info = await shell(serial, 'ls -1 /storage 2>/dev/null; echo __SEP__; df -k /storage/emulated/0 /storage/* 2>/dev/null; echo __SEP__; getprop ro.product.manufacturer; echo __SEP__; getprop ro.product.model', 3000);
				const [lsText = '', dfText = '', mfg = '', mdl = ''] = info.split('__SEP__');
				manufacturer = mfg.trim();
				if (mdl.trim()) model = mdl.trim();
				storages = probeStorages(lsText, dfText);
			} catch {
				storages = [{ name: 'Internal storage', remote: '/sdcard', total: 0, used: 0, free: 0 }];
			}
		}
		const total = storages.reduce((s, x) => s + x.total, 0);
		const used = storages.reduce((s, x) => s + x.used, 0);
		const free = storages.reduce((s, x) => s + x.free, 0);
		const display = model || product || serial;
		rows.push({
			id: `adb:${serial}`,
			serial,
			usbPath,
			state,
			authorized: ready,
			display,
			name: display,
			model,
			product,
			manufacturer,
			transportId: transport,
			backend: 'adb',
			isMounted: ready,
			path: ready ? `/adb/${serial}` : null,
			sizeBytes: total,
			usedBytes: used,
			freeBytes: free,
			size: fmtShort(total),
			used: fmtShort(used),
			free: fmtShort(free),
			storages: storages.map((s) => ({
				name: s.name,
				remote: s.remote,
				path: `/adb/${serial}/${s.name}`,
				sizeBytes: s.total,
				usedBytes: s.used,
				freeBytes: s.free,
				size: fmtShort(s.total),
				used: fmtShort(s.used),
				free: fmtShort(s.free),
				usePercent: s.total > 0 ? `${Math.round((s.used / s.total) * 100)}%` : null,
			})),
		});
	}
	devCache = { at: Date.now(), list: rows };
	return rows;
}

export async function listAdbDevices() {
	return readDevices(true);
}

async function resolveAdb(raw) {
	if (!isAdbPath(raw)) throw new Error('Invalid ADB path');
	const parts = norm(raw).slice('/adb'.length).split('/').filter(Boolean);
	if (!parts.length) return { dev: null, storage: null, rel: '' };
	const [serial, storName = '', ...rest] = parts;
	const list = await readDevices(false);
	const dev = list.find((d) => d.serial === serial);
	if (!dev) throw Object.assign(new Error(`ENOENT: ADB device not found: ${serial}`), { code: 'ENOENT' });
	if (dev.state === 'unauthorized') throw new Error('ADB device is unauthorized — unlock your device and allow USB debugging');
	if (dev.state !== 'device') throw new Error(`ADB device is ${dev.state} (${dev.serial})`);
	if (!storName) return { dev, storage: null, rel: '' };
	const storage = dev.storages.find((s) => s.name === storName);
	if (!storage) throw Object.assign(new Error(`ENOENT: ADB storage not found: ${storName}`), { code: 'ENOENT' });
	return { dev, storage, rel: rest.join('/') };
}

function parseTime(raw) {
	const clean = String(raw || '').trim().split('.')[0].replace(' ', 'T');
	if (!/^\d{4}-\d{2}-\d{2}T/.test(clean)) return null;
	const dt = new Date(`${clean}Z`);
	return Number.isNaN(dt.getTime()) ? null : dt.toISOString();
}

export async function listAdbDir(raw) {
	const { dev, storage, rel } = await resolveAdb(raw);
	if (!dev) {
		const devs = await listAdbDevices();
		return devs.map((d) => ({
			name: d.display,
			path: `/adb/${d.serial}`,
			isDirectory: true, isFile: false, isSymbolicLink: false,
			size: 0, extension: '', isHidden: false,
			createdAt: null, modifiedAt: null, accessedAt: null,
			permissions: null, uid: null, gid: null, inode: null,
		}));
	}
	if (!storage) {
		return dev.storages.map((s) => ({
			name: s.name,
			path: s.path,
			isDirectory: true, isFile: false, isSymbolicLink: false,
			size: 0, extension: '', isHidden: false,
			createdAt: null, modifiedAt: null, accessedAt: null,
			permissions: null, uid: null, gid: null, inode: null,
		}));
	}
	const rem = joinRemote(storage.remote, rel);
	const qrem = quote(rem === '/' ? '/' : `${rem}/`);
	const qdir = quote(rem);
	const out = await shell(dev.serial, `ls -la ${qrem} 2>/dev/null; echo __SYMLINK_DIRS__; for p in ${qdir}/*; do [ -L "$p" ] && [ -d "$p" ] && printf '%s\\n' "\${p##*/}"; done 2>/dev/null; true`);
	const [lsPart = '', symPart = ''] = out.split('__SYMLINK_DIRS__');
	const symDirs = new Set(symPart.split(/\r?\n/).map((l) => l.trim()).filter(Boolean));
	if (!lsPart.trim()) await shell(dev.serial, `ls -d ${qrem} >/dev/null`);
	const base = rel ? `${storage.path}/${rel}` : storage.path;
	const items = [];
	for (const line of lsPart.split(/\r?\n/)) {
		if (!line || line.startsWith('total ')) continue;
		const m = LS_RE.exec(line) || LS_ALT_RE.exec(line);
		if (!m) continue;
		const [, mode, size, timeStr, rawName] = m;
		const isSym = mode.startsWith('l');
		const name = isSym ? rawName.split(' -> ')[0] : rawName;
		if (!name || name === '.' || name === '..' || name.includes('/')) continue;
		const isDir = mode.startsWith('d') || (isSym && symDirs.has(name));
		const modified = parseTime(timeStr);
		items.push({
			name,
			path: `${base}/${name}`,
			isDirectory: isDir,
			isFile: !isDir,
			isSymbolicLink: isSym,
			size: isDir ? 0 : Number(size) || 0,
			extension: isDir ? '' : path.extname(name).toLowerCase(),
			isHidden: name.startsWith('.'),
			createdAt: modified,
			modifiedAt: modified,
			accessedAt: modified,
			permissions: mode,
			uid: null,
			gid: null,
			inode: null,
		});
	}
	return items;
}

export async function statAdb(raw) {
	let dev, storage, rel;
	try {
		({ dev, storage, rel } = await resolveAdb(raw));
	} catch {
		return null;
	}
	if (!dev || !storage || !rel) return { isDirectory: true, isFile: false, size: 0 };
	try {
		const out = await shell(dev.serial, `stat -L -c '%F|%s' ${quote(joinRemote(storage.remote, rel))} 2>/dev/null`);
		const line = out.split(/\r?\n/)[0]?.trim() || '';
		if (!line.includes('|')) return null;
		const [kind, sz] = line.split('|');
		const isDir = kind.includes('directory');
		return { isDirectory: isDir, isFile: !isDir, size: isDir ? 0 : Number(sz) || 0 };
	} catch {
		return null;
	}
}

export async function getCachedAdbFile(raw, st = null) {
	const p = cachePath(raw);
	const info = await fs.stat(p).catch(() => null);
	if (!info?.isFile()) return null;
	if (st && info.size !== st.size) return null;
	return p;
}

function runTransfer(args, { onProgress, signal, pollPath = null, total = 0 } = {}) {
	return new Promise((resolve, reject) => {
		const child = spawn('adb', args, { stdio: ['ignore', 'ignore', 'pipe'] });
		let stderr = '';
		let aborted = false;
		const onAbort = () => {
			aborted = true;
			child.kill('SIGTERM');
		};
		signal?.addEventListener('abort', onAbort, { once: true });
		const timer = pollPath && onProgress ? setInterval(async () => {
			const st = await fs.stat(pollPath).catch(() => null);
			if (st) onProgress(st.size, total);
		}, 120) : null;
		timer?.unref?.();
		child.stderr.setEncoding('utf8');
		child.stderr.on('data', (chunk) => { stderr += chunk; });
		const cleanup = () => {
			if (timer) clearInterval(timer);
			signal?.removeEventListener('abort', onAbort);
		};
		child.on('error', (err) => { cleanup(); reject(err); });
		child.on('close', (code) => {
			cleanup();
			if (aborted) return reject(Object.assign(new Error('Operation cancelled'), { code: 'OPERATION_CANCELLED' }));
			if (code !== 0) return reject(new Error(stderr.trim() || `ADB transfer failed (exit ${code})`));
			resolve();
		});
	});
}

export async function fetchAdbFile(raw, opts = {}) {
	const { dev, storage, rel } = await resolveAdb(raw);
	if (!dev || !storage || !rel) throw new Error('Cannot read an ADB storage root as a file');
	const st = await statAdb(raw);
	if (!st) throw Object.assign(new Error(`ADB file not found: ${raw}`), { code: 'ENOENT' });
	if (!st.isFile) throw new Error('Item is not a file');
	const cached = await getCachedAdbFile(raw, st);
	if (cached) {
		opts.onProgress?.(st.size, st.size);
		return cached;
	}
	await fs.mkdir(CACHE, { recursive: true });
	const dest = cachePath(raw);
	const part = `${dest}.${process.pid}.${Date.now()}.part`;
	try {
		await runTransfer(['-s', dev.serial, 'pull', joinRemote(storage.remote, rel), part], { ...opts, pollPath: part, total: st.size });
		await fs.rename(part, dest);
		opts.onProgress?.(st.size, st.size);
		return dest;
	} catch (err) {
		await fs.rm(part, { force: true }).catch(() => {});
		throw err;
	}
}

export async function sendAdbFile(local, dst, opts = {}) {
	const { dev, storage, rel } = await resolveAdb(dst);
	if (!dev || !storage || !rel) throw new Error('Invalid ADB destination');
	const st = await fs.stat(local);
	await runTransfer(['-s', dev.serial, 'push', local, joinRemote(storage.remote, rel)], { ...opts, total: st.size });
	opts.onProgress?.(st.size, st.size);
}

export async function mkdirAdb(parent, name) {
	const { dev, storage, rel } = await resolveAdb(parent);
	if (!dev || !storage) throw new Error('Cannot create folder at ADB device root');
	await shell(dev.serial, `mkdir -p ${quote(`${joinRemote(storage.remote, rel).replace(/\/+$/, '')}/${name}`)}`);
}

export async function newFileAdb(parent, name) {
	const { dev, storage, rel } = await resolveAdb(parent);
	if (!dev || !storage) throw new Error('Cannot create file at ADB device root');
	await shell(dev.serial, `touch ${quote(`${joinRemote(storage.remote, rel).replace(/\/+$/, '')}/${name}`)}`);
}

export async function renameAdb(raw, name) {
	const { dev, storage, rel } = await resolveAdb(raw);
	if (!dev || !storage || !rel) throw new Error('Invalid ADB item');
	const parentRel = rel.includes('/') ? rel.slice(0, rel.lastIndexOf('/')) : '';
	await shell(dev.serial, `mv ${quote(joinRemote(storage.remote, rel))} ${quote(`${joinRemote(storage.remote, parentRel).replace(/\/+$/, '')}/${name}`)}`);
}

export async function pullAdbAny(raw, localDir) {
	const { dev, storage, rel } = await resolveAdb(raw);
	if (!dev || !storage || !rel) throw new Error('Cannot pull an ADB storage root');
	await fs.mkdir(localDir, { recursive: true });
	const dest = path.join(localDir, path.basename(rel));
	await run(['-s', dev.serial, 'pull', joinRemote(storage.remote, rel), dest], 300000);
	return dest;
}

export async function trashAdbDevice(raw) {
	const { dev, storage, rel } = await resolveAdb(raw);
	if (!dev || !storage || !rel) throw new Error('Cannot trash an ADB storage root');
	if (rel === '.trash-storage' || rel.startsWith('.trash-storage/')) return deleteAdb(raw);
	if (storage.remote === '/') throw new Error('Device trash is not available under ADB root; delete permanently or switch ADB trash to Host trash in Settings');
	const oldRem = joinRemote(storage.remote, rel);
	const base = path.basename(rel);
	const trashDir = `${storage.remote.replace(/\/+$/, '')}/.trash-storage`;
	const infoDir = `${trashDir}/.info`;
	const expiry = Math.floor(Date.now() / 1000) + 30 * 86400;
	let name = base.startsWith('.trashed-') ? base : `.trashed-${expiry}-${base}`;
	const check = await shell(dev.serial, `test -e ${quote(`${trashDir}/${name}`)} && echo EXISTS`).catch(() => '');
	if (check.includes('EXISTS')) name = `.trashed-${expiry + (Date.now() % 1000)}-${base}`;
	const dstRem = `${trashDir}/${name}`;
	const date = new Date().toISOString().slice(0, 19);
	const devicePath = rel.replace(/^\/+/, '');
	const meta = `[Trash Info]\nPath=${devicePath}\nDeletionDate=${date}\n`;
	await shell(dev.serial, `mkdir -p ${quote(trashDir)} ${quote(infoDir)} && mv ${quote(oldRem)} ${quote(dstRem)} && printf '%s' ${quote(meta)} > ${quote(`${infoDir}/${name}.trashinfo`)} && am broadcast -a android.intent.action.MEDIA_SCANNER_SCAN_FILE -d ${quote(`file://${dstRem}`)} >/dev/null 2>&1 || true`);
}

export async function readAdbTrashInfo(raw) {
	let dev, storage, rel;
	try { ({ dev, storage, rel } = await resolveAdb(raw)); }
	catch { return null; }
	if (!dev || !storage || !rel.startsWith('.trash-storage/')) return null;
	const rest = rel.slice('.trash-storage/'.length);
	if (!rest || rest === '.info' || rest.startsWith('.info/')) return null;
	const slash = rest.indexOf('/');
	const top = slash < 0 ? rest : rest.slice(0, slash);
	const nested = slash < 0 ? '' : rest.slice(slash + 1);
	const infoRem = `${storage.remote.replace(/\/+$/, '')}/.trash-storage/.info/${top}.trashinfo`;
	const rawInfo = await shell(dev.serial, `cat ${quote(infoRem)} 2>/dev/null`).catch(() => '');
	if (!rawInfo) return null;
	const origMatch = rawInfo.match(/^Path=(.+)$/m);
	if (!origMatch) return null;
	const dateMatch = rawInfo.match(/^DeletionDate=(.+)$/m);
	const baseRaw = origMatch[1].trim();
	const baseOrig = baseRaw.startsWith('/adb/')
		? baseRaw
		: `${storage.path}/${baseRaw.replace(new RegExp(`^${storage.remote.replace(/\/+$/, '').replace(/[.*+?^${}()|[\]\\]/g, '\\$&')}/`), '').replace(/^\/+/, '')}`;
	const originalPath = nested ? `${baseOrig.replace(/\/+$/, '')}/${nested}` : baseOrig;
	return {
		source: 'adb',
		originalPath,
		originalDir: path.dirname(originalPath),
		deletionDate: dateMatch?.[1]?.trim() || null,
		trashName: top,
		trashRoot: `${storage.path}/.trash-storage`,
		infoPath: infoRem,
	};
}

export async function deleteAdb(raw) {
	const { dev, storage, rel } = await resolveAdb(raw);
	if (!dev || !storage || !rel) throw new Error('Cannot delete ADB storage root');
	await shell(dev.serial, `rm -rf ${quote(joinRemote(storage.remote, rel))}`);
}

export async function uniqueAdbName(dir, name, isDir = false) {
	const rows = await listAdbDir(dir);
	const seen = new Set(rows.map((r) => r.name));
	if (!seen.has(name)) return name;
	const ext = isDir ? '' : path.extname(name);
	const stem = isDir ? name : path.basename(name, ext);
	for (let i = 1; i < 10000; i++) {
		const cand = `${stem} (${i})${ext}`;
		if (!seen.has(cand)) return cand;
	}
	throw new Error('Could not find a unique name');
}

export async function measureAdb(raw, totals, onCheck = null) {
	if (onCheck) await onCheck();
	const st = await statAdb(raw);
	if (!st) throw Object.assign(new Error(`ENOENT: ${raw}`), { code: 'ENOENT' });
	totals.totalItems++;
	if (!st.isDirectory) {
		totals.totalBytes += st.size || 0;
		return;
	}
	for (const row of await listAdbDir(raw)) await measureAdb(row.path, totals, onCheck);
}

export async function summarizeAdb(raw) {
	const st = await statAdb(raw);
	if (!st?.isDirectory) return { path: raw, contents: 0, isDirectory: false };
	let contents = 0;
	const stack = [norm(raw)];
	while (stack.length) {
		const rows = await listAdbDir(stack.pop()).catch(() => []);
		contents += rows.length;
		for (const row of rows) if (row.isDirectory) stack.push(row.path);
	}
	return { path: raw, contents, isDirectory: true };
}
