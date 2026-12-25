import crypto from 'node:crypto';
import path from 'node:path';

export const UNITS = ['B', 'KB', 'MB', 'GB', 'TB', 'PB'];
export const CORS = {
	get 'Access-Control-Allow-Origin'() {
		return process.env.APP_FRONTEND_HOST?.trim() || '*';
	},
};
export const SSE = {
	get 'Access-Control-Allow-Origin'() {
		return process.env.APP_FRONTEND_HOST?.trim() || '*';
	},
	'Content-Type': 'text/event-stream',
	'Cache-Control': 'no-cache, no-transform',
	Connection: 'keep-alive',
};

export function cacheRoot() {
	return path.resolve(process.env.CACHE_DIR || './app/cache');
}

export function dataRoot() {
	return path.resolve(process.env.DATABASE_DIR || './app/data');
}

export function cacheDir(name) {
	return path.join(cacheRoot(), name);
}

export function sha256(val, len = 0) {
	const digest = crypto.createHash('sha256').update(String(val)).digest('hex');
	return len > 0 ? digest.slice(0, len) : digest;
}

export function fmtBytes(bytes, dec = 2) {
	const num = Number(bytes);
	if (!Number.isFinite(num) || num <= 0) return '0 B';
	const idx = Math.min(Math.floor(Math.log(num) / Math.log(1024)), UNITS.length - 1);
	return `${(num / 1024 ** idx).toFixed(idx >= 2 ? dec : 0)} ${UNITS[idx]}`;
}

export function fmtShort(bytes) {
	if (bytes == null || bytes === '') return null;
	const num = Number(bytes);
	if (!Number.isFinite(num)) return String(bytes);
	if (num <= 0) return '0B';
	const idx = Math.min(Math.floor(Math.log(num) / Math.log(1024)), UNITS.length - 1);
	const unit = UNITS[idx][0];
	return `${(num / 1024 ** idx).toFixed(idx > 1 ? 1 : 0)}${unit}`;
}

export function fail(res, code, error, extra) {
	if (res.headersSent) return res.destroy();
	return res.status(code).json(extra ? { error, ...extra } : { error });
}
