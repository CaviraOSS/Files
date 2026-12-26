const UNITS = ['B', 'KB', 'MB', 'GB', 'TB'];

export function formatBytes(bytes, dec = 2) {
	if (!Number.isFinite(bytes) || bytes <= 0) return '0 B';
	const idx = Math.min(Math.floor(Math.log(bytes) / Math.log(1024)), UNITS.length - 1);
	return `${(bytes / 1024 ** idx).toFixed(idx >= 2 ? dec : 0)} ${UNITS[idx]}`;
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
