export const KEYBIND_DEFS = [
	// Navigation
	{ id: "navBack", group: "Navigation", label: "Back", desc: "Go to previous folder in history", fallback: "Alt+ArrowLeft" },
	{ id: "navForward", group: "Navigation", label: "Forward", desc: "Go to next folder in history", fallback: "Alt+ArrowRight" },
	{ id: "navUp", group: "Navigation", label: "Parent folder", desc: "Move up one directory level", fallback: "Backspace" },
	{ id: "editPath", group: "Navigation", label: "Edit location", desc: "Switch location bar to text editing", fallback: "Ctrl+L" },
	{ id: "focusPath", group: "Navigation", label: "Focus location", desc: "Open location bar editor", fallback: "F6" },
	{ id: "refresh", group: "Navigation", label: "Refresh", desc: "Reload the current directory", fallback: "F5" },
	{ id: "openItem", group: "Navigation", label: "Open item", desc: "Open the focused file or folder", fallback: "Enter" },
	{ id: "newTab", group: "Navigation", label: "New tab", desc: "Open a new explorer tab", fallback: "Ctrl+T" },
	{ id: "closeTab", group: "Navigation", label: "Close tab", desc: "Close the active tab", fallback: "Ctrl+W" },
	{ id: "restoreTab", group: "Navigation", label: "Restore closed tab", desc: "Reopen the most recently closed tab", fallback: "Ctrl+Shift+T" },

	// Selection & actions
	{ id: "selectAll", group: "Selection & actions", label: "Select all", desc: "Select every visible item", fallback: "Ctrl+A" },
	{ id: "copy", group: "Selection & actions", label: "Copy", desc: "Copy selected items to clipboard", fallback: "Ctrl+C" },
	{ id: "cut", group: "Selection & actions", label: "Cut", desc: "Cut selected items for moving", fallback: "Ctrl+X" },
	{ id: "trash", group: "Selection & actions", label: "Move to Trash", desc: "Send selected items to Trash", fallback: "Delete" },
	{ id: "deletePermanent", group: "Selection & actions", label: "Delete permanently", desc: "Bypass Trash and delete immediately", fallback: "Shift+Delete" },
	{ id: "openTerminal", group: "Selection & actions", label: "Open in external terminal", desc: "Launch an external terminal in the current folder", fallback: "Shift+F4" },
	{ id: "newFolder", group: "Selection & actions", label: "New folder", desc: "Create a new folder in the current directory", fallback: "Ctrl+Shift+N" },
	{ id: "rename", group: "Selection & actions", label: "Rename", desc: "Rename the selected file or folder", fallback: "F2" },
	{ id: "undo", group: "Selection & actions", label: "Undo", desc: "Undo the last file action", fallback: "Ctrl+Z" },
	{ id: "redo", group: "Selection & actions", label: "Redo", desc: "Redo the last undone file action", fallback: "Ctrl+Y" },

	// View & interface
	{ id: "toggleHidden", group: "View & interface", label: "Hidden files", desc: "Show or hide hidden files", fallback: "Ctrl+H" },
	{ id: "toggleSearch", group: "View & interface", label: "Search", desc: "Toggle the search toolbar", fallback: "Ctrl+F" },
	{ id: "toggleEmbeddedTerminal", group: "View & interface", label: "Embedded terminal", desc: "Toggle the integrated bottom terminal", fallback: "F4" },
	{ id: "toggleDetails", group: "View & interface", label: "Details panel", desc: "Show or hide the details sidebar", fallback: "Alt+Enter" },
	{ id: "viewList", group: "View & interface", label: "List view", desc: "Switch layout to detailed list", fallback: "Ctrl+1" },
	{ id: "viewGrid", group: "View & interface", label: "Grid view", desc: "Switch layout to icon grid", fallback: "Ctrl+2" },
	{ id: "viewColumns", group: "View & interface", label: "Columns view", desc: "Switch layout to compact columns", fallback: "Ctrl+3" },
	{ id: "zoomIn", group: "View & interface", label: "Zoom in", desc: "Increase interface scale", fallback: "Ctrl+=" },
	{ id: "zoomOut", group: "View & interface", label: "Zoom out", desc: "Decrease interface scale", fallback: "Ctrl+-" },
	{ id: "zoomReset", group: "View & interface", label: "Reset zoom", desc: "Restore interface scale to 100%", fallback: "Ctrl+0" },
	{ id: "reloadApp", group: "View & interface", label: "Reload window", desc: "Reload the application", fallback: "Ctrl+R" },

	// Panels
	{ id: "splitRight", group: "Panels", label: "Split right", desc: "Add a panel beside the active panel", fallback: "Ctrl+Shift+D" },
	{ id: "splitDown", group: "Panels", label: "Split down", desc: "Add a panel below the active panel", fallback: "Ctrl+Shift+E" },
	{ id: "closePanel", group: "Panels", label: "Close panel", desc: "Close the active split panel", fallback: "Ctrl+Shift+W" },
	{ id: "focusPanelLeft", group: "Panels", label: "Focus panel left", desc: "Move focus to the panel on the left", fallback: "Ctrl+Alt+ArrowLeft" },
	{ id: "focusPanelRight", group: "Panels", label: "Focus panel right", desc: "Move focus to the panel on the right", fallback: "Ctrl+Alt+ArrowRight" },
	{ id: "focusPanelUp", group: "Panels", label: "Focus panel up", desc: "Move focus to the panel above", fallback: "Ctrl+Alt+ArrowUp" },
	{ id: "focusPanelDown", group: "Panels", label: "Focus panel down", desc: "Move focus to the panel below", fallback: "Ctrl+Alt+ArrowDown" },
	{ id: "swapPanelNext", group: "Panels", label: "Swap panel", desc: "Swap the active panel with the next panel", fallback: "Ctrl+Shift+S" },
	{ id: "balancePanels", group: "Panels", label: "Balance panels", desc: "Reset all split ratios to equal size", fallback: "Ctrl+Shift+B" },
];

export const DEFAULT_KEYBINDS = Object.fromEntries(KEYBIND_DEFS.map((d) => [d.id, d.fallback]));

const MOD_KEYS = new Set(["Control", "Shift", "Alt", "Meta"]);

function normalizeKeyName(key) {
	if (!key) return "";
	if (key === " ") return "Space";
	if (key === "+") return "=";
	if (key.length === 1) return key.toUpperCase();
	return key;
}

export function normalizeCombo(raw) {
	if (typeof raw !== "string") return "";
	const trimmed = raw.trim();
	if (!trimmed) return "";
	const parts = trimmed.split("+").map((p) => p.trim()).filter(Boolean);
	let ctrl = false;
	let alt = false;
	let shift = false;
	let key = "";
	for (const part of parts) {
		const low = part.toLowerCase();
		if (low === "ctrl" || low === "control" || low === "mod" || low === "cmd" || low === "meta") ctrl = true;
		else if (low === "alt" || low === "option") alt = true;
		else if (low === "shift") shift = true;
		else key = normalizeKeyName(part);
	}
	if (!key) return "";
	const out = [];
	if (ctrl) out.push("Ctrl");
	if (alt) out.push("Alt");
	if (shift) out.push("Shift");
	out.push(key);
	return out.join("+");
}

export function eventToCombo(e) {
	if (!e || MOD_KEYS.has(e.key)) return null;
	const key = normalizeKeyName(e.key);
	if (!key) return null;
	const out = [];
	if (e.ctrlKey || e.metaKey) out.push("Ctrl");
	if (e.altKey) out.push("Alt");
	if (e.shiftKey) out.push("Shift");
	out.push(key);
	return out.join("+");
}

export function matchesKeybind(e, combo) {
	if (!combo || !e) return false;
	const target = normalizeCombo(combo);
	if (!target) return false;
	const actual = eventToCombo(e);
	if (!actual) return false;
	if (actual === target) return true;
	// Allow Shift+= to match Ctrl+= on US keyboards when user presses Ctrl++
	if (target.endsWith("+=") && e.key === "=" && !target.includes("Shift+") && e.shiftKey) return false;
	if (target.endsWith("+=") && e.key === "+" && Boolean(e.ctrlKey || e.metaKey) === target.includes("Ctrl+") && Boolean(e.altKey) === target.includes("Alt+")) {
		return true;
	}
	return false;
}

export function formatKeybindTokens(combo) {
	const norm = normalizeCombo(combo);
	if (!norm) return [];
	return norm.split("+").map((token) => {
		if (token === "ArrowLeft") return "←";
		if (token === "ArrowRight") return "→";
		if (token === "ArrowUp") return "↑";
		if (token === "ArrowDown") return "↓";
		if (token === "Backspace") return "Backspace";
		if (token === "Delete") return "Del";
		if (token === "=") return "+";
		return token;
	});
}

export function findKeybindConflicts(binds = {}) {
	const byCombo = new Map();
	for (const def of KEYBIND_DEFS) {
		const combo = normalizeCombo(binds[def.id] ?? def.fallback);
		if (!combo) continue;
		if (!byCombo.has(combo)) byCombo.set(combo, []);
		byCombo.get(combo).push(def);
	}
	const conflicts = {};
	for (const defs of byCombo.values()) {
		if (defs.length < 2) continue;
		for (const def of defs) {
			conflicts[def.id] = defs.filter((other) => other.id !== def.id).map((other) => other.label);
		}
	}
	return conflicts;
}
