const STORAGE_KEY = "files:tabs";

const MODE_TITLES = {
	home: "Home",
	analytics: "Analytics",
	manage: "Manage storage",
	drives: "Drives",
	network: "Network",
	terminal: "Terminal",
	quickshare: "Quick Share",
	settings: "Settings",
};

function listLeaves(node, out = []) {
	if (!node) return out;
	if (node.type === "leaf") {
		out.push(node);
		return out;
	}
	listLeaves(node.a, out);
	listLeaves(node.b, out);
	return out;
}

function findLeaf(node, id) {
	if (!node) return null;
	if (node.type === "leaf") return node.id === id ? node : null;
	return findLeaf(node.a, id) || findLeaf(node.b, id);
}

function nextLeafId(tree) {
	const leaves = listLeaves(tree);
	return leaves.length ? Math.max(...leaves.map((l) => l.id)) + 1 : 1;
}

function insertSplit(node, targetId, dir, newLeaf, insertBefore = false) {
	if (!node) return newLeaf;
	if (node.type === "leaf") {
		if (node.id !== targetId) return node;
		return insertBefore
			? { type: "split", dir, ratio: 0.5, a: newLeaf, b: node }
			: { type: "split", dir, ratio: 0.5, a: node, b: newLeaf };
	}
	return {
		...node,
		a: insertSplit(node.a, targetId, dir, newLeaf, insertBefore),
		b: insertSplit(node.b, targetId, dir, newLeaf, insertBefore),
	};
}

function removeLeafNode(node, targetId) {
	if (!node) return null;
	if (node.type === "leaf") return node.id === targetId ? null : node;
	const a = removeLeafNode(node.a, targetId);
	const b = removeLeafNode(node.b, targetId);
	if (!a) return b;
	if (!b) return a;
	return { ...node, a, b };
}

function swapLeafContents(node, idA, leafA, idB, leafB) {
	if (!node) return node;
	if (node.type === "leaf") {
		if (node.id === idA) {
			return { ...leafB, id: idA };
		}
		if (node.id === idB) {
			return { ...leafA, id: idB };
		}
		return node;
	}
	return {
		...node,
		a: swapLeafContents(node.a, idA, leafA, idB, leafB),
		b: swapLeafContents(node.b, idA, leafA, idB, leafB),
	};
}

function balanceNode(node) {
	if (!node || node.type === "leaf") return node;
	return { ...node, ratio: 0.5, a: balanceNode(node.a), b: balanceNode(node.b) };
}

function migrateLegacyPanels(panels) {
	if (!Array.isArray(panels) || panels.length < 2) return null;
	let tree = { type: "leaf", id: panels[0].id || 1, path: panels[0].path || "/", filePath: panels[0].filePath || null };
	for (let i = 1; i < panels.length; i++) {
		const p = panels[i];
		const leaf = { type: "leaf", id: p.id || i + 1, path: p.path || "/", filePath: p.filePath || null };
		tree = { type: "split", dir: "h", ratio: 0.5, a: tree, b: leaf };
	}
	return tree;
}

function cloneTabSnapshot(tab, index) {
	return {
		path: tab.path || "/",
		filePath: tab.filePath || null,
		mode: tab.mode || "files",
		ui: tab.ui ? JSON.parse(JSON.stringify(tab.ui)) : {},
		layout: tab.layout ? JSON.parse(JSON.stringify(tab.layout)) : null,
		activePanelId: tab.activePanelId ?? null,
		index,
	};
}

class TabManager {
	tabs = $state([{ id: 1, path: "/", filePath: null, mode: "home", ui: {}, layout: null, activePanelId: null }]);
	closedTabs = $state([]);
	currentTabId = $state(1);
	tabsLoaded = $state(false);
	hasStoredTabs = false;

	activeTab = $derived(this.tabs.find((t) => t.id === this.currentTabId) ?? this.tabs[0]);
	currentMode = $derived(this.activeTab?.mode ?? "files");
	activeLayout = $derived(this.activeTab?.layout?.type === "split" ? this.activeTab.layout : null);
	activePanels = $derived(this.activeLayout ? listLeaves(this.activeLayout) : []);
	activePanel = $derived.by(() => {
		const list = this.activePanels;
		if (!list.length) return null;
		return list.find((p) => p.id === this.activeTab?.activePanelId) ?? list[0];
	});
	currentTabPath = $derived(this.activePanel?.path ?? this.activeTab?.path ?? "/");

	constructor() {
		let saveTimer = null;
		let pendingPayload = null;
		const flush = () => {
			clearTimeout(saveTimer);
			saveTimer = null;
			if (pendingPayload !== null && this.tabsLoaded) {
				try {
					localStorage.setItem(STORAGE_KEY, pendingPayload);
				} catch {}
				pendingPayload = null;
			}
		};
		if (typeof window !== "undefined") {
			window.addEventListener("pagehide", flush);
			window.addEventListener("beforeunload", flush);
		}
		$effect.root(() => {
			$effect(() => {
				const tabs = this.tabs;
				const currentTabId = this.currentTabId;
				for (const t of tabs) {
					void t.path;
					void t.mode;
					void t.filePath;
					void t.ui;
					void t.layout;
					void t.activePanelId;
					void t.title;
				}
				if (!this.tabsLoaded) return;
				clearTimeout(saveTimer);
				saveTimer = setTimeout(() => {
					pendingPayload = JSON.stringify({ tabs, currentTabId });
					flush();
				}, 250);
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
					this.tabs = parsed.tabs.map(({ id, path, filePath, mode, ui, layout, panels, activePanelId }) => {
						const normLayout = layout?.type === "split" ? layout : migrateLegacyPanels(panels);
						return {
							id,
							path,
							filePath: filePath || null,
							mode: mode || "files",
							ui: ui && typeof ui === "object" ? ui : {},
							layout: normLayout,
							activePanelId: normLayout ? activePanelId ?? listLeaves(normLayout)[0]?.id ?? null : null,
						};
					});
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
		if (tab?.mode === "terminal") {
			return tab.ui?.termTitle || "Terminal";
		}
		if (tab?.mode && tab.mode !== "files") {
			return MODE_TITLES[tab.mode] ?? tab.mode;
		}
		if (!targetPath || targetPath === "/") return "/";
		return targetPath.split("/").filter(Boolean).pop() || "/";
	}

	openDir(targetPath) {
		if (!targetPath || !this.activeTab) return;
		this.activeTab.mode = "files";
		if (this.activeTab.layout?.type === "split") {
			const leaf = findLeaf(this.activeTab.layout, this.activeTab.activePanelId) ?? listLeaves(this.activeTab.layout)[0];
			if (leaf) {
				leaf.path = targetPath;
				leaf.filePath = null;
			}
		}
		this.activeTab.path = targetPath;
		this.activeTab.filePath = null;
	}

	splitPanel(dir = "h", defaultPath = null) {
		const tab = this.activeTab;
		if (!tab || tab.mode !== "files") return;
		if (!tab.layout || tab.layout.type !== "split") {
			const first = { type: "leaf", id: 1, path: tab.path || "/", filePath: tab.filePath || null };
			const second = { type: "leaf", id: 2, path: defaultPath || tab.path || "/", filePath: null };
			tab.layout = { type: "split", dir, ratio: 0.5, a: first, b: second };
			tab.activePanelId = 2;
			return;
		}
		const leaves = listLeaves(tab.layout);
		if (leaves.length >= 6) return;
		const src = findLeaf(tab.layout, tab.activePanelId) ?? leaves[leaves.length - 1];
		const newId = nextLeafId(tab.layout);
		const newLeaf = { type: "leaf", id: newId, path: defaultPath || src.path || "/", filePath: null };
		tab.layout = insertSplit(tab.layout, src.id, dir, newLeaf, false);
		tab.activePanelId = newId;
	}

	addPanel(defaultPath = null) {
		this.splitPanel("h", defaultPath);
	}

	closePanel(panelId = null) {
		const tab = this.activeTab;
		if (!tab?.layout) return;
		const leaves = listLeaves(tab.layout);
		const targetId = panelId ?? tab.activePanelId ?? leaves[leaves.length - 1]?.id;
		const removedLeaf = findLeaf(tab.layout, targetId);
		const next = removeLeafNode(tab.layout, targetId);
		if (!next || next.type === "leaf") {
			const remain = next ?? leaves[0];
			if (remain.kind === "terminal") {
				tab.mode = "terminal";
				tab.ui = { ...(tab.ui || {}), termId: remain.termId, termTitle: remain.termTitle || "Terminal" };
				tab.path = remain.path || "/";
				tab.filePath = null;
			} else {
				tab.path = remain.path;
				tab.filePath = remain.filePath || null;
			}
			tab.layout = null;
			tab.activePanelId = null;
			return removedLeaf;
		}
		tab.layout = next;
		const remLeaves = listLeaves(next);
		if (!findLeaf(next, tab.activePanelId)) {
			const pick = remLeaves[remLeaves.length - 1];
			tab.activePanelId = pick.id;
			if (pick.kind !== "terminal") {
				tab.path = pick.path;
				tab.filePath = pick.filePath || null;
			}
		}
		return removedLeaf;
	}

	insertTerminalPanel(targetId, zone, session) {
		const tab = this.activeTab;
		if (!tab || !session?.id) return;
		const dir = zone === "left" || zone === "right" ? "h" : "v";
		const insertBefore = zone === "left" || zone === "top";
		if (!tab.layout) {
			const firstLeaf = { type: "leaf", id: 1, path: tab.path || "/", filePath: tab.filePath || null };
			const termLeaf = {
				type: "leaf",
				id: 2,
				kind: "terminal",
				termId: session.id,
				termTitle: session.title || "Terminal",
				path: session.cwd || "/",
				filePath: null,
			};
			tab.layout = insertBefore
				? { type: "split", dir, ratio: 0.5, a: termLeaf, b: firstLeaf }
				: { type: "split", dir, ratio: 0.5, a: firstLeaf, b: termLeaf };
			tab.activePanelId = termLeaf.id;
			tab.mode = "files";
			return;
		}
		const newId = nextLeafId(tab.layout);
		const termLeaf = {
			type: "leaf",
			id: newId,
			kind: "terminal",
			termId: session.id,
			termTitle: session.title || "Terminal",
			path: session.cwd || "/",
			filePath: null,
		};
		const anchorId = targetId ?? tab.activePanelId ?? listLeaves(tab.layout)[0]?.id;
		tab.layout = insertSplit(tab.layout, anchorId, dir, termLeaf, insertBefore);
		tab.activePanelId = newId;
	}

	mergeTabIntoActive(sourceTabId, targetLeafId, zone = "right") {
		const active = this.activeTab;
		if (!active || sourceTabId === active.id) return false;
		const srcIdx = this.tabs.findIndex((t) => t.id === sourceTabId);
		if (srcIdx < 0) return false;
		const src = this.tabs[srcIdx];
		if (src.mode !== "files" && src.mode !== "terminal") return false;
		if (active.mode !== "files" && active.mode !== "terminal") return false;

		const toLeaf = (tab, id) =>
			tab.mode === "terminal"
				? {
						type: "leaf",
						id,
						kind: "terminal",
						termId: tab.ui?.termId,
						termTitle: tab.ui?.termTitle || "Terminal",
						path: tab.path || "/",
						filePath: null,
					}
				: { type: "leaf", id, path: tab.path || "/", filePath: tab.filePath || null };

		const dir = zone === "left" || zone === "right" ? "h" : "v";
		const insertBefore = zone === "left" || zone === "top";

		if (!active.layout) {
			const firstLeaf = toLeaf(active, 1);
			const incomingLeaf = toLeaf(src, 2);
			active.layout = insertBefore
				? { type: "split", dir, ratio: 0.5, a: incomingLeaf, b: firstLeaf }
				: { type: "split", dir, ratio: 0.5, a: firstLeaf, b: incomingLeaf };
			active.activePanelId = incomingLeaf.id;
			active.mode = "files";
		} else {
			let counter = nextLeafId(active.layout);
			const cloneWithIds = (n) => {
				if (n.type === "leaf") return { ...n, id: counter++ };
				return { ...n, a: cloneWithIds(n.a), b: cloneWithIds(n.b) };
			};
			const incomingNode = src.layout?.type === "split" ? cloneWithIds(src.layout) : toLeaf(src, counter++);
			const anchorId = targetLeafId ?? active.activePanelId ?? listLeaves(active.layout)[0]?.id;
			active.layout = insertSplit(active.layout, anchorId, dir, incomingNode, insertBefore);
			const addedLeaves = listLeaves(incomingNode);
			if (addedLeaves.length) active.activePanelId = addedLeaves[0].id;
		}

		this.tabs = this.tabs.filter((t) => t.id !== sourceTabId);
		return true;
	}

	extractPanelToTab(panelId) {
		const tab = this.activeTab;
		if (!tab?.layout) return false;
		const removed = this.closePanel(panelId);
		if (!removed) return false;
		const newId = this.getNextId();
		if (removed.kind === "terminal") {
			this.tabs.push({
				id: newId,
				path: removed.path || "/",
				filePath: null,
				mode: "terminal",
				ui: { termId: removed.termId, termTitle: removed.termTitle || "Terminal" },
				layout: null,
				activePanelId: null,
			});
		} else {
			this.tabs.push({
				id: newId,
				path: removed.path || "/",
				filePath: removed.filePath || null,
				mode: "files",
				ui: {},
				layout: null,
				activePanelId: null,
			});
		}
		this.currentTabId = newId;
		return true;
	}

	focusPanel(panelId) {
		const tab = this.activeTab;
		if (!tab?.layout) return;
		const p = findLeaf(tab.layout, panelId);
		if (!p) return;
		tab.activePanelId = p.id;
		if (p.kind !== "terminal") {
			tab.path = p.path;
			tab.filePath = p.filePath || null;
		}
	}

	movePanelTo(fromId, toId, zone = "center") {
		const tab = this.activeTab;
		if (!tab?.layout || !fromId || !toId || fromId === toId) return;
		const fromLeaf = findLeaf(tab.layout, fromId);
		const toLeaf = findLeaf(tab.layout, toId);
		if (!fromLeaf || !toLeaf) return;
		if (zone === "center") {
			tab.layout = swapLeafContents(tab.layout, fromId, { ...fromLeaf }, toId, { ...toLeaf });
			tab.activePanelId = toId;
			if (fromLeaf.kind !== "terminal") {
				tab.path = fromLeaf.path;
				tab.filePath = fromLeaf.filePath || null;
			}
			return;
		}
		const detached = { ...fromLeaf };
		const without = removeLeafNode(tab.layout, fromId);
		if (!without) return;
		const dir = zone === "left" || zone === "right" ? "h" : "v";
		const insertBefore = zone === "left" || zone === "top";
		tab.layout = insertSplit(without, toId, dir, detached, insertBefore);
		tab.activePanelId = fromId;
		if (fromLeaf.kind !== "terminal") {
			tab.path = fromLeaf.path;
			tab.filePath = fromLeaf.filePath || null;
		}
	}

	swapPanelWithNext() {
		const tab = this.activeTab;
		if (!tab?.layout) return;
		const leaves = listLeaves(tab.layout);
		if (leaves.length < 2) return;
		const idx = Math.max(0, leaves.findIndex((l) => l.id === tab.activePanelId));
		const nextIdx = (idx + 1) % leaves.length;
		this.movePanelTo(leaves[idx].id, leaves[nextIdx].id, "center");
	}

	findAncestorSplits(panelId) {
		const tab = this.activeTab;
		if (!tab?.layout) return { h: null, v: null };
		const found = { h: null, v: null };
		const walk = (node) => {
			if (!node || node.type === "leaf") return node?.id === panelId;
			if (walk(node.a)) {
				if (node.dir === "h" && !found.h) found.h = { node, branch: "a" };
				if (node.dir === "v" && !found.v) found.v = { node, branch: "a" };
				return true;
			}
			if (walk(node.b)) {
				if (node.dir === "h" && !found.h) found.h = { node, branch: "b" };
				if (node.dir === "v" && !found.v) found.v = { node, branch: "b" };
				return true;
			}
			return false;
		};
		walk(tab.layout);
		return found;
	}

	resetPanelWeights() {
		const tab = this.activeTab;
		if (!tab?.layout) return;
		tab.layout = balanceNode(tab.layout);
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

	addTab(defaultPath = "/", mode = "home") {
		const newId = this.getNextId();
		this.tabs.push({ id: newId, path: defaultPath, filePath: null, mode, ui: {}, layout: null, activePanelId: null });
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
				ui: {},
				layout: null,
				activePanelId: null,
			});
			this.currentTabId = newId;
		} else if (mode === "files") {
			this.openDir(targetPath);
		} else {
			this.changeMode(mode);
		}
	}

	openTerminalTab(session) {
		if (!session?.id) return;
		const newId = this.getNextId();
		this.tabs.push({
			id: newId,
			path: session.cwd || "/",
			filePath: null,
			mode: "terminal",
			ui: { termId: session.id, termTitle: session.title || "Terminal" },
			layout: null,
			activePanelId: null,
		});
		this.currentTabId = newId;
	}

	openInNewTab(item, directory) {
		const fullPath = item.path || (directory === "/" ? `/${item.name}` : `${directory}/${item.name}`);
		const newId = this.getNextId();
		this.tabs.push({
			id: newId,
			path: item.isDirectory ? fullPath : directory,
			filePath: item.isDirectory ? null : fullPath,
			mode: "files",
			ui: {},
			layout: null,
			activePanelId: null,
		});
		this.currentTabId = newId;
	}

	pushClosed(tabsWithIndex) {
		if (!tabsWithIndex?.length) return;
		const snaps = tabsWithIndex.map(({ tab, index }) => cloneTabSnapshot(tab, index));
		this.closedTabs = [...this.closedTabs, ...snaps].slice(-20);
	}

	restoreTab() {
		if (!this.closedTabs.length) return false;
		const snap = this.closedTabs[this.closedTabs.length - 1];
		this.closedTabs = this.closedTabs.slice(0, -1);
		const newId = this.getNextId();
		const restored = {
			id: newId,
			path: snap.path || "/",
			filePath: snap.filePath || null,
			mode: snap.mode || "files",
			ui: snap.ui && typeof snap.ui === "object" ? snap.ui : {},
			layout: snap.layout?.type === "split" ? snap.layout : null,
			activePanelId: snap.activePanelId ?? null,
		};
		const at = Math.min(this.tabs.length, Math.max(0, snap.index ?? this.tabs.length));
		const next = [...this.tabs];
		next.splice(at, 0, restored);
		this.tabs = next;
		this.currentTabId = newId;
		return true;
	}

	removeTab(e, id) {
		e?.stopPropagation?.();
		if (this.tabs.length <= 1) return;

		const idx = this.tabs.findIndex((t) => t.id === id);
		if (idx >= 0) this.pushClosed([{ tab: this.tabs[idx], index: idx }]);
		this.tabs = this.tabs.filter((t) => t.id !== id);

		if (this.currentTabId === id) {
			const nextTab = this.tabs[Math.min(idx, this.tabs.length - 1)];
			this.currentTabId = nextTab.id;
		}
	}

	closeTabsLeft(id) {
		const idx = this.tabs.findIndex((t) => t.id === id);
		if (idx <= 0) return;
		this.pushClosed(this.tabs.slice(0, idx).map((tab, i) => ({ tab, index: i })));
		const kept = this.tabs.slice(idx);
		this.tabs = kept;
		if (!kept.some((t) => t.id === this.currentTabId)) {
			this.currentTabId = kept[0].id;
		}
	}

	closeTabsRight(id) {
		const idx = this.tabs.findIndex((t) => t.id === id);
		if (idx < 0 || idx >= this.tabs.length - 1) return;
		this.pushClosed(this.tabs.slice(idx + 1).map((tab, i) => ({ tab, index: idx + 1 + i })));
		const kept = this.tabs.slice(0, idx + 1);
		this.tabs = kept;
		if (!kept.some((t) => t.id === this.currentTabId)) {
			this.currentTabId = kept[kept.length - 1].id;
		}
	}

	closeAllTabs(fallbackHome = "/") {
		this.pushClosed(this.tabs.map((tab, index) => ({ tab, index })));
		const newId = this.getNextId();
		this.tabs = [{ id: newId, path: fallbackHome, filePath: null, mode: "home", ui: {}, layout: null, activePanelId: null }];
		this.currentTabId = newId;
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
