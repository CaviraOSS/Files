import fs from 'node:fs/promises';
import os from 'node:os';
import path from 'node:path';
import { execFile, spawn } from 'node:child_process';
import { promisify } from 'node:util';
import { fmtShort, sha256 } from './shared.js';

const exec = promisify(execFile);
const LINUX = process.platform === 'linux';
const ROOT = '/sdcard';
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

export function parseAdbPath(raw) {
	if (!isAdbPath(raw)) return null;
	const parts = norm(raw).slice('/adb'.length).split('/').filter(Boolean);
	if (!parts.length) return { serial: '', rel: '' };
	const [serial, ...rest] = parts;
	return { serial, rel: rest.join('/') };
}

function remotePath(rel) {
	const clean = String(rel || '').replace(/^\/+|\/+$/g, '');
	return clean ? `${ROOT}/${clean}` : ROOT;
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

async function readDevices(fresh = false) {
	if (!LINUX) return [];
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
		let transport = '';
		for (const tok of parts.slice(2)) {
			if (tok.startsWith('model:')) model = tok.slice(6).replaceAll('_', ' ');
			else if (tok.startsWith('product:')) product = tok.slice(8);
			else if (tok.startsWith('transport_id:')) transport = tok.slice(13);
		}
		let manufacturer = '';
		let total = 0;
		let used = 0;
		let free = 0;
		const ready = state === 'device';
		if (ready) {
			try {
				const info = await shell(serial, 'df -k /sdcard 2>/dev/null | tail -n 1; echo __SEP__; getprop ro.product.manufacturer; echo __SEP__; getprop ro.product.model', 3000);
				const [df = '', mfg = '', mdl = ''] = info.split('__SEP__');
				const cols = df.trim().split(/\s+/);
				if (cols.length >= 4) {
					total = (Number(cols[1]) || 0) * 1024;
					used = (Number(cols[2]) || 0) * 1024;
					free = (Number(cols[3]) || 0) * 1024;
				}
				manufacturer = mfg.trim();
				if (mdl.trim()) model = mdl.trim();
			} catch {}
		}
		const display = model || product || serial;
		rows.push({
			id: `adb:${serial}`,
			serial,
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
			storages: ready ? [{
				name: 'Internal storage',
				path: `/adb/${serial}`,
				sizeBytes: total,
				usedBytes: used,
				freeBytes: free,
				size: fmtShort(total),
				used: fmtShort(used),
				free: fmtShort(free),
				usePercent: total > 0 ? `${Math.round((used / total) * 100)}%` : null,
			}] : [],
		});
	}
	devCache = { at: Date.now(), list: rows };
	return rows;
}

export async function listAdbDevices() {
	return readDevices(true);
}

async function ensureReady(serial) {
	const list = await readDevices(false);
	const dev = list.find((d) => d.serial === serial);
	if (!dev || dev.state === 'device') return;
	if (dev.state === 'unauthorized') throw new Error('ADB device is unauthorized — unlock your device and allow USB debugging');
	throw new Error(`ADB device is ${dev.state} (${dev.serial})`);
}

function parseTime(raw) {
	const clean = String(raw || '').trim().split('.')[0].replace(' ', 'T');
	if (!/^\d{4}-\d{2}-\d{2}T/.test(clean)) return null;
	const dt = new Date(`${clean}Z`);
	return Number.isNaN(dt.getTime()) ? null : dt.toISOString();
}

export async function listAdbDir(raw) {
	const parsed = parseAdbPath(raw);
	if (!parsed) throw new Error('Invalid ADB path');
	if (!parsed.serial) {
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
	await ensureReady(parsed.serial);
	const out = await shell(parsed.serial, `ls -la ${quote(remotePath(parsed.rel))}`);
	const base = parsed.rel ? `/adb/${parsed.serial}/${parsed.rel}` : `/adb/${parsed.serial}`;
	const items = [];
	for (const line of out.split(/\r?\n/)) {
		if (!line || line.startsWith('total ')) continue;
		const m = LS_RE.exec(line) || LS_ALT_RE.exec(line);
		if (!m) continue;
		const [, mode, size, timeStr, rawName] = m;
		const isSym = mode.startsWith('l');
		const name = isSym ? rawName.split(' -> ')[0] : rawName;
		if (!name || name === '.' || name === '..') continue;
		const isDir = mode.startsWith('d');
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
	const parsed = parseAdbPath(raw);
	if (!parsed) return null;
	if (!parsed.serial || !parsed.rel) return { isDirectory: true, isFile: false, size: 0 };
	await ensureReady(parsed.serial);
	try {
		const out = await shell(parsed.serial, `stat -c '%F|%s' ${quote(remotePath(parsed.rel))} 2>/dev/null`);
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
	const parsed = parseAdbPath(raw);
	if (!parsed?.serial || !parsed.rel) throw new Error('Cannot read an ADB root as a file');
	await ensureReady(parsed.serial);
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
		await runTransfer(['-s', parsed.serial, 'pull', remotePath(parsed.rel), part], { ...opts, pollPath: part, total: st.size });
		await fs.rename(part, dest);
		opts.onProgress?.(st.size, st.size);
		return dest;
	} catch (err) {
		await fs.rm(part, { force: true }).catch(() => {});
		throw err;
	}
}

export async function sendAdbFile(local, dst, opts = {}) {
	const parsed = parseAdbPath(dst);
	if (!parsed?.serial || !parsed.rel) throw new Error('Invalid ADB destination');
	await ensureReady(parsed.serial);
	const st = await fs.stat(local);
	await runTransfer(['-s', parsed.serial, 'push', local, remotePath(parsed.rel)], { ...opts, total: st.size });
	opts.onProgress?.(st.size, st.size);
}

export async function mkdirAdb(parent, name) {
	const parsed = parseAdbPath(parent);
	if (!parsed?.serial) throw new Error('Invalid ADB folder');
	await ensureReady(parsed.serial);
	await shell(parsed.serial, `mkdir -p ${quote(`${remotePath(parsed.rel)}/${name}`)}`);
}

export async function newFileAdb(parent, name) {
	const parsed = parseAdbPath(parent);
	if (!parsed?.serial) throw new Error('Invalid ADB folder');
	await ensureReady(parsed.serial);
	await shell(parsed.serial, `touch ${quote(`${remotePath(parsed.rel)}/${name}`)}`);
}

export async function renameAdb(raw, name) {
	const parsed = parseAdbPath(raw);
	if (!parsed?.serial || !parsed.rel) throw new Error('Invalid ADB item');
	await ensureReady(parsed.serial);
	const parentRel = parsed.rel.includes('/') ? parsed.rel.slice(0, parsed.rel.lastIndexOf('/')) : '';
	await shell(parsed.serial, `mv ${quote(remotePath(parsed.rel))} ${quote(`${remotePath(parentRel)}/${name}`)}`);
}

export async function deleteAdb(raw) {
	const parsed = parseAdbPath(raw);
	if (!parsed?.serial || !parsed.rel) throw new Error('Cannot delete ADB root');
	await ensureReady(parsed.serial);
	await shell(parsed.serial, `rm -rf ${quote(remotePath(parsed.rel))}`);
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
