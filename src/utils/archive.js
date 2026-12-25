import fs from "node:fs/promises";
import { createReadStream, createWriteStream } from "node:fs";
import path from "node:path";
import { Readable } from "node:stream";
import { createGunzip } from "node:zlib";
import { pipeline } from "node:stream/promises";
import { execFile } from "node:child_process";
import { promisify } from "node:util";

const exec = promisify(execFile);
const BUF = { maxBuffer: 64 * 1024 * 1024 };
const WIN = process.platform === "win32";
const ZIP_ASM = "Add-Type -AssemblyName System.IO.Compression.FileSystem;";
const ARCHIVE_SUFFIXES = [".tar.gz", ".tgz", ".tar.xz", ".txz", ".tar.bz2", ".tbz2", ".tar", ".gz", ".gzip", ".iso", ".zip", ".apk", ".jar", ".7z", ".rar"];
const BSDTAR_KINDS = new Set(["tar-xz", "tar-bz2", "7z", "rar"]);

export function isZipPath(file) {
	return path.extname(file).toLowerCase() === ".zip";
}

export function isArchivePath(file) {
	const lower = String(file).toLowerCase();
	return ARCHIVE_SUFFIXES.some((suffix) => lower.endsWith(suffix));
}

export function validateArchiveEntries(entries) {
	for (const e of entries) {
		const norm = e.replace(/\\/g, "/");
		if (!norm || e.includes("\0") || norm.startsWith("/") || /^[a-z]:/i.test(norm) || norm.split("/").includes("..")) {
			throw new Error(`Unsafe path in archive: ${e}`);
		}
	}
}

export async function listZipEntries(file) {
	let out;
	if (!WIN) {
		const { stdout: info } = await exec("zipinfo", ["-l", file], BUF);
		if (info.split(/\r?\n/).some((line) => /^l[rwxStTs-]{9}\s/.test(line))) {
			throw new Error("Archives containing symbolic links cannot be extracted");
		}
		({ stdout: out } = await exec("unzip", ["-Z1", file], BUF));
	} else {
		const script = `${ZIP_ASM} $a = [IO.Compression.ZipFile]::OpenRead('${esc(file)}'); try { $a.Entries | ForEach-Object { if (($_.ExternalAttributes -shr 16 -band 0xF000) -eq 0xA000) { throw 'Archives containing symbolic links cannot be extracted' }; $_.FullName } } finally { $a.Dispose() }`;
		({ stdout: out } = await ps(script));
	}
	const entries = out.split(/\r?\n/).filter(Boolean);
	validateArchiveEntries(entries);
	return entries;
}

export async function getZipEntrySizes(file) {
	if (!WIN) {
		const { stdout } = await exec("unzip", ["-l", file], BUF);
		const sizes = new Map();
		for (const line of stdout.split(/\r?\n/)) {
			const m = /^\s*(\d+)\s+\d{4}-\d{2}-\d{2}\s+\d{2}:\d{2}\s{2,}(.*)$/.exec(line);
			if (m) sizes.set(m[2], Number(m[1]));
		}
		return sizes;
	}
	const script = `${ZIP_ASM} $a = [IO.Compression.ZipFile]::OpenRead('${esc(file)}'); try { @($a.Entries | ForEach-Object { @{ Name = $_.FullName; Size = $_.Length } }) | ConvertTo-Json -Compress } finally { $a.Dispose() }`;
	const { stdout } = await ps(script);
	const rows = JSON.parse(stdout || "[]");
	return new Map((Array.isArray(rows) ? rows : [rows]).map((r) => [r.Name, Number(r.Size)]));
}

export async function listArchiveEntries(file) {
	const kind = archiveKind(file);
	if (kind === "zip" || kind === "apk" || kind === "jar") return listZipEntries(file);
	if (BSDTAR_KINDS.has(kind)) return (await readBsdtarArchive(file)).entries;
	if (kind === "tar" || kind === "tar-gzip") return (await readTarArchive(file)).entries;
	if (kind === "gzip") return [gzipEntryName(file)];
	return [...(await readIsoArchive(file)).entries.keys()];
}

export async function getArchiveEntrySizes(file) {
	const kind = archiveKind(file);
	if (kind === "zip" || kind === "apk" || kind === "jar") return getZipEntrySizes(file);
	if (BSDTAR_KINDS.has(kind)) return (await readBsdtarArchive(file)).sizes;
	if (kind === "tar" || kind === "tar-gzip") return (await readTarArchive(file)).sizes;
	if (kind === "gzip") return new Map([[gzipEntryName(file), await getGzipSize(file)]]);
	return new Map([...(await readIsoArchive(file)).entries].map(([name, entry]) => [name, entry.size]));
}

export function parseArchivePath(val) {
	const suffix = ARCHIVE_SUFFIXES.map((item) => item.replace(/\./g, "\\.")).join("|");
	const m = new RegExp(`^(.*?(?:${suffix}))!(?:/(.*))?$`, "i").exec(val);
	return m ? { archivePath: m[1], entryPath: (m[2] || "").replace(/\\/g, "/").replace(/^\/+|\/+$/g, "") } : null;
}

export async function extractArchiveEntries(file, entries, dest, signal) {
	const kind = archiveKind(file);
	if (kind === "zip" || kind === "apk" || kind === "jar") return extractZipEntries(file, entries, dest, signal);
	if (BSDTAR_KINDS.has(kind)) return extractBsdtarEntries(file, entries, dest, signal);
	if (kind === "tar" || kind === "tar-gzip") {
		const result = await readTarArchive(file, { entries, dest, signal });
		if (entries != null && !result.selected) throw new Error("No matching archive entries were found");
		return result.extracted;
	}
	if (kind === "gzip") {
		const name = gzipEntryName(file);
		if (entries != null && !entries.some((entry) => normalizeEntry(entry) === name)) {
			throw new Error("No matching archive entries were found");
		}
		const target = await safeTarget(dest, name);
		await pipeline(
			createReadStream(file, { signal }),
			createGunzip(),
			createWriteStream(target, { flags: "w" }),
			{ signal },
		);
		return [name];
	}
	return extractIsoEntries(file, entries, dest, signal);
}

export async function extractZipEntries(file, entries, dest, signal) {
	const all = await listZipEntries(file);
	const list = entries != null
		? all.filter((e) => {
			const normEntry = normalizeEntry(e);
			return entries.some((req) => {
				const norm = normalizeEntry(req);
				return normEntry === norm || normEntry.startsWith(`${norm}/`);
			});
		})
		: all;
	if (entries != null && !list.length) throw new Error("No matching archive entries were found");

	if (WIN) {
		const b64 = Buffer.from(JSON.stringify(list)).toString("base64");
		const script = `${ZIP_ASM} $a = [IO.Compression.ZipFile]::OpenRead('${esc(file)}'); $d = [IO.Path]::GetFullPath('${esc(dest)}').TrimEnd([IO.Path]::DirectorySeparatorChar); $p = $d + [IO.Path]::DirectorySeparatorChar; $list = [Text.Encoding]::UTF8.GetString([Convert]::FromBase64String('${b64}')) | ConvertFrom-Json; try { foreach ($n in $list) { $e = $a.GetEntry($n); if ($null -eq $e) { continue }; $t = [IO.Path]::GetFullPath([IO.Path]::Combine($d, $n.Replace('/', [IO.Path]::DirectorySeparatorChar))); if (!$t.StartsWith($p, [StringComparison]::OrdinalIgnoreCase)) { throw 'Unsafe path in archive' }; if ($n.EndsWith('/')) { [IO.Directory]::CreateDirectory($t) | Out-Null; continue }; [IO.Directory]::CreateDirectory([IO.Path]::GetDirectoryName($t)) | Out-Null; $in = $e.Open(); try { $out = [IO.File]::Create($t); try { $in.CopyTo($out) } finally { $out.Dispose() } } finally { $in.Dispose() } } } finally { $a.Dispose() }`;
		await ps(script);
		return list;
	}

	const selected = entries != null ? list.map((e) => e.replace(/([*?[\]\\])/g, "\\$1")) : [];
	await exec("unzip", ["-o", "-q", "-d", dest, file, ...selected], { ...BUF, signal });
	return list;
}

function archiveKind(file) {
	const lower = String(file).toLowerCase();
	if (lower.endsWith(".zip")) return "zip";
	if (lower.endsWith(".iso")) return "iso";
	if (lower.endsWith(".tar.gz") || lower.endsWith(".tgz")) return "tar-gzip";
	if (lower.endsWith(".tar.xz") || lower.endsWith(".txz")) return "tar-xz";
	if (lower.endsWith(".tar.bz2") || lower.endsWith(".tbz2")) return "tar-bz2";
	if (lower.endsWith(".tar")) return "tar";
	if (lower.endsWith(".gz") || lower.endsWith(".gzip")) return "gzip";
	if (lower.endsWith(".apk")) return "apk";
	if (lower.endsWith(".jar")) return "jar";
	if (lower.endsWith(".7z")) return "7z";
	if (lower.endsWith(".rar")) return "rar";
	throw new Error(`Unsupported archive format: ${path.basename(file)}`);
}

async function readBsdtarArchive(file, signal) {
	const { stdout } = await exec("bsdtar", ["-tvf", file], { ...BUF, signal });
	const entries = [];
	const raw = [];
	const sizes = new Map();
	for (const line of stdout.split(/\r?\n/)) {
		if (!line.trim()) continue;
		if (/^[lhbcsp]/.test(line)) throw new Error("Archives containing links or special files cannot be opened");
		const m = /^\S+\s+\d+\s+\S+\s+\S+\s+(\d+)\s+\S+\s+\S+\s+\S+\s+(.+)$/.exec(line);
		if (!m) continue;
		const size = Number(m[1]) || 0;
		const rawName = m[2];
		const isDir = line.startsWith("d") || rawName.endsWith("/");
		const norm = normalizeEntry(rawName);
		if (!norm) continue;
		validateArchiveEntries([norm]);
		const entryName = isDir ? `${norm}/` : norm;
		entries.push(entryName);
		raw.push({ rawName, norm, isDir });
		sizes.set(norm, isDir ? 0 : size);
	}
	return { entries, raw, sizes };
}

async function extractBsdtarEntries(file, entries, dest, signal) {
	const info = await readBsdtarArchive(file, signal);
	const requested = entries == null ? null : entries.map(normalizeEntry).filter(Boolean);
	const picked = requested == null
		? info.raw
		: info.raw.filter((item) => requested.some((req) => item.norm === req || item.norm.startsWith(`${req}/`)));
	if (requested != null && !picked.length) throw new Error("No matching archive entries were found");

	const args = ["-xf", file, "-C", dest, "--no-same-owner", "--no-same-permissions"];
	if (requested != null) args.push("--", ...picked.map((item) => item.rawName));
	await exec("bsdtar", args, { ...BUF, signal });
	return picked.map((item) => (item.isDir ? `${item.norm}/` : item.norm));
}

function normalizeEntry(entry) {
	return entry.replace(/\\/g, "/").replace(/^\/+|\/+$/g, "").split("/").filter((part) => part && part !== ".").join("/");
}

function gzipEntryName(file) {
	return path.basename(file).replace(/\.(?:gz|gzip)$/i, "");
}

async function getGzipSize(file) {
	let size = 0;
	for await (const chunk of gzipStream(file)) size += chunk.length;
	return size;
}

async function readTarArchive(file, options = {}) {
	const gzip = archiveKind(file) === "tar-gzip";
	const stream = gzip ? gzipStream(file, options.signal) : createReadStream(file, { signal: options.signal });
	const reader = new ByteReader(stream);
	const entries = [];
	const sizes = new Map();
	const selected = options.entries == null ? null : options.entries.map(normalizeEntry);
	const localPax = {};
	let globalPax = {};
	let longName = null;
	let selectedCount = 0;
	const extracted = [];
	const root = options.dest ? path.resolve(options.dest) : null;

	try {
		while (true) {
			const header = await reader.read(512);
			if (!header || header.every((byte) => byte === 0)) break;
			const checksum = tarNumber(header.subarray(148, 156));
			let actualChecksum = 0;
			for (let i = 0; i < header.length; i++) actualChecksum += i >= 148 && i < 156 ? 32 : header[i];
			if (checksum !== actualChecksum) throw new Error("Invalid tar archive header");

			const name = tarString(header.subarray(0, 100));
			const prefix = tarString(header.subarray(345, 500));
			const type = header[156] === 0 ? "0" : String.fromCharCode(header[156]);
			const headerSize = tarNumber(header.subarray(124, 136));

			if (["L", "K", "x", "g", "V"].includes(type)) {
				if (headerSize > 1024 * 1024) throw new Error("Tar metadata record is too large");
				const metadata = await reader.read(headerSize);
				if (type === "L") longName = metadata.toString("utf8").replace(/\0+$/, "");
				else if (type === "x" || type === "g") {
					const values = parsePax(metadata);
					if (type === "g") globalPax = { ...globalPax, ...values };
					else Object.assign(localPax, values);
				}
				await reader.skip((512 - (headerSize % 512)) % 512);
				continue;
			}

			const attributes = { ...globalPax, ...localPax };
			const rawName = attributes.path || longName || [prefix, name].filter(Boolean).join("/");
			let entryName = normalizeEntry(rawName);
			const size = attributes.size == null ? headerSize : Number(attributes.size);
			const isDirectory = type === "5";
			if (!Number.isSafeInteger(size) || size < 0) throw new Error(`Invalid tar entry size: ${rawName}`);
			if (!["0", "5", "7"].includes(type)) throw new Error("Tar archives containing links or special files cannot be opened");
			if (!entryName && isDirectory) {
				await reader.skip(size + (512 - (size % 512)) % 512);
				for (const key of Object.keys(localPax)) delete localPax[key];
				longName = null;
				continue;
			}
			if (!entryName) throw new Error("Empty path in tar archive");
			validateArchiveEntries([entryName]);
			if (isDirectory) entryName = `${entryName.replace(/\/+$/, "")}/`;
			entries.push(entryName);
			sizes.set(entryName.replace(/\/$/, ""), isDirectory ? 0 : size);

			const shouldExtract = root && (selected == null || selected.some((item) => {
				const normalized = entryName.replace(/\/$/, "");
				return normalized === item || normalized.startsWith(`${item}/`);
			}));
			if (shouldExtract) {
				const targetName = entryName.replace(/\/$/, "");
				if (isDirectory) {
					await ensureSafeDirectory(root, targetName);
				} else {
					const target = await safeTarget(root, targetName);
					await pipeline(Readable.from(reader.take(size)), createWriteStream(target, { flags: "w" }), { signal: options.signal });
				}
				selectedCount++;
				extracted.push(entryName);
			} else {
				await reader.skip(size);
			}
			await reader.skip((512 - (size % 512)) % 512);
			for (const key of Object.keys(localPax)) delete localPax[key];
			longName = null;
		}
	} finally {
		stream.destroy();
	}
	return { entries, sizes, selected: selectedCount, extracted };
}

async function readIsoArchive(file) {
	const handle = await fs.open(file, "r");
	try {
		const imageSize = (await handle.stat()).size;
		let primary = null;
		let joliet = null;
		for (let sector = 16; sector < 80 && (sector + 1) * 2048 <= imageSize; sector++) {
			const descriptor = await readAt(handle, sector * 2048, 2048);
			if (descriptor.toString("ascii", 1, 6) !== "CD001") throw new Error("Invalid ISO volume descriptor");
			if (descriptor[0] === 1 && !primary) primary = descriptor;
			if (descriptor[0] === 2 && [0x40, 0x43, 0x45].includes(descriptor[90]) && descriptor[89] === 0x2f && descriptor[88] === 0x25) {
				joliet = descriptor;
			}
			if (descriptor[0] === 255) break;
		}
		const descriptor = joliet || primary;
		if (!descriptor) throw new Error("Unsupported or invalid ISO image");
		const root = parseIsoRecord(descriptor, 156);
		if (!root?.isDirectory) throw new Error("ISO image has no root directory");

		const entries = new Map();
		const visited = new Set();
		async function walk(directory, prefix = "") {
			const key = `${directory.extent}:${directory.size}`;
			if (visited.has(key)) return;
			visited.add(key);
			if (directory.extent * 2048 + directory.size > imageSize) throw new Error("ISO entry extends beyond the image");
			if (directory.size > 64 * 1024 * 1024) throw new Error("ISO directory is too large to read");
			const data = await readAt(handle, directory.extent * 2048, directory.size);
			let offset = 0;
			while (offset < data.length) {
				const length = data[offset];
				if (!length) {
					offset = Math.ceil((offset + 1) / 2048) * 2048;
					continue;
				}
				const record = parseIsoRecord(data, offset);
				if (!record) throw new Error("Invalid ISO directory record");
				offset += length;
				if (record.extent * 2048 + record.size > imageSize) throw new Error("ISO entry extends beyond the image");
				if (record.identifier.length === 1 && record.identifier[0] < 2) continue;
				if (joliet && record.identifier.length % 2) throw new Error("Invalid Joliet filename");
				const identifier = joliet ? Buffer.from(record.identifier).swap16().toString("utf16le") : record.identifier.toString("utf8");
				const name = identifier.replace(/\0+$/, "").replace(/;\d+$/, "").replace(/\.$/, "");
				if (!name || name.includes("/") || name.includes("\0")) continue;
				const entryPath = `${prefix}${name}`;
				const entryName = record.isDirectory ? `${entryPath}/` : entryPath;
				validateArchiveEntries([entryName]);
				entries.set(entryName, record);
				if (record.isDirectory) await walk(record, `${entryPath}/`);
			}
		}
		await walk(root);
		return { entries };
	} finally {
		await handle.close();
	}
}

async function extractIsoEntries(file, entries, dest, signal) {
	const archive = await readIsoArchive(file);
	const requested = entries == null ? null : entries.map(normalizeEntry);
	const selected = [...archive.entries].filter(([name]) => requested == null || requested.some((item) => {
		const normalized = name.replace(/\/$/, "");
		return normalized === item || normalized.startsWith(`${item}/`);
	}));
	if (requested != null && !selected.length) throw new Error("No matching archive entries were found");
	const root = path.resolve(dest);
	for (const [name, entry] of selected) {
		if (signal?.aborted) throw signal.reason || new Error("Operation cancelled");
		const targetName = name.replace(/\/$/, "");
		if (entry.isDirectory) {
			await ensureSafeDirectory(root, targetName);
			continue;
		}
		const target = await safeTarget(root, targetName);
		if (!entry.size) {
			await fs.writeFile(target, "");
			continue;
		}
		await pipeline(
			createReadStream(file, { start: entry.extent * 2048, end: entry.extent * 2048 + entry.size - 1, signal }),
			createWriteStream(target, { flags: "w" }),
			{ signal },
		);
	}
	return selected.map(([name]) => name);
}

function parseIsoRecord(buffer, offset) {
	const length = buffer[offset];
	if (!length || offset + length > buffer.length || length < 34) return null;
	const identifierLength = buffer[offset + 32];
	const identifierStart = offset + 33;
	if (identifierLength > length - 33) return null;
	const extent = buffer.readUInt32LE(offset + 2);
	const size = buffer.readUInt32LE(offset + 10);
	if (!Number.isSafeInteger(extent * 2048 + size)) throw new Error("Invalid ISO entry size");
	return {
		extent,
		size,
		isDirectory: Boolean(buffer[offset + 25] & 0x02),
		identifier: buffer.subarray(identifierStart, identifierStart + identifierLength),
	};
}

async function readAt(handle, position, length) {
	const buffer = Buffer.alloc(length);
	let read = 0;
	while (read < length) {
		const result = await handle.read(buffer, read, length - read, position + read);
		if (!result.bytesRead) break;
		read += result.bytesRead;
	}
	if (read !== length) throw new Error("Unexpected end of archive");
	return buffer;
}

async function safeTarget(root, entry) {
	validateArchiveEntries([entry]);
	const target = path.resolve(root, ...entry.split("/"));
	const relative = path.relative(root, target);
	if (!relative || relative === ".." || relative.startsWith(`..${path.sep}`) || path.isAbsolute(relative)) {
		throw new Error(`Unsafe path in archive: ${entry}`);
	}
	const parent = path.dirname(relative);
	await ensureSafeDirectory(root, parent === "." ? "" : parent.split(path.sep).join("/"));
	try {
		const stat = await fs.lstat(target);
		if (stat.isSymbolicLink() || !stat.isFile()) throw new Error(`Cannot overwrite unsafe archive target: ${entry}`);
	} catch (error) {
		if (error.code !== "ENOENT") throw error;
	}
	return target;
}

async function ensureSafeDirectory(root, relative) {
	let current = root;
	for (const part of relative.split("/").filter(Boolean)) {
		current = path.join(current, part);
		try {
			const stat = await fs.lstat(current);
			if (stat.isSymbolicLink() || !stat.isDirectory()) throw new Error(`Cannot write through unsafe archive path: ${relative}`);
		} catch (error) {
			if (error.code !== "ENOENT") throw error;
			await fs.mkdir(current);
		}
	}
}

function parsePax(buffer) {
	const values = {};
	let offset = 0;
	while (offset < buffer.length) {
		const space = buffer.indexOf(0x20, offset);
		if (space === -1) throw new Error("Invalid tar extended header");
		const length = Number(buffer.toString("ascii", offset, space));
		if (!Number.isSafeInteger(length) || length <= space - offset + 1 || offset + length > buffer.length) {
			throw new Error("Invalid tar extended header");
		}
		const record = buffer.toString("utf8", space + 1, offset + length - 1);
		const split = record.indexOf("=");
		if (split > 0) values[record.slice(0, split)] = record.slice(split + 1);
		offset += length;
	}
	return values;
}

function tarString(buffer) {
	const end = buffer.indexOf(0);
	return buffer.toString("utf8", 0, end === -1 ? buffer.length : end);
}

function tarNumber(buffer) {
	if (buffer[0] & 0x80) {
		const value = Buffer.from(buffer);
		value[0] &= 0x7f;
		const number = value.reduce((sum, byte) => sum * 256n + BigInt(byte), 0n);
		if (number > BigInt(Number.MAX_SAFE_INTEGER)) throw new Error("Tar entry is too large");
		return Number(number);
	}
	const text = buffer.toString("ascii").replace(/\0.*$/, "").trim();
	if (!text) return 0;
	if (!/^[0-7]+$/.test(text)) throw new Error("Invalid tar archive number");
	return parseInt(text, 8);
}

class ByteReader {
	constructor(stream) {
		this.iterator = stream[Symbol.asyncIterator]();
		this.buffer = Buffer.alloc(0);
		this.ended = false;
	}

	async fill(size) {
		while (this.buffer.length < size && !this.ended) {
			const next = await this.iterator.next();
			if (next.done) this.ended = true;
			else this.buffer = this.buffer.length ? Buffer.concat([this.buffer, next.value]) : next.value;
		}
	}

	async read(size) {
		await this.fill(size);
		if (!this.buffer.length && this.ended) return null;
		if (this.buffer.length < size) throw new Error("Unexpected end of tar archive");
		const result = this.buffer.subarray(0, size);
		this.buffer = this.buffer.subarray(size);
		return result;
	}

	async *take(size) {
		while (size > 0) {
			await this.fill(1);
			if (!this.buffer.length) throw new Error("Unexpected end of tar archive");
			const length = Math.min(size, this.buffer.length);
			const chunk = this.buffer.subarray(0, length);
			this.buffer = this.buffer.subarray(length);
			size -= length;
			yield chunk;
		}
	}

	async skip(size) {
		for await (const _chunk of this.take(size)) { }
	}
}

function esc(val) {
	return val.replace(/'/g, "''");
}

function ps(script) {
	return exec("powershell", ["-NoProfile", "-Command", script], BUF);
}

function gzipStream(file, signal) {
	const source = createReadStream(file, { signal });
	const stream = createGunzip();
	source.on("error", (error) => stream.destroy(error));
	stream.on("close", () => source.destroy());
	source.pipe(stream);
	return stream;
}
