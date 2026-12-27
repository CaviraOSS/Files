const STORAGE_KEY = "files:tabs";

const MODE_TITLES = {
	analytics: "Analytics",
	manage: "Manage storage",
	drives: "Drives",
	quickshare: "Quick Share",
	settings: "Settings",
};

class TabManager {
	tabs = $state([{ id: 1, path: "/", filePath: null, mode: "files", ui: {} }]);
	currentTabId = $state(1);
	tabsLoaded = $state(false);
	hasStoredTabs = false;

	activeTab = $derived(this.tabs.find((t) => t.id === this.currentTabId) ?? this.tabs[0]);
	currentMode = $derived(this.activeTab?.mode ?? "files");
	currentTabPath = $derived(this.activeTab?.path ?? "/");

	constructor() {
		$effect.root(() => {
			$effect(() => {
				const payload = JSON.stringify({
					tabs: this.tabs,
					currentTabId: this.currentTabId,
				});

				if (this.tabsLoaded) {
					localStorage.setItem(STORAGE_KEY, payload);
				}
			});
		});
	}

	load() {
		try {
			const gen = JSON.parse(localStorage.getItem("files:config.general") || "null");
			if (gen && gen.restoreTabs === false) {
				this.tabsLoaded = true;
				return;
			}
			const raw = localStorage.getItem(STORAGE_KEY);
			if (raw) {
				const parsed = JSON.parse(raw);
				if (Array.isArray(parsed.tabs) && parsed.tabs.length > 0) {
					this.tabs = parsed.tabs.map(({ id, path, filePath, mode, ui }) => ({
						id,
						path,
						filePath: filePath || null,
						mode: mode || "files",
						ui: ui && typeof ui === "object" ? ui : {},
					}));
					this.currentTabId = parsed.tabs.some((t) => t.id === parsed.currentTabId)
						? parsed.currentTabId
						: parsed.tabs[0].id;
					this.hasStoredTabs = true;
				}
			}
		} catch (err) {
			console.error("Failed to parse saved tabs:", err);
		}

		this.tabsLoaded = true;
	}

	applyDefaultHome(homePath = "/") {
		if (!this.hasStoredTabs && this.tabs.length === 1 && this.tabs[0].path === "/") {
			this.tabs[0].path = homePath;
		}
	}

	getNextId() {
		return this.tabs.length ? Math.max(...this.tabs.map((t) => t.id)) + 1 : 1;
	}

	getTabTitle(tab) {
		const targetPath = tab?.filePath || tab?.path;
		if (tab?.mode && tab.mode !== "files") {
			return MODE_TITLES[tab.mode] ?? tab.mode;
		}
		if (!targetPath || targetPath === "/") return "/";
		return targetPath.split("/").filter(Boolean).pop() || "/";
	}

	openDir(targetPath) {
		if (!targetPath || !this.activeTab) return;
		this.activeTab.mode = "files";
		this.activeTab.path = targetPath;
		this.activeTab.filePath = null;
	}

	switchTab(id) {
		this.currentTabId = id;
	}

	patchUi(patch, tabId = null) {
		const target = tabId != null ? this.tabs.find((t) => t.id === tabId) : this.activeTab;
		if (!target) return;
		target.ui = { ...(target.ui || {}), ...patch };
	}

	getUi(tabId = null) {
		const target = tabId != null ? this.tabs.find((t) => t.id === tabId) : this.activeTab;
		return target?.ui || {};
	}

	addTab(defaultPath = "/") {
		const newId = this.getNextId();
		this.tabs.push({ id: newId, path: defaultPath, filePath: null, mode: "files", ui: {} });
		this.currentTabId = newId;
	}

	openSidebarItem(e, { path: targetPath, mode = "files" }, fallbackHome = "/") {
		if (e.ctrlKey || e.metaKey) {
			e.preventDefault();
			const newId = this.getNextId();
			this.tabs.push({
				id: newId,
				path: targetPath || this.activeTab?.path || fallbackHome,
				filePath: null,
				mode,
			});
			this.currentTabId = newId;
		} else if (mode === "files") {
			this.openDir(targetPath);
		} else {
			this.changeMode(mode);
		}
	}

	openInNewTab(item, directory) {
		console.log(item, directory);
		const fullPath = item.path || (directory === "/" ? `/${item.name}` : `${directory}/${item.name}`);
		const newId = this.getNextId();
		this.tabs.push({
			id: newId,
			path: item.isDirectory ? fullPath : directory,
			filePath: item.isDirectory ? null : fullPath,
			mode: "files",
		});
		this.currentTabId = newId;
	}

	removeTab(e, id) {
		e.stopPropagation();
		if (this.tabs.length <= 1) return;

		const idx = this.tabs.findIndex((t) => t.id === id);
		this.tabs = this.tabs.filter((t) => t.id !== id);

		if (this.currentTabId === id) {
			const nextTab = this.tabs[Math.min(idx, this.tabs.length - 1)];
			this.currentTabId = nextTab.id;
		}
	}

	reorderTab(fromId, toId, side = "before") {
		if (!fromId || !toId || fromId === toId) return;
		const fromIdx = this.tabs.findIndex((t) => t.id === fromId);
		if (fromIdx < 0) return;
		const next = [...this.tabs];
		const [moved] = next.splice(fromIdx, 1);
		let toIdx = next.findIndex((t) => t.id === toId);
		if (toIdx < 0) return;
		if (side === "after") toIdx += 1;
		next.splice(toIdx, 0, moved);
		this.tabs = next;
	}

	changeMode(mode) {
		if (this.currentMode === mode || !this.activeTab) return;
		this.activeTab.mode = mode;
	}
}

export const tabManager = new TabManager();
