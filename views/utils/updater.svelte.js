import { isTauri, tauriInvoke } from "#lib/utils/api.js";
import { appConfig } from "#lib/utils/config.svelte.js";

const REPO = "CaviraOSS/Files";
const API = `https://api.github.com/repos/${REPO}`;
const WEB = `https://github.com/${REPO}`;
const COMMIT_KEY = "files:update.lastCommit";
const FALLBACK_VERSION = "0.2.0";

function decodeXml(str) {
	return String(str || "")
		.replace(/&lt;/g, "<")
		.replace(/&gt;/g, ">")
		.replace(/&quot;/g, '"')
		.replace(/&#39;|&apos;/g, "'")
		.replace(/&amp;/g, "&");
}

function xmlTag(block, tag) {
	const m = new RegExp(`<${tag}[^>]*>([\\s\\S]*?)</${tag}>`, "i").exec(block);
	return m ? decodeXml(m[1].trim()) : "";
}

function parseAtomEntry(xml) {
	const m = /<entry[\s\S]*?<\/entry>/i.exec(xml);
	if (!m) return null;
	const entry = m[0];
	const linkM = /<link[^>]*href="([^"]+)"/i.exec(entry);
	return {
		id: xmlTag(entry, "id"),
		title: xmlTag(entry, "title"),
		updated: xmlTag(entry, "updated"),
		author: xmlTag(entry, "name"),
		href: linkM ? decodeXml(linkM[1]) : "",
	};
}

function buildExpectedAsset(tag, platform) {
	if (!tag) return null;
	if (platform === "windows") {
		const name = `files-x86_64-${tag}.exe`;
		return { name, url: `${WEB}/releases/download/${tag}/${name}`, size: 0 };
	}
	const name = `files-x86_64-${tag}.zst`;
	return { name, url: `${WEB}/releases/download/${tag}/${name}`, size: 0 };
}

function parseChecksumFor(body, fileName) {
	if (!body || !fileName) return "";
	const esc = fileName.replace(/[.*+?^${}()|[\]\\]/g, "\\$&");
	const m = new RegExp(`([0-9a-f]{64})\\s+${esc}`, "i").exec(body);
	return m ? m[1].toLowerCase() : "";
}

function normalizeVer(raw) {
	return String(raw || "").trim().replace(/^v/i, "").split("-")[0];
}

function compareVersions(a, b) {
	const pa = normalizeVer(a).split(".").map((n) => parseInt(n, 10) || 0);
	const pb = normalizeVer(b).split(".").map((n) => parseInt(n, 10) || 0);
	const len = Math.max(pa.length, pb.length, 3);
	for (let i = 0; i < len; i++) {
		const da = pa[i] || 0;
		const db = pb[i] || 0;
		if (da !== db) return da > db ? 1 : -1;
	}
	return 0;
}

function detectPlatform() {
	const ua = typeof navigator !== "undefined" ? (navigator.userAgent || "").toLowerCase() : "";
	if (ua.includes("win")) return "windows";
	if (ua.includes("mac")) return "macos";
	return "linux";
}

function pickReleaseAsset(assets, platform) {
	const list = Array.isArray(assets) ? assets : [];
	if (platform === "windows") {
		return list.find((a) => /\.exe$/i.test(a.name)) || null;
	}
	if (platform === "linux") {
		return list.find((a) => /\.zst$/i.test(a.name)) || list.find((a) => /\.appimage$/i.test(a.name)) || null;
	}
	return list[0] || null;
}

function pickArtifact(artifacts, platform) {
	const list = Array.isArray(artifacts) ? artifacts : [];
	if (platform === "windows") {
		return list.find((a) => /windows/i.test(a.name)) || null;
	}
	return list.find((a) => /linux/i.test(a.name)) || null;
}

function readStoredCommit() {
	try {
		return localStorage.getItem(COMMIT_KEY) || "";
	} catch {
		return "";
	}
}

class UpdaterStore {
	currentVersion = $state(FALLBACK_VERSION);
	currentCommit = $state("");
	shortCommit = $derived(this.currentCommit ? this.currentCommit.slice(0, 7) : "");
	systemInstalled = $state(true);
	installPath = $state("/usr/bin/files");
	installOs = $state("linux");
	checking = $state(false);
	installing = $state(false);
	needsRestart = $state(false);
	error = $state("");
	checkedAt = $state(0);
	available = $state(false);
	channel = $state("releases");
	latest = $state(null);
	promptDismissed = $state(false);
	logs = $state([]);

	log(msg, level = "info") {
		const time = new Date().toLocaleTimeString([], { hour12: false, hour: "2-digit", minute: "2-digit", second: "2-digit" });
		this.logs = [...this.logs.slice(-49), { id: `${Date.now()}-${Math.random().toString(36).slice(2, 6)}`, time, level, msg }];
	}

	async fetchRaw(url, label) {
		this.log(`Requesting ${label}...`);
		if (isTauri) {
			const res = await tauriInvoke("updater_fetch", { url });
			const status = Number(res?.status || 0);
			const body = String(res?.body || "");
			this.log(`${label} → HTTP ${status}`, status >= 200 && status < 300 ? "info" : "error");
			return { ok: status >= 200 && status < 300, status, text: async () => body, json: async () => JSON.parse(body || "{}") };
		}
		const ctrl = new AbortController();
		const timer = setTimeout(() => ctrl.abort(), 12000);
		try {
			const res = await fetch(url, { headers: { Accept: "application/vnd.github+json" }, signal: ctrl.signal });
			this.log(`${label} → HTTP ${res.status}`, res.ok ? "info" : "error");
			return res;
		} catch (err) {
			if (err?.name === "AbortError") throw new Error(`${label} timed out after 12s`);
			throw err;
		} finally {
			clearTimeout(timer);
		}
	}

	async fetchJson(url, _headers, label) {
		return this.fetchRaw(url, label);
	}

	async loadVersion() {
		if (!isTauri) {
			this.currentCommit = readStoredCommit();
			return this.currentVersion;
		}
		try {
			const [v, c, inst] = await Promise.all([
				tauriInvoke("app_version").catch(() => ""),
				tauriInvoke("app_commit").catch(() => ""),
				tauriInvoke("app_install_status").catch(() => null),
			]);
			if (typeof v === "string" && v.trim()) this.currentVersion = v.trim();
			const built = typeof c === "string" ? c.trim() : "";
			this.currentCommit = built || readStoredCommit();
			if (inst && typeof inst === "object") {
				this.systemInstalled = Boolean(inst.installed);
				if (typeof inst.path === "string" && inst.path) this.installPath = inst.path;
				if (typeof inst.os === "string" && inst.os) this.installOs = inst.os;
			}
		} catch {}
		return this.currentVersion;
	}

	async openUrl(url) {
		if (!url) return;
		if (isTauri) {
			await tauriInvoke("open_url", { url });
		} else {
			window.open(url, "_blank", "noopener");
		}
	}

	async restart() {
		if (!isTauri) {
			window.location.reload();
			return;
		}
		await tauriInvoke("restart_app");
	}

	async check(overrideChannel = null) {
		if (this.checking) return;
		const chan = overrideChannel || appConfig.values.general?.updateChannel || "releases";
		this.channel = chan;
		this.checking = true;
		this.error = "";
		this.available = false;
		this.latest = null;
		this.promptDismissed = false;
		this.logs = [];
		this.log(`Starting update check (${chan} channel)`);
		try {
			const ver = await this.loadVersion();
			const platform = detectPlatform();
			this.log(`Installed v${ver} on ${platform}`);
			const headers = { Accept: "application/vnd.github+json" };

			if (chan === "releases") {
				let res = await this.fetchJson(`${API}/releases/latest`, headers, "GitHub latest release");
				if (res.status === 403 || res.status === 429 || res.status === 0) {
					this.log("API rate-limited/blocked; switching to public releases Atom feed");
					const atomRes = await this.fetchRaw(`${WEB}/releases.atom`, "GitHub releases feed");
					if (!atomRes.ok) throw new Error(`Releases feed returned HTTP ${atomRes.status}`);
					const entry = parseAtomEntry(await atomRes.text());
					const tagMatch = entry?.href?.match(/\/releases\/tag\/([^/?#]+)/);
					const tag = tagMatch ? decodeURIComponent(tagMatch[1]) : (entry?.title || "").trim();
					if (!tag) throw new Error("No published releases found yet.");
					const asset = buildExpectedAsset(tag, platform);
					const newer = compareVersions(tag, this.currentVersion) > 0;
					this.log(`Latest release (feed): ${tag} (${newer ? "update available" : "up to date"})`);
					this.available = newer;
					this.latest = {
						channel: "releases",
						version: tag,
						title: entry?.title || tag,
						url: entry?.href || `${WEB}/releases/tag/${tag}`,
						publishedAt: entry?.updated || "",
						body: "",
						asset,
						assets: asset ? [asset] : [],
					};
				} else if (!res.ok) {
					if (res.status === 404) throw new Error("No published releases found yet.");
					throw new Error(`GitHub returned ${res.status}`);
				} else {
					const rel = await res.json();
					const tag = String(rel.tag_name || "").trim();
					const asset = pickReleaseAsset(rel.assets, platform);
					const newer = Boolean(tag) && compareVersions(tag, this.currentVersion) > 0;
					this.log(`Latest release: ${tag || "none"} (${newer ? "update available" : "up to date"})`);
					if (asset) this.log(`Matched package: ${asset.name}`);
					else this.log(`No matching asset found for ${platform}`, "error");
					this.available = newer;
					this.latest = {
						channel: "releases",
						version: tag || "unknown",
						title: rel.name || tag,
						url: rel.html_url || `${WEB}/releases/latest`,
						publishedAt: rel.published_at || "",
						body: rel.body || "",
						asset: asset ? { name: asset.name, url: asset.browser_download_url, size: asset.size || 0 } : null,
						assets: (rel.assets || []).map((a) => ({ name: a.name, url: a.browser_download_url, size: a.size || 0 })),
					};
				}
			} else {
				const cRes = await this.fetchJson(`${API}/commits/main`, headers, "Latest commit on main");
				let sha = "";
				let message = "";
				let author = "";
				let publishedAt = "";
				let commitUrl = `${WEB}/commits/main`;
				let usedFeed = false;

				if (cRes.status === 403 || cRes.status === 429 || cRes.status === 0) {
					usedFeed = true;
					this.log("API rate-limited/blocked; switching to public commits Atom feed");
					const atomRes = await this.fetchRaw(`${WEB}/commits/main.atom`, "GitHub commits feed");
					if (!atomRes.ok) throw new Error(`Commits feed returned HTTP ${atomRes.status}`);
					const entry = parseAtomEntry(await atomRes.text());
					const shaMatch = (entry?.id || "").match(/([0-9a-f]{40})/i) || (entry?.href || "").match(/\/commit\/([0-9a-f]{7,40})/i);
					sha = shaMatch ? shaMatch[1] : "";
					message = entry?.title || "";
					author = entry?.author || "";
					publishedAt = entry?.updated || "";
					commitUrl = entry?.href || commitUrl;
				} else if (!cRes.ok) {
					throw new Error(`GitHub commits returned ${cRes.status}`);
				} else {
					const commit = await cRes.json();
					sha = String(commit.sha || "");
					message = String(commit.commit?.message || "").split(/\r?\n/)[0];
					author = commit.commit?.author?.name || commit.author?.login || "";
					publishedAt = commit.commit?.author?.date || "";
					commitUrl = commit.html_url || commitUrl;
				}

				const shortSha = sha.slice(0, 7);
				const installedSha = (this.currentCommit || readStoredCommit()).toLowerCase();
				const sameCommit = Boolean(sha && installedSha) && (sha.toLowerCase() === installedSha || sha.toLowerCase().startsWith(installedSha) || installedSha.startsWith(sha.toLowerCase()));
				const isNewer = Boolean(sha) && !sameCommit;
				this.log(`Latest commit${usedFeed ? " (feed)" : ""}: ${shortSha || "unknown"}${installedSha ? ` vs installed ${installedSha.slice(0, 7)}` : ""} (${isNewer ? "update available" : "up to date"})`);

				let run = null;
				let artifact = null;
				let artifacts = [];
				if (!usedFeed) {
					try {
						const rRes = await this.fetchJson(`${API}/actions/runs?head_sha=${encodeURIComponent(sha)}&per_page=10`, headers, "GitHub Actions runs");
						if (rRes.ok) {
							const rJson = await rRes.json();
							const runs = Array.isArray(rJson.workflow_runs) ? rJson.workflow_runs : [];
							run = runs.find((r) => /release/i.test(r.name || "")) || runs[0] || null;
							if (run) {
								this.log(`Workflow: ${run.name} (${run.conclusion || run.status})`);
								if (run.artifacts_url) {
									const aRes = await this.fetchJson(run.artifacts_url, headers, "Workflow artifacts");
									if (aRes.ok) {
										const aJson = await aRes.json();
										artifacts = (aJson.artifacts || []).map((a) => ({
											id: a.id,
											name: a.name,
											size: a.size_in_bytes || 0,
											expired: Boolean(a.expired),
											downloadUrl: a.archive_download_url || "",
										}));
										artifact = pickArtifact(artifacts, platform);
										this.log(`Found ${artifacts.length} artifact(s)${artifact ? `, matched ${artifact.name}` : ""}`);
									}
								}
							} else {
								this.log("No Actions run found for this commit yet");
							}
						}
					} catch (err) {
						this.log(`Actions lookup failed: ${err?.message || err}`, "error");
					}
				} else {
					run = { id: 0, name: "Actions (main)", status: "open in browser", conclusion: "", url: `${WEB}/actions?query=branch%3Amain` };
				}

				this.available = isNewer;
				this.latest = {
					channel: "commits",
					sha,
					shortSha,
					message,
					author,
					publishedAt,
					url: commitUrl,
					run: run
						? {
								id: run.id,
								name: run.name || "Release",
								status: run.status || "",
								conclusion: run.conclusion || "",
								url: run.html_url || run.url || "",
							}
						: null,
					artifact,
					artifacts,
				};
			}
			this.log("Check complete");
		} catch (err) {
			const msg = err?.message || "Failed to check for updates";
			this.error = msg;
			this.log(msg, "error");
		} finally {
			this.checkedAt = Date.now();
			this.checking = false;
		}
	}

	async install(asset = null) {
		if (this.installing || !this.latest) return null;
		this.installing = true;
		this.error = "";
		try {
			const platform = detectPlatform();
			const chosen =
				asset ||
				this.latest.asset ||
				(this.latest.channel === "commits"
					? {
							name: platform === "windows" ? "files-x86_64-nightly.exe" : "files-x86_64-nightly.zst",
							url: `${WEB}/releases/download/nightly/${platform === "windows" ? "files-x86_64-nightly.exe" : "files-x86_64-nightly.zst"}`,
							size: 0,
						}
					: null);
			if (!chosen?.url) {
				window.open(this.latest.url, "_blank", "noopener");
				return { openedBrowser: true, url: this.latest.url };
			}
			const expectedHash = parseChecksumFor(this.latest.body, chosen.name);
			this.log(`Checking/downloading ${chosen.name}...`);
			if (!isTauri) {
				window.open(chosen.url, "_blank", "noopener");
				return { openedBrowser: true, url: chosen.url };
			}
			const res = await tauriInvoke("install_update", {
				url: chosen.url,
				fileName: chosen.name,
				expectedSize: chosen.size || null,
				expectedHash: expectedHash || null,
			});
			if (res?.reused) this.log(`Existing ${chosen.name} matched; skipped download`);
			else this.log(`Downloaded ${chosen.name} to ${res?.path || chosen.name}`);
			if (res?.installed) {
				this.systemInstalled = true;
				this.needsRestart = true;
				this.available = false;
				this.log("Extracted and updated files in /usr");
			}
			if (this.latest.channel === "commits" && this.latest.sha) {
				this.markCommitInstalled(this.latest.sha);
			}
			return res;
		} catch (err) {
			const msg = err?.message || "Failed to download update";
			this.error = msg;
			this.log(msg, "error");
			throw err;
		} finally {
			this.installing = false;
		}
	}

	markCommitInstalled(sha) {
		if (!sha) return;
		this.currentCommit = sha;
		try {
			localStorage.setItem(COMMIT_KEY, sha);
		} catch {}
		if (this.latest?.sha === sha) this.available = false;
	}
}

export const updater = new UpdaterStore();
