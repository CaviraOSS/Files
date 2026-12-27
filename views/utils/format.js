import { appConfig } from '#lib/utils/config.svelte.js';

const UNIT_SPECS = {
	si: { base: 1000, mult: 1, units: ['B', 'KB', 'MB', 'GB', 'TB'] },
	iec: { base: 1024, mult: 1, units: ['B', 'KiB', 'MiB', 'GiB', 'TiB'] },
	'bit-si': { base: 1000, mult: 8, units: ['b', 'Kb', 'Mb', 'Gb', 'Tb'] },
	'bit-iec': { base: 1024, mult: 8, units: ['b', 'Kib', 'Mib', 'Gib', 'Tib'] },
};

export function formatBytes(bytes, dec = 2, unitOverride = null) {
	const unitKey = unitOverride || appConfig.values.general?.sizeUnit || 'iec';
	const spec = UNIT_SPECS[unitKey] || UNIT_SPECS.iec;
	if (!Number.isFinite(bytes) || bytes <= 0) return `0 ${spec.units[0]}`;
	const val = bytes * spec.mult;
	const idx = Math.min(Math.floor(Math.log(val) / Math.log(spec.base)), spec.units.length - 1);
	return `${(val / spec.base ** idx).toFixed(idx >= 2 ? dec : 0)} ${spec.units[idx]}`;
}

export function formatSize(bytes) {
	return formatBytes(bytes, 2);
}

export function formatDate(val, time = false) {
	if (!val) return '—';
	const date = new Date(val);
	if (Number.isNaN(date.getTime())) return '—';
	const opts = { day: '2-digit', month: 'short', year: 'numeric' };
	if (time) {
		opts.hour = '2-digit';
		opts.minute = '2-digit';
	}
	return date.toLocaleDateString('en-IN', opts);
}

export function formatDuration(sec, showHours = false) {
	if (!Number.isFinite(sec) || sec < 0) return showHours ? '—' : '0:00';
	const total = Math.floor(sec);
	const hrs = Math.floor(total / 3600);
	const mins = Math.floor((total % 3600) / 60);
	const rem = total % 60;
	if (hrs > 0) return `${hrs}:${String(mins).padStart(2, '0')}:${String(rem).padStart(2, '0')}`;
	return `${mins}:${String(rem).padStart(2, '0')}`;
}

export function formatRate(bps) {
	if (!Number.isFinite(bps) || bps <= 0) return '—';
	if (bps >= 1_000_000) return `${(bps / 1_000_000).toFixed(2)} Mbps`;
	if (bps >= 1_000) return `${(bps / 1_000).toFixed(1)} Kbps`;
	return `${Math.round(bps)} bps`;
}

export function formatRatio(w, h) {
	let a = w;
	let b = h;
	while (b) [a, b] = [b, a % b];
	return `${w / a}:${h / a}`;
}

export async function copyText(val) {
	if (!val) return false;
	try {
		if (navigator.clipboard?.writeText) {
			await navigator.clipboard.writeText(val);
			return true;
		}
	} catch {}
	try {
		const el = document.createElement('textarea');
		el.value = String(val);
		el.setAttribute('readonly', '');
		el.style.position = 'fixed';
		el.style.top = '-9999px';
		el.style.opacity = '0';
		document.body.appendChild(el);
		el.select();
		const ok = document.execCommand('copy');
		el.remove();
		return ok;
	} catch {
		return false;
	}
}

export function errorText(err, fallback = 'Something went wrong') {
	if (!err) return fallback;
	if (typeof err === 'string') return err.trim() || fallback;
	if (typeof err.message === 'string' && err.message.trim()) return err.message.trim();
	return fallback;
}

export function formatDriveError(err, mounting = true) {
	const raw = errorText(err, mounting ? 'Failed to mount drive' : 'Failed to unmount drive');
	const lower = raw.toLowerCase();
	if (/wrong fs type|bad superblock|bad option|missing codepage|dirty|hibernat/.test(lower)) {
		return {
			message: 'Filesystem needs repair or is hibernated (e.g. Windows Fast Startup).',
			raw,
		};
	}
	if (/not authorized|authentication|dismissed|cancelled|canceled|polkit/.test(lower)) {
		return { message: 'Authentication cancelled.', raw };
	}
	if (/target is busy|device is busy|busy/.test(lower)) {
		return { message: 'Drive is busy — close open files and retry.', raw };
	}
	if (/already mounted/.test(lower)) {
		return { message: 'Drive is already mounted.', raw };
	}
	if (/not mounted/.test(lower)) {
		return { message: 'Drive is not mounted.', raw };
	}
	if (/no medium/.test(lower)) {
		return { message: 'No media inserted.', raw };
	}
	const clean = raw
		.replace(/^Error (?:un)?mounting [^:]+:\s*/i, '')
		.replace(/^GDBus\.Error:[^:]+:\s*/i, '')
		.replace(/^Error (?:un)?mounting [^:]+:\s*/i, '')
		.trim();
	return {
		message: clean.length > 140 ? `${clean.slice(0, 137)}…` : clean || raw,
		raw,
	};
}
