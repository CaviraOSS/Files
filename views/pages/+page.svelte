<script>
	import { PUBLIC_APP_NAME } from "$app/env/public";
	import { apiPlacesGet, isTauri, tauriInvoke, tauriListen } from "#lib/utils/api.js";
	import { applyTheme } from "#lib/utils/theme.js";
	import { onMount } from "svelte";

	import { hoverScroll, scrollHorizontal } from "#lib/utils/scroll.js";
	import { operations, activeOperationCount, clearFinishedOperations, controlOperation, latestOperationId, startOperation, updateOperationProgress, finishOperation } from "#lib/utils/operations.js";
	import { apiGetOperations, formatSize, canAcceptDrop, dropToPath, clearActiveDrag } from "#lib/utils/files.js";
	import { tabManager } from "#lib/utils/tabs.svelte.js";
	import { terminalStore } from "#lib/utils/terminalStore.svelte.js";
	import { appConfig } from "#lib/utils/config.svelte.js";
	import { updater } from "#lib/utils/updater.svelte.js";
	import { showAlert } from "#lib/utils/alerts.svelte.js";
	import { DEFAULT_KEYBINDS, matchesKeybind } from "#lib/utils/keybinds.js";

	import icons from "#lib/icons/index.js";
	import Files from "./Files.svelte";
	import Progress from "#lib/components/Progress.svelte";
	import Modal from "#lib/components/Modal.svelte";
	import Button from "#lib/components/Button.svelte";
	import Alerts from "#lib/components/Alerts.svelte";
	import Tooltip from "#lib/components/Tooltip.svelte";
	import SplitNode from "#lib/components/SplitNode.svelte";
	import Aside0 from "#lib/includes/Aside_0.svelte";
	const loadDirPicker = () => import("#lib/components/DirPicker.svelte");

	const loadAnalytics = () => import("./Analytics.svelte");
	const loadHome = () => import("./Home.svelte");
	const loadManage = () => import("./Manage.svelte");
	const loadDrives = () => import("./Drives.svelte");
	const loadNetwork = () => import("./Network.svelte");
	const loadSettings = () => import("./Settings.svelte");
	const loadQuickshare = () => import("./Quickshare.svelte");
	const loadTerminal = () => import("#lib/components/Terminal.svelte");
	const loadAside1 = () => import("#lib/includes/Aside_1.svelte");

	applyTheme();

	let data = $state({
		places: {},
		user: {
			home: "/",
			name: "User",
		},
		drives: [],
		swaps: [],
		mtp: [],
		adb: [],
	});

	const OPS_LOCK_KEY = "files:config.persistOpsPopup";
	const isOpsWindow = typeof window !== "undefined" && new URLSearchParams(window.location.search).get("win") === "operations";
	const isPickerWindow = typeof window !== "undefined" && new URLSearchParams(window.location.search).get("win") === "dirpicker";
	const isSubWindow = isOpsWindow || isPickerWindow;
	let pickerCfg = $state({ value: "/", title: "Select folder", subtitle: "Navigate to a folder and confirm your selection.", confirmLabel: "Select folder" });
	let showOperations = $state(false);
	let persistOpsPopup = $state(false);
	let opsPanelEl = $state(null);
	let opsBtnEl = $state(null);
	let opsMirror = $state([]);
	let tabDropId = $state(null);
	let tabSpringTimer = null;
	let tabSpringId = null;
	let tabDragId = $state(null);
	let tabDragActive = $state(false);
	let tabReorderTarget = $state(null);
	let tabMenu = $state(null);
	let tabMenuEl = $state(null);

	function openTabMenu(e, tabId) {
		e.preventDefault();
		e.stopPropagation();
		hideTabPreview();
		const x = Math.min(window.innerWidth - 200, Math.max(8, e.clientX));
		const y = Math.min(window.innerHeight - 180, Math.max(8, e.clientY));
		tabMenu = { id: tabId, x, y };
	}

	$effect(() => {
		if (!tabMenu) return;
		const onDown = (ev) => {
			if (!tabMenuEl?.contains(ev.target)) tabMenu = null;
		};
		const onKey = (ev) => {
			if (ev.key === "Escape") tabMenu = null;
		};
		window.addEventListener("pointerdown", onDown, true);
		window.addEventListener("keydown", onKey);
		return () => {
			window.removeEventListener("pointerdown", onDown, true);
			window.removeEventListener("keydown", onKey);
		};
	});
	let suppressTabClick = false;
	let ctrlHeld = $state(false);
	let panelDragId = $state(null);
	let panelDropTarget = $state(null);
	let panelOverTabBar = $state(false);
	let termDropTarget = $state(null);

	function calcTermDropZone(e) {
		const r = e.currentTarget.getBoundingClientRect();
		const nx = (e.clientX - r.left) / Math.max(1, r.width);
		const ny = (e.clientY - r.top) / Math.max(1, r.height);
		const dl = nx;
		const dr = 1 - nx;
		const dt = ny;
		const db = 1 - ny;
		const m = Math.min(dl, dr, dt, db);
		if (m === dl) return "left";
		if (m === dr) return "right";
		if (m === dt) return "top";
		return "bottom";
	}

	function handleTermDropOnPanel(targetId, zone, termId) {
		termDropTarget = null;
		terminalStore.draggingId = null;
		const promoted = terminalStore.promoteToTab(termId);
		if (promoted) tabManager.insertTerminalPanel(targetId, zone, promoted);
	}

	$effect(() => {
		if (!terminalStore.draggingId && !tabDragActive && termDropTarget) {
			termDropTarget = null;
		}
	});
	let resizingPanelId = $state(null);
	let resizeHud = $state(null);
	let suppressContextMenuUntil = 0;
	let expandedOpId = $state(null);
	let panelContainerEl = $state(null);

	function startPanelCtrlResize(e, panelId) {
		if (!(ctrlHeld || e.ctrlKey) || e.button !== 2 || !tabManager.activeLayout || !panelContainerEl) return;
		e.preventDefault();
		e.stopPropagation();
		suppressContextMenuUntil = Infinity;
		const { h, v } = tabManager.findAncestorSplits(panelId);
		if (!h && !v) {
			suppressContextMenuUntil = Date.now() + 250;
			return;
		}
		const panelEl = panelContainerEl.querySelector(`[data-panel-id="${panelId}"]`);
		const initRect = panelEl?.getBoundingClientRect();
		const hParent = h ? panelEl?.closest(".flex-row") : null;
		const vParent = v ? panelEl?.closest(".flex-col") : null;
		const hTotal = Math.max(1, hParent?.getBoundingClientRect().width || panelContainerEl.getBoundingClientRect().width);
		const vTotal = Math.max(1, vParent?.getBoundingClientRect().height || panelContainerEl.getBoundingClientRect().height);
		const startX = e.clientX;
		const startY = e.clientY;
		const startHRatio = h ? Number(h.node.ratio) || 0.5 : 0.5;
		const startVRatio = v ? Number(v.node.ratio) || 0.5 : 0.5;
		resizingPanelId = panelId;
		if (initRect) resizeHud = { w: Math.round(initRect.width), h: Math.round(initRect.height) };
		document.body.style.cursor = "nwse-resize";
		document.body.style.userSelect = "none";

		const onMove = (ev) => {
			if (h) {
				const dx = (ev.clientX - startX) / hTotal;
				const nextH = startHRatio + dx;
				h.node.ratio = Number(Math.min(0.85, Math.max(0.15, nextH)).toFixed(4));
			}
			if (v) {
				const dy = (ev.clientY - startY) / vTotal;
				const nextV = startVRatio + dy;
				v.node.ratio = Number(Math.min(0.85, Math.max(0.15, nextV)).toFixed(4));
			}
			const r = panelEl?.getBoundingClientRect();
			if (r) resizeHud = { w: Math.round(r.width), h: Math.round(r.height) };
		};
		const onUp = () => {
			window.removeEventListener("pointermove", onMove);
			window.removeEventListener("pointerup", onUp);
			window.removeEventListener("pointercancel", onUp);
			document.body.style.cursor = "";
			document.body.style.userSelect = "";
			resizingPanelId = null;
			resizeHud = null;
			suppressContextMenuUntil = Date.now() + 250;
		};
		window.addEventListener("pointermove", onMove);
		window.addEventListener("pointerup", onUp);
		window.addEventListener("pointercancel", onUp);
	}

	function isTypingTarget(el) {
		return Boolean(el?.closest?.('input, textarea, select, [contenteditable="true"]'));
	}

	function detectDropZone(x, y, rect) {
		const rx = (x - rect.left) / Math.max(1, rect.width);
		const ry = (y - rect.top) / Math.max(1, rect.height);
		const edge = 0.28;
		const dLeft = rx;
		const dRight = 1 - rx;
		const dTop = ry;
		const dBottom = 1 - ry;
		const minEdge = Math.min(dLeft, dRight, dTop, dBottom);
		if (minEdge > edge) return "center";
		if (minEdge === dLeft) return "left";
		if (minEdge === dRight) return "right";
		if (minEdge === dTop) return "top";
		return "bottom";
	}

	function startPanelCtrlDrag(e, panelId) {
		if (!ctrlHeld || e.button !== 0 || !tabManager.activeLayout) return;
		e.preventDefault();
		e.stopPropagation();
		panelDragId = panelId;
		panelDropTarget = null;
		panelOverTabBar = false;
		document.body.style.cursor = "grabbing";
		document.body.style.userSelect = "none";
		const onMove = (ev) => {
			if (tabStripEl && ev.clientY <= tabStripEl.getBoundingClientRect().bottom + 12) {
				panelOverTabBar = true;
				panelDropTarget = null;
				return;
			}
			panelOverTabBar = false;
			if (!panelContainerEl) return;
			const nodes = [...panelContainerEl.querySelectorAll("[data-panel-id]")];
			let found = null;
			for (const node of nodes) {
				const r = node.getBoundingClientRect();
				if (ev.clientX >= r.left && ev.clientX <= r.right && ev.clientY >= r.top && ev.clientY <= r.bottom) {
					const id = Number(node.dataset.panelId);
					if (id !== panelDragId) {
						found = { id, zone: detectDropZone(ev.clientX, ev.clientY, r) };
					}
					break;
				}
			}
			panelDropTarget = found;
		};
		const onUp = () => {
			window.removeEventListener("pointermove", onMove);
			window.removeEventListener("pointerup", onUp);
			window.removeEventListener("pointercancel", onUp);
			document.body.style.cursor = "";
			document.body.style.userSelect = "";
			if (panelDragId && panelOverTabBar) {
				tabManager.extractPanelToTab(panelDragId);
			} else if (panelDragId && panelDropTarget && panelDropTarget.id !== panelDragId) {
				tabManager.movePanelTo(panelDragId, panelDropTarget.id, panelDropTarget.zone);
			}
			panelDragId = null;
			panelDropTarget = null;
			panelOverTabBar = false;
		};
		window.addEventListener("pointermove", onMove);
		window.addEventListener("pointerup", onUp);
		window.addEventListener("pointercancel", onUp);
	}

	function focusPanelByDirection(dir) {
		if (!panelContainerEl || !tabManager.activeLayout) return;
		const activeId = tabManager.activeTab?.activePanelId ?? tabManager.activePanels[0]?.id;
		const nodes = [...panelContainerEl.querySelectorAll("[data-panel-id]")];
		const curEl = nodes.find((n) => Number(n.dataset.panelId) === activeId);
		if (!curEl) return;
		const cr = curEl.getBoundingClientRect();
		const cx = cr.left + cr.width / 2;
		const cy = cr.top + cr.height / 2;
		let bestId = null;
		let bestScore = Infinity;
		for (const node of nodes) {
			const id = Number(node.dataset.panelId);
			if (id === activeId) continue;
			const r = node.getBoundingClientRect();
			const nx = r.left + r.width / 2;
			const ny = r.top + r.height / 2;
			const dx = nx - cx;
			const dy = ny - cy;
			if (dir === "left" && dx >= -10) continue;
			if (dir === "right" && dx <= 10) continue;
			if (dir === "up" && dy >= -10) continue;
			if (dir === "down" && dy <= 10) continue;
			const primary = dir === "left" || dir === "right" ? Math.abs(dx) : Math.abs(dy);
			const cross = dir === "left" || dir === "right" ? Math.abs(dy) : Math.abs(dx);
			const score = primary + cross * 1.5;
			if (score < bestScore) {
				bestScore = score;
				bestId = id;
			}
		}
		if (bestId !== null) tabManager.focusPanel(bestId);
	}

	$effect(() => {
		const onKeyDown = (e) => {
			if (e.key === "Control" || e.key === "Meta") ctrlHeld = true;
			if (isTypingTarget(e.target) || tabManager.currentMode !== "files") return;
			const kb = appConfig.values.keybinds || {};
			if (matchesKeybind(e, kb.splitRight || "Ctrl+Shift+D")) {
				e.preventDefault();
				tabManager.splitPanel("h");
			} else if (matchesKeybind(e, kb.splitDown || "Ctrl+Shift+E")) {
				e.preventDefault();
				tabManager.splitPanel("v");
			} else if (tabManager.activeLayout && matchesKeybind(e, kb.closePanel || "Ctrl+Shift+W")) {
				e.preventDefault();
				tabManager.closePanel();
			} else if (tabManager.activeLayout && matchesKeybind(e, kb.focusPanelLeft || "Ctrl+Alt+ArrowLeft")) {
				e.preventDefault();
				focusPanelByDirection("left");
			} else if (tabManager.activeLayout && matchesKeybind(e, kb.focusPanelRight || "Ctrl+Alt+ArrowRight")) {
				e.preventDefault();
				focusPanelByDirection("right");
			} else if (tabManager.activeLayout && matchesKeybind(e, kb.focusPanelUp || "Ctrl+Alt+ArrowUp")) {
				e.preventDefault();
				focusPanelByDirection("up");
			} else if (tabManager.activeLayout && matchesKeybind(e, kb.focusPanelDown || "Ctrl+Alt+ArrowDown")) {
				e.preventDefault();
				focusPanelByDirection("down");
			} else if (tabManager.activeLayout && matchesKeybind(e, kb.swapPanelNext || "Ctrl+Shift+S")) {
				e.preventDefault();
				tabManager.swapPanelWithNext();
			} else if (tabManager.activeLayout && matchesKeybind(e, kb.balancePanels || "Ctrl+Shift+B")) {
				e.preventDefault();
				tabManager.resetPanelWeights();
			}
		};
		const onKeyUp = (e) => {
			if (e.key === "Control" || e.key === "Meta") ctrlHeld = false;
		};
		const onBlur = () => {
			ctrlHeld = false;
			panelDragId = null;
			panelDropTarget = null;
		};
		const onContextMenu = (e) => {
			if (resizingPanelId !== null || Date.now() < suppressContextMenuUntil) {
				e.preventDefault();
				e.stopPropagation();
				return;
			}
			if (e.ctrlKey && e.target?.closest?.("[data-panel-id]") && tabManager.activeLayout) {
				e.preventDefault();
				e.stopPropagation();
			}
		};
		window.addEventListener("keydown", onKeyDown);
		window.addEventListener("keyup", onKeyUp);
		window.addEventListener("blur", onBlur);
		window.addEventListener("contextmenu", onContextMenu, true);
		return () => {
			window.removeEventListener("keydown", onKeyDown);
			window.removeEventListener("keyup", onKeyUp);
			window.removeEventListener("blur", onBlur);
			window.removeEventListener("contextmenu", onContextMenu, true);
		};
	});

	function tabPointerDown(e, tabId) {
		if (e.button !== 0 || e.target.closest("button")) return;
		const startX = e.clientX;
		const startY = e.clientY;
		tabDragId = tabId;
		tabDragActive = false;
		tabReorderTarget = null;
		const onMove = (ev) => {
			if (!tabDragId) return;
			if (!tabDragActive && (Math.abs(ev.clientX - startX) > 6 || Math.abs(ev.clientY - startY) > 6)) {
				tabDragActive = true;
				suppressTabClick = true;
				hideTabPreview();
				document.body.style.cursor = "grabbing";
				document.body.style.userSelect = "none";
			}
			if (!tabDragActive || !tabStripEl) return;

			const stripRect = tabStripEl.getBoundingClientRect();
			const srcTab = tabManager.tabs.find((t) => t.id === tabDragId);
			const canMergeIntoViewport =
				tabDragId !== tabManager.currentTabId &&
				(srcTab?.mode === "files" || srcTab?.mode === "terminal") &&
				(tabManager.currentMode === "files" || tabManager.currentMode === "terminal") &&
				ev.clientY > stripRect.bottom + 14;

			if (canMergeIntoViewport) {
				tabReorderTarget = null;
				const el = document.elementFromPoint(ev.clientX, ev.clientY);
				const panelEl = el?.closest?.("[data-panel-id]");
				if (panelEl) {
					const r = panelEl.getBoundingClientRect();
					const nx = (ev.clientX - r.left) / Math.max(1, r.width);
					const ny = (ev.clientY - r.top) / Math.max(1, r.height);
					const m = Math.min(nx, 1 - nx, ny, 1 - ny);
					const zone = m === nx ? "left" : m === 1 - nx ? "right" : m === ny ? "top" : "bottom";
					const pid = Number(panelEl.dataset.panelId) || panelEl.dataset.panelId;
					termDropTarget = { id: pid, zone, label: `Merge tab ${zone}` };
					return;
				}
				const vpEl = el?.closest?.("[data-single-viewport]");
				if (vpEl) {
					const r = vpEl.getBoundingClientRect();
					const nx = (ev.clientX - r.left) / Math.max(1, r.width);
					const ny = (ev.clientY - r.top) / Math.max(1, r.height);
					const m = Math.min(nx, 1 - nx, ny, 1 - ny);
					const zone = m === nx ? "left" : m === 1 - nx ? "right" : m === ny ? "top" : "bottom";
					termDropTarget = { id: "single", zone, label: `Merge tab ${zone}` };
					return;
				}
				termDropTarget = null;
				return;
			}

			termDropTarget = null;
			const nodes = [...tabStripEl.querySelectorAll("[data-tab]")];
			let target = null;
			for (const node of nodes) {
				const r = node.getBoundingClientRect();
				if (ev.clientX >= r.left && ev.clientX <= r.right) {
					const id = Number(node.dataset.tabId) || node.dataset.tabId;
					const side = ev.clientX < r.left + r.width / 2 ? "before" : "after";
					target = { id, side };
					break;
				}
			}
			if (!target && nodes.length) {
				const first = nodes[0];
				const last = nodes[nodes.length - 1];
				if (ev.clientX < first.getBoundingClientRect().left) {
					target = { id: Number(first.dataset.tabId) || first.dataset.tabId, side: "before" };
				} else if (ev.clientX > last.getBoundingClientRect().right) {
					target = { id: Number(last.dataset.tabId) || last.dataset.tabId, side: "after" };
				}
			}
			tabReorderTarget = target;
		};
		const onUp = () => {
			window.removeEventListener("pointermove", onMove);
			window.removeEventListener("pointerup", onUp);
			window.removeEventListener("pointercancel", onUp);
			document.body.style.cursor = "";
			document.body.style.userSelect = "";
			if (tabDragActive && tabDragId && termDropTarget) {
				const targetId = termDropTarget.id === "single" ? null : termDropTarget.id;
				tabManager.mergeTabIntoActive(tabDragId, targetId, termDropTarget.zone);
			} else if (tabDragActive && tabDragId && tabReorderTarget && tabReorderTarget.id !== tabDragId) {
				tabManager.reorderTab(tabDragId, tabReorderTarget.id, tabReorderTarget.side);
			}
			tabDragId = null;
			tabDragActive = false;
			tabReorderTarget = null;
			termDropTarget = null;
			setTimeout(() => (suppressTabClick = false), 0);
		};
		window.addEventListener("pointermove", onMove);
		window.addEventListener("pointerup", onUp);
		window.addEventListener("pointercancel", onUp);
	}

	function clearTabSpring() {
		clearTimeout(tabSpringTimer);
		tabSpringTimer = null;
		tabSpringId = null;
	}
	let prevOpsActive = 0;
	let autoHideTimer = null;
	let isNativeApp = $state(false);
	let focusedDrive = $state(null);
	const opsList = $derived(isOpsWindow ? opsMirror : $operations);
	const opsActiveCount = $derived(isOpsWindow ? opsMirror.filter((op) => ["running", "paused", "pausing", "resuming", "cancelling"].includes(op.status)).length : $activeOperationCount);
	const autoHideOps = $derived(appConfig.values.general.autoHideOpsModal ?? true);
	const useNativeOpsWin = $derived(isNativeApp && Boolean(appConfig.values.general.modalsInNewWindow));

	function openOperations() {
		if (useNativeOpsWin) {
			tauriInvoke("open_sub_window", {
				label: "ops-window",
				url: "/?win=operations",
				title: "File operations",
				width: 420,
				height: 520,
			}).catch((err) => console.error("Failed to open operations window:", err));
			return;
		}
		showOperations = !showOperations;
	}

	function emitOpsSync() {
		if (!isNativeApp || isOpsWindow) return;
		window.__TAURI__?.event?.emit("ops:sync", $operations).catch(() => {});
	}

	function opsAction(action, id = null) {
		if (isOpsWindow) {
			window.__TAURI__?.event?.emit("ops:action", { action, id }).catch(() => {});
			return;
		}
		if (action === "clear") {
			clearFinishedOperations();
			if (!persistOpsPopup) showOperations = false;
		} else if (id) {
			controlOperation(id, action);
		}
	}

	function toggleOpsLock() {
		persistOpsPopup = !persistOpsPopup;
		try {
			localStorage.setItem(OPS_LOCK_KEY, String(persistOpsPopup));
		} catch {}
	}

	function formatOperationSpeed(operation) {
		if (operation.speedBytesPerSecond > 0) {
			const speed = operation.speedBytesPerSecond;
			return `${speed >= 1024 ? formatSize(speed) : `${Math.round(speed)} Bytes`}/s`;
		}
		if (operation.speedItemsPerSecond > 0) return `${operation.speedItemsPerSecond.toFixed(1)} items/s`;
		return "Estimating speed";
	}

	function formatOperationEta(seconds) {
		if (seconds === null) return "Estimating";
		const remaining = Math.ceil(seconds);
		const hours = Math.floor(remaining / 3600);
		const minutes = Math.floor((remaining % 3600) / 60);
		const secs = remaining % 60;
		return hours ? `${hours}h ${minutes}m` : minutes ? `${minutes}m ${secs}s` : `${secs}s`;
	}

	const defaultHome = $derived(appConfig.values.general.defaultHome || data.user?.home || "/");
	const brightness = $derived(appConfig.values.appearance.brightness ?? 100);
	const modalBg = $derived(`color-mix(in oklab, var(--color-modal-bg, #000000) ${Math.round((appConfig.values.appearance?.modalOpacity ?? 0.5) * 100)}%, transparent)`);
	const modalBlur = $derived(`blur(var(--blur-modal, 24px))`);

	function closeSubWin(label) {
		if (isNativeApp) tauriInvoke("close_sub_window", { label }).catch(() => {});
		else window.close();
	}

	function startSubDrag(e) {
		if (!isNativeApp || e.button !== 0 || e.target.closest("button, input")) return;
		window.__TAURI__?.window?.getCurrentWindow?.()?.startDragging?.().catch(() => {});
	}

	let placesBusy = false;

	async function refreshPlaces() {
		if (placesBusy || isSubWindow) return;
		placesBusy = true;
		try {
			const json = await apiPlacesGet();
			if (json && typeof json === "object") {
				data = json;
				tabManager.applyDefaultHome(appConfig.values.general.defaultHome || data.user?.home || "/");
			}
		} catch (err) {
			console.error("Failed to load places:", err);
		} finally {
			placesBusy = false;
		}
	}

	onMount(async () => {
		isNativeApp = Boolean(window.__TAURI__?.core?.invoke);
		try {
			persistOpsPopup = localStorage.getItem(OPS_LOCK_KEY) === "true";
		} catch {}
		appConfig.hydrateLocal();
		let unConfigSync = null;
		if (isNativeApp) {
			try {
				unConfigSync = await appConfig.initSync();
			} catch (err) {
				console.error("Failed to init config sync:", err);
			}
		}

		if (isOpsWindow) {
			let unlisten = null;
			try {
				await appConfig.load();
			} catch {}
			if (isNativeApp) {
				try {
					unlisten = await tauriListen("ops:sync", (ev) => {
						if (Array.isArray(ev.payload)) opsMirror = ev.payload;
					});
					window.__TAURI__?.event?.emit("ops:ready", {}).catch(() => {});
				} catch (err) {
					console.error("Failed to subscribe ops sync:", err);
				}
			}
			return () => {
				unlisten?.();
				unConfigSync?.();
			};
		}

		if (isPickerWindow) {
			let unlisten = null;
			try {
				await appConfig.load();
			} catch {}
			if (isNativeApp) {
				try {
					unlisten = await tauriListen("picker:init", (ev) => {
						const cfg = ev.payload || {};
						pickerCfg = {
							value: cfg.value || "/",
							title: cfg.title || "Select folder",
							subtitle: cfg.subtitle || "",
							confirmLabel: cfg.confirmLabel || "Select folder",
						};
					});
					window.__TAURI__?.event?.emit("picker:ready", {}).catch(() => {});
				} catch (err) {
					console.error("Failed to subscribe picker init:", err);
				}
			}
			return () => {
				unlisten?.();
				unConfigSync?.();
			};
		}

		tabManager.load();

		let unReady = null;
		let unAction = null;
		let unPlaces = null;
		let unDrag = null;
		let unQs = null;
		let qsSource = null;

		const qsOps = new Map();
		const qsRecvProgress = new Map();
		const handleQsGlobalEvent = (update) => {
			if (!update || isSubWindow) return;
			if (update.type === "accepted") {
				const qid = `recv:${update.id}`;
				if (!qsOps.has(qid)) {
					const sender = update.request?.sender || "Nearby device";
					const totalBytes = update.request?.totalBytes || 0;
					const opId = startOperation("quickshare-receive", [], sender, {
						totalBytes: totalBytes > 0 ? totalBytes : null,
						totalItems: update.totalItems || 1,
					});
					qsOps.set(qid, opId);
					qsRecvProgress.set(qid, {});
				}
			} else if (update.type === "progress") {
				const qid = `recv:${update.id}`;
				let opId = qsOps.get(qid);
				if (!opId) {
					opId = startOperation("quickshare-receive", [], update.name || "Nearby device", {
						totalBytes: update.totalBytes > 0 ? update.totalBytes : null,
						totalItems: 1,
					});
					qsOps.set(qid, opId);
					qsRecvProgress.set(qid, {});
				}
				const fp = qsRecvProgress.get(qid) || {};
				fp[update.name || "file"] = {
					receivedBytes: Number(update.receivedBytes) || 0,
					totalBytes: Number(update.totalBytes) || 0,
				};
				qsRecvProgress.set(qid, fp);
				let rb = 0;
				let tb = 0;
				for (const entry of Object.values(fp)) {
					rb += entry.receivedBytes;
					tb += entry.totalBytes;
				}
				updateOperationProgress(opId, {
					bytesTransferred: rb,
					totalBytes: tb > 0 ? tb : null,
				});
			} else if (update.type === "complete") {
				const qid = `recv:${update.id}`;
				const opId = qsOps.get(qid);
				if (opId) {
					finishOperation(opId);
					qsOps.delete(qid);
					qsRecvProgress.delete(qid);
				}
			} else if (update.type === "declined" || update.type === "disconnected") {
				const qid = `recv:${update.id}`;
				const opId = qsOps.get(qid);
				if (opId) {
					const fp = qsRecvProgress.get(qid) || {};
					let rb = 0;
					let tb = 0;
					for (const entry of Object.values(fp)) {
						rb += entry.receivedBytes;
						tb += entry.totalBytes;
					}
					if (update.type === "disconnected" && tb > 0 && rb >= tb) finishOperation(opId);
					else finishOperation(opId, { cancelled: update.type === "declined", message: "Transfer disconnected" });
					qsOps.delete(qid);
					qsRecvProgress.delete(qid);
				}
			} else if (update.type === "error" && update.id) {
				const qid = `recv:${update.id}`;
				const opId = qsOps.get(qid);
				if (opId) {
					finishOperation(opId, { message: update.message || "Quick Share transfer failed" });
					qsOps.delete(qid);
					qsRecvProgress.delete(qid);
				}
			} else if (update.type === "send-update" && update.job) {
				const job = update.job;
				const qid = `send:${job.id}`;
				let opId = qsOps.get(qid);
				const isActive = ["connecting", "awaiting-accept", "sending"].includes(job.status);
				if (isActive) {
					if (!opId) {
						opId = startOperation("quickshare-send", [job.filePath || job.fileName || "file"], job.fileName || "file", {
							totalBytes: job.totalBytes > 0 ? job.totalBytes : null,
							totalItems: 1,
						});
						qsOps.set(qid, opId);
					}
					updateOperationProgress(opId, {
						bytesTransferred: Number(job.sentBytes) || 0,
						totalBytes: job.totalBytes > 0 ? job.totalBytes : null,
					});
				} else if (job.status === "completed") {
					if (opId) finishOperation(opId);
					qsOps.delete(qid);
				} else if (job.status === "failed" || job.status === "disconnected") {
					if (opId) finishOperation(opId, { message: job.error || "Quick Share send failed" });
					qsOps.delete(qid);
				}
			}
		};

		if (isNativeApp) {
			try {
				unReady = await tauriListen("ops:ready", () => emitOpsSync());
				unAction = await tauriListen("ops:action", (ev) => {
					const { action, id } = ev.payload || {};
					if (action === "clear") clearFinishedOperations();
					else if (id && action) controlOperation(id, action);
				});
				unPlaces = await tauriListen("places:changed", (ev) => {
					if (ev.payload && typeof ev.payload === "object" && Array.isArray(ev.payload.drives)) {
						data = ev.payload;
					}
				});
				unDrag = await tauriListen("external-drag-ended", () => {
					clearActiveDrag();
					clearTabSpring();
					tabDropId = null;
				});
				if (!isSubWindow) {
					unQs = await tauriListen("quickshare-event", (ev) => {
						handleQsGlobalEvent(ev.payload);
					});
					tauriInvoke("quickshare_status")
						.then((snap) => {
							for (const tx of snap?.transfers || []) {
								if (tx.status !== "receiving") continue;
								const qid = `recv:${tx.id}`;
								if (qsOps.has(qid)) continue;
								const opId = startOperation("quickshare-receive", [], tx.sender || "Nearby device", {
									totalBytes: tx.totalBytes > 0 ? tx.totalBytes : null,
									totalItems: tx.totalItems || 1,
								});
								qsOps.set(qid, opId);
								qsRecvProgress.set(qid, tx.fileProgress || {});
								updateOperationProgress(opId, {
									bytesTransferred: Number(tx.receivedBytes) || 0,
									totalBytes: tx.totalBytes > 0 ? tx.totalBytes : null,
								});
							}
							for (const job of snap?.outbound || []) {
								handleQsGlobalEvent({ type: "send-update", job });
							}
						})
						.catch(() => {});
				}
			} catch (err) {
				console.error("Failed to subscribe ops events:", err);
			}
		} else if (!isSubWindow && typeof EventSource !== "undefined") {
			qsSource = new EventSource(`${PUBLIC_APP_HOST || ""}/api/v1/quickshare/events`);
			qsSource.addEventListener("update", (ev) => {
				try {
					handleQsGlobalEvent(JSON.parse(ev.data));
				} catch {}
			});
		}

		try {
			await appConfig.load();
		} catch (err) {
			console.error("Failed to load config:", err);
		}

		updater.loadVersion().catch(() => {});
		if (appConfig.values.general?.checkUpdatesOnBoot ?? true) {
			updater.check().then(async () => {
				if (updater.available && updater.latest) {
					if (appConfig.values.general?.autoUpdate) {
						try {
							const res = await updater.install();
							if (res?.installed) showAlert(`Updated from ${res.fileName} — restart to apply`, 5000);
						} catch {}
						return;
					}
					const label = updater.latest.channel === "releases" ? updater.latest.version : `commit ${updater.latest.shortSha}`;
					showAlert(`Update available (${label}) — open Settings → Updates`, 5000);
				}
			}).catch(() => {});
		}

		try {
			await apiGetOperations();
		} catch (err) {
			console.error("Failed to load file operations:", err);
		}

		await refreshPlaces();

		const onFocus = () => refreshPlaces();
		const onVis = () => {
			if (document.visibilityState === "visible") refreshPlaces();
		};
		window.addEventListener("focus", onFocus);
		document.addEventListener("visibilitychange", onVis);
		const pollTimer = !isNativeApp
			? setInterval(() => {
					if (document.visibilityState === "visible") refreshPlaces();
				}, 8000)
			: null;

		return () => {
			unReady?.();
			unAction?.();
			unPlaces?.();
			unDrag?.();
			unQs?.();
			qsSource?.close();
			unConfigSync?.();
			window.removeEventListener("focus", onFocus);
			document.removeEventListener("visibilitychange", onVis);
			if (pollTimer !== null) clearInterval(pollTimer);
		};
	});

	function closeApp() {
		window.__TAURI__.core.invoke("close_app").catch((error) => console.error("Failed to close app:", error));
	}

	let windowBlurSupported = $state(true);

	$effect(() => {
		if (!isNativeApp) return;
		const enabled = Boolean(appConfig.values.blur.enabled && appConfig.values.blur.windowEnabled);
		const radius = Number(appConfig.values.blur.window) || 0;
		window.__TAURI__.core
			.invoke("set_window_blur", { enabled, radius })
			.then((ok) => {
				windowBlurSupported = Boolean(ok);
			})
			.catch((error) => {
				windowBlurSupported = false;
				console.error("Failed to set window blur:", error);
			});
	});

	$effect(() => {
		if (!isNativeApp || isSubWindow) return;
		$operations;
		emitOpsSync();
	});

	$effect(() => {
		if (!isNativeApp || isSubWindow) return;
		const enabled = Boolean(appConfig.values.general?.indexEnabled ?? true);
		const bg = Boolean(appConfig.values.general?.indexBackground ?? false);
		if (!enabled || !bg) return;
		const mins = Math.max(5, Number(appConfig.values.general?.indexIntervalMins ?? 30));
		const timer = setInterval(() => {
			tauriInvoke("indexer_start", {
				root: null,
				threads: appConfig.values.general?.indexThreads ?? 2,
				delayMs: appConfig.values.general?.indexDelayMs ?? 5,
			}).catch(() => {});
		}, mins * 60_000);
		return () => clearInterval(timer);
	});

	$effect(() => {
		if (isSubWindow || !$latestOperationId) return;
		if (useNativeOpsWin) {
			openOperations();
		} else {
			showOperations = true;
		}
	});

	$effect(() => {
		const count = opsActiveCount;
		const wasActive = prevOpsActive > 0;
		prevOpsActive = count;
		if (count > 0) {
			clearTimeout(autoHideTimer);
			autoHideTimer = null;
			return;
		}
		if (!wasActive || !autoHideOps) return;
		clearTimeout(autoHideTimer);
		autoHideTimer = setTimeout(() => {
			autoHideTimer = null;
			if (opsActiveCount > 0 || !autoHideOps) return;
			if (isOpsWindow) {
				closeSubWin("ops-window");
			} else if (showOperations && !persistOpsPopup) {
				showOperations = false;
			}
		}, 600);
		return () => {
			clearTimeout(autoHideTimer);
			autoHideTimer = null;
		};
	});

	$effect(() => {
		if (isSubWindow || !showOperations || persistOpsPopup || useNativeOpsWin) return;
		function onDown(e) {
			if (opsPanelEl?.contains(e.target) || opsBtnEl?.contains(e.target)) return;
			showOperations = false;
		}
		document.addEventListener("pointerdown", onDown);
		return () => document.removeEventListener("pointerdown", onDown);
	});

	const tabIcons = {
		home: "home",
		files: "folder",
		analytics: "presentationChart",
		manage: "starWand",
		drives: "drive",
		network: "wifi",
		terminal: "terminal",
		quickshare: "quickshare",
		settings: "cog",
	};
	const miscList = [
		{ id: "analytics", label: "Analytics" },
		{ id: "network", label: "Network" },
		{ id: "quickshare", label: "Quick Share" },
		{ id: "settings", label: "Settings" },
	];

	$effect(() => {
		window.addEventListener("keydown", handleGlobalKeydown);
		return () => {
			window.removeEventListener("keydown", handleGlobalKeydown);
		};
	});

	const ZOOM_STEP = 0.1;

	function applyZoom(next) {
		appConfig.set("appearance", { zoom: next }, { debounce: 180 });
	}

	function handleGlobalKeydown(e) {
		const el = e.target;
		if (el && (el.tagName === "INPUT" || el.tagName === "TEXTAREA" || el.isContentEditable) && el.closest("[data-keybind-capture]")) return;
		const binds = appConfig.values.keybinds || DEFAULT_KEYBINDS;
		const hit = (id) => matchesKeybind(e, binds[id] ?? DEFAULT_KEYBINDS[id]);
		const zoom = appConfig.values.appearance.zoom;

		if (hit("reloadApp")) return e.preventDefault(), window.location.reload();
		if (hit("toggleEmbeddedTerminal") || (e.key === "F4" && !e.shiftKey && !e.ctrlKey && !e.altKey && !e.metaKey)) {
			e.preventDefault();
			terminalStore.dockOpen = !terminalStore.dockOpen;
			return;
		}
		if (hit("zoomIn")) return e.preventDefault(), applyZoom(zoom + ZOOM_STEP);
		if (hit("zoomOut")) return e.preventDefault(), applyZoom(zoom - ZOOM_STEP);
		if (hit("zoomReset")) return e.preventDefault(), applyZoom(1);
		if (isSubWindow) return;
		if (hit("newTab")) return e.preventDefault(), tabManager.addTab(defaultHome);
		if (hit("restoreTab")) return e.preventDefault(), tabManager.restoreTab();
		if (hit("closeTab") && tabManager.tabs.length > 1) return e.preventDefault(), tabManager.removeTab(e, tabManager.currentTabId);
	}

	let tabStripEl = $state(null);
	let lockedTabWidth = $state(null);

	function lockTabWidth() {
		if (!tabStripEl || lockedTabWidth !== null) return;
		const firstTab = tabStripEl.querySelector("[data-tab]");
		if (firstTab) {
			lockedTabWidth = firstTab.getBoundingClientRect().width;
		}
	}

	function unlockTabWidth() {
		lockedTabWidth = null;
	}

	let previewTab = $state(null);
	let previewPos = $state({ x: 0, y: 0 });
	let hoverTimeout = null;
	let lastPreviewClosedAt = 0;

	function showTabPreview(e, tab) {
		clearTimeout(hoverTimeout);
		const rect = e.currentTarget.getBoundingClientRect();
		const nextPos = {
			x: Math.min(rect.left, window.innerWidth - 280),
			y: rect.bottom + 6,
		};

		const withinWarmWindow = previewTab !== null || Date.now() - lastPreviewClosedAt < 1000;

		if (withinWarmWindow) {
			previewTab = tab;
			previewPos = nextPos;
		} else {
			hoverTimeout = setTimeout(() => {
				previewTab = tab;
				previewPos = nextPos;
			}, 300);
		}
	}

	function hideTabPreview() {
		clearTimeout(hoverTimeout);
		if (previewTab !== null) {
			lastPreviewClosedAt = Date.now();
			previewTab = null;
		}
	}

	$effect(() => {
		return () => clearTimeout(hoverTimeout);
	});
</script>

<svelte:head>
	<title>{isPickerWindow ? pickerCfg.title : isOpsWindow ? "File operations" : tabManager.getTabTitle(tabManager.activeTab)} | {PUBLIC_APP_NAME}</title>
</svelte:head>

{#snippet opsBody()}
	<div use:hoverScroll class="overflow-y-auto p-2 px-1 pl-1.5 flex flex-col gap-1 scrollbar-gutter-auto min-h-0 grow">
		{#if opsList.length === 0}
			<div class="py-10 px-4 flex flex-col items-center justify-center text-center gap-2">
				<div class="size-9 rounded-xl bg-white/3 border border-white/10 flex items-center justify-center text-zinc-500">
					{@html icons.get("check", "size-4")}
				</div>
				<div>
					<div class="text-zinc-300 font-medium">No recent operations</div>
					<div class="text-xs text-zinc-500 mt-0.5">Copies, moves, archives, and uploads appear here</div>
				</div>
			</div>
		{:else}
			{#each opsList as operation (operation.id)}
				{@const isRunning = operation.status === "running"}
				{@const isPaused = operation.status === "paused"}
				{@const isActive = ["running", "paused", "pausing", "resuming", "cancelling"].includes(operation.status)}
				{@const isFailed = operation.status === "failed"}
				{@const isWaiting = operation.status === "waiting"}
				{@const waveSpeed = operation.speedBytesPerSecond > 0 ? Math.min(120, Math.max(18, Math.round(Math.max(0, Math.log10(operation.speedBytesPerSecond) - 3) * 13 + 20))) : 12}
				{@const statusLabel = isRunning
					? "In progress"
					: isPaused
						? "Paused"
						: operation.status === "pausing"
							? "Pausing"
							: operation.status === "resuming"
								? "Resuming"
								: operation.status === "cancelling"
									? "Cancelling"
									: isFailed
										? "Failed"
										: isWaiting
											? "Needs attention"
											: operation.status === "cancelled"
												? "Cancelled"
												: "Complete"}
				{@const isExpanded = expandedOpId === operation.id}
				{@const btnCls = "py-1.5 border border-white/5 shadow-sm shadow-black rounded-lg bg-white/5 hover:bg-white/10 text-zinc-300 transition-colors"}
				<!-- svelte-ignore a11y_click_events_have_key_events -->
				<!-- svelte-ignore a11y_no_static_element_interactions -->
				<div
					onclick={() => (expandedOpId = isExpanded ? null : operation.id)}
					class="p-3 rounded-md first:rounded-t-xl last:rounded-b-xl bg-white/3 hover:bg-white/5 border border-white/5 transition-colors cursor-pointer">
					<div class="flex items-start justify-between gap-2.5">
						<div class="min-w-0">
							<div class="font-medium text-zinc-100 truncate">{operation.title}</div>
							{#if operation.details}
								<div class="mt-0.5 text-xs text-zinc-500 truncate" title={operation.details}>
									{operation.details}
								</div>
							{/if}
						</div>

						<div class="flex items-center gap-1.5 shrink-0">
							<span class="px-2 py-0.5 rounded-full text-xs font-medium border bg-white/5 border-white/10 text-zinc-300">
								{statusLabel}
							</span>
							<span class="text-zinc-500 transition-transform {isExpanded ? 'rotate-90' : ''}">
								{@html icons.get("chevronRight", "size-3.5")}
							</span>
						</div>
					</div>

					{#if isActive}
						<div class="mt-2.5">
							<div class="mt-1.5 flex items-center justify-between gap-2 text-xs text-zinc-500">
								<span class={operation.percent !== null ? "text-zinc-300" : ""}>
									{operation.percent === null ? "Working…" : `${operation.percent}%`}
								</span>
								{#if isRunning}
									<span class="truncate text-right">
										{formatOperationSpeed(operation)} · ETA {formatOperationEta(operation.etaSeconds)}
									</span>
								{:else}
									<span class="truncate text-right">Paused</span>
								{/if}
							</div>
							<div class="w-full pr-2">
								<Progress progress={operation.percent ?? 0} max={100} strokeWidth={3} speed={waveSpeed} amplitude={3.7} wavelength={40} paused={!isRunning} class="mt-1" />
							</div>
						</div>
					{/if}

					{#if isActive && (operation.controls?.pause || operation.controls?.resume || operation.controls?.cancel)}
						<div class="mt-2 grid grid-cols-2 gap-2">
							{#if isRunning && operation.controls?.pause}
								<Button variant="default" size="none" onclick={(e) => { e.stopPropagation(); opsAction("pause", operation.id); }} class={btnCls}>Pause</Button>
							{/if}
							{#if isPaused && operation.controls?.resume}
								<Button variant="default" size="none" onclick={(e) => { e.stopPropagation(); opsAction("resume", operation.id); }} class={btnCls}>Resume</Button>
							{/if}
							{#if !(isRunning && operation.controls?.pause) && !(isPaused && operation.controls?.resume)}
								<div class=""></div>
							{/if}
							{#if operation.controls?.cancel}
								<Button
									variant="danger"
									size="none"
									disabled={operation.status === "cancelling"}
									onclick={(e) => { e.stopPropagation(); opsAction("cancel", operation.id); }}
									class="py-1.5 border border-red-500/10 shadow-sm shadow-black">
									Cancel
								</Button>
							{/if}
						</div>
					{/if}

					{#if isExpanded}
						<div class="mt-2.5 pt-2.5 border-t border-white/5 flex flex-col gap-1 text-xs text-zinc-400 select-text">
							{#if operation.action}
								<div class="flex justify-between gap-2"><span class="text-zinc-500">Action</span><span class="text-zinc-200 capitalize">{operation.action}</span></div>
							{/if}
							{#if operation.id}
								<div class="flex justify-between gap-2"><span class="text-zinc-500">ID</span><span class="text-zinc-300 truncate">{operation.id}</span></div>
							{/if}
							{#if operation.percent !== null && operation.percent !== undefined}
								<div class="flex justify-between gap-2"><span class="text-zinc-500">Progress</span><span class="text-zinc-200 tabular-nums">{operation.percent}%</span></div>
							{/if}
							{#if operation.totalBytes > 0}
								<div class="flex justify-between gap-2"><span class="text-zinc-500">Transferred</span><span class="text-zinc-200 tabular-nums">{formatSize(operation.processedBytes || 0)} / {formatSize(operation.totalBytes)}</span></div>
							{/if}
							{#if operation.startedAt}
								<div class="flex justify-between gap-2"><span class="text-zinc-500">Started</span><span class="text-zinc-300 tabular-nums">{new Date(operation.startedAt).toLocaleTimeString()}</span></div>
							{/if}
							{#if operation.finishedAt}
								<div class="flex justify-between gap-2"><span class="text-zinc-500">Finished</span><span class="text-zinc-300 tabular-nums">{new Date(operation.finishedAt).toLocaleTimeString()}</span></div>
							{/if}
							{#if operation.details}
								<div class="pt-1 text-zinc-400 break-all">{operation.details}</div>
							{/if}
						</div>
					{/if}

					{#if operation.controlError}
						<div class="mt-2 px-2.5 py-1.5 rounded-lg bg-white/5 border border-white/10 text-xs text-zinc-400 wrap-break-word select-text">
							{operation.controlError}
						</div>
					{/if}

					{#if operation.error}
						<div class="mt-2 px-2.5 py-1.5 rounded-lg bg-white/5 border border-white/10 text-xs text-zinc-400 wrap-break-word select-text">
							{operation.error}
						</div>
					{/if}
				</div>
			{/each}
		{/if}
	</div>
{/snippet}

{#if isPickerWindow}
	<div
		style:filter={brightness !== 100 ? `brightness(${brightness}%)` : undefined}
		class="h-svh w-screen">
		{#await loadDirPicker() then { default: DirPicker }}
			<DirPicker
				standalone
				value={pickerCfg.value}
				title={pickerCfg.title}
				subtitle={pickerCfg.subtitle}
				confirmLabel={pickerCfg.confirmLabel}
				onSelect={(chosen) => {
					window.__TAURI__?.event?.emit("picker:select", { path: chosen }).catch(() => {});
				}}
				onClose={() => {
					window.__TAURI__?.event?.emit("picker:close", {}).catch(() => {});
					closeSubWin("dirpicker-window");
				}} />
		{/await}
	</div>
{:else if isOpsWindow}
	<div
		style:background-color={modalBg}
		style:backdrop-filter={modalBlur}
		style:-webkit-backdrop-filter={modalBlur}
		style:filter={brightness !== 100 ? `brightness(${brightness}%)` : undefined}
		class="h-svh w-screen rounded-2xl border border-white/10 text-zinc-300 flex flex-col overflow-hidden select-none">
		<!-- svelte-ignore a11y_no_static_element_interactions -->
		<div onmousedown={startSubDrag} class="px-4 py-3 border-b border-white/5 flex items-center justify-between gap-2 shrink-0 cursor-move">
			<div class="flex items-center gap-2 min-w-0">
				<h2 class="text-sm font-medium text-zinc-100 truncate">File operations</h2>
				{#if opsActiveCount > 0}
					<span class="px-2 py-0.5 rounded-full text-xs bg-white/5 text-zinc-300 shrink-0">{opsActiveCount} active</span>
				{/if}
			</div>
			<div class="flex items-center gap-1.5 shrink-0">
				{#if opsList.some((op) => op.status !== "running")}
					<Button variant="pill" size="xs" onclick={() => opsAction("clear")} class="border border-white/5 shrink-0">Clear finished</Button>
				{/if}
				<Button variant="icon" size="icon-sm" aria-label="Close" title="Close" onclick={() => closeSubWin("ops-window")}>
					{@html icons.get("x", "size-3.5")}
				</Button>
			</div>
		</div>
		{@render opsBody()}
	</div>
{:else}
<div
	style:background-color={isTauri ? `color-mix(in oklab, var(--color-black) ${Math.round((appConfig.values.appearance.windowOpacity ?? 1) * 100)}%, transparent)` : undefined}
	style:filter={brightness !== 100 ? `brightness(${brightness}%)` : undefined}
	data-window-blur={isNativeApp && !windowBlurSupported ? "compositor" : undefined}
	class="{isTauri ? '' : 'bg-black'} h-svh w-screen text-zinc-300 overflow-hidden relative select-none">
	<!-- svelte-ignore a11y_no_static_element_interactions -->
	<div class="flex items-center px-2 mt-2.5 gap-1.5 text-sm min-w-0 w-full" onmousedown={(e) => { if (isNativeApp && e.button === 0 && !e.target.closest("button, [data-tab], input")) window.__TAURI__.window.getCurrentWindow().startDragging().catch(console.error); }}>
		<!-- svelte-ignore a11y_no_static_element_interactions -->
		<div
			onmouseenter={lockTabWidth}
			onmouseleave={unlockTabWidth}
			ondragover={(e) => {
				if (terminalStore.draggingId || e.dataTransfer?.types?.includes?.("application/x-cavira-terminal")) {
					e.preventDefault();
					if (e.dataTransfer) e.dataTransfer.dropEffect = "move";
				}
			}}
			ondrop={(e) => {
				const termId = e.dataTransfer?.getData("application/x-cavira-terminal") || terminalStore.draggingId;
				if (!termId) return;
				e.preventDefault();
				e.stopPropagation();
				terminalStore.draggingId = null;
				const promoted = terminalStore.promoteToTab(termId);
				if (promoted) tabManager.openTerminalTab(promoted);
			}}
			class="flex items-center flex-1 min-w-0 gap-1 {terminalStore.draggingId || panelOverTabBar ? 'rounded-xl ring-1 ring-white/25 bg-white/5 px-1 transition-all' : ''}">
			<div bind:this={tabStripEl} use:hoverScroll onwheel={scrollHorizontal} class="flex items-center gap-1 min-w-0 overflow-x-auto scrollbar-none">
				{#each tabManager.tabs as tab (tab.id)}
					{@const isActive = tab.id === tabManager.currentTabId}
					{@const isReordering = tabDragActive && tabDragId === tab.id}
					{@const reorderBefore = tabDragActive && tabReorderTarget?.id === tab.id && tabReorderTarget?.side === "before" && tabDragId !== tab.id}
					{@const reorderAfter = tabDragActive && tabReorderTarget?.id === tab.id && tabReorderTarget?.side === "after" && tabDragId !== tab.id}
					<!-- svelte-ignore a11y_click_events_have_key_events -->
					<!-- svelte-ignore a11y_no_static_element_interactions -->
					<div
						data-tab
						data-tab-id={tab.id}
						onpointerdown={(e) => tabPointerDown(e, tab.id)}
						oncontextmenu={(e) => openTabMenu(e, tab.id)}
						onclick={() => {
							if (suppressTabClick) return;
							hideTabPreview();
							tabManager.switchTab(tab.id);
						}}
						onmouseenter={(e) => showTabPreview(e, tab)}
						onmouseleave={hideTabPreview}
						ondragover={(e) => {
							if (tab.mode !== "files" || !canAcceptDrop(e)) return;
							const dest = tab.filePath || tab.path;
							if (!dest || dest.includes("!/")) return;
							e.preventDefault();
							e.stopPropagation();
							if (e.dataTransfer) e.dataTransfer.dropEffect = e.ctrlKey || e.metaKey ? "move" : "copy";
							tabDropId = tab.id;
							if (tabSpringId !== tab.id) {
								clearTabSpring();
								tabSpringId = tab.id;
								tabSpringTimer = setTimeout(() => {
									if (tabDropId === tab.id) {
										clearTabSpring();
										tabManager.switchTab(tab.id);
									}
								}, 500);
							}
						}}
						ondragleave={(e) => {
							if (tabDropId === tab.id && !e.currentTarget?.contains?.(e.relatedTarget)) {
								tabDropId = null;
								if (tabSpringId === tab.id) clearTabSpring();
							}
						}}
						ondrop={async (e) => {
							clearTabSpring();
							tabDropId = null;
							if (tab.mode !== "files" || !canAcceptDrop(e)) return;
							const dest = tab.filePath || tab.path;
							if (!dest || dest.includes("!/")) return;
							e.preventDefault();
							e.stopPropagation();
							try {
								await dropToPath(e, dest);
							} catch (err) {
								console.error("Tab drop failed:", err);
							} finally {
								clearActiveDrag();
							}
						}}
						style:width={lockedTabWidth !== null ? `${lockedTabWidth}px` : undefined}
						style:flex-shrink={lockedTabWidth !== null ? "0" : undefined}
						style:flex-grow={lockedTabWidth !== null ? "0" : undefined}
						class="group relative flex-auto w-56 min-w-16 max-w-56 h-8 rounded-lg px-2.5 pr-2 flex items-center gap-2 transition-colors cursor-pointer select-none {isReordering ? 'opacity-50' : ''} {tabDropId === tab.id ? 'ring-1 ring-white/30 bg-white/10 text-white' : isActive ? 'bg-zinc-900 text-white' : 'bg-zinc-950 text-zinc-400 hover:bg-zinc-900/70 hover:text-zinc-200'}">
						{#if reorderBefore}
							<span class="pointer-events-none absolute -left-0.75 top-1 bottom-1 w-0.5 rounded-full bg-white/80 z-10"></span>
						{/if}
						{#if reorderAfter}
							<span class="pointer-events-none absolute -right-0.75 top-1 bottom-1 w-0.5 rounded-full bg-white/80 z-10"></span>
						{/if}
						<span class="shrink-0">
							{#if tab.mode === "files"}
								{@html icons.material(tabManager.getTabTitle(tab), "size-4", true) || icons.get(tabIcons[tab.mode] || "folder", "size-4")}
							{:else}
								{@html icons.get(tabIcons[tab.mode] || "folder", "size-4")}
							{/if}
						</span>
						<span class="text-sm truncate flex-1 min-w-0 pb-0.5 {tab.mode !== 'files' ? 'capitalize' : ''}">
							{tabManager.getTabTitle(tab)}
						</span>
						{#if tabManager.tabs.length > 1}
							<Button
								variant="raw"
								size="none"
								aria-label="Close tab"
								onclick={(e) => {
									hideTabPreview();
									if (tab.mode === "terminal" && tab.ui?.termId) terminalStore.kill(tab.ui.termId);
									tabManager.removeTab(e, tab.id);
								}}
								class="p-0.5 rounded-md shrink-0 transition-opacity hover:bg-zinc-700 cursor-pointer {isActive ? 'opacity-100' : 'opacity-0 group-hover:opacity-100'}">
								{@html icons.get("x", "size-3.5")}
							</Button>
						{/if}
					</div>
				{/each}
			</div>

			<Button variant="raw" size="none" aria-label="New tab" title="New tab" onclick={() => tabManager.addTab(defaultHome)} class="p-1.5 hover:bg-zinc-900 rounded-md transition-colors shrink-0 cursor-pointer">
				{@html icons.get("add", "size-4")}
			</Button>
		</div>

		<div data-tauri-drag-region class="shrink-0 w-8 h-8"></div>
		<div class="flex items-center gap-1 shrink-0 pl-1">
			{#if tabManager.currentMode === "files"}
				<Button
					variant="raw"
					size="none"
					aria-label="Split panel right"
					title="Split right (Ctrl+Shift+D · Hold Ctrl + drag to tile)"
					disabled={tabManager.activePanels.length >= 6}
					onclick={() => tabManager.splitPanel("h")}
					class="p-1.5 rounded-md text-zinc-400 hover:bg-zinc-900 hover:text-white transition-colors shrink-0 cursor-pointer disabled:opacity-40 disabled:cursor-not-allowed">
					{@html icons.get("columns", "size-4")}
				</Button>
				<Button
					variant="raw"
					size="none"
					aria-label="Split panel down"
					title="Split down (Ctrl+Shift+E)"
					disabled={tabManager.activePanels.length >= 6}
					onclick={() => tabManager.splitPanel("v")}
					class="p-1.5 rounded-md text-zinc-400 hover:bg-zinc-900 hover:text-white transition-colors shrink-0 cursor-pointer disabled:opacity-40 disabled:cursor-not-allowed">
					{@html icons.get("columns", "size-4 rotate-90")}
				</Button>
				{#if tabManager.activePanels.length > 1}
					<Button
						variant="raw"
						size="none"
						aria-label="Close active panel"
						title="Close active panel (Ctrl+Shift+W)"
						onclick={() => tabManager.closePanel()}
						class="p-1.5 rounded-md text-zinc-400 hover:bg-zinc-900 hover:text-white transition-colors shrink-0 cursor-pointer">
						{@html icons.get("x", "size-4")}
					</Button>
				{/if}
				<div class="w-px h-4 bg-zinc-800 rounded-full mx-1"></div>
			{/if}
			<Button variant="raw" size="none" bind:ref={opsBtnEl} aria-label="Show file operations" aria-expanded={showOperations} onclick={openOperations} class="flex items-center p-1.5 rounded-md transition-colors shrink-0 cursor-pointer text-zinc-400 hover:text-white {showOperations ? 'bg-white/10' : 'bg-black hover:bg-zinc-900'}">
				{@html icons.get("sandclock", "size-4")}
				{#if $activeOperationCount > 0}
					<span class="ml-1 pr-1 text-center">
						{$activeOperationCount}
					</span>
				{/if}
			</Button>
			<Button variant="raw" size="none" aria-label="Reload window" title="Reload window" onclick={() => window.location.reload()} class="p-1.5 rounded-md text-zinc-400 hover:bg-zinc-900 hover:text-white transition-colors shrink-0 cursor-pointer">
				{@html icons.get("rotateLeft", "size-4")}
			</Button>
			{#if isNativeApp}
				<Button variant="raw" size="none" aria-label="Close app" title="Close app" onclick={closeApp} class="p-1.5 rounded-md text-zinc-400 hover:bg-zinc-900 hover:text-white transition-colors shrink-0 cursor-pointer">
					{@html icons.get("x", "size-4")}
				</Button>
			{/if}
		</div>
	</div>

	{#if previewTab}
		{@const previewPath = previewTab.mode === "files" ? previewTab.filePath || previewTab.path || "/" : `/${previewTab.mode}`}
		<div role="tooltip" style:left={`${Math.max(8, previewPos.x)}px`} style:top={`${previewPos.y}px`} class="fixed z-140 w-64 max-w-[calc(100vw-1rem)] px-3 py-2.5 rounded-xl bg-black/80 backdrop-blur-xl border border-white/10 shadow-2xl pointer-events-none select-none">
			<div class="flex items-center gap-1">
				<span class="shrink-0 text-zinc-400 mt-0.5">
					{@html icons.get(tabIcons[previewTab.mode] || "folder", "size-4")}
				</span>
				<span class="text-xs font-medium text-zinc-100 truncate {previewTab.mode !== 'files' ? 'capitalize' : ''}">
					{tabManager.getTabTitle(previewTab)}
				</span>
			</div>
			<span class="text-xs mt-1 text-zinc-500 break-all line-clamp-2">
				{previewPath}
			</span>
		</div>
	{/if}

	{#if showOperations && !useNativeOpsWin}
		<Modal
			mode="popup"
			bind:panelEl={opsPanelEl}
			title="File operations"
			ariaLabel="File operations"
			badge={$activeOperationCount > 0 ? `${$activeOperationCount} active` : ""}
			class="fixed z-130 top-12 right-2 w-96 max-w-[calc(100vw-1rem)] max-h-[70vh] select-none"
			headerClass="px-4 py-3 border-b border-white/5"
			onClose={() => (showOperations = false)}>
			{#snippet headerActions()}
				{#if $operations.some((operation) => operation.status !== "running")}
					<Button
						variant="pill"
						size="xs"
						onclick={() => opsAction("clear")}
						class="border border-white/5">
						Clear finished
					</Button>
				{/if}
				<Button
					variant="icon"
					size="icon-sm"
					active={persistOpsPopup}
					aria-label="Lock popup"
					aria-pressed={persistOpsPopup}
					title="lock popup"
					onclick={toggleOpsLock}>
					{@html icons.get("lock", "size-3.5")}
				</Button>
			{/snippet}

			{@render opsBody()}
		</Modal>
	{/if}

	<Alerts />
	<Tooltip />
	<main class="relative flex h-[calc(100svh-3rem)] w-screen pt-2.5">
		{#if appConfig.values.appearance.sidebarStyle === "tree"}
			{#await loadAside1() then mod}
				{@const Aside1 = mod.default}
				<Aside1
					onDrivesChanged={async () => { data = await apiPlacesGet(); }}
					onOpenDriveProperties={(id) => {
						focusedDrive = id;
						tabManager.openSidebarItem({}, { mode: "drives" }, data.user?.home || "/");
					}}
					{tabManager}
					{data}
					{miscList}
					{tabIcons} />
			{/await}
		{:else}
			<Aside0
				onDrivesChanged={async () => { data = await apiPlacesGet(); }}
				onOpenDriveProperties={(id) => {
					focusedDrive = id;
					tabManager.openSidebarItem({}, { mode: "drives" }, data.user?.home || "/");
				}}
				{tabManager}
				{data}
				{miscList}
				{tabIcons} />
		{/if}

		<div class="grow min-w-0 min-h-0 flex flex-col">
		{#if tabManager.currentMode === "home"}
			{#await loadHome() then mod}
				{@const Home = mod.default}
				<Home
					{data}
					{tabManager}
					onOpenPath={(p) => tabManager.openSidebarItem({}, { path: p }, data.user?.home || "/")}
					onOpenFile={(item) => {
						const parent = item.parentDir || item.path?.replace(/[\\/][^\\/]+$/, "") || "/";
						tabManager.openDir(parent);
						if (tabManager.activeTab) {
							tabManager.activeTab.filePath = item.path;
						}
					}}
					onDrivesChanged={async () => { data = await apiPlacesGet(); }}
					onOpenMode={(mode) => tabManager.openSidebarItem({}, { mode }, data.user?.home || "/")} />
			{/await}
		{:else if tabManager.currentMode === "files"}
			{#if tabManager.activeLayout && tabManager.activeTab}
				<div bind:this={panelContainerEl} class="relative grow flex min-w-0 min-h-0 overflow-hidden">
					<SplitNode
						bind:node={() => tabManager.activeTab?.layout, (v) => { if (tabManager.activeTab) tabManager.activeTab.layout = v; }}
						activePanelId={tabManager.activeTab.activePanelId ?? tabManager.activePanels[0]?.id}
						{ctrlHeld}
						dragId={panelDragId}
						{resizingPanelId}
						{resizeHud}
						dropTarget={panelDropTarget}
						canClosePanel={tabManager.activePanels.length > 1}
						mtpDevices={data.mtp}
						adbDevices={data.adb}
						onFocus={(id) => tabManager.focusPanel(id)}
						onStartDrag={(e, id) => startPanelCtrlDrag(e, id)}
						onStartResize={(e, id) => startPanelCtrlResize(e, id)}
						onClosePanel={(id) => {
							const removed = tabManager.closePanel(id);
							if (removed?.kind === "terminal" && removed?.termId) terminalStore.kill(removed.termId);
						}}
						onOpenInTab={(item, directory) => tabManager.openInNewTab(item, directory)}
						termDragId={terminalStore.draggingId}
						{termDropTarget}
						onTermDragOver={(id, zone) => (termDropTarget = { id, zone })}
						onTermDrop={(id, zone, termId) => handleTermDropOnPanel(id, zone, termId)} />
					{#if ctrlHeld && !panelDragId && !resizingPanelId}
						<div class="pointer-events-none fixed bottom-3 left-1/2 -translate-x-1/2 z-50 px-3 py-1 rounded-full bg-zinc-950/90 border border-white/10 text-xs text-zinc-300 shadow-xl backdrop-blur-md">
							Ctrl + Left drag to move · Ctrl + Right drag to resize
						</div>
					{/if}
				</div>
			{:else if tabManager.activeTab}
				<!-- svelte-ignore a11y_no_static_element_interactions -->
				<div
					data-single-viewport
					ondragover={(e) => {
						if (!terminalStore.draggingId && !e.dataTransfer?.types?.includes?.("application/x-cavira-terminal")) return;
						e.preventDefault();
						if (e.dataTransfer) e.dataTransfer.dropEffect = "move";
						termDropTarget = { id: "single", zone: calcTermDropZone(e), label: `Tile terminal ${calcTermDropZone(e)}` };
					}}
					ondragleave={(e) => {
						if (!e.currentTarget?.contains?.(e.relatedTarget) && termDropTarget?.id === "single") {
							termDropTarget = null;
						}
					}}
					ondrop={(e) => {
						const id = e.dataTransfer?.getData("application/x-cavira-terminal") || terminalStore.draggingId;
						if (!id) return;
						e.preventDefault();
						e.stopPropagation();
						handleTermDropOnPanel(null, calcTermDropZone(e), id);
					}}
					class="relative grow flex min-w-0 min-h-0 overflow-hidden">
					<Files bind:directory={tabManager.activeTab.path} bind:filePath={tabManager.activeTab.filePath} mtpDevices={data.mtp} adbDevices={data.adb} onOpenInTab={(item, directory) => tabManager.openInNewTab(item, directory)} />
					{#if termDropTarget?.id === "single"}
						{@const z = termDropTarget.zone}
						{@const pCls = z === "left" ? "inset-y-0 left-0 w-1/2" : z === "right" ? "inset-y-0 right-0 w-1/2" : z === "top" ? "inset-x-0 top-0 h-1/2" : "inset-x-0 bottom-0 h-1/2"}
						<div class="pointer-events-none absolute z-40 rounded-xl bg-sky-400/10 border border-sky-400/60 transition-all duration-75 {pCls}">
							<div class="w-full h-full flex items-center justify-center">
								<span class="px-2.5 py-1 rounded-full bg-zinc-950/85 border border-white/10 text-xs text-zinc-200 backdrop-blur-md">
									{termDropTarget.label || `Tile ${z}`}
								</span>
							</div>
						</div>
					{/if}
				</div>
			{/if}
		{:else if tabManager.currentMode === "analytics"}
			{#await loadAnalytics() then mod}
				{@const Analytics = mod.default}
				<Analytics />
			{/await}
		{:else if tabManager.currentMode === "manage"}
			{#await loadManage() then mod}
				{@const Manage = mod.default}
				<Manage />
			{/await}
		{:else if tabManager.currentMode === "drives"}
			{#await loadDrives() then mod}
				{@const Drives = mod.default}
				<Drives
					externalData={data}
					highlightNode={focusedDrive}
					onHighlightDone={() => (focusedDrive = null)}
					onDrivesChanged={async () => { data = await apiPlacesGet(); }}
					onOpenPath={(p) => tabManager.openSidebarItem({}, { path: p }, data.user?.home || "/")} />
			{/await}
		{:else if tabManager.currentMode === "settings"}
			{#await loadSettings() then mod}
				{@const Settings = mod.default}
				<Settings />
			{/await}
		{:else if tabManager.currentMode === "network"}
			{#await loadNetwork() then mod}
				{@const Network = mod.default}
				<Network onOpenHost={(p) => tabManager.openSidebarItem({}, { path: p }, data.user?.home || "/")} />
			{/await}
		{:else if tabManager.currentMode === "terminal"}
			{#await loadTerminal() then mod}
				{@const Terminal = mod.default}
				<Terminal
					fullMode
					termId={tabManager.activeTab?.ui?.termId}
					cwd={tabManager.activeTab?.path || data.user?.home || "/"} />
			{/await}
		{:else if tabManager.currentMode === "quickshare"}
			{#await loadQuickshare() then mod}
				{@const Quickshare = mod.default}
				<Quickshare />
			{/await}
		{/if}
		{#if terminalStore.dockOpen && tabManager.currentMode !== "files" && tabManager.currentMode !== "terminal"}
			{#await loadTerminal() then mod}
				{@const Terminal = mod.default}
				<Terminal
					cwd={data.user?.home || "/"}
					onClose={() => (terminalStore.dockOpen = false)}
					class="mr-2 mb-2" />
			{/await}
		{/if}
		</div>
	</main>
</div>

{#if tabMenu}
	{@const menuIdx = tabManager.tabs.findIndex((t) => t.id === tabMenu.id)}
	{@const totalTabs = tabManager.tabs.length}
	<div
		bind:this={tabMenuEl}
		style:left="{tabMenu.x}px"
		style:top="{tabMenu.y}px"
		class="fixed z-[160] min-w-44 p-1.5 rounded-2xl bg-zinc-950/92 backdrop-blur-xl border border-white/10 shadow-2xl flex flex-col gap-0.5 text-xs select-none">
		<Button
			variant="menu"
			size="xs"
			disabled={tabManager.closedTabs.length === 0}
			onclick={() => {
				tabMenu = null;
				tabManager.restoreTab();
			}}>
			Restore closed tab
		</Button>
		<div class="my-1 h-px bg-white/10"></div>
		<Button
			variant="menu"
			size="xs"
			disabled={totalTabs <= 1}
			onclick={() => {
				const id = tabMenu.id;
				tabMenu = null;
				tabManager.removeTab(null, id);
			}}>
			Close tab
		</Button>
		<Button
			variant="menu"
			size="xs"
			disabled={menuIdx <= 0}
			onclick={() => {
				const id = tabMenu.id;
				tabMenu = null;
				tabManager.closeTabsLeft(id);
			}}>
			Close tabs to the left
		</Button>
		<Button
			variant="menu"
			size="xs"
			disabled={menuIdx < 0 || menuIdx >= totalTabs - 1}
			onclick={() => {
				const id = tabMenu.id;
				tabMenu = null;
				tabManager.closeTabsRight(id);
			}}>
			Close tabs to the right
		</Button>
		<div class="my-1 h-px bg-white/10"></div>
		<Button
			variant="danger-ghost"
			size="xs"
			class="w-full text-left justify-start flex items-center"
			onclick={() => {
				tabMenu = null;
				tabManager.closeAllTabs(data.user?.home || "/");
			}}>
			Close all tabs
		</Button>
	</div>
{/if}
{/if}
