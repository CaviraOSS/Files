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
			const { files, info } = trashDirs();
			const name = `${Date.now()}_${path.basename(targetPath)}`;
			const date = new Date().toISOString().slice(0, 19);
			await Promise.all([fs.mkdir(files, { recursive: true }), fs.mkdir(info, { recursive: true })]);
			await fs.writeFile(path.join(info, `${name}.trashinfo`), `[Trash Info]\nPath=${encodeURI(path.resolve(targetPath))}\nDeletionDate=${date}\n`);
			await fs.rename(targetPath, path.join(files, name));
		}
	}
}

export async function restoreFromTrash(targetPath) {
	if (process.platform !== 'linux') {
		throw new Error('Restore from Trash is currently supported on Linux only');
	}
	const { files, info } = trashDirs();
	const src = path.resolve(targetPath);
	const rel = path.relative(files, src);
	if (!rel || rel === '..' || rel.startsWith(`..${path.sep}`) || path.isAbsolute(rel)) {
		throw new Error('Item is not inside Trash');
	}
	if (rel.includes(path.sep)) {
		throw new Error('Restore the parent folder from Trash instead');
	}

	const meta = path.join(info, `${rel}.trashinfo`);
	const raw = await fs.readFile(meta, 'utf8').catch(() => {
		throw new Error(`Missing trash metadata for "${rel}"`);
	});
	const match = raw.match(/^Path=(.+)$/m);
	if (!match) throw new Error(`Invalid trash metadata for "${rel}"`);

	const decoded = decodeURIComponent(match[1].trim());
	const dest = path.isAbsolute(decoded) ? decoded : path.resolve(path.dirname(path.dirname(files)), decoded);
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
