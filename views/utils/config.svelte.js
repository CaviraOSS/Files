import { PUBLIC_APP_HOST, isTauri, tauriInvoke, tauriListen } from "#lib/utils/api.js";
import { DEFAULT_KEYBINDS } from "#lib/utils/keybinds.js";
import { THEME_DEFAULTS, BLUR_DEFAULTS, ANIM_DEFAULTS, applyTheme, normalizeTheme, normalizeBlur, normalizeAnim } from "#lib/utils/theme.js";

const API = `${PUBLIC_APP_HOST || ""}/api/v1/config`;

const LOCAL_KEYS = {
	zoom: "files:config.zoom",
	sidebarWidth: "files:config.sidebarWidth",
	detailsWidth: "files:config.detailsWidth",
	windowOpacity: "files:config.windowOpacity",
	modalOpacity: "files:config.modalOpacity",
	brightness: "files:config.brightness",
	view: "files:config.view",
	general: "files:config.general",
	keybinds: "files:config.keybinds",
	theme: "files:config.theme",
	blur: "files:config.blur",
	animations: "files:config.animations",
	places: "files:config.places",
};

const SECTIONS = ["appearance", "files", "general", "keybinds", "theme", "blur", "animations", "places"];

export const CONFIG_DEFAULTS = {
	appearance: {
		zoom: 1,
		sidebarWidth: 256,
		detailsWidth: 320,
		windowOpacity: 1,
		modalOpacity: 0.5,
		brightness: 100,
		sidebarStyle: "classic",
	},
	files: {
		viewMode: "grid",
		gridDisplaySize: 150,
		sortKey: "name",
		sortDir: 1,
		foldersFirst: true,
		naturalSort: true,
		hiddenLast: false,
		groupBy: "none",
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
		searchScope: "here",
		doubleClickOpen: true,
		perDirConfig: false,
		showCommandBar: true,
	},
	general: {
		defaultHome: "",
		confirmPermanentDelete: true,
		restoreTabs: true,
		showRecentFiles: false,
		modalsInNewWindow: false,
		autoHideOpsModal: true,
		updateChannel: "releases",
		checkUpdatesOnBoot: true,
		autoUpdate: false,
		indexEnabled: true,
		indexBackground: false,
		indexThreads: 2,
		indexDelayMs: 5,
		indexIntervalMins: 30,
		preferredTerminal: "",
		terminalOrder: [],
		preferAdb: true,
		trashModeMtp: "device",
		trashModeAdb: "device",
		trashModeDrives: "device",
		sizeUnit: "iec",
	},
	keybinds: { ...DEFAULT_KEYBINDS },
	theme: { ...THEME_DEFAULTS },
	blur: { ...BLUR_DEFAULTS },
	animations: { ...ANIM_DEFAULTS },
	places: { order: [], custom: [] },
};

function cloneDefaults() {
	return {
		appearance: { ...CONFIG_DEFAULTS.appearance },
		files: { ...CONFIG_DEFAULTS.files },
		general: { ...CONFIG_DEFAULTS.general },
		keybinds: { ...CONFIG_DEFAULTS.keybinds },
		theme: { ...CONFIG_DEFAULTS.theme },
		blur: { ...CONFIG_DEFAULTS.blur },
		animations: { ...CONFIG_DEFAULTS.animations },
		places: { order: [], custom: [] },
	};
}

function readJson(key) {
	try {
		const raw = localStorage.getItem(key);
		return raw ? JSON.parse(raw) : null;
	} catch {
		return null;
	}
}

function writeJson(key, val) {
	try {
		localStorage.setItem(key, JSON.stringify(val));
	} catch {}
}

export function applyZoomStyle(zoom) {
	if (typeof document === "undefined") return;
	const clamped = Math.min(1.5, Math.max(0.7, Number(Number(zoom).toFixed(2)) || 1));
	document.documentElement.style.zoom = "";
	document.documentElement.style.fontSize = `${clamped * 100}%`;
	return clamped;
}

class ConfigStore {
	values = $state(cloneDefaults());
	defaults = $state(cloneDefaults());
	cache = $state(null);
	info = $state(null);
	loaded = $state(false);
	loading = $state(false);
	saving = $state(false);
	version = $state(0);

	#timers = new Map();
	#loadPromise = null;
	#localReady = false;
	#winId = Math.random().toString(36).slice(2);
	#unSync = null;

	#emitSync(key = null) {
		if (!isTauri || typeof window === "undefined") return;
		const payload = key
			? { from: this.#winId, key, value: $state.snapshot(this.values[key]) }
			: { from: this.#winId, key: null, values: $state.snapshot(this.values) };
		window.__TAURI__?.event?.emit("config:sync", payload).catch(() => {});
	}

	async initSync() {
		if (!isTauri || this.#unSync) return this.#unSync;
		this.#unSync = await tauriListen("config:sync", (ev) => {
			const msg = ev.payload;
			if (!msg || msg.from === this.#winId) return;
			if (msg.key && msg.value && typeof msg.value === "object" && this.values[msg.key]) {
				this.values[msg.key] = { ...CONFIG_DEFAULTS[msg.key], ...msg.value };
				this.#mirrorLocal(msg.key);
			} else if (msg.values && typeof msg.values === "object") {
				for (const sec of SECTIONS) {
					if (msg.values[sec] && typeof msg.values[sec] === "object") {
						this.values[sec] = { ...CONFIG_DEFAULTS[sec], ...msg.values[sec] };
						this.#mirrorLocal(sec);
					}
				}
			}
			applyTheme(this.values.theme, this.values.blur, this.values.animations);
			applyZoomStyle(this.values.appearance.zoom);
			this.version += 1;
		});
		return this.#unSync;
	}

	hydrateLocal() {
		if (this.#localReady || typeof localStorage === "undefined") return;
		this.#localReady = true;

		try {
			const z = localStorage.getItem(LOCAL_KEYS.zoom);
			if (z !== null && Number.isFinite(Number(z))) {
				this.values.appearance.zoom = Math.min(1.5, Math.max(0.7, Number(Number(z).toFixed(2))));
			}
			const w = localStorage.getItem(LOCAL_KEYS.sidebarWidth);
			if (w !== null && Number.isFinite(Number(w))) {
				this.values.appearance.sidebarWidth = Math.round(Math.min(600, Math.max(160, Number(w))));
			}
			const dw = localStorage.getItem(LOCAL_KEYS.detailsWidth);
			if (dw !== null && Number.isFinite(Number(dw))) {
				this.values.appearance.detailsWidth = Math.round(Math.min(640, Math.max(220, Number(dw))));
			}
			const o = localStorage.getItem(LOCAL_KEYS.windowOpacity);
			if (o !== null && Number.isFinite(Number(o))) {
				this.values.appearance.windowOpacity = Math.min(1, Math.max(0, Number(Number(o).toFixed(2))));
			}
			const mo = localStorage.getItem(LOCAL_KEYS.modalOpacity);
			if (mo !== null && Number.isFinite(Number(mo))) {
				this.values.appearance.modalOpacity = Math.min(1, Math.max(0, Number(Number(mo).toFixed(2))));
			}
			const br = localStorage.getItem(LOCAL_KEYS.brightness);
			if (br !== null && Number.isFinite(Number(br))) {
				this.values.appearance.brightness = Math.round(Math.min(200, Math.max(50, Number(br))));
			}
		} catch {}

		const view = readJson(LOCAL_KEYS.view);
		if (view && typeof view === "object") {
			this.values.files = { ...this.values.files, ...view };
		}
		const gen = readJson(LOCAL_KEYS.general);
		if (gen && typeof gen === "object") {
			this.values.general = { ...this.values.general, ...gen };
		}
		const binds = readJson(LOCAL_KEYS.keybinds);
		if (binds && typeof binds === "object") {
			this.values.keybinds = { ...this.values.keybinds, ...binds };
		}
		const savedTheme = readJson(LOCAL_KEYS.theme);
		if (savedTheme && typeof savedTheme === "object") {
			this.values.theme = normalizeTheme(savedTheme);
		}
		const savedBlur = readJson(LOCAL_KEYS.blur);
		if (savedBlur && typeof savedBlur === "object") {
			this.values.blur = normalizeBlur(savedBlur);
		}
		const savedAnim = readJson(LOCAL_KEYS.animations);
		if (savedAnim && typeof savedAnim === "object") {
			this.values.animations = normalizeAnim(savedAnim);
		}
		const savedPlaces = readJson(LOCAL_KEYS.places);
		if (savedPlaces && typeof savedPlaces === "object") {
			this.values.places = {
				order: Array.isArray(savedPlaces.order) ? savedPlaces.order : [],
				custom: Array.isArray(savedPlaces.custom) ? savedPlaces.custom : [],
			};
		}
		applyTheme(this.values.theme, this.values.blur, this.values.animations);
		applyZoomStyle(this.values.appearance.zoom);
	}

	#mirrorLocal(key) {
		if (typeof localStorage === "undefined") return;
		try {
			if (key === "appearance") {
				localStorage.setItem(LOCAL_KEYS.zoom, String(this.values.appearance.zoom));
				localStorage.setItem(LOCAL_KEYS.sidebarWidth, String(this.values.appearance.sidebarWidth));
				localStorage.setItem(LOCAL_KEYS.detailsWidth, String(this.values.appearance.detailsWidth));
				localStorage.setItem(LOCAL_KEYS.windowOpacity, String(this.values.appearance.windowOpacity));
				localStorage.setItem(LOCAL_KEYS.modalOpacity, String(this.values.appearance.modalOpacity));
				localStorage.setItem(LOCAL_KEYS.brightness, String(this.values.appearance.brightness));
			} else if (key === "files") {
				writeJson(LOCAL_KEYS.view, this.values.files);
			} else if (key === "general") {
				writeJson(LOCAL_KEYS.general, this.values.general);
			} else if (key === "keybinds") {
				writeJson(LOCAL_KEYS.keybinds, this.values.keybinds);
			} else if (key === "theme") {
				writeJson(LOCAL_KEYS.theme, this.values.theme);
			} else if (key === "blur") {
				writeJson(LOCAL_KEYS.blur, this.values.blur);
			} else if (key === "animations") {
				writeJson(LOCAL_KEYS.animations, this.values.animations);
			} else if (key === "places") {
				writeJson(LOCAL_KEYS.places, this.values.places);
			}
		} catch {}
	}

	#applyRemote(data) {
		if (data?.defaults) this.defaults = data.defaults;
		if (data?.config) {
			for (const key of SECTIONS) {
				if (data.config[key] && typeof data.config[key] === "object") {
					this.values[key] = { ...CONFIG_DEFAULTS[key], ...data.config[key] };
					this.#mirrorLocal(key);
				}
			}
			applyTheme(this.values.theme, this.values.blur, this.values.animations);
			applyZoomStyle(this.values.appearance.zoom);
		}
		if (data?.cache) this.cache = data.cache;
		if (data?.info) this.info = data.info;
		this.version += 1;
	}

	async load(force = false) {
		this.hydrateLocal();
		if (this.loaded && !force) return this.values;
		if (this.#loadPromise && !force) return this.#loadPromise;

		this.loading = true;
		this.#loadPromise = (async () => {
			try {
				let data;
				if (isTauri) {
					data = await tauriInvoke("config_get");
				} else {
					const res = await fetch(API);
					data = await res.json().catch(() => ({}));
					if (!res.ok) throw new Error(data.error || `Failed to load settings (${res.status})`);
				}
				this.#applyRemote(data);
				this.loaded = true;
				return this.values;
			} finally {
				this.loading = false;
				this.#loadPromise = null;
			}
		})();
		return this.#loadPromise;
	}

	async #push(key, payload) {
		this.saving = true;
		try {
			let data;
			if (isTauri) {
				data = await tauriInvoke("config_post", { body: { key, value: payload } });
			} else {
				const res = await fetch(API, {
					method: "POST",
					headers: { "Content-Type": "application/json" },
					body: JSON.stringify({ key, value: payload }),
				});
				data = await res.json().catch(() => ({}));
				if (!res.ok) throw new Error(data.error || `Failed to save settings (${res.status})`);
			}
			if (data.value && typeof data.value === "object") {
				this.values[key] = { ...this.values[key], ...data.value };
				this.#mirrorLocal(key);
			}
			return data;
		} finally {
			this.saving = false;
		}
	}

	set(key, patch, { debounce = 220, bumpVersion = false } = {}) {
		if (!this.values[key] || !patch || typeof patch !== "object") return;
		let normalized = patch;
		if (key === "appearance") {
			normalized = { ...patch };
			if (Object.hasOwn(normalized, "zoom")) {
				normalized.zoom = Math.min(1.5, Math.max(0.7, Number(Number(normalized.zoom).toFixed(2)) || 1));
			}
			if (Object.hasOwn(normalized, "windowOpacity")) {
				const raw = Number(normalized.windowOpacity);
				normalized.windowOpacity = Math.min(1, Math.max(0, Number.isFinite(raw) ? Number(raw.toFixed(2)) : CONFIG_DEFAULTS.appearance.windowOpacity));
			}
			if (Object.hasOwn(normalized, "modalOpacity")) {
				const raw = Number(normalized.modalOpacity);
				normalized.modalOpacity = Math.min(1, Math.max(0, Number.isFinite(raw) ? Number(raw.toFixed(2)) : CONFIG_DEFAULTS.appearance.modalOpacity));
			}
			if (Object.hasOwn(normalized, "brightness")) {
				const raw = Number(normalized.brightness);
				normalized.brightness = Math.round(Math.min(200, Math.max(50, Number.isFinite(raw) ? raw : CONFIG_DEFAULTS.appearance.brightness)));
			}
		}
		const next = { ...this.values[key], ...normalized };
		const changed = Object.keys(normalized).some((k) => this.values[key][k] !== next[k]);
		if (!changed) return;

		this.values[key] = next;
		if (key === "appearance" && Object.hasOwn(normalized, "zoom")) {
			applyZoomStyle(next.zoom);
		}
		if (key === "theme" || key === "blur" || key === "animations") {
			applyTheme(this.values.theme, this.values.blur, this.values.animations);
		}
		this.#mirrorLocal(key);
		this.#emitSync(key);
		if (bumpVersion) this.version += 1;

		clearTimeout(this.#timers.get(key));
		if (debounce <= 0) {
			return this.#push(key, { ...this.values[key] });
		}
		this.#timers.set(
			key,
			setTimeout(() => {
				this.#timers.delete(key);
				this.#push(key, { ...this.values[key] }).catch((err) => console.error("Config save failed:", err));
			}, debounce)
		);
	}

	async save(key, patch, { bumpVersion = true } = {}) {
		return this.set(key, patch, { debounce: 0, bumpVersion });
	}

	async reset(key = null) {
		for (const timer of this.#timers.values()) clearTimeout(timer);
		this.#timers.clear();
		this.saving = true;
		try {
			const body = key ? { action: "reset", key } : { action: "reset" };
			let data;
			if (isTauri) {
				data = await tauriInvoke("config_post", { body });
			} else {
				const res = await fetch(API, {
					method: "POST",
					headers: { "Content-Type": "application/json" },
					body: JSON.stringify(body),
				});
				data = await res.json().catch(() => ({}));
				if (!res.ok) throw new Error(data.error || `Failed to reset settings (${res.status})`);
			}
			this.#applyRemote(data);
			this.#emitSync();
			return data;
		} finally {
			this.saving = false;
		}
	}

	async clearCache(target = "all") {
		this.saving = true;
		try {
			const body = { action: "clear-cache", target };
			let data;
			if (isTauri) {
				data = await tauriInvoke("config_post", { body });
			} else {
				const res = await fetch(API, {
					method: "POST",
					headers: { "Content-Type": "application/json" },
					body: JSON.stringify(body),
				});
				data = await res.json().catch(() => ({}));
				if (!res.ok) throw new Error(data.error || `Failed to clear cache (${res.status})`);
			}
			if (data.cache) this.cache = data.cache;
			return data;
		} finally {
			this.saving = false;
		}
	}
}

export const appConfig = new ConfigStore();
