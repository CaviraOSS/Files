const VIDEO_EXTENSIONS = new Set([
	"3g2",
	"3gp",
	"asf",
	"avi",
	"divx",
	"drc",
	"dv",
	"f4v",
	"flv",
	"m2ts",
	"m4v",
	"mkv",
	"mov",
	"mp4",
	"mpeg",
	"mpg",
	"mpv",
	"mts",
	"mxf",
	"ogv",
	"qt",
	"rm",
	"rmvb",
	"ts",
	"vob",
	"webm",
	"wmv",
	"wtv",
	"y4m",
]);

const PLAYLIST_EXTENSIONS = new Set(["m3u8", "m3u"]);
const SUBTITLE_EXTENSIONS = new Set(["srt", "vtt", "ass", "ssa", "sub", "sbv"]);

function getExt(item) {
	return (item?.extension || item?.name?.split(".").pop() || "").toLowerCase().replace(/^\./, "");
}

export function isVideoFile(item) {
	if (!item || item.isDirectory) return false;
	const mime = (item.mime || item.mimeType || "").toLowerCase();
	if (mime.startsWith("video/")) return true;
	if (mime) return false;
	return VIDEO_EXTENSIONS.has(getExt(item));
}

export function isPlaylistFile(item) {
	if (!item || item.isDirectory) return false;
	const mime = (item.mime || item.mimeType || "").toLowerCase();
	if (mime === "application/vnd.apple.mpegurl" || mime === "audio/x-mpegurl" || mime === "application/x-mpegurl") return true;
	return PLAYLIST_EXTENSIONS.has(getExt(item));
}

export function isSubtitleFile(item) {
	if (!item || item.isDirectory) return false;
	const mime = (item.mime || item.mimeType || "").toLowerCase();
	if (mime === "text/vtt") return true;
	return SUBTITLE_EXTENSIONS.has(getExt(item));
}

function escapeRegex(s) {
	return String(s || "").replace(/[.*+?^${}()|[\]\\]/g, "\\$&");
}

function stripExt(name = "") {
	const idx = name.lastIndexOf(".");
	return idx > 0 ? name.slice(0, idx) : name;
}

function cleanVideoStem(stem = "") {
	return stem
		.replace(/[\[\(].*?[\]\)]/g, " ")
		.replace(/\b(2160p|1080p|720p|480p|4k|uhd|hdr|10bit|8bit|x264|x265|h\.?264|h\.?265|hevc|av1|aac|ac3|dts|web-?dl|webrip|bluray|brrip|remux|proper|repack)\b/gi, " ")
		.replace(/[._-]+/g, " ")
		.replace(/\s+/g, " ")
		.trim()
		.toLowerCase();
}

function detectEpisodeToken(text = "") {
	const m = /(?:^|[\s._\-\[\(])(s\d{1,2}\s*e\d{1,3}|\d{1,2}x\d{1,3}|ep?\s?\d{1,3})(?:$|[\s._\-\]\)])/i.exec(text);
	return m ? m[1].replace(/\s+/g, "").toLowerCase() : "";
}

function detectSubLang(subStem, videoStem) {
	const stripped = subStem.replace(new RegExp(`^${escapeRegex(videoStem)}[._\\-\\s]*`, "i"), "");
	const m = /(?:^|[._\-\s])(en|eng|english|es|spa|spanish|fr|fre|fra|french|de|ger|deu|german|ja|jpn|japanese|ko|kor|korean|zh|chi|zho|chinese|pt|por|portuguese|ru|rus|russian|it|ita|italian|ar|ara|arabic|hi|hin|hindi|nl|dut|nld|dutch|sv|swe|swedish|pl|pol|polish|tr|tur|turkish|id|ind|indonesian|vi|vie|vietnamese|th|tha|thai|sdh|cc|forced)$/i.exec(stripped || subStem);
	return m ? m[1].toUpperCase() : "";
}

export function matchSubtitles(videoItem, dirItems = []) {
	const subs = (dirItems || []).filter(isSubtitleFile);
	if (!videoItem || !subs.length) return { matched: [], all: [] };

	const vStem = stripExt(videoItem.name || "");
	const vClean = cleanVideoStem(vStem);
	const vEp = detectEpisodeToken(vStem);
	const exactRe = new RegExp(`^${escapeRegex(vStem)}(?:[._\\-\\s]+[^/]+)?$`, "i");
	const words = vClean.split(" ").filter((w) => w.length >= 3);
	const wordRes = words.map((w) => new RegExp(`\\b${escapeRegex(w)}\\b`, "i"));

	const annotated = subs.map((sub) => {
		const sStem = stripExt(sub.name || "");
		const sClean = cleanVideoStem(sStem);
		const sEp = detectEpisodeToken(sStem);
		let score = 0;

		if (sStem.toLowerCase() === vStem.toLowerCase()) score = 100;
		else if (exactRe.test(sStem)) score = 90;
		else if (vEp && sEp && vEp === sEp) {
			const overlap = wordRes.filter((re) => re.test(sClean)).length;
			score = overlap > 0 ? 75 + Math.min(20, overlap * 5) : 60;
		} else if (vClean && sClean && (sClean.startsWith(vClean) || vClean.startsWith(sClean))) {
			score = 55;
		} else if (wordRes.length >= 2) {
			const overlap = wordRes.filter((re) => re.test(sClean)).length;
			const ratio = overlap / wordRes.length;
			if (ratio >= 0.6) score = Math.round(ratio * 50);
		}

		return {
			item: sub,
			score,
			matched: score >= 40,
			lang: detectSubLang(sStem, vStem),
		};
	});

	annotated.sort((a, b) => b.score - a.score || (a.item.name || "").localeCompare(b.item.name || ""));
	return {
		matched: annotated.filter((x) => x.matched),
		all: annotated,
	};
}

function assTimeToVtt(t = "") {
	const m = /^(\d+):(\d{1,2}):(\d{1,2})\.(\d{1,3})$/.exec(t.trim());
	if (!m) return null;
	const hh = m[1].padStart(2, "0");
	const mm = m[2].padStart(2, "0");
	const ss = m[3].padStart(2, "0");
	const ms = m[4].padEnd(3, "0").slice(0, 3);
	return `${hh}:${mm}:${ss}.${ms}`;
}

export function toWebVtt(rawText = "", ext = "") {
	const e = String(ext || "").toLowerCase().replace(/^\./, "");
	const clean = String(rawText || "").replace(/^\uFEFF/, "").replace(/\r\n/g, "\n").replace(/\r/g, "\n");
	if (e === "vtt") return clean.startsWith("WEBVTT") ? clean : `WEBVTT\n\n${clean}`;
	if (e === "ass" || e === "ssa") {
		const cues = [];
		for (const line of clean.split("\n")) {
			if (!line.startsWith("Dialogue:")) continue;
			const parts = line.slice(9).split(",");
			if (parts.length < 10) continue;
			const start = assTimeToVtt(parts[1]);
			const end = assTimeToVtt(parts[2]);
			if (!start || !end) continue;
			const body = parts
				.slice(9)
				.join(",")
				.replace(/\{[^}]*\}/g, "")
				.replace(/\\[Nn]/g, "\n")
				.replace(/\\h/g, " ")
				.trim();
			if (body) cues.push(`${start} --> ${end}\n${body}`);
		}
		return `WEBVTT\n\n${cues.join("\n\n")}\n`;
	}
	if (e === "sbv") {
		const out = clean.replace(/(\d+):(\d{2}):(\d{2})\.(\d{3}),(\d+):(\d{2}):(\d{2})\.(\d{3})/g, (_, h1, m1, s1, ms1, h2, m2, s2, ms2) => {
			return `${h1.padStart(2, "0")}:${m1}:${s1}.${ms1} --> ${h2.padStart(2, "0")}:${m2}:${s2}.${ms2}`;
		});
		return `WEBVTT\n\n${out}`;
	}
	const out = clean
		.replace(/(\d{2}:\d{2}:\d{2}),(\d{3})/g, "$1.$2")
		.replace(/(\d{2}:\d{2}),(\d{3})/g, "00:$1.$2");
	return `WEBVTT\n\n${out}`;
}

export function resolvePlaylistEntry(entry, baseDir = "/") {
	const trimmed = String(entry || "").trim();
	if (!trimmed) return "";
	if (/^(https?|files|asset|blob|data):/i.test(trimmed)) return trimmed;
	if (/^[a-zA-Z]:[\\/]/.test(trimmed) || trimmed.startsWith("/")) return trimmed;
	const base = String(baseDir || "/").replace(/[\\/]+$/, "");
	return `${base}/${trimmed.replace(/^\.\//, "")}`;
}

export function parseM3uPlaylist(rawText = "", baseDir = "/") {
	const lines = String(rawText || "").replace(/^\uFEFF/, "").split(/\r?\n/);
	const entries = [];
	let pendingTitle = "";
	let pendingDuration = null;
	let pendingMeta = "";
	let isHls = false;

	for (const raw of lines) {
		const line = raw.trim();
		if (!line) continue;
		if (line.startsWith("#EXT-X-TARGETDURATION") || line.startsWith("#EXT-X-MEDIA-SEQUENCE") || line.startsWith("#EXT-X-STREAM-INF")) {
			isHls = true;
		}
		if (line.startsWith("#EXTINF:")) {
			const rest = line.slice(8);
			const comma = rest.indexOf(",");
			const durRaw = comma >= 0 ? rest.slice(0, comma) : rest;
			const dur = Number.parseFloat(durRaw);
			pendingDuration = Number.isFinite(dur) && dur >= 0 ? dur : null;
			pendingTitle = comma >= 0 ? rest.slice(comma + 1).trim() : "";
			continue;
		}
		if (line.startsWith("#EXT-X-STREAM-INF:")) {
			const res = /RESOLUTION=(\d+x\d+)/i.exec(line)?.[1] || "";
			const bw = /BANDWIDTH=(\d+)/i.exec(line)?.[1];
			pendingMeta = [res, bw ? `${Math.round(Number(bw) / 1000)} kbps` : ""].filter(Boolean).join(" · ");
			continue;
		}
		if (line.startsWith("#")) continue;

		const resolved = resolvePlaylistEntry(line, baseDir);
		const fallbackName = line.split(/[\\/]/).filter(Boolean).at(-1)?.split("?")[0] || line;
		entries.push({
			raw: line,
			src: resolved,
			isRemote: /^https?:/i.test(resolved),
			title: pendingTitle || pendingMeta || fallbackName,
			meta: pendingMeta || "",
			duration: pendingDuration,
		});
		pendingTitle = "";
		pendingDuration = null;
		pendingMeta = "";
	}

	const isSegmentStream = isHls && entries.some((e) => /\.(ts|m4s|aac|mp4)(\?|$)/i.test(e.raw));
	return { isHls, isSegmentStream, entries };
}
