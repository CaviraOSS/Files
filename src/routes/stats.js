import fs from 'node:fs';
import path from 'node:path';
import os from 'node:os';
import { analyzeStorage } from '../handlers/fs.analyze.js';
import moveToTrash from '../utils/trash.js';
import { cacheDir, fmtBytes } from '../utils/shared.js';

const META = cacheDir('meta');
const HOME = path.join(META, 'home.json');
const STATS = path.join(META, 'home_refined.json');
const CACHE = path.join(META, 'manage_cache.json');
const HOME_RE = /^(\/home\/[^/]+\/)/;
const MB = 1024 * 1024;
const DAY = 86_400_000;
const UNITS = ['B', 'KB', 'MB', 'GB', 'TB'];
const LABELS = {
	videos: { label: 'Videos', icon: 'play', dot: 'bg-indigo-400', bar: 'bg-indigo-400/70' },
	photos: { label: 'Photos & Images', icon: 'picture', dot: 'bg-emerald-400', bar: 'bg-emerald-400/70' },
	audio: { label: 'Audio & Music', icon: 'music', dot: 'bg-amber-400', bar: 'bg-amber-400/70' },
	archives: { label: 'Archives & ISOs', icon: 'code', dot: 'bg-rose-400', bar: 'bg-rose-400/70' },
	docs: { label: 'Documents', icon: 'textFile', dot: 'bg-sky-400', bar: 'bg-sky-400/70' },
	other: { label: 'Other Files', icon: 'folder', dot: 'bg-zinc-400', bar: 'bg-zinc-400/70' },
};
const CATEGORIES = [
	{ id: 'node_modules', label: 'node_modules', group: 'Developer', icon: 'code', type: 'dir', description: 'Project dependency folders that can be reinstalled anytime', rootRegex: /^(.*\/node_modules)(?:\/|$)/ },
	{ id: 'js_pkg_caches', label: 'JS Package Caches', group: 'Developer', icon: 'code', type: 'dir', description: 'npm, pnpm, Yarn, and Bun global stores & caches', rootRegex: /^(\/home\/[^/]+\/(?:\.npm|\.pnpm-store|\.yarn|\.bun|\.local\/share\/pnpm|\.cache\/(?:npm|pnpm|yarn)))(?:\/|$)/ },
	{ id: 'build_outputs', label: 'Build Outputs', group: 'Developer', icon: 'code', type: 'dir', description: 'Generated dist, build, .next, .nuxt, and .svelte-kit folders', rootRegex: /^(.*\/(?:\.next|\.nuxt|\.svelte-kit|dist|build))(?:\/|$)/ },
	{ id: 'dev_caches', label: 'Caches (~/.cache)', group: 'Developer', icon: 'folder', type: 'dir', description: 'Top-level application and package manager cache directories', rootRegex: /^(\/home\/[^/]+\/\.cache\/[^/]+)(?:\/|$)/ },
	{ id: 'git_repos', label: 'Git Metadata (.git)', group: 'Developer', icon: 'code', type: 'dir', description: 'Git object stores and repository histories', rootRegex: /^(.*\/\.git)(?:\/|$)/ },
	{ id: 'python_venvs', label: 'Python Virtual Envs', group: 'Developer', icon: 'code', type: 'dir', description: 'Local venv, .venv, and conda environments', rootRegex: /^(.*\/(?:\.?venv|miniconda3?|anaconda3?))(?:\/|$)/ },
	{ id: 'rust_targets', label: 'Rust Build Targets', group: 'Developer', icon: 'code', type: 'dir', description: 'Compiled Rust target directories', rootRegex: /^(.*\/target)(?:\/(?:debug|release)(?:\/|$))/ },
	{ id: 'java_gradle', label: 'Java & Android', group: 'Developer', icon: 'code', type: 'dir', description: 'Gradle, Maven (.m2), and Android SDK caches', rootRegex: /^(\/home\/[^/]+\/(?:\.gradle|\.m2|\.android))(?:\/|$)/ },
	{ id: 'go_cache', label: 'Go Packages', group: 'Developer', icon: 'code', type: 'dir', description: 'Go module caches and build artifacts', rootRegex: /^(\/home\/[^/]+\/(?:go\/pkg|\.cache\/go-build))(?:\/|$)/ },
	{ id: 'flatpak_snap', label: 'Flatpak & Snap', group: 'Developer', icon: 'folder', type: 'dir', description: 'Sandboxed app runtimes and data', rootRegex: /^(\/home\/[^/]+\/(?:\.local\/share\/flatpak|\.var\/app|snap))(?:\/|$)/ },
	{ id: 'large_files', label: 'Large Files (>100 MB)', group: 'Files', icon: 'folder', type: 'file', description: 'Individual files taking up more than 100 MB of space', minSize: 100 * MB },
	{ id: 'iso_images', label: 'ISO & Disk Images', group: 'Files', icon: 'code', type: 'file', description: 'OS installers, VM disks, and raw disk images', extensions: ['.iso', '.img', '.dmg', '.vdi', '.vmdk', '.qcow2'] },
	{ id: 'archives', label: 'Archives & Packages', group: 'Files', icon: 'folder', type: 'file', description: 'Compressed archives and installer packages', extensions: ['.zip', '.tar', '.gz', '.tgz', '.xz', '.bz2', '.7z', '.rar', '.deb', '.rpm', '.appimage'] },
	{ id: 'videos', label: 'Large Videos', group: 'Files', icon: 'play', type: 'file', description: 'Video files larger than 20 MB', extensions: ['.mp4', '.mkv', '.avi', '.mov', '.webm', '.m4v', '.ts'], minSize: 20 * MB },
	{ id: 'audio', label: 'Audio & Music', group: 'Files', icon: 'music', type: 'file', description: 'Audio files larger than 10 MB', extensions: ['.mp3', '.flac', '.wav', '.ogg', '.opus', '.m4a', '.aac'], minSize: 10 * MB },
	{ id: 'images', label: 'Large Photos & RAW', group: 'Files', icon: 'picture', type: 'file', description: 'Image and RAW files larger than 5 MB', extensions: ['.jpg', '.jpeg', '.png', '.webp', '.tiff', '.tif', '.heic', '.raw', '.cr2', '.nef', '.arw', '.dng', '.psd'], minSize: 5 * MB },
	{ id: 'logs_temp', label: 'Logs & Temp Files', group: 'Files', icon: 'textFile', type: 'file', description: 'Log, temporary, and backup files over 1 MB', extensions: ['.log', '.tmp', '.temp', '.bak', '.old', '.swp', '.dmp'], minSize: MB },
	{ id: 'old_files', label: 'Old Files (>6 Months)', group: 'Files', icon: 'textFile', type: 'file', description: 'Files over 10 MB untouched for more than 180 days', minSize: 10 * MB, olderThanMs: 180 * DAY },
];

fs.mkdirSync(META, { recursive: true });
let mem = null;

app.get('/api/v1/manage/categories', (req, res) => {
	try { res.json({ categories: loadCache(req.query.refresh === '1').categories }); }
	catch (err) { res.status(500).json({ error: err.message }); }
});

app.get('/api/v1/manage/items', (req, res) => {
	try {
		const cache = loadCache(req.query.refresh === '1');
		const cat = cache.categories.find((c) => c.id === req.query.category);
		if (!cat) return res.status(400).json({ error: 'Invalid category' });
		res.json({ category: cat, items: cache.itemsByCategory[cat.id] ?? [] });
	} catch (err) { res.status(500).json({ error: err.message }); }
});

app.post('/api/v1/manage/delete', async (req, res) => {
	try {
		const paths = req.body?.paths;
		if (!Array.isArray(paths) || !paths.length) return res.status(400).json({ error: 'No paths provided' });
		const deleted = [], failed = [], home = os.homedir();

		for (const raw of paths) {
			const target = path.resolve(String(raw));
			const rel = path.relative(home, target);
			if (!rel || rel === '..' || rel.startsWith(`..${path.sep}`) || path.isAbsolute(rel)) {
				failed.push({ path: raw, error: 'Path outside the user home is not allowed' });
				continue;
			}
			try { await moveToTrash(target); deleted.push(target); }
			catch (err) { failed.push({ path: target, error: err.message }); }
		}

		if (deleted.length && mem) {
			const set = new Set(deleted);
			for (const cat of mem.categories) {
				let count = 0, bytes = 0;
				mem.itemsByCategory[cat.id] = (mem.itemsByCategory[cat.id] ?? []).filter((item) => {
					const hit = set.has(item.path) || deleted.some((d) => item.path.startsWith(`${d}/`));
					if (!hit) return true;
					count++; bytes += item.size;
					return false;
				});
				if (count) {
					cat.count = Math.max(0, cat.count - count);
					cat.totalBytes = Math.max(0, cat.totalBytes - bytes);
					cat.sizeLabel = fmt(cat.totalBytes);
				}
			}
			fs.writeFileSync(CACHE, JSON.stringify(mem), 'utf-8');
		}
		if (deleted.length && fs.existsSync(STATS)) fs.unlinkSync(STATS);
		res.json({ deleted, failed });
	} catch (err) { res.status(500).json({ error: err.message }); }
});

app.get('/api/v1/stats', async (_req, res) => {
	try {
		if (!fs.existsSync(HOME)) return res.status(404).json({ error: 'Home metadata cache not found', path: HOME });
		if (fs.existsSync(STATS) && fs.statSync(HOME).mtimeMs <= fs.statSync(STATS).mtimeMs) {
			return res.json(JSON.parse(fs.readFileSync(STATS, 'utf-8')));
		}

		const rootMount = process.platform === 'win32' ? (path.parse(os.homedir()).root || 'C:\\') : '/';
		const [analysis, disk] = await Promise.all([analyzeStorage(HOME), fs.promises.statfs(rootMount)]);
		const total = disk.blocks * disk.bsize;
		const free = disk.bfree * disk.bsize;
		const avail = disk.bavail * disk.bsize;
		const used = total - free;
		const homeBytes = analysis.grandTotalBytes;
		const devBytes = analysis.devCacheCategories.reduce((s, x) => s + x.bytes, 0);
		const pct = (bytes) => (bytes / (homeBytes || 1)) * 100;

		const out = {
			disk: {
				totalBytes: total, freeBytes: free, availableBytes: avail, usedBytes: used, homeBytes,
				totalGB: gb(total), freeGB: gb(free), usedGB: gb(used), homeGB: gb(homeBytes),
				homeFiles: analysis.grandTotalFiles, devCacheBytes: devBytes,
			},
			mediaCategories: analysis.mediaCategories.map((x) => ({ ...x, ...LABELS[x.id], sizeGB: gb(x.bytes), sizeLabel: fmt(x.bytes), pct: pct(x.bytes) })),
			devCacheCategories: analysis.devCacheCategories.map((x) => ({ ...x, sizeLabel: fmt(x.bytes), pct: pct(x.bytes) })),
			diskSegments: [
				{ label: 'Home usage', gb: gb(homeBytes), color: 'bg-cyan-400' },
				{ label: 'System (/)', gb: Math.max(0, gb(used) - gb(homeBytes)), color: 'bg-zinc-700' },
			],
			hardlinksSkipped: analysis.hardlinksSkipped,
			elapsedMs: analysis.elapsedMs,
		};
		fs.writeFileSync(STATS, JSON.stringify(out, null, 2), 'utf-8');
		res.json(out);
	} catch (err) {
		console.error('Storage stats API error:', err.message);
		res.status(500).json({ error: 'Failed to analyze storage', details: err.message });
	}
});

function gb(bytes) {
	return bytes / 1024 ** 3;
}

function fmt(bytes) {
	return fmtBytes(bytes, 2);
}

function collect(index, cat) {
	const now = Date.now();
	if (cat.type === 'dir') {
		const groups = new Map();
		for (const dir in index) {
			const normDir = dir.replaceAll('\\', '/');
			const m = normDir.match(cat.rootRegex);
			if (!m) continue;
			const root = m[1], entry = index[dir];
			const g = groups.get(root) ?? { path: root, name: path.basename(root), parent: path.dirname(root), size: 0, files: 0, mtimeMs: entry.mtimeMs || 0, isDir: true };
			if (entry.mtimeMs > g.mtimeMs) g.mtimeMs = entry.mtimeMs;
			for (const f in entry.files) { g.size += entry.files[f].size || 0; g.files++; }
			groups.set(root, g);
		}
		return [...groups.values()].filter((g) => g.size > 0).sort((a, b) => b.size - a.size);
	}

	const items = [], seen = new Set();
	for (const dir in index) {
		const files = index[dir].files;
		for (const f in files) {
			const st = files[f], size = st.size || 0;
			if (st.ino && seen.has(st.ino)) continue;
			if (st.ino) seen.add(st.ino);
			if (cat.minSize && size < cat.minSize) continue;
			if (cat.olderThanMs && now - (st.mtimeMs || now) < cat.olderThanMs) continue;
			if (cat.extensions && !cat.extensions.some((ext) => f.toLowerCase().endsWith(ext))) continue;
			items.push({ path: `${dir}/${f}`, name: f, parent: dir, size, mtimeMs: st.mtimeMs || 0, isDir: false });
		}
	}
	return items.sort((a, b) => b.size - a.size);
}

function loadCache(refresh = false) {
	if (!fs.existsSync(HOME)) throw new Error(`Home metadata cache not found at ${HOME}`);
	const mtime = fs.statSync(HOME).mtimeMs;
	if (!refresh && mem?.sourceMtimeMs === mtime) return mem;
	if (!refresh && fs.existsSync(CACHE)) {
		try {
			const disk = JSON.parse(fs.readFileSync(CACHE, 'utf-8'));
			if (disk.sourceMtimeMs === mtime) return (mem = disk);
		} catch {}
	}

	const index = JSON.parse(fs.readFileSync(HOME, 'utf-8'));
	const categories = [], itemsByCategory = {};
	for (const cat of CATEGORIES) {
		const items = collect(index, cat);
		const total = items.reduce((s, x) => s + x.size, 0);
		categories.push({ id: cat.id, label: cat.label, group: cat.group, icon: cat.icon, type: cat.type, description: cat.description, count: items.length, totalBytes: total, sizeLabel: fmt(total) });
		itemsByCategory[cat.id] = items.slice(0, 500);
	}
	mem = { sourceMtimeMs: mtime, categories, itemsByCategory };
	fs.writeFileSync(CACHE, JSON.stringify(mem), 'utf-8');
	return mem;
}