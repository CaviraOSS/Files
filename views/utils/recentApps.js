const KEY = "files:recentAppsByExt";
const MAX = 6;

function readAll() {
	if (typeof localStorage === "undefined") return {};
	try {
		const raw = localStorage.getItem(KEY);
		const parsed = raw ? JSON.parse(raw) : null;
		return parsed && typeof parsed === "object" ? parsed : {};
	} catch {
		return {};
	}
}

export function getRecentApps(ext) {
	const key = String(ext || "").trim().toLowerCase().replace(/^\./, "");
	if (!key) return [];
	const list = readAll()[key];
	return Array.isArray(list) ? list.filter((a) => a && a.id && a.name) : [];
}

export function recordRecentApp(ext, app) {
	const key = String(ext || "").trim().toLowerCase().replace(/^\./, "");
	if (!key || !app?.id || !app?.name) return;
	const all = readAll();
	const prev = Array.isArray(all[key]) ? all[key] : [];
	const entry = { id: app.id, name: app.name, command: app.command || "" };
	all[key] = [entry, ...prev.filter((a) => a?.id !== entry.id)].slice(0, MAX);
	try {
		localStorage.setItem(KEY, JSON.stringify(all));
	} catch {}
}
