import { execFile } from 'node:child_process';
import fs from 'node:fs/promises';
import os from 'node:os';
import path from 'node:path';
import { promisify } from 'node:util';

const exec = promisify(execFile);

function trashDirs() {
	const root = path.join(process.env.XDG_DATA_HOME || path.join(os.homedir(), '.local/share'), 'Trash');
	return { files: path.join(root, 'files'), info: path.join(root, 'info') };
}

function findTrashRoot(target) {
	const { files, info } = trashDirs();
	const abs = path.resolve(target);
	const rel = path.relative(files, abs);
	if (rel && rel !== '..' && !rel.startsWith(`..${path.sep}`) && !path.isAbsolute(rel)) {
		const parts = rel.split(path.sep);
		return { root: path.dirname(files), infoDir: info, top: parts[0], nested: parts.slice(1).join('/'), source: 'host' };
	}
	const s = abs.replaceAll('\\', '/');
	for (const marker of ['/.Trash-', '/.Trash/']) {
		const idx = s.indexOf(marker);
		if (idx < 0) continue;
		const after = s.slice(idx + 1);
		const fpos = after.indexOf('/files/');
		if (fpos < 0) continue;
		const root = `${s.slice(0, idx)}/${after.slice(0, fpos)}`;
		const relAll = after.slice(fpos + '/files/'.length);
		const slash = relAll.indexOf('/');
		const top = slash < 0 ? relAll : relAll.slice(0, slash);
		const nested = slash < 0 ? '' : relAll.slice(slash + 1);
		if (top) return { root, infoDir: path.join(root, 'info'), top, nested, source: 'drive' };
	}
	return null;
}

export async function readTrashInfo(target) {
	if (process.platform !== 'linux') return null;
	const found = findTrashRoot(target);
	if (!found) return null;
	const infoPath = path.join(found.infoDir, `${found.top}.trashinfo`);
	const raw = await fs.readFile(infoPath, 'utf8').catch(() => null);
	if (!raw) return null;
	const origMatch = raw.match(/^Path=(.+)$/m);
	if (!origMatch) return null;
	const dateMatch = raw.match(/^DeletionDate=(.+)$/m);
	let decoded;
	try { decoded = decodeURIComponent(origMatch[1].trim()); }
	catch { return null; }
	const baseOrig = path.isAbsolute(decoded) || decoded.startsWith('/mtp/') || decoded.startsWith('/adb/')
		? decoded
		: path.resolve(path.dirname(found.root), decoded);
	const originalPath = found.nested ? `${baseOrig.replace(/\/+$/, '')}/${found.nested}` : baseOrig;
	return {
		source: found.source,
		originalPath,
		originalDir: path.dirname(originalPath),
		deletionDate: dateMatch?.[1]?.trim() || null,
		trashName: found.top,
		trashRoot: found.root,
		infoPath,
	};
}

export async function moveToHostTrashWithMeta(srcPath, origPath) {
	if (process.platform !== 'linux') return moveToTrash(srcPath);
	const { files, info } = trashDirs();
	await Promise.all([fs.mkdir(files, { recursive: true }), fs.mkdir(info, { recursive: true })]);
	const base = path.basename(origPath || srcPath);
	let name = base;
	const exists = async (p) => fs.lstat(p).then(() => true, () => false);
	if ((await exists(path.join(files, name))) || (await exists(path.join(info, `${name}.trashinfo`)))) {
		name = `${Date.now()}_${base}`;
	}
	const date = new Date().toISOString().slice(0, 19);
	const infoPath = path.join(info, `${name}.trashinfo`);
	const dest = path.join(files, name);
	await fs.writeFile(infoPath, `[Trash Info]\nPath=${encodeURI(origPath)}\nDeletionDate=${date}\n`);
	try {
		await fs.rename(srcPath, dest);
	} catch (err) {
		if (err.code === 'EXDEV') {
			await fs.cp(srcPath, dest, { recursive: true, preserveTimestamps: true });
			await fs.rm(srcPath, { recursive: true, force: true });
		} else {
			await fs.unlink(infoPath).catch(() => {});
			throw err;
		}
	}
}

export async function moveToTrashWithMode(targetPath, mode = 'device') {
	if (process.platform === 'linux' && mode === 'host') {
		return moveToHostTrashWithMeta(targetPath, path.resolve(targetPath));
	}
	return moveToTrash(targetPath);
}

export default async function moveToTrash(targetPath) {
	if (process.platform === 'darwin') {
		const escaped = targetPath.replace(/"/g, '\\"');
		await exec('osascript', ['-e', `tell application "Finder" to delete POSIX file "${escaped}"`]);
	} else if (process.platform === 'win32') {
		const escaped = targetPath.replace(/'/g, "''");
		const command = `Add-Type -AssemblyName Microsoft.VisualBasic; if (Test-Path -LiteralPath '${escaped}' -PathType Container) { [Microsoft.VisualBasic.FileIO.FileSystem]::DeleteDirectory('${escaped}', 'OnlyErrorDialogs', 'SendToRecycleBin') } else { [Microsoft.VisualBasic.FileIO.FileSystem]::DeleteFile('${escaped}', 'OnlyErrorDialogs', 'SendToRecycleBin') }`;
		await exec('powershell', ['-NoProfile', '-Command', command]);
	} else {
		try {
			await exec('gio', ['trash', targetPath]);
		} catch {
			await moveToHostTrashWithMeta(targetPath, path.resolve(targetPath));
		}
	}
}

export async function restoreFromTrash(targetPath) {
	if (process.platform !== 'linux') {
		throw new Error('Restore from Trash is currently supported on Linux only');
	}
	const found = findTrashRoot(targetPath);
	if (!found) throw new Error('Item is not inside Trash');
	if (found.nested) throw new Error('Restore the parent folder from Trash instead');

	const src = path.join(found.root, 'files', found.top);
	const meta = path.join(found.infoDir, `${found.top}.trashinfo`);
	const raw = await fs.readFile(meta, 'utf8').catch(() => {
		throw new Error(`Missing trash metadata for "${found.top}"`);
	});
	const match = raw.match(/^Path=(.+)$/m);
	if (!match) throw new Error(`Invalid trash metadata for "${found.top}"`);

	const decoded = decodeURIComponent(match[1].trim());
	const dest = path.isAbsolute(decoded) ? decoded : path.resolve(path.dirname(found.root), decoded);
	const exists = await fs.lstat(dest).then(() => true, (err) => {
		if (err.code === 'ENOENT') return false;
		throw err;
	});
	if (exists) throw new Error(`Restore destination already exists: ${dest}`);

	await fs.mkdir(path.dirname(dest), { recursive: true });
	try {
		await fs.rename(src, dest);
	} catch (err) {
		if (err.code !== 'EXDEV') throw err;
		await fs.cp(src, dest, { recursive: true, preserveTimestamps: true });
		await fs.rm(src, { recursive: true, force: true });
	}
	await fs.unlink(meta).catch(() => {});
	return dest;
}
