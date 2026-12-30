import fs from 'node:fs/promises';
import { createReadStream, watch } from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import crypto from 'node:crypto';
import { execFile } from 'node:child_process';
import { promisify } from 'node:util';
import { pipeline } from 'node:stream/promises';
import { extractArchiveEntries, getArchiveEntrySizes, isArchivePath, listArchiveEntries, parseArchivePath } from '../utils/archive.js';
import { fetchMtpFile, isMtpPath, listMtpDir, statMtp, summarizeMtp } from '../utils/mtp.js';
import { fetchAdbFile, isAdbPath, listAdbDir, readAdbTrashInfo, statAdb, summarizeAdb } from '../utils/adb.js';
import { readTrashInfo } from '../utils/trash.js';
const isRemote = (val) => isMtpPath(val) || isAdbPath(val);
const fetchRemote = (val) => (isAdbPath(val) ? fetchAdbFile(val) : fetchMtpFile(val));
import { CORS, SSE, cacheDir, fail, sha256 } from '../utils/shared.js';

const exec = promisify(execFile);
const ALGOS = new Set(['md5', 'sha1', 'sha256', 'sha384', 'sha512']);
const VIDEO_EXTS = new Set(['.3gp', '.avi', '.m4v', '.mkv', '.mov', '.mp4', '.mpeg', '.mpg', '.ogv', '.webm']);
const AUDIO_EXTS = new Set(['.mp3', '.flac', '.wav', '.ogg', '.opus', '.m4a', '.aac']);
const MIMES = { ...app.mime.image, ...app.mime.video };
const SAFE_HEADERS = { 'X-Content-Type-Options': 'nosniff' };
const SANDBOX_HEADERS = { ...SAFE_HEADERS, 'Content-Security-Policy': "default-src 'none'; sandbox" };
const RANGE = { ...CORS, ...SAFE_HEADERS, 'Accept-Ranges': 'bytes' };
const SVG_EXTS = new Set(['.svg', '.svgz']);
const SANDBOX_EXTS = new Set(['.svg', '.svgz', '.html', '.htm', '.xhtml', '.xml']);
const THUMBS = cacheDir('thumbnails');
const DIRSIZE_CACHE = cacheDir('dirsize');
const dirSizeJobs = new Map();
const SKIP_DIRS = new Set(['node_modules', '.git', '.cache', 'dist', 'build', '.svelte-kit', '.next']);
const inflight = new Map();

async function readDirSizeCache(target, mtimeMs = 0, ctimeMs = 0) {
	try {
		const raw = await fs.readFile(path.join(DIRSIZE_CACHE, `${sha256(target)}.json`), 'utf8');
		const data = JSON.parse(raw);
		if (!isRemote(target)) {
			if (mtimeMs > (data.dirMtimeMs || 0) || ctimeMs > (data.dirCtimeMs || 0) || (data.calculatedAtMs || 0) < Math.max(mtimeMs, ctimeMs)) {
				return null;
			}
		}
		return { totalBytes: data.totalBytes || 0, totalFiles: data.totalFiles || 0, totalDirs: data.totalDirs || 0, unreadable: data.unreadable || 0, calculatedAt: data.calculatedAt || null, cached: true };
	} catch { return null; }
}

async function writeDirSizeCache(target, stats, mtimeMs = 0, ctimeMs = 0) {
	const iso = new Date().toISOString();
	await fs.mkdir(DIRSIZE_CACHE, { recursive: true });
	await fs.writeFile(path.join(DIRSIZE_CACHE, `${sha256(target)}.json`), JSON.stringify({ path: target, ...stats, calculatedAt: iso, calculatedAtMs: Date.now(), dirMtimeMs: mtimeMs, dirCtimeMs: ctimeMs }));
	return iso;
}

app.get('/api/v1/files/metadata', async (req, res) => {
	const raw = String(req.query?.path || '').trim();
	if (!raw) return fail(res, 400, 'Missing path');
	try {
		const local = isRemote(raw) ? await fetchRemote(raw) : path.resolve(raw);
		const st = await fs.stat(local).catch(() => null);
		if (!st?.isFile()) return res.json({ source: null, groups: [] });
		const { execFile } = await import('node:child_process');
		const { promisify } = await import('node:util');
		const run = promisify(execFile);
		const skip = new Set(['SourceFile', 'ExifToolVersion', 'Directory', 'FileName', 'FilePermissions', 'FileModifyDate', 'FileAccessDate', 'FileInodeChangeDate', 'FileSize']);
		const groups = new Map();
		const rank = (name) => {
			if (/^(EXIF|ExifIFD|IFD0|IFD1)$/.test(name)) return 0;
			if (name === 'GPS') return 1;
			if (name === 'Composite') return 2;
			if (/^XMP/.test(name)) return 3;
			if (name === 'IPTC') return 4;
			if (name === 'ICC_Profile') return 5;
			if (/^(PNG|JFIF|GIF|WebP|BMP)$/.test(name)) return 6;
			if (name === 'PDF') return 7;
			if (/^(QuickTime|Track\d|Matroska|MPEG|ID3|FLAC|Vorbis|RIFF|Format|Audio|Video)/.test(name)) return 8;
			if (name === 'File') return 20;
			return 12;
		};
		let source = null;
		const push = (g, k, v) => {
			if (v == null) return;
			const s = Array.isArray(v) ? v.map(String).join(', ').trim() : String(v).trim();
			if (!s || s.startsWith('(Binary data')) return;
			if (!groups.has(g)) groups.set(g, []);
			groups.get(g).push({ key: k, value: s });
		};
		try {
			const { stdout } = await run('exiftool', ['-json', '-G1', '-a', '-u', '-s', local], { maxBuffer: 8 * 1024 * 1024 });
			const arr = JSON.parse(stdout);
			const obj = arr?.[0];
			if (obj && typeof obj === 'object') {
				for (const [fk, val] of Object.entries(obj)) {
					const idx = fk.indexOf(':');
					const g = idx > 0 ? fk.slice(0, idx).trim() : 'File';
					const k = idx > 0 ? fk.slice(idx + 1).trim() : fk.trim();
					if (skip.has(k) || g === 'ExifTool' || g === 'System') continue;
					push(g, k, val);
				}
				if (groups.size) source = 'exiftool';
			}
		} catch {}
		if (!groups.size) {
			try {
				const { stdout } = await run('file', ['-b', '--', local]);
				push('File', 'Description', stdout.trim());
				if (groups.size) source = 'file';
			} catch {}
		}
		const outGroups = [...groups.entries()]
			.sort((a, b) => rank(a[0]) - rank(b[0]) || a[0].localeCompare(b[0]))
			.map(([name, items]) => ({ name, items }));
		return res.json({ source, groups: outGroups });
	} catch (err) {
		return res.json({ source: null, groups: [], error: err.message });
	}
});

app.post('/api/v1/files/dirsize', (req, res) => {
	const { id, action } = req.body || {};
	const job = dirSizeJobs.get(id);
	if (!job) return fail(res, 404, 'Job not found');
	if (action === 'pause') job.paused = true;
	else if (action === 'resume') job.paused = false;
	else if (action === 'cancel') { job.cancelled = true; job.paused = false; }
	else return fail(res, 400, 'Invalid action');
	return res.json({ ok: true });
});

app.get('/api/v1/files/dirsize', async (req, res) => {
	const { id, path: target } = req.query;
	if (!id || !target) return fail(res, 400, 'Missing id or path');
	res.writeHead(200, SSE);
	res.flushHeaders?.();
	res.write(': connected\n\n');
	const job = { paused: false, cancelled: false };
	dirSizeJobs.set(id, job);
	const emit = (payload) => { if (!res.writableEnded) res.write(`event: progress\ndata: ${JSON.stringify({ id, ...payload })}\n\n`); };
	let totalBytes = 0, totalFiles = 0, totalDirs = 0, unreadable = 0, lastEmit = 0;
	let closed = false;
	res.on('close', () => { closed = true; job.cancelled = true; });
	req.on('aborted', () => { closed = true; job.cancelled = true; });
	const maybeEmit = () => {
		const now = Date.now();
		if (now - lastEmit >= 50) {
			lastEmit = now;
			emit({ status: 'running', totalBytes, totalFiles, totalDirs, unreadable });
		}
	};
	const waitPause = async () => {
		if (!job.paused) return;
		emit({ status: 'paused', totalBytes, totalFiles, totalDirs, unreadable });
		while (job.paused && !job.cancelled && !closed) await new Promise((r) => setTimeout(r, 60));
		if (!job.cancelled && !closed) emit({ status: 'running', totalBytes, totalFiles, totalDirs, unreadable });
	};
	try {
		const isAdb = isAdbPath(target);
		const isRem = isRemote(target);
		const st0 = isRem ? null : await fs.stat(target).catch(() => null);
		const mtimeMs = st0?.mtimeMs || 0;
		const ctimeMs = st0?.ctimeMs || 0;
		emit({ status: 'running', totalBytes, totalFiles, totalDirs, unreadable });
		const stack = [target];
		while (stack.length && !job.cancelled && !closed) {
			await waitPause();
			if (job.cancelled || closed) break;
			const cur = stack.pop();
			if (isRem) {
				let rows;
				try { rows = await (isAdb ? listAdbDir(cur) : listMtpDir(cur)); }
				catch { unreadable++; continue; }
				for (const row of rows) {
					if (job.cancelled || closed) break;
					if (row.isDirectory) { totalDirs++; if (row.path) stack.push(row.path); }
					else { totalFiles++; totalBytes += Number(row.size) || 0; }
					maybeEmit();
				}
			} else {
				let entries;
				try { entries = await fs.readdir(cur, { withFileTypes: true }); }
				catch { unreadable++; continue; }
				for (const entry of entries) {
					await waitPause();
					if (job.cancelled || closed) break;
					if (entry.isSymbolicLink()) { totalFiles++; maybeEmit(); continue; }
					const full = path.join(cur, entry.name);
					if (entry.isDirectory()) { totalDirs++; stack.push(full); }
					else if (entry.isFile()) {
						totalFiles++;
						try { totalBytes += (await fs.lstat(full)).size; } catch { unreadable++; }
					}
					maybeEmit();
				}
			}
			maybeEmit();
		}
		if (job.cancelled || closed) emit({ status: 'cancelled', totalBytes, totalFiles, totalDirs, unreadable });
		else {
			const calculatedAt = await writeDirSizeCache(target, { totalBytes, totalFiles, totalDirs, unreadable }, mtimeMs, ctimeMs);
			emit({ status: 'completed', totalBytes, totalFiles, totalDirs, unreadable, calculatedAt, cached: false });
		}
	} catch (err) {
		emit({ status: 'failed', error: err.message });
	} finally {
		dirSizeJobs.delete(id);
		if (!res.writableEnded) res.end();
	}
});

app.get('/api/v1/files', async (req, res) => {
	try {
		const { dir, path: file, algo, watch: live, thumb, info, calcSize } = req.query;
		if (dir && typeof dir === 'string') return live === '1' || live === 'true' ? await monitor(req, res, dir) : await list(res, dir);
		if (file && typeof file === 'string') {
			if (info === '1' || info === 'true') return await fileInfo(res, file, calcSize === '1' || calcSize === 'true');
			if (thumb === '1' || thumb === 'true') return await thumbnail(res, file);
			return Object.hasOwn(req.query, 'algo') ? await hash(res, file, algo) : await serve(req, res, file);
		}
		return fail(res, 400, 'Missing "dir" or "path" query parameter');
	} catch (err) {
		console.error('Files API error:', err.message);
		return fail(res, 500, req.query.dir ? 'Failed to read directory contents' : 'Failed to handle file request', { details: err.message });
	}
});

app.post('/api/v1/files', async (req, res) => {
	req.setTimeout(0);
	res.setTimeout(0);
	try {
		const body = req.body || {};
		if (body.action === 'export') return await extract(res, body);
		if (body.action === 'summary') return await summary(res, body);
		if (body.action === 'search') return await search(res, body);
		if (body.action === 'git') return await gitInfo(res, body);
		return fail(res, 400, 'Invalid action');
	} catch (err) {
		console.error('Files POST error:', err.message);
		const label = req.body?.action === 'export' ? 'export archive contents' : req.body?.action === 'search' ? 'search files' : req.body?.action === 'git' ? 'read git info' : 'summarize selected items';
		return fail(res, 500, `Failed to ${label}: ${err.message}`);
	}
});

async function serve(req, res, file) {
	try {
		if (isRemote(file)) file = await fetchRemote(file);
		const stat = await fs.stat(file);
		if (!stat.isFile()) return res.status(404).end();

		const ext = path.extname(file).toLowerCase();
		const mime = ext === '.ts' ? await tsMime(file, stat) : MIMES[ext];
		const base = mime ? { ...RANGE, 'Content-Type': mime } : RANGE;
		const headers = SANDBOX_EXTS.has(ext) || mime === 'image/svg+xml' ? { ...base, ...SANDBOX_HEADERS } : base;
		const range = req.headers.range;
		if (!range) {
			res.writeHead(200, { ...headers, 'Content-Length': stat.size });
			return send(file, res);
		}

		const match = /^bytes=(\d*)-(\d*)$/.exec(range);
		if (!match || (!match[1] && !match[2]) || !stat.size) return invalid(res, stat, headers);

		const start = match[1] ? Number(match[1]) : Math.max(0, stat.size - Number(match[2]));
		const end = Math.min(match[1] && match[2] ? Number(match[2]) : stat.size - 1, stat.size - 1);
		if (!Number.isSafeInteger(start) || !Number.isSafeInteger(end) || start < 0 || start >= stat.size || start > end) {
			return invalid(res, stat, headers);
		}

		res.writeHead(206, { ...headers, 'Content-Range': `bytes ${start}-${end}/${stat.size}`, 'Content-Length': end - start + 1 });
		return send(file, res, { start, end });
	} catch (err) {
		if (err.code === 'ENOENT') return res.status(404).end();
		console.error('File error:', err);
		return fail(res, 500, 'Failed to read file');
	}
}

async function hash(res, file, raw) {
	try {
		const algo = String(raw || 'sha256').toLowerCase();
		if (!ALGOS.has(algo)) return fail(res, 400, 'Invalid path or algorithm');
		if (isRemote(file)) file = await fetchRemote(file);
		const digest = crypto.createHash(algo);
		await pipeline(createReadStream(file), digest);
		return res.json({ hash: digest.digest('hex') });
	} catch {
		return fail(res, 404, 'Unreadable file');
	}
}

async function list(res, dir) {
	const archive = parseArchivePath(dir);
	if (archive) {
		const origSrc = archive.archivePath;
		const src = isRemote(origSrc) ? await fetchRemote(origSrc) : origSrc;
		const stat = await fs.stat(src).catch(() => null);
		if (!isArchivePath(origSrc) || !stat?.isFile()) return fail(res, 400, 'Provided path is not a supported archive file');

		const [entries, sizes] = await Promise.all([listArchiveEntries(src), getArchiveEntrySizes(src)]);
		const prefix = archive.entryPath ? `${archive.entryPath}/` : '';
		const map = new Map();
		for (const entry of entries) {
			const norm = entry.replace(/\\/g, '/');
			if (!norm.startsWith(prefix)) continue;
			const rest = norm.slice(prefix.length);
			if (!rest) continue;
			const slash = rest.indexOf('/');
			const name = slash < 0 ? rest : rest.slice(0, slash);
			map.set(name, meta(name, origSrc, null, { isDirectory: () => slash >= 0 || norm.endsWith('/') }, sizes, prefix));
		}
		return res.json([...map.values()]);
	}
	if (isMtpPath(dir)) return res.json(await listMtpDir(dir));
	if (isAdbPath(dir)) return res.json(await listAdbDir(dir));

	if (!(await fs.stat(dir)).isDirectory()) return fail(res, 400, 'Provided path is not a directory');

	const entries = await fs.readdir(dir, { withFileTypes: true });
	const files = await Promise.all(entries.map(async (entry) => {
		const full = path.join(dir, entry.name);
		const stat = await fs.stat(full).catch(() => fs.lstat(full).catch((err) => console.warn(`Metadata failed for ${full}:`, err.message)));
		const mime = path.extname(entry.name).toLowerCase() === '.ts' ? await tsMime(full, stat) : null;
		return meta(entry.name, full, stat, entry, null, null, mime);
	}));
	return res.json(files);
}

async function monitor(req, res, dir) {
	if (isRemote(dir)) {
		res.writeHead(200, SSE);
		res.write(': connected\n\n');
		const ping = setInterval(() => { if (!res.writableEnded) res.write(': keep-alive\n\n'); }, 5000);
		ping.unref?.();
		const stop = () => clearInterval(ping);
		res.on('close', stop);
		req.on('aborted', stop);
		return;
	}
	let watcher;
	try {
		if (!(await fs.stat(dir)).isDirectory()) return fail(res, 400, 'Provided path is not a directory');
	} catch (err) {
		return fail(res, 400, `Unable to watch directory: ${err.message}`);
	}

	try {
		watcher = watch(dir, { persistent: false }, (event, file) => {
			if (!res.writableEnded) res.write(`event: change\ndata: ${JSON.stringify({ event, filename: file?.toString() ?? null })}\n\n`);
		});
	} catch (err) {
		return fail(res, 500, `Unable to watch directory: ${err.message}`);
	}

	res.writeHead(200, SSE);
	res.write(': connected\n\n');
	const ping = setInterval(() => { if (!res.writableEnded) res.write(': keep-alive\n\n'); }, 5000);
	ping.unref?.();

	let closed = false;
	const stop = () => {
		if (closed) return;
		closed = true;
		clearInterval(ping);
		watcher.close();
	};
	watcher.on('error', (err) => {
		if (!res.writableEnded) {
			res.write(`event: change\ndata: ${JSON.stringify({ error: err.message })}\n\n`);
			res.end();
		}
		stop();
	});
	res.on('close', stop);
	req.on('aborted', stop);
}

async function extract(res, body) {
	const { archivePath: src, entries, destPath: dest } = body;
	if (typeof src !== 'string' || !isArchivePath(src) || typeof dest !== 'string' || !dest) {
		return fail(res, 400, 'Invalid archive export request');
	}
	if (entries != null && (!Array.isArray(entries) || entries.some((item) => typeof item !== 'string'))) {
		return fail(res, 400, 'Invalid archive entries');
	}

	const localSrc = isRemote(src) ? await fetchRemote(src) : src;
	const home = os.homedir();
	const target = dest === '~' ? home : dest.startsWith('~/') ? path.join(home, dest.slice(2)) : dest;
	const [from, to] = await Promise.all([fs.stat(localSrc), fs.stat(target)]);
	if (!from.isFile()) return fail(res, 400, 'Archive path is not a file');
	if (!to.isDirectory()) return fail(res, 400, 'Export destination is not a directory');
	const list = await extractArchiveEntries(localSrc, entries ?? null, target);
	return res.json({ exported: list.length });
}

function modeSymbolic(mode, isDir, isSym) {
	const lead = isSym ? 'l' : isDir ? 'd' : '-';
	const flags = [[0o400, 'r'], [0o200, 'w'], [0o100, 'x'], [0o040, 'r'], [0o020, 'w'], [0o010, 'x'], [0o004, 'r'], [0o002, 'w'], [0o001, 'x']];
	return lead + flags.map(([bit, ch]) => (mode & bit ? ch : '-')).join('');
}

async function lookupIdName(file, target) {
	try {
		const raw = await fs.readFile(file, 'utf8');
		for (const line of raw.split(/\r?\n/)) {
			const cols = line.split(':');
			if (cols.length >= 3 && Number(cols[2]) === target) return cols[0];
		}
	} catch {}
	return null;
}

async function dirSizeLocal(root) {
	let totalBytes = 0, totalFiles = 0, totalDirs = 0, unreadable = 0;
	const stack = [root];
	while (stack.length) {
		const cur = stack.pop();
		let entries;
		try { entries = await fs.readdir(cur, { withFileTypes: true }); }
		catch { unreadable++; continue; }
		for (const entry of entries) {
			const full = path.join(cur, entry.name);
			if (entry.isDirectory()) {
				totalDirs++;
				stack.push(full);
			} else if (entry.isFile()) {
				totalFiles++;
				try { totalBytes += (await fs.stat(full)).size; }
				catch { unreadable++; }
			}
		}
	}
	return { totalBytes, totalFiles, totalDirs, unreadable };
}

async function dirSizeRemote(root, isAdb) {
	let totalBytes = 0, totalFiles = 0, totalDirs = 0, unreadable = 0;
	const stack = [root];
	while (stack.length) {
		const cur = stack.pop();
		let rows;
		try { rows = await (isAdb ? listAdbDir(cur) : listMtpDir(cur)); }
		catch { unreadable++; continue; }
		for (const row of rows) {
			if (row.isDirectory) {
				totalDirs++;
				if (row.path) stack.push(row.path);
			} else {
				totalFiles++;
				totalBytes += Number(row.size) || 0;
			}
		}
	}
	return { totalBytes, totalFiles, totalDirs, unreadable };
}

async function fileInfo(res, target, doSize) {
	const name = path.basename(target) || target;
	const location = path.dirname(target);
	if (isAdbPath(target)) {
		const st = await statAdb(target);
		if (!st) return fail(res, 404, 'Not found');
		let dirStats = null;
		if (st.isDirectory) {
			if (doSize) {
				dirStats = await dirSizeRemote(target, true);
				const calculatedAt = await writeDirSizeCache(target, dirStats, 0, 0);
				dirStats = { ...dirStats, calculatedAt, cached: false };
			} else dirStats = await readDirSizeCache(target, 0, 0);
		}
		return res.json({
			name, path: target, location,
			isDirectory: st.isDirectory, isFile: st.isFile, isSymbolicLink: false,
			size: st.size, extension: st.isDirectory ? '' : path.extname(name).toLowerCase(),
			isHidden: name.startsWith('.'),
			trash: await readAdbTrashInfo(target),
			dirStats,
		});
	}
	if (isMtpPath(target)) {
		const st = await statMtp(target);
		if (!st) return fail(res, 404, 'Not found');
		let dirStats = null;
		if (st.isDirectory) {
			if (doSize) {
				dirStats = await dirSizeRemote(target, false);
				const calculatedAt = await writeDirSizeCache(target, dirStats, 0, 0);
				dirStats = { ...dirStats, calculatedAt, cached: false };
			} else dirStats = await readDirSizeCache(target, 0, 0);
		}
		return res.json({
			name, path: target, location,
			isDirectory: st.isDirectory, isFile: st.isFile, isSymbolicLink: false,
			size: st.size, extension: st.isDirectory ? '' : path.extname(name).toLowerCase(),
			isHidden: name.startsWith('.'),
			trash: null,
			dirStats,
		});
	}
	const lstat = await fs.lstat(target);
	const isSym = lstat.isSymbolicLink();
	const st = await fs.stat(target).catch(() => lstat);
	const isDir = st.isDirectory();
	const symlinkTarget = isSym ? await fs.readlink(target).catch(() => null) : null;
	const ext = isDir ? '' : path.extname(name).toLowerCase();
	const mime = isDir ? null : (ext === '.ts' ? await tsMime(target, st) : (MIMES[ext] || app.mime.all?.[ext] || 'application/octet-stream'));
	const mode = process.platform !== 'win32' ? st.mode & 0o777 : null;
	const [owner, group, trash] = await Promise.all([
		process.platform === 'linux' ? lookupIdName('/etc/passwd', st.uid) : null,
		process.platform === 'linux' ? lookupIdName('/etc/group', st.gid) : null,
		readTrashInfo(target),
	]);
	let dirStats = null;
	if (isDir) {
		if (doSize) {
			const stats = await dirSizeLocal(target);
			const calculatedAt = await writeDirSizeCache(target, stats, st.mtimeMs || 0, st.ctimeMs || 0);
			dirStats = { ...stats, calculatedAt, cached: false };
		} else dirStats = await readDirSizeCache(target, st.mtimeMs || 0, st.ctimeMs || 0);
	}
	return res.json({
		name, path: target, location,
		isDirectory: isDir, isFile: st.isFile(), isSymbolicLink: isSym, symlinkTarget,
		size: isDir ? 0 : st.size,
		diskSize: !isDir && st.blocks ? st.blocks * 512 : null,
		extension: ext, mime, isHidden: name.startsWith('.'),
		readonly: mode !== null ? !(mode & 0o222) : false,
		createdAt: st.birthtime, modifiedAt: st.mtime, accessedAt: st.atime, changedAt: st.ctime,
		permissions: mode !== null ? mode.toString(8) : null,
		permissionsSymbolic: mode !== null ? modeSymbolic(mode, isDir, isSym) : null,
		uid: st.uid ?? null, gid: st.gid ?? null, owner, group,
		inode: st.ino ?? null, hardlinks: st.nlink ?? null, deviceId: st.dev ?? null,
		trash,
		dirStats,
	});
}

async function summary(res, body) {
	const targets = body.paths;
	if (!Array.isArray(targets) || targets.some((item) => typeof item !== 'string')) {
		return fail(res, 400, 'Invalid paths');
	}

	const summaries = await Promise.all(targets.map(async (target) => {
		if (isMtpPath(target)) return summarizeMtp(target);
		if (isAdbPath(target)) return summarizeAdb(target);
		if (!(await fs.stat(target)).isDirectory()) return { path: target, contents: 0, isDirectory: false };
		let contents = 0;
		const stack = [target];
		while (stack.length) {
			const rows = await fs.readdir(stack.pop(), { withFileTypes: true });
			contents += rows.length;
			for (const row of rows) if (row.isDirectory()) stack.push(path.join(row.parentPath, row.name));
		}
		return { path: target, contents, isDirectory: true };
	}));
	return res.json({ summaries });
}

async function send(file, res, range) {
	const stream = createReadStream(file, range);
	stream.on('error', (err) => {
		console.error('Stream error:', err);
		fail(res, 500, 'Failed to read file');
	});
	try {
		await pipeline(stream, res);
	} catch {
		if (!res.writableEnded) res.destroy();
	}
}

function invalid(res, stat, headers) {
	res.writeHead(416, { ...headers, 'Content-Range': `bytes */${stat.size}`, 'Content-Length': 0 });
	return res.end();
}

async function fileContentHash(src, size) {
	const FULL_LIMIT = 2 * 1024 * 1024;
	const CHUNK = 256 * 1024;
	const hash = crypto.createHash('sha256');
	const sizeBuf = Buffer.alloc(8);
	sizeBuf.writeBigUInt64LE(BigInt(size));
	hash.update(sizeBuf);
	const fh = await fs.open(src, 'r');
	try {
		if (size <= FULL_LIMIT) {
			const buf = Buffer.alloc(64 * 1024);
			let pos = 0;
			while (pos < size) {
				const { bytesRead } = await fh.read(buf, 0, buf.length, pos);
				if (!bytesRead) break;
				hash.update(buf.subarray(0, bytesRead));
				pos += bytesRead;
			}
		} else {
			const buf = Buffer.alloc(CHUNK);
			const r1 = await fh.read(buf, 0, CHUNK, 0);
			if (r1.bytesRead) hash.update(buf.subarray(0, r1.bytesRead));
			const mid = Math.max(0, Math.floor(size / 2) - Math.floor(CHUNK / 2));
			const r2 = await fh.read(buf, 0, CHUNK, mid);
			if (r2.bytesRead) hash.update(buf.subarray(0, r2.bytesRead));
			const end = Math.max(0, size - CHUNK);
			const r3 = await fh.read(buf, 0, CHUNK, end);
			if (r3.bytesRead) hash.update(buf.subarray(0, r3.bytesRead));
		}
	} finally {
		await fh.close().catch(() => {});
	}
	return hash.digest('hex');
}

async function thumbnail(res, file) {
	try {
		if (isRemote(file)) file = await fetchRemote(file);
		const src = path.resolve(file);
		const stat = await fs.stat(src);
		if (!stat.isFile()) return res.status(404).end();

		const ext = path.extname(src).toLowerCase();
		if (SVG_EXTS.has(ext)) {
			res.writeHead(200, { ...CORS, ...SANDBOX_HEADERS, 'Content-Type': 'image/svg+xml', 'Content-Length': stat.size, 'Cache-Control': 'public, max-age=86400' });
			return send(src, res);
		}

		const isApk = ext === '.apk';
		const isTs = ext === '.ts' && (await tsMime(src, stat)) === 'video/mp2t';
		const isVideo = isTs || VIDEO_EXTS.has(ext);
		const isAudio = AUDIO_EXTS.has(ext);
		const isImage = !isApk && !isVideo && !isAudio && Boolean(app.mime.image[ext]);
		if (!isApk && !isImage && !isVideo && !isAudio) return res.status(404).end();

		const contentHash = await fileContentHash(src, stat.size).catch(() => sha256(`${src}:${stat.size}`));
		const key = sha256(isApk ? `apk:v3:${contentHash}` : `thumb:v3:${contentHash}`);
		const etag = `"${key}"`;
		const reqEtag = String(res.req?.headers?.['if-none-match'] || '').trim();
		if (reqEtag && (reqEtag === etag || reqEtag === key)) {
			res.writeHead(304, { ...CORS, ETag: etag, 'Cache-Control': 'public, max-age=0, must-revalidate' });
			return res.end();
		}
		const out = path.join(THUMBS, `${key}.tmp`);
		await fs.mkdir(THUMBS, { recursive: true });

		const cached = await fs.stat(out).catch(() => null);
		if (!cached || cached.size === 0) {
			if (!inflight.has(key)) {
				const job = (isApk ? buildApkThumb(src, out) : buildThumb(src, out, { isVideo, isAudio })).finally(() => inflight.delete(key));
				inflight.set(key, job);
			}
			const ok = await inflight.get(key);
			if (!ok) return res.status(404).end();
		}

		const thumbStat = await fs.stat(out);
		let contentType = 'image/jpeg';
		if (isApk) {
			const fh = await fs.open(out, 'r');
			const head = Buffer.alloc(12);
			await fh.read(head, 0, 12, 0).catch(() => {});
			await fh.close().catch(() => {});
			if (head[0] === 0x89 && head[1] === 0x50 && head[2] === 0x4e && head[3] === 0x47) contentType = 'image/png';
			else if (head.subarray(0, 4).toString('ascii') === 'RIFF' && head.subarray(8, 12).toString('ascii') === 'WEBP') contentType = 'image/webp';
		}
		res.writeHead(200, { ...CORS, ...SAFE_HEADERS, 'Content-Type': contentType, 'Content-Length': thumbStat.size, ETag: etag, 'Cache-Control': 'public, max-age=0, must-revalidate' });
		return send(out, res);
	} catch {
		return res.status(404).end();
	}
}

const RASTER_RES = /\.(?:png|webp|jpe?g)$/i;
const BAD_APK_ENTRY = /background|bg_|monochrome|notification|notif|ic_stat|badge|splash|banner|shortcut|widget|abc_|design_|mtrl_|ic_arrow|ic_close|ic_menu|ic_search|ic_call|shadow|mask|small/;

function parseResStringPool(buf, off) {
	if (off + 28 > buf.length) return [];
	const hdr = buf.readUInt16LE(off + 2);
	const count = buf.readUInt32LE(off + 8);
	const flags = buf.readUInt32LE(off + 16);
	const strStart = buf.readUInt32LE(off + 20);
	const utf8 = (flags & 0x100) !== 0;
	const base = off + strStart;
	const out = [];
	for (let i = 0; i < count && i < 65536; i++) {
		const op = off + hdr + i * 4;
		if (op + 4 > buf.length) break;
		let p = base + buf.readUInt32LE(op);
		if (p >= buf.length) { out.push(''); continue; }
		if (utf8) {
			p += (buf[p] & 0x80) ? 2 : 1;
			if (p >= buf.length) { out.push(''); continue; }
			const c = buf[p];
			let len = c;
			if (c & 0x80) { len = ((c & 0x7f) << 8) | (buf[p + 1] || 0); p += 2; }
			else p += 1;
			out.push(buf.subarray(p, Math.min(buf.length, p + len)).toString('utf8'));
		} else {
			if (p + 2 > buf.length) { out.push(''); continue; }
			const u1 = buf.readUInt16LE(p);
			let len = u1;
			if (u1 & 0x8000) { len = ((u1 & 0x7fff) << 16) | (p + 4 <= buf.length ? buf.readUInt16LE(p + 2) : 0); p += 4; }
			else p += 2;
			out.push(buf.subarray(p, Math.min(buf.length, p + len * 2)).toString('utf16le'));
		}
	}
	return out;
}

function densityRank(d) {
	if (d === 640) return 100;
	if (d === 480) return 90;
	if (d === 320) return 80;
	if (d === 240) return 70;
	if (d === 160) return 60;
	if (d === 65535) return 50;
	if (d === 0) return 40;
	if (d === 120) return 30;
	if (d === 65534) return 10;
	return Math.max(15, Math.min(95, Math.floor(d / 10)));
}

function parseAxmlIconRefs(buf, wantTag, wantAttrs) {
	if (buf.length < 8 || buf.readUInt16LE(0) !== 0x0003) return [];
	let off = buf.readUInt16LE(2);
	const limit = Math.min(buf.length, buf.readUInt32LE(4));
	let strings = [];
	const resIds = [];
	while (off + 8 <= limit) {
		const ct = buf.readUInt16LE(off);
		const ch = buf.readUInt16LE(off + 2);
		const cs = buf.readUInt32LE(off + 4);
		if (cs < 8 || off + cs > limit) break;
		if (ct === 0x0001) strings = parseResStringPool(buf, off);
		else if (ct === 0x0180) {
			for (let p = off + ch; p + 4 <= off + cs; p += 4) resIds.push(buf.readUInt32LE(p));
		} else if (ct === 0x0102 && off + 30 <= limit) {
			const tag = strings[buf.readUInt32LE(off + 20)] || '';
			const attrStart = buf.readUInt16LE(off + 24);
			const attrSize = buf.readUInt16LE(off + 26);
			const attrCount = buf.readUInt16LE(off + 28);
			if (tag === wantTag && attrSize >= 20) {
				const base = off + 16 + attrStart;
				const matches = [];
				for (let i = 0; i < attrCount; i++) {
					const a = base + i * attrSize;
					if (a + 20 > off + cs) break;
					const idx = buf.readUInt32LE(a + 4);
					const aname = strings[idx] || '';
					const ares = resIds[idx] || 0;
					const pri = wantAttrs.findIndex(([rid, nm]) => (rid && ares === rid) || aname === nm);
					if (pri >= 0) {
						const vt = buf[a + 15];
						const vd = buf.readUInt32LE(a + 16);
						if (vt === 0x01 && vd) matches.push([pri, { id: vd }]);
						else if (vt === 0x03 && strings[vd]) matches.push([pri, { str: strings[vd] }]);
					}
				}
				if (matches.length) {
					matches.sort((a, b) => a[0] - b[0]);
					return matches.map(([, r]) => r);
				}
			}
		}
		off += cs;
	}
	return [];
}

function lookupArscValues(buf, targetId) {
	if (buf.length < 12 || buf.readUInt16LE(0) !== 0x0002) return [];
	let off = buf.readUInt16LE(2);
	const limit = Math.min(buf.length, buf.readUInt32LE(4));
	const wantPkg = (targetId >>> 24) & 0xff;
	const wantType = (targetId >>> 16) & 0xff;
	const wantEntry = targetId & 0xffff;
	let globalStrings = [];
	const results = [];
	while (off + 8 <= limit) {
		const ct = buf.readUInt16LE(off);
		const ch = buf.readUInt16LE(off + 2);
		const cs = buf.readUInt32LE(off + 4);
		if (cs < 8 || off + cs > limit) break;
		if (ct === 0x0001 && !globalStrings.length) globalStrings = parseResStringPool(buf, off);
		else if (ct === 0x0200 && buf.readUInt32LE(off + 8) === wantPkg) {
			let p = off + ch;
			const pend = off + cs;
			while (p + 8 <= pend) {
				const st = buf.readUInt16LE(p);
				const sh = buf.readUInt16LE(p + 2);
				const ss = buf.readUInt32LE(p + 4);
				if (ss < 8 || p + ss > pend) break;
				if (st === 0x0201) {
					const tid = buf[p + 8];
					const count = buf.readUInt32LE(p + 12);
					const entriesStart = buf.readUInt32LE(p + 16);
					if (tid === wantType && wantEntry < count) {
						const cfgSize = buf.readUInt32LE(p + 20);
						const density = cfgSize >= 18 ? buf.readUInt16LE(p + 36) : 0;
						const rel = buf.readUInt32LE(p + sh + wantEntry * 4);
						if (rel !== 0xffffffff) {
							const e = p + entriesStart + rel;
							if (e + 16 <= p + ss) {
								const esize = buf.readUInt16LE(e);
								const eflags = buf.readUInt16LE(e + 2);
								if ((eflags & 1) === 0 && e + esize + 8 <= p + ss) {
									const vt = buf[e + esize + 3];
									const vd = buf.readUInt32LE(e + esize + 4);
									const rank = densityRank(density);
									if (vt === 0x03 && globalStrings[vd]) results.push([rank, { str: globalStrings[vd] }]);
									else if (vt === 0x01 && vd) results.push([rank, { id: vd }]);
								}
							}
						}
					}
				}
				p += ss;
			}
		}
		off += cs;
	}
	return results.sort((a, b) => b[0] - a[0]);
}

async function readZipEntry(src, name, max) {
	try {
		const { stdout } = await exec('unzip', ['-p', src, name], { timeout: 10000, encoding: 'buffer', maxBuffer: max });
		return stdout?.length ? stdout : null;
	} catch {
		return null;
	}
}

async function resolveApkRef(src, entrySet, arsc, ref, depth = 0) {
	if (depth > 4 || !ref) return null;
	if (ref.str) {
		if (RASTER_RES.test(ref.str) && entrySet.has(ref.str)) return ref.str;
		if (ref.str.toLowerCase().endsWith('.xml') && entrySet.has(ref.str)) {
			const xml = await readZipEntry(src, ref.str, 512 * 1024);
			if (!xml) return null;
			for (const next of [...parseAxmlIconRefs(xml, 'foreground', [[0x01010199, 'drawable']]), ...parseAxmlIconRefs(xml, 'item', [[0x01010199, 'drawable']])]) {
				const found = await resolveApkRef(src, entrySet, arsc, next, depth + 1);
				if (found) return found;
			}
		}
		return null;
	}
	if (ref.id) {
		const cands = lookupArscValues(arsc, ref.id);
		for (const [, v] of cands) if (v.str && RASTER_RES.test(v.str) && entrySet.has(v.str)) return v.str;
		for (const [, v] of cands) {
			const found = await resolveApkRef(src, entrySet, arsc, v, depth + 1);
			if (found) return found;
		}
	}
	return null;
}

function scoreApkEntry(name) {
	const low = name.toLowerCase();
	if (!RASTER_RES.test(low)) return -1000;
	if (BAD_APK_ENTRY.test(low)) return -200;
	const stem = (low.split('/').pop() || low).split('.')[0];
	let score = low.startsWith('res/mipmap') ? 50 : low.startsWith('res/drawable') ? 15 : low.startsWith('res/') ? 0 : -10;
	if (stem === 'ic_launcher_round') score += 80;
	else if (stem === 'ic_launcher') score += 75;
	else if (stem === 'app_icon' || stem === 'icon') score += 65;
	else if (low.includes('ic_launcher_round')) score += 55;
	else if (low.includes('ic_launcher_foreground')) score += 25;
	else if (low.includes('ic_launcher')) score += 45;
	else if (low.includes('launcher') || low.includes('app_icon')) score += 35;
	else if (low.includes('icon') || low.includes('logo')) score += 15;
	if (low.includes('xxxhdpi')) score += 12;
	else if (low.includes('xxhdpi')) score += 10;
	else if (low.includes('xhdpi')) score += 8;
	else if (low.includes('hdpi')) score += 6;
	else if (low.includes('mdpi')) score += 4;
	if (low.endsWith('.png')) score += 4;
	else if (low.endsWith('.webp')) score += 2;
	return score;
}

async function buildApkThumb(src, out) {
	const part = `${out}.${process.pid}.${Date.now()}.part`;
	try {
		const { stdout } = await exec('unzip', ['-Z1', src], { timeout: 10000, maxBuffer: 16 * 1024 * 1024 });
		const entries = stdout.split(/\r?\n/).filter(Boolean);
		const entrySet = new Set(entries);
		let pick = null;
		for (const tool of ['aapt2', 'aapt']) {
			try {
				const { stdout: badging } = await exec(tool, ['dump', 'badging', src], { timeout: 5000, maxBuffer: 4 * 1024 * 1024 });
				let bestDpi = -1;
				for (const line of badging.split(/\r?\n/)) {
					const m = /^application-icon-(\d+):'([^']+)'/.exec(line);
					if (m && Number(m[1]) > bestDpi && RASTER_RES.test(m[2]) && entrySet.has(m[2])) {
						bestDpi = Number(m[1]);
						pick = m[2];
					}
				}
				if (pick) break;
			} catch {}
		}
		if (!pick && entrySet.has('AndroidManifest.xml') && entrySet.has('resources.arsc')) {
			const [manifest, arsc] = await Promise.all([
				readZipEntry(src, 'AndroidManifest.xml', 4 * 1024 * 1024),
				readZipEntry(src, 'resources.arsc', 32 * 1024 * 1024),
			]);
			if (manifest && arsc) {
				const refs = parseAxmlIconRefs(manifest, 'application', [[0x01010002, 'icon'], [0x0101052c, 'roundIcon']]);
				for (const r of refs) {
					const found = await resolveApkRef(src, entrySet, arsc, r, 0);
					if (found) { pick = found; break; }
				}
			}
		}
		if (!pick) {
			let bestScore = 0;
			for (const name of entries) {
				const sc = scoreApkEntry(name);
				if (sc > bestScore) { bestScore = sc; pick = name; }
			}
		}
		if (!pick) return false;
		const rawBuf = await readZipEntry(src, pick, 8 * 1024 * 1024);
		if (!rawBuf?.length) return false;
		await fs.writeFile(part, rawBuf);
		await fs.rename(part, out);
		return true;
	} catch {
		await fs.rm(part, { force: true }).catch(() => {});
		return false;
	}
}

async function buildThumb(src, out, { isVideo, isAudio }) {
	const part = `${out}.${process.pid}.${Date.now()}.part`;
	const run = async (args) => {
		await exec('ffmpeg', args, { timeout: 15000, maxBuffer: 1024 * 1024 });
		const st = await fs.stat(part).catch(() => null);
		if (!st?.size) throw new Error('Empty thumbnail');
	};
	const base = (extra = []) => ['-v', 'error', '-y', ...extra, '-i', src, ...(isAudio ? ['-an'] : []), '-vf', 'scale=320:-2', '-q:v', '5', '-frames:v', '1', '-f', 'image2', part];
	try {
		if (isVideo) await run(base(['-ss', '1'])).catch(() => run(base()));
		else await run(base());
		await fs.rename(part, out);
		return true;
	} catch {
		await fs.rm(part, { force: true }).catch(() => {});
		return false;
	}
}

async function search(res, body) {
	const { dir, query = '', recursive = false, names = true, content = false, hidden = true } = body;
	const needle = String(query).trim().toLowerCase();
	if (typeof dir !== 'string' || !dir || !needle) return res.json({ files: [] });
	if (!(await fs.stat(dir)).isDirectory()) return fail(res, 400, 'Search root is not a directory');

	const found = [];
	const stack = [{ target: path.resolve(dir), depth: 0 }];
	const maxDepth = recursive ? 6 : 0;
	const maxResults = 200;

	while (stack.length && found.length < maxResults) {
		const { target, depth } = stack.pop();
		const rows = await fs.readdir(target, { withFileTypes: true }).catch(() => []);
		for (const row of rows) {
			if (found.length >= maxResults) break;
			if (!hidden && row.name.startsWith('.')) continue;
			const full = path.join(target, row.name);
			let matched = names && row.name.toLowerCase().includes(needle);
			const isDir = row.isDirectory();

			if (!matched && content && row.isFile()) {
				const st = await fs.stat(full).catch(() => null);
				if (st && st.size > 0 && st.size <= 512 * 1024) {
					const buf = await fs.readFile(full).catch(() => null);
					if (buf && !buf.subarray(0, 512).includes(0) && buf.toString('utf8').toLowerCase().includes(needle)) {
						matched = true;
					}
				}
			}

			if (matched) {
				const stat = await fs.stat(full).catch(() => fs.lstat(full).catch(() => null));
				const mime = path.extname(row.name).toLowerCase() === '.ts' ? await tsMime(full, stat) : null;
				found.push(meta(row.name, full, stat, row, null, null, mime));
			}

			if (isDir && depth < maxDepth && !SKIP_DIRS.has(row.name)) {
				stack.push({ target: full, depth: depth + 1 });
			}
		}
	}
	return res.json({ files: found });
}

async function gitInfo(res, body) {
	const { dir, cmd, branch: targetBranch } = body;
	if (typeof dir !== 'string' || !dir || isRemote(dir) || parseArchivePath(dir)) return res.json({ isRepo: false });
	const stat = await fs.stat(dir).catch(() => null);
	if (!stat?.isDirectory()) return res.json({ isRepo: false });

	const git = (cwd, args, timeout = 3000) => exec('git', ['-C', cwd, ...args], { timeout, maxBuffer: 1024 * 1024 }).then((r) => r.stdout, () => null);
	const root = (await git(dir, ['rev-parse', '--show-toplevel']))?.trim();
	if (!root) return res.json({ isRepo: false });

	let actionMessage = null;
	if (cmd) {
		const netOpts = { timeout: 30000, maxBuffer: 2 * 1024 * 1024 };
		try {
			if (cmd === 'fetch') {
				await exec('git', ['-C', root, 'fetch', '--all', '--prune'], netOpts);
				actionMessage = 'Fetched latest refs from remotes';
			} else if (cmd === 'pull') {
				const { stdout } = await exec('git', ['-C', root, 'pull', '--ff-only'], netOpts);
				actionMessage = stdout.trim().split(/\r?\n/).at(-1) || 'Pulled latest changes';
			} else if (cmd === 'push') {
				await exec('git', ['-C', root, 'push'], netOpts);
				actionMessage = 'Pushed commits to remote';
			} else if (cmd === 'checkout') {
				const refs = (await git(root, ['for-each-ref', '--format=%(refname:short)', 'refs/heads'])) || '';
				const valid = new Set(refs.split(/\r?\n/).map((b) => b.trim()).filter(Boolean));
				if (typeof targetBranch !== 'string' || !valid.has(targetBranch)) {
					return fail(res, 400, 'Invalid local branch');
				}
				await exec('git', ['-C', root, 'checkout', targetBranch], netOpts);
				actionMessage = `Switched to ${targetBranch}`;
			} else {
				return fail(res, 400, 'Invalid git action');
			}
		} catch (err) {
			return fail(res, 500, (err.stderr || err.stdout || err.message || 'Git command failed').trim().split(/\r?\n/)[0]);
		}
	}

	const [branchRaw, branchesRaw, headRaw, logRaw, remoteRaw, statusRaw, tagRaw, countRaw, stashRaw] = await Promise.all([
		git(root, ['branch', '--show-current']),
		git(root, ['for-each-ref', '--format=%(refname:short)', 'refs/heads']),
		git(root, ['rev-parse', '--short', 'HEAD']),
		git(root, ['log', '-1', '--format=%H%x1f%h%x1f%an%x1f%ae%x1f%aI%x1f%ar%x1f%s%x1f%b']),
		git(root, ['remote', '-v']),
		git(root, ['status', '--porcelain=v1', '-b']),
		git(root, ['describe', '--tags', '--exact-match']),
		git(root, ['rev-list', '--count', 'HEAD']),
		git(root, ['stash', 'list']),
	]);

	const branchName = branchRaw?.trim() || '';
	const branches = (branchesRaw || '').split(/\r?\n/).map((b) => b.trim()).filter(Boolean);
	const shortHead = headRaw?.trim() || null;
	const detached = !branchName && Boolean(shortHead);
	const [hash, shortHash, author, email, date, relativeDate, subject, commitBody] = logRaw
		? logRaw.trimEnd().split('\x1f')
		: [null, shortHead, null, null, null, null, null, ''];

	const remoteMap = new Map();
	for (const line of (remoteRaw || '').split(/\r?\n/)) {
		const m = /^(\S+)\s+(\S+)\s+\((fetch|push)\)$/.exec(line.trim());
		if (!m) continue;
		const row = remoteMap.get(m[1]) || { name: m[1], fetch: null, push: null };
		row[m[3]] = m[2];
		remoteMap.set(m[1], row);
	}

	let ahead = 0, behind = 0, upstream = null;
	const dirty = { staged: 0, modified: 0, untracked: 0, conflicts: 0, total: 0 };
	for (const line of (statusRaw || '').split(/\r?\n/)) {
		if (!line) continue;
		if (line.startsWith('## ')) {
			const up = /^##\s+[^.\s]+\.\.\.([^\s]+)/.exec(line);
			if (up) upstream = up[1];
			const ah = /ahead (\d+)/.exec(line);
			const bh = /behind (\d+)/.exec(line);
			if (ah) ahead = Number(ah[1]);
			if (bh) behind = Number(bh[1]);
			continue;
		}
		const xy = line.slice(0, 2);
		if (xy === '??') dirty.untracked++;
		else if (xy === 'UU' || xy === 'AA' || xy === 'DD' || xy.includes('U')) dirty.conflicts++;
		else {
			if (xy[0] !== ' ') dirty.staged++;
			if (xy[1] !== ' ') dirty.modified++;
		}
		dirty.total++;
	}

	return res.json({
		isRepo: true,
		actionMessage,
		root,
		name: path.basename(root),
		branch: branchName || (detached ? `detached@${shortHash}` : 'HEAD'),
		branches,
		detached,
		upstream,
		tag: tagRaw?.trim() || null,
		ahead,
		behind,
		hash: hash || null,
		shortHash: shortHash || shortHead || null,
		author: author || null,
		email: email || null,
		date: date || null,
		relativeDate: relativeDate || null,
		subject: subject || (hash ? '' : 'No commits yet'),
		body: (commitBody || '').trim(),
		commitCount: countRaw ? Number(countRaw.trim()) || 0 : 0,
		stashCount: stashRaw ? stashRaw.split(/\r?\n/).filter(Boolean).length : 0,
		dirty,
		remotes: [...remoteMap.values()],
	});
}

async function tsMime(file, stat) {
	if (!stat?.isFile()) return null;
	if (stat.size < 188) return 'text/typescript';
	let fh;
	try {
		fh = await fs.open(file, 'r');
		const buf = Buffer.alloc(Math.min(stat.size, 576));
		const { bytesRead: len } = await fh.read(buf, 0, buf.length, 0);
		if (len >= 377 && buf[0] === 0x47 && buf[188] === 0x47 && buf[376] === 0x47) return 'video/mp2t';
		if (len >= 389 && buf[4] === 0x47 && buf[196] === 0x47 && buf[388] === 0x47) return 'video/mp2t';
		if (len >= 188 && buf[0] === 0x47 && buf.subarray(0, 188).includes(0)) return 'video/mp2t';
		return 'text/typescript';
	} catch {
		return 'text/typescript';
	} finally {
		await fh?.close();
	}
}

function meta(name, target, stat, entry, sizes, prefix, mime = null) {
	const dir = stat ? stat.isDirectory() : entry?.isDirectory?.() ?? false;
	const zip = Boolean(sizes);
	return {
		name,
		path: zip ? `${target}!/${prefix}${name}` : target,
		isDirectory: dir,
		isFile: zip ? !dir : stat ? stat.isFile() : entry?.isFile?.() ?? false,
		isSymbolicLink: zip ? false : Boolean(entry?.isSymbolicLink?.()),
		size: dir ? 0 : zip ? sizes.get(prefix + name) ?? 0 : stat?.size ?? 0,
		extension: path.extname(name).toLowerCase(),
		...(mime ? { mime } : {}),
		isHidden: name.startsWith('.'),
		createdAt: stat?.birthtime ?? null,
		modifiedAt: stat?.mtime ?? null,
		accessedAt: stat?.atime ?? null,
		permissions: stat ? (stat.mode & 0o777).toString(8) : null,
		uid: stat?.uid ?? null,
		gid: stat?.gid ?? null,
		inode: stat?.ino ?? null,
	};
}