import fs from 'node:fs/promises';
import os from 'node:os';
import path from 'node:path';
import { cacheDir, cacheRoot, dataRoot } from '../utils/shared.js';

const TABLE = 'config';
const ALL_KEY = 'all';
const ROUTE = '/api/v1/config';

const VIEW_MODES = new Set(['list', 'grid', 'columns']);
const SORT_KEYS = new Set(['name', 'modified', 'created', 'accessed', 'size', 'type', 'extension', 'permissions', 'owner']);
const GROUP_KEYS = new Set(['none', 'name', 'type', 'extension', 'date', 'created', 'accessed', 'size', 'permissions', 'owner']);
const SEARCH_SCOPES = new Set(['here', 'all']);
const SIDEBAR_STYLES = new Set(['classic', 'tree']);
const TRASH_MODES = new Set(['device', 'host']);
const UPDATE_CHANNELS = new Set(['releases', 'commits']);
const COLOR_RE = /^(transparent|#[0-9a-fA-F]{3,4}|#[0-9a-fA-F]{6}|#[0-9a-fA-F]{8}|rgba?\([^)]+\))$/;

const DEFAULT_BLUR = {
	enabled: true,
	windowEnabled: false,
	window: 16,
	modal: 24,
	canvas: 0,
	md: 12,
	lg: 16,
	xl: 24,
};

const DEFAULT_ANIM = {
	enabled: true,
	pulse: true,
	scale: 1,
	fast: 100,
	normal: 150,
	slow: 200,
	slower: 300,
};

const DEFAULT_THEME = {
	bgWindow: '#000000',
	bgModal: '#000000',
	bgCanvas: '#09090b',
	bgSurface: '#18181b',
	bgRaised: '#27272a',
	bgBorder: '#3f3f46',
	bgOverlay: '#ffffff',
	textBright: '#f4f4f5',
	textStrong: '#e4e4e7',
	textPrimary: '#d4d4d8',
	textSecondary: '#a1a1aa',
	textMuted: '#71717a',
	textFaint: '#52525b',
	accentDanger: '#f87171',
	accentWarning: '#fbbf24',
	accentSuccess: '#34d399',
	accentInfo: '#38bdf8',
};

const DEFAULT_KEYBINDS = {
	navBack: 'Alt+ArrowLeft',
	navForward: 'Alt+ArrowRight',
	navUp: 'Backspace',
	editPath: 'Ctrl+L',
	focusPath: 'F6',
	refresh: 'F5',
	openItem: 'Enter',
	newTab: 'Ctrl+T',
	closeTab: 'Ctrl+W',
	selectAll: 'Ctrl+A',
	copy: 'Ctrl+C',
	cut: 'Ctrl+X',
	trash: 'Delete',
	deletePermanent: 'Shift+Delete',
	openTerminal: 'F4',
	newFolder: 'Ctrl+Shift+N',
	rename: 'F2',
	undo: 'Ctrl+Z',
	redo: 'Ctrl+Y',
	toggleHidden: 'Ctrl+H',
	toggleSearch: 'Ctrl+F',
	toggleDetails: 'Alt+Enter',
	viewList: 'Ctrl+1',
	viewGrid: 'Ctrl+2',
	viewColumns: 'Ctrl+3',
	zoomIn: 'Ctrl+=',
	zoomOut: 'Ctrl+-',
	zoomReset: 'Ctrl+0',
	reloadApp: 'Ctrl+R',
	splitRight: 'Ctrl+Shift+D',
	splitDown: 'Ctrl+Shift+E',
	closePanel: 'Ctrl+Shift+W',
	focusPanelLeft: 'Ctrl+Alt+ArrowLeft',
	focusPanelRight: 'Ctrl+Alt+ArrowRight',
	focusPanelUp: 'Ctrl+Alt+ArrowUp',
	focusPanelDown: 'Ctrl+Alt+ArrowDown',
	swapPanelNext: 'Ctrl+Shift+S',
	balancePanels: 'Ctrl+Shift+B',
};

const DEFAULTS = {
	appearance: {
		zoom: 1,
		sidebarWidth: 256,
		detailsWidth: 320,
		windowOpacity: 1,
		modalOpacity: 0.5,
		brightness: 100,
		sidebarStyle: 'classic',
	},
	files: {
		viewMode: 'grid',
		gridDisplaySize: 150,
		sortKey: 'name',
		sortDir: 1,
		foldersFirst: true,
		naturalSort: true,
		hiddenLast: false,
		groupBy: 'none',
		showHidden: true,
		showDotFiles: true,
		showFolders: true,
		showExtensions: true,
		showThumbnails: true,
		showApkIcons: true,
		showHoverPreviews: true,
		loopGifs: false,
		openMediaInApp: true,
		showHiddenBadges: true,
		showSearch: false,
		searchScope: 'here',
		doubleClickOpen: true,
		perDirConfig: false,
		showCommandBar: true,
	},
	general: {
		defaultHome: '',
		confirmPermanentDelete: true,
		restoreTabs: true,
		modalsInNewWindow: false,
		autoHideOpsModal: true,
		updateChannel: 'releases',
		checkUpdatesOnBoot: true,
		autoUpdate: false,
		indexEnabled: true,
		indexBackground: false,
		indexThreads: 2,
		indexDelayMs: 5,
		indexIntervalMins: 30,
		preferredTerminal: '',
		terminalOrder: [],
		preferAdb: true,
		trashModeMtp: 'device',
		trashModeAdb: 'device',
		trashModeDrives: 'device',
		sizeUnit: 'iec',
	},
	keybinds: { ...DEFAULT_KEYBINDS },
	theme: { ...DEFAULT_THEME },
	blur: { ...DEFAULT_BLUR },
	animations: { ...DEFAULT_ANIM },
	places: { order: [], custom: [] },
};

const KEYS = Object.keys(DEFAULTS);

const clamp = (val, min, max, fallback, dec = 0) => {
	const num = Number(val);
	if (!Number.isFinite(num)) return fallback;
	const out = Math.min(max, Math.max(min, num));
	return dec > 0 ? Number(out.toFixed(dec)) : Math.round(out);
};

const bool = (val, fallback) => (typeof val === 'boolean' ? val : fallback);
const pick = (val, allowed, fallback) => (allowed.has(val) ? val : fallback);

function normPath(raw) {
	const s = String(raw || '').trim().replaceAll('\\', '/').replace(/\/+/g, '/');
	if (/^[a-zA-Z]:\/?$/.test(s)) return `${s[0]}:/`;
	return s.length > 1 ? s.replace(/\/$/, '') : s;
}

function cacheDirs() {
	const tmp = os.tmpdir();
	return {
		thumbnails: cacheDir('thumbnails'),
		smart: cacheDir('smart'),
		mtp: path.join(tmp, 'files-mtp_cache'),
		adb: path.join(tmp, 'files-adb_cache'),
		archives: path.join(tmp, 'files-idkMan-someRandomArchiveFile'),
	};
}

function sanitize(key, raw = {}, base = DEFAULTS[key]) {
	const src = raw && typeof raw === 'object' ? raw : {};
	if (key === 'appearance') {
		return {
			zoom: clamp(src.zoom ?? base.zoom, 0.7, 1.5, base.zoom, 2),
			sidebarWidth: clamp(src.sidebarWidth ?? base.sidebarWidth, 160, 600, base.sidebarWidth),
			detailsWidth: clamp(src.detailsWidth ?? base.detailsWidth, 220, 640, base.detailsWidth),
			windowOpacity: clamp(src.windowOpacity ?? base.windowOpacity, 0, 1, base.windowOpacity, 2),
			modalOpacity: clamp(src.modalOpacity ?? base.modalOpacity, 0, 1, base.modalOpacity, 2),
			brightness: clamp(src.brightness ?? base.brightness, 50, 200, base.brightness),
			sidebarStyle: pick(src.sidebarStyle, SIDEBAR_STYLES, base.sidebarStyle),
		};
	}
	if (key === 'files') {
		const sortDir = src.sortDir === -1 || src.sortDir === 1 ? src.sortDir : base.sortDir;
		return {
			viewMode: pick(src.viewMode, VIEW_MODES, base.viewMode),
			gridDisplaySize: clamp(src.gridDisplaySize ?? base.gridDisplaySize, 120, 500, base.gridDisplaySize),
			sortKey: pick(src.sortKey, SORT_KEYS, base.sortKey),
			sortDir,
			foldersFirst: bool(src.foldersFirst, base.foldersFirst),
			naturalSort: bool(src.naturalSort, base.naturalSort),
			hiddenLast: bool(src.hiddenLast, base.hiddenLast),
			groupBy: pick(src.groupBy, GROUP_KEYS, base.groupBy),
			showHidden: bool(src.showHidden, base.showHidden),
			showDotFiles: bool(src.showDotFiles, base.showDotFiles),
			showFolders: bool(src.showFolders, base.showFolders),
			showExtensions: bool(src.showExtensions, base.showExtensions),
			showThumbnails: bool(src.showThumbnails, base.showThumbnails),
			showApkIcons: bool(src.showApkIcons, base.showApkIcons),
			showHoverPreviews: bool(src.showHoverPreviews, base.showHoverPreviews),
			loopGifs: bool(src.loopGifs, base.loopGifs),
			openMediaInApp: bool(src.openMediaInApp, base.openMediaInApp),
			showHiddenBadges: bool(src.showHiddenBadges, base.showHiddenBadges),
			showSearch: bool(src.showSearch, base.showSearch),
			searchScope: pick(src.searchScope, SEARCH_SCOPES, base.searchScope),
			doubleClickOpen: bool(src.doubleClickOpen, base.doubleClickOpen),
			perDirConfig: bool(src.perDirConfig, base.perDirConfig),
			showCommandBar: bool(src.showCommandBar, base.showCommandBar),
		};
	}
	if (key === 'general') {
		const home = typeof src.defaultHome === 'string' ? src.defaultHome.trim() : base.defaultHome;
		return {
			defaultHome: home ? normPath(home) : '',
			confirmPermanentDelete: bool(src.confirmPermanentDelete, base.confirmPermanentDelete),
			restoreTabs: bool(src.restoreTabs, base.restoreTabs),
			modalsInNewWindow: bool(src.modalsInNewWindow, base.modalsInNewWindow),
			autoHideOpsModal: bool(src.autoHideOpsModal, base.autoHideOpsModal),
			updateChannel: pick(src.updateChannel, UPDATE_CHANNELS, base.updateChannel || 'releases'),
			checkUpdatesOnBoot: bool(src.checkUpdatesOnBoot, base.checkUpdatesOnBoot ?? true),
			autoUpdate: bool(src.autoUpdate, base.autoUpdate ?? false),
			indexEnabled: bool(src.indexEnabled, base.indexEnabled ?? true),
			indexBackground: bool(src.indexBackground, base.indexBackground ?? false),
			indexThreads: Math.max(1, Math.min(16, Math.round(Number(src.indexThreads ?? base.indexThreads ?? 2)))),
			indexDelayMs: Math.max(0, Math.min(200, Math.round(Number(src.indexDelayMs ?? base.indexDelayMs ?? 5)))),
			indexIntervalMins: Math.max(5, Math.min(1440, Math.round(Number(src.indexIntervalMins ?? base.indexIntervalMins ?? 30)))),
			preferredTerminal: typeof src.preferredTerminal === 'string' ? src.preferredTerminal.trim().slice(0, 64) : (base.preferredTerminal ?? ''),
			terminalOrder: Array.isArray(src.terminalOrder)
				? [...new Set(src.terminalOrder.filter((t) => typeof t === 'string' && t.trim()).map((t) => t.trim().slice(0, 64)))].slice(0, 50)
				: [...(base.terminalOrder || [])],
			preferAdb: bool(src.preferAdb, base.preferAdb),
			trashModeMtp: pick(src.trashModeMtp, TRASH_MODES, base.trashModeMtp || 'device'),
			trashModeAdb: pick(src.trashModeAdb, TRASH_MODES, base.trashModeAdb || 'device'),
			trashModeDrives: pick(src.trashModeDrives, TRASH_MODES, base.trashModeDrives || 'device'),
			sizeUnit: pick(src.sizeUnit, ['iec', 'si', 'bit-iec', 'bit-si'], base.sizeUnit || 'iec'),
		};
	}
	if (key === 'keybinds') {
		const out = {};
		for (const id of Object.keys(DEFAULT_KEYBINDS)) {
			const val = src[id];
			out[id] = typeof val === 'string' ? val.trim().slice(0, 64) : (base[id] ?? DEFAULT_KEYBINDS[id]);
		}
		return out;
	}
	if (key === 'theme') {
		const out = {};
		for (const id of Object.keys(DEFAULT_THEME)) {
			const val = typeof src[id] === 'string' ? src[id].trim().toLowerCase() : '';
			out[id] = COLOR_RE.test(val) ? val : (base[id] ?? DEFAULT_THEME[id]);
		}
		return out;
	}
	if (key === 'blur') {
		return {
			enabled: bool(src.enabled, base.enabled),
			windowEnabled: bool(src.windowEnabled, base.windowEnabled),
			window: clamp(src.window ?? base.window, 0, 48, base.window),
			modal: clamp(src.modal ?? base.modal, 0, 48, base.modal),
			canvas: clamp(src.canvas ?? base.canvas, 0, 48, base.canvas),
			md: clamp(src.md ?? base.md, 0, 32, base.md),
			lg: clamp(src.lg ?? base.lg, 0, 40, base.lg),
			xl: clamp(src.xl ?? base.xl, 0, 48, base.xl),
		};
	}
	if (key === 'animations') {
		return {
			enabled: bool(src.enabled, base.enabled),
			pulse: bool(src.pulse, base.pulse),
			scale: clamp(src.scale ?? base.scale, 0.25, 2, base.scale, 2),
			fast: clamp(src.fast ?? base.fast, 0, 400, base.fast),
			normal: clamp(src.normal ?? base.normal, 0, 500, base.normal),
			slow: clamp(src.slow ?? base.slow, 0, 600, base.slow),
			slower: clamp(src.slower ?? base.slower, 0, 800, base.slower),
		};
	}
	if (key === 'places') {
		const order = Array.isArray(src.order)
			? [...new Set(src.order.filter((item) => typeof item === 'string' && item.trim()).map((item) => item.trim().slice(0, 512)))].slice(0, 200)
			: [...(base.order || [])];
		const seen = new Set();
		const custom = [];
		if (Array.isArray(src.custom)) {
			for (const entry of src.custom) {
				if (!entry || typeof entry !== 'object') continue;
				const p = typeof entry.path === 'string' ? normPath(entry.path) : '';
				if (!p || seen.has(p)) continue;
				seen.add(p);
				const keyVal = typeof entry.key === 'string' && entry.key.trim() ? entry.key.trim().slice(0, 512) : `custom:${p}`;
				const name = typeof entry.name === 'string' && entry.name.trim() ? entry.name.trim().slice(0, 128) : p === '/' ? '/' : p.split('/').filter(Boolean).at(-1) || p;
				const icon = typeof entry.icon === 'string' && entry.icon.trim() ? entry.icon.trim().slice(0, 64) : 'folder';
				custom.push({ key: keyVal, name, path: p, icon });
				if (custom.length >= 100) break;
			}
		}
		return { order, custom };
	}
	return { ...DEFAULTS[key] };
}

function readAll() {
	const map = db.get(TABLE, ALL_KEY);
	const out = {};
	for (const key of KEYS) {
		const stored = db.get(TABLE, key) ?? map?.[key];
		out[key] = sanitize(key, stored, DEFAULTS[key]);
	}
	return out;
}

async function persistAll(next) {
	for (const key of KEYS) db.set(TABLE, key, next[key]);
	db.set(TABLE, ALL_KEY, next);
	await db.flush();
}

async function measureDir(dir) {
	let files = 0;
	let bytes = 0;
	const walk = async (cur) => {
		const entries = await fs.readdir(cur, { withFileTypes: true }).catch(() => []);
		for (const entry of entries) {
			const full = path.join(cur, entry.name);
			if (entry.isDirectory()) await walk(full);
			else if (entry.isFile()) {
				const st = await fs.stat(full).catch(() => null);
				if (st) {
					files += 1;
					bytes += st.size;
				}
			}
		}
	};
	await walk(dir);
	return { path: dir, files, bytes };
}

async function cacheStats() {
	const dirs = cacheDirs();
	const out = {};
	await Promise.all(
		Object.entries(dirs).map(async ([name, dir]) => {
			out[name] = await measureDir(dir);
		})
	);
	return out;
}

async function clearDir(dir) {
	const before = await measureDir(dir);
	const entries = await fs.readdir(dir).catch(() => []);
	await Promise.all(entries.map((name) => fs.rm(path.join(dir, name), { recursive: true, force: true }).catch(() => {})));
	const after = await measureDir(dir);
	return {
		files: Math.max(0, before.files - after.files),
		bytes: Math.max(0, before.bytes - after.bytes),
	};
}

function appInfo() {
	return {
		platform: process.platform,
		arch: process.arch,
		node: process.version,
		hostname: os.hostname(),
		home: os.homedir(),
		cacheDir: cacheRoot(),
		dataDir: dataRoot(),
	};
}

export default async function registerConfig() {
	app.get(ROUTE, async (_req, res) => {
		try {
			const config = readAll();
			const cache = await cacheStats();
			res.json({ config, keys: KEYS, defaults: DEFAULTS, cache, info: appInfo() });
		} catch (err) {
			console.error('Config GET error:', err.message);
			res.status(500).json({ error: `Failed to load settings: ${err.message}` });
		}
	});

	app.post(ROUTE, async (req, res) => {
		try {
			const body = req.body || {};

			if (body.action === 'clear-cache') {
				const dirs = cacheDirs();
				const target = body.target || 'all';
				const names = target === 'all' ? Object.keys(dirs) : Object.hasOwn(dirs, target) ? [target] : null;
				if (!names) return res.status(400).json({ error: 'Invalid cache target' });
				let files = 0;
				let bytes = 0;
				for (const name of names) {
					const freed = await clearDir(dirs[name]);
					files += freed.files;
					bytes += freed.bytes;
				}
				return res.json({ ok: true, cleared: { target, files, bytes }, cache: await cacheStats() });
			}

			if (body.action === 'reset') {
				const current = readAll();
				if (body.key) {
					if (!KEYS.includes(body.key)) return res.status(400).json({ error: 'Unknown settings key' });
					current[body.key] = structuredClone(DEFAULTS[body.key]);
					db.set(TABLE, body.key, current[body.key]);
					db.set(TABLE, ALL_KEY, current);
					await db.flush();
				} else {
					const fresh = structuredClone(DEFAULTS);
					await persistAll(fresh);
					return res.json({ ok: true, config: fresh, keys: KEYS, defaults: DEFAULTS, cache: await cacheStats(), info: appInfo() });
				}
				return res.json({ ok: true, config: current, keys: KEYS, defaults: DEFAULTS, cache: await cacheStats(), info: appInfo() });
			}

			const current = readAll();
			if (body.values && typeof body.values === 'object') {
				let changed = false;
				for (const [k, v] of Object.entries(body.values)) {
					if (!KEYS.includes(k)) continue;
					current[k] = sanitize(k, { ...current[k], ...(v && typeof v === 'object' ? v : {}) }, current[k]);
					db.set(TABLE, k, current[k]);
					changed = true;
				}
				if (!changed) return res.status(400).json({ error: 'No valid settings keys provided' });
				db.set(TABLE, ALL_KEY, current);
				await db.flush();
				return res.json({ ok: true, config: current, keys: KEYS });
			}

			const { key, value } = body;
			if (!key || !KEYS.includes(key)) return res.status(400).json({ error: 'Invalid settings key' });
			const next = sanitize(key, { ...current[key], ...(value && typeof value === 'object' ? value : {}) }, current[key]);
			current[key] = next;
			db.set(TABLE, key, next);
			db.set(TABLE, ALL_KEY, current);
			await db.flush();
			return res.json({ ok: true, key, value: next, config: current, keys: KEYS });
		} catch (err) {
			console.error('Config POST error:', err.message);
			res.status(500).json({ error: `Failed to save settings: ${err.message}` });
		}
	});
};
