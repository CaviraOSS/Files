const LANG_BY_EXT = {
	js: "js", mjs: "js", cjs: "js", jsx: "js",
	ts: "js", mts: "js", cts: "js", tsx: "js",
	svelte: "markup", html: "markup", htm: "markup", xml: "markup", svg: "markup",
	css: "css", scss: "css", less: "css",
	rs: "rust",
	py: "python", pyw: "python",
	json: "json", jsonc: "json",
	toml: "config", ini: "config", conf: "config", env: "config", cfg: "config",
	yaml: "config", yml: "config",
	sh: "bash", bash: "bash", zsh: "bash", fish: "bash",
	c: "c", h: "c", cpp: "c", hpp: "c", cc: "c", java: "c", go: "c", kt: "c", cs: "c",
	sql: "sql",
	md: "md", markdown: "md",
};

const KEYWORDS = {
	js: "async await break case catch class const continue debugger default delete do else enum export extends false finally for from function get if import in instanceof let new null of return set static super switch this throw true try typeof undefined var void while with yield",
	rust: "as async await break const continue crate dyn else enum extern false fn for if impl in let loop match mod move mut pub ref return self Self static struct super trait true type unsafe use where while",
	python: "False None True and as assert async await break class continue def del elif else except finally for from global if import in is lambda nonlocal not or pass raise return try while with yield",
	bash: "if then else elif fi for while do done case esac in function return export local unset echo cd exit source",
	c: "auto bool break case char const continue default do double else enum extern false float for func go goto if int interface long map namespace new null package private protected public return short sizeof static struct switch template this true type typedef unsigned using var void while",
	sql: "SELECT FROM WHERE AND OR NOT INSERT INTO VALUES UPDATE SET DELETE CREATE TABLE DROP ALTER JOIN LEFT RIGHT INNER OUTER ON GROUP BY ORDER ASC DESC LIMIT AS DISTINCT NULL TRUE FALSE",
};

export const SYNTAX_THEMES = [
	{
		id: "default",
		label: "Default",
		colors: { com: "#71717a", str: "#6ee7b7", val: "#6ee7b7", kw: "#7dd3fc", bool: "#fcd34d", num: "#fcd34d", tag: "#7dd3fc", sec: "#7dd3fc", key: "#f4f4f5", attr: "#fde68a" },
	},
	{
		id: "catppuccin",
		label: "Catppuccin",
		colors: { com: "#6c7086", str: "#a6e3a1", val: "#a6e3a1", kw: "#cba6f7", bool: "#fab387", num: "#fab387", tag: "#89b4fa", sec: "#cba6f7", key: "#cdd6f4", attr: "#f9e2af" },
	},
	{
		id: "tokyo-night",
		label: "Tokyo Night",
		colors: { com: "#565f89", str: "#9ece6a", val: "#9ece6a", kw: "#bb9af7", bool: "#ff9e64", num: "#ff9e64", tag: "#7aa2f7", sec: "#7aa2f7", key: "#c0caf5", attr: "#e0af68" },
	},
	{
		id: "gruvbox",
		label: "Gruvbox",
		colors: { com: "#928374", str: "#b8bb26", val: "#b8bb26", kw: "#fb4934", bool: "#d3869b", num: "#d3869b", tag: "#83a598", sec: "#fabd2f", key: "#ebdbb2", attr: "#fe8019" },
	},
	{
		id: "nord",
		label: "Nord",
		colors: { com: "#616e88", str: "#a3be8c", val: "#a3be8c", kw: "#81a1c1", bool: "#b48ead", num: "#b48ead", tag: "#88c0d0", sec: "#88c0d0", key: "#eceff4", attr: "#ebcb8b" },
	},
	{
		id: "monokai",
		label: "Monokai",
		colors: { com: "#75715e", str: "#e6db74", val: "#e6db74", kw: "#f92672", bool: "#ae81ff", num: "#ae81ff", tag: "#66d9ef", sec: "#a6e22e", key: "#f8f8f2", attr: "#a6e22e" },
	},
	{
		id: "minimal",
		label: "Minimal",
		colors: { com: "#52525b", str: "#a1a1aa", val: "#a1a1aa", kw: "#ffffff", bool: "#d4d4d8", num: "#d4d4d8", tag: "#e4e4e7", sec: "#e4e4e7", key: "#f4f4f5", attr: "#d4d4d8" },
	},
];

export const SYNTAX_SAMPLE = `// Cavira Files preview
export async function greet(name) {
  const count = 3;
  return { ok: true, msg: \`Hello, \${name}!\`, count };
}`;

export function getSyntaxTheme(id) {
	return SYNTAX_THEMES.find((t) => t.id === id) || SYNTAX_THEMES[0];
}

export function readSavedSyntaxTheme() {
	if (typeof localStorage === "undefined") return "default";
	try {
		return localStorage.getItem("files:syntaxTheme") || "default";
	} catch {
		return "default";
	}
}

export function saveSyntaxTheme(id) {
	if (typeof localStorage === "undefined") return;
	try {
		localStorage.setItem("files:syntaxTheme", id);
	} catch {}
}

function escapeHtml(s) {
	return s.replace(/&/g, "&amp;").replace(/</g, "&lt;").replace(/>/g, "&gt;");
}

export function detectLanguage(ext = "") {
	return LANG_BY_EXT[String(ext || "").toLowerCase().replace(/^\./, "")] || "plain";
}

function buildTokenRegex(lang) {
	if (lang === "json") {
		return /(?<str>"(?:\\.|[^"\\])*")(?=\s*:)|(?<val>"(?:\\.|[^"\\])*")|(?<num>-?\b\d+(?:\.\d+)?(?:[eE][+-]?\d+)?\b)|(?<bool>\b(?:true|false|null)\b)/g;
	}
	if (lang === "config") {
		return /(?<com>#.*$)|(?<sec>^\s*\[[^\]]+\])|(?<str>"(?:\\.|[^"\\])*"|'(?:\\.|[^'\\])*')|(?<key>^\s*[\w.-]+(?=\s*[:=]))|(?<bool>\b(?:true|false|yes|no|null)\b)|(?<num>\b\d+(?:\.\d+)?\b)/gm;
	}
	if (lang === "markup") {
		return /(?<com><!--[\s\S]*?-->)|(?<tag><\/?[\w:-]+|\/?>)|(?<str>"(?:\\.|[^"\\])*"|'(?:\\.|[^'\\])*')|(?<attr>\b[\w:-]+(?==))/g;
	}
	if (lang === "css") {
		return /(?<com>\/\*[\s\S]*?\*\/)|(?<str>"(?:\\.|[^"\\])*"|'(?:\\.|[^'\\])*')|(?<key>[\w-]+(?=\s*:))|(?<num>-?\d+(?:\.\d+)?(?:px|em|rem|%|vh|vw|s|ms|deg)?\b|#[0-9a-fA-F]{3,8}\b)/g;
	}
	if (lang === "md") {
		return /(?<tag>^#{1,6}\s+.*$)|(?<str>`[^`]+`)|(?<key>\*\*[^*]+\*\*)|(?<com>^\s*[-*]\s)/gm;
	}
	if (lang === "python" || lang === "bash") {
		const kw = KEYWORDS[lang].split(" ").join("|");
		return new RegExp(`(?<com>#.*$)|(?<str>"(?:\\\\.|[^"\\\\])*"|'(?:\\\\.|[^'\\\\])*')|(?<kw>\\b(?:${kw})\\b)|(?<num>\\b\\d+(?:\\.\\d+)?\\b)`, "gm");
	}
	if (lang === "sql") {
		const kw = KEYWORDS.sql.split(" ").join("|");
		return new RegExp(`(?<com>--.*$)|(?<str>'(?:''|[^'])*')|(?<kw>\\b(?:${kw})\\b)|(?<num>\\b\\d+(?:\\.\\d+)?\\b)`, "gim");
	}
	const kwList = KEYWORDS[lang];
	if (!kwList) return null;
	const kw = kwList.split(" ").join("|");
	return new RegExp(
		`(?<com>\\/\\/.*$|\\/\\*[\\s\\S]*?\\*\\/)|(?<str>"(?:\\\\.|[^"\\\\])*"|'(?:\\\\.|[^'\\\\])*'|\`(?:\\\\.|[^\`\\\\])*\`)|(?<kw>\\b(?:${kw})\\b)|(?<num>\\b(?:0x[0-9a-fA-F]+|\\d+(?:\\.\\d+)?)\\b)`,
		"gm",
	);
}

export function highlightCode(text, ext = "", themeId = null) {
	const lang = detectLanguage(ext);
	const re = buildTokenRegex(lang);
	if (!re) return escapeHtml(text);
	const palette = getSyntaxTheme(themeId || readSavedSyntaxTheme()).colors;
	let out = "";
	let last = 0;
	for (const m of text.matchAll(re)) {
		const idx = m.index ?? 0;
		if (idx > last) out += escapeHtml(text.slice(last, idx));
		const g = m.groups || {};
		const kind = Object.keys(g).find((k) => g[k] !== undefined);
		const color = kind ? palette[kind] : null;
		const ital = kind === "com" ? ";font-style:italic" : "";
		out += color ? `<span style="color:${color}${ital}">${escapeHtml(m[0])}</span>` : escapeHtml(m[0]);
		last = idx + m[0].length;
	}
	if (last < text.length) out += escapeHtml(text.slice(last));
	return out;
}
