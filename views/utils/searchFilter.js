const HISTORY_KEY = "files:searchHistory";

const TYPE_EXTS = {
	image: new Set(["png", "jpg", "jpeg", "webp", "avif", "gif", "svg", "bmp", "ico", "tif", "tiff", "heic", "heif"]),
	video: new Set(["mp4", "mkv", "webm", "mov", "avi", "flv", "wmv", "m4v", "ts", "mts", "m2ts", "mpg", "mpeg", "ogv"]),
	audio: new Set(["mp3", "flac", "wav", "ogg", "opus", "m4a", "aac", "wma", "alac"]),
	archive: new Set(["zip", "tar", "gz", "tgz", "xz", "txz", "bz2", "7z", "rar", "iso", "zst", "apk", "jar"]),
	doc: new Set(["pdf", "doc", "docx", "odt", "rtf", "txt", "md", "csv", "xls", "xlsx", "ods", "ppt", "pptx", "odp"]),
	code: new Set(["js", "mjs", "ts", "tsx", "jsx", "svelte", "html", "css", "scss", "rs", "py", "go", "c", "h", "cpp", "hpp", "java", "kt", "cs", "json", "toml", "yaml", "yml", "sh", "sql", "xml"]),
};

const SIZE_MULT = {
	b: 1,
	kb: 1024,
	k: 1024,
	kib: 1024,
	mb: 1024 ** 2,
	m: 1024 ** 2,
	mib: 1024 ** 2,
	gb: 1024 ** 3,
	g: 1024 ** 3,
	gib: 1024 ** 3,
};

function parseSizeExpr(raw) {
	const m = /^(>=|<=|>|<|=)?\s*(\d+(?:\.\d+)?)\s*(b|kb|kib|k|mb|mib|m|gb|gib|g)?$/i.exec(String(raw || "").trim());
	if (!m) return null;
	const op = m[1] || ">=";
	const num = Number(m[2]);
	const mult = SIZE_MULT[(m[3] || "b").toLowerCase()] || 1;
	if (!Number.isFinite(num)) return null;
	return { op, bytes: num * mult };
}

function parseDateMs(raw) {
	const ms = Date.parse(String(raw || "").trim());
	return Number.isFinite(ms) ? ms : null;
}

export function parseSearchQuery(raw) {
	const tokens = [];
	const terms = [];
	const re = /(\w+):"([^"]+)"|(\w+):(\S+)|"([^"]+)"|(\S+)/g;
	for (const m of String(raw || "").matchAll(re)) {
		if (m[1]) {
			tokens.push({ key: m[1].toLowerCase(), value: m[2] });
		} else if (m[3]) {
			tokens.push({ key: m[3].toLowerCase(), value: m[4] });
		} else if (m[5]) {
			terms.push(m[5].toLowerCase());
		} else if (m[6]) {
			terms.push(m[6].toLowerCase());
		}
	}
	return { tokens, terms, hasFilters: tokens.length > 0 };
}

export function stringifySearchTokens(tokens = [], terms = []) {
	const parts = [];
	for (const t of tokens) {
		if (!t.key || !t.value) continue;
		const v = /\s/.test(t.value) ? `"${t.value}"` : t.value;
		parts.push(`${t.key}:${v}`);
	}
	for (const term of terms) {
		if (term) parts.push(/\s/.test(term) ? `"${term}"` : term);
	}
	return parts.join(" ");
}

export function matchesSearchItem(item, parsed, { tagsForPath = () => [] } = {}) {
	if (!parsed) return true;
	const name = String(item?.name || "").toLowerCase();
	const path = String(item?.path || item?.parentDir || "").toLowerCase();
	const dot = name.lastIndexOf(".");
	const ext = !item?.isDirectory && dot > 0 ? name.slice(dot + 1) : String(item?.extension || "").toLowerCase().replace(/^\./, "");
	const mime = String(item?.mime || item?.mimeType || "").toLowerCase();
	const size = Number(item?.size) || 0;
	const modRaw = item?.modifiedAt || item?.mtime || item?.recentAt || 0;
	const modMs = typeof modRaw === "number" ? modRaw : parseDateMs(modRaw) || 0;
	const tags = tagsForPath(item?.path || "") || [];

	for (const term of parsed.terms) {
		if (!name.includes(term) && !path.includes(term)) return false;
	}

	for (const { key, value } of parsed.tokens) {
		const v = value.toLowerCase();
		if (key === "ext" || key === "extension") {
			const wanted = v.split(",").map((s) => s.trim().replace(/^\./, "")).filter(Boolean);
			if (wanted.length && !wanted.includes(ext)) return false;
		} else if (key === "type" || key === "has") {
			const wanted = v.split(",").map((s) => s.trim()).filter(Boolean);
			const ok = wanted.some((w) => {
				if (w === "folder" || w === "dir") return Boolean(item?.isDirectory);
				if (w === "file") return !item?.isDirectory;
				if (TYPE_EXTS[w]?.has(ext)) return true;
				if (mime.startsWith(`${w}/`)) return true;
				return false;
			});
			if (!ok) return false;
		} else if (key === "size") {
			const expr = parseSizeExpr(v);
			if (expr) {
				if (expr.op === ">" && !(size > expr.bytes)) return false;
				if (expr.op === ">=" && !(size >= expr.bytes)) return false;
				if (expr.op === "<" && !(size < expr.bytes)) return false;
				if (expr.op === "<=" && !(size <= expr.bytes)) return false;
				if (expr.op === "=" && Math.abs(size - expr.bytes) > 1024) return false;
			}
		} else if (key === "before") {
			const ms = parseDateMs(v);
			if (ms !== null && modMs && !(modMs < ms + 86400000)) return false;
		} else if (key === "after") {
			const ms = parseDateMs(v);
			if (ms !== null && !(modMs >= ms)) return false;
		} else if (key === "is") {
			if (v === "hidden" && !(item?.isHidden || item?.name?.startsWith("."))) return false;
			if ((v === "folder" || v === "dir") && !item?.isDirectory) return false;
			if (v === "file" && item?.isDirectory) return false;
			if (v === "tagged" && tags.length === 0) return false;
		} else if (key === "tag") {
			if (!tags.some((t) => String(t).toLowerCase() === v)) return false;
		} else if (key === "in" || key === "from") {
			if (!path.includes(v)) return false;
		} else if (!name.includes(`${key}:${v}`)) {
			return false;
		}
	}
	return true;
}

export function getSearchHistory() {
	if (typeof localStorage === "undefined") return [];
	try {
		const raw = JSON.parse(localStorage.getItem(HISTORY_KEY) || "[]");
		return Array.isArray(raw) ? raw.slice(0, 12) : [];
	} catch {
		return [];
	}
}

export function pushSearchHistory(q) {
	const clean = String(q || "").trim();
	if (!clean || typeof localStorage === "undefined") return [];
	const prev = getSearchHistory().filter((x) => x !== clean);
	const next = [clean, ...prev].slice(0, 12);
	try {
		localStorage.setItem(HISTORY_KEY, JSON.stringify(next));
	} catch {}
	return next;
}

export function clearSearchHistory() {
	if (typeof localStorage === "undefined") return [];
	try {
		localStorage.removeItem(HISTORY_KEY);
	} catch {}
	return [];
}
