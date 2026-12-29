export const THEME_DEFAULTS = {
	bgWindow: '#000000',
	bgModal: '#000000',
	bgCanvas: '#09090b',
	bgSurface: '#18181b',
	bgRaised: '#27272a',
	bgBorder: '#3f3f46',
	bgOverlay: '#ffffff',
	textBright: '#f4f4f5',
	textStrong: '#e4e4e7',
	textPrimary: '#d4d4d8',
	textSecondary: '#a1a1aa',
	textMuted: '#71717a',
	textFaint: '#52525b',
	accentDanger: '#f87171',
	accentWarning: '#fbbf24',
	accentSuccess: '#34d399',
	accentInfo: '#38bdf8',
};

export const THEME_FIELDS = [
	{ key: 'bgWindow', group: 'Background', label: 'Window', desc: 'Outer app frame and modal glass base' },
	{ key: 'bgModal', group: 'Background', label: 'Modal', desc: 'Background tint for modals, popups, and floating dialogs' },
	{ key: 'bgCanvas', group: 'Background', label: 'Canvas', desc: 'Headers, sidebars, and main panels' },
	{ key: 'bgSurface', group: 'Background', label: 'Surface', desc: 'Active navigation pills and cards' },
	{ key: 'bgRaised', group: 'Background', label: 'Raised', desc: 'Tracks, toggles, and elevated controls' },
	{ key: 'bgBorder', group: 'Background', label: 'Border', desc: 'Strong dividers and resize indicators' },
	{ key: 'bgOverlay', group: 'Background', label: 'Glass overlay', desc: 'Base tint for translucent buttons and borders' },
	{ key: 'textBright', group: 'Text', label: 'Bright', desc: 'Headings and high-emphasis labels' },
	{ key: 'textStrong', group: 'Text', label: 'Strong', desc: 'Active item names and titles' },
	{ key: 'textPrimary', group: 'Text', label: 'Primary', desc: 'Default body and button text' },
	{ key: 'textSecondary', group: 'Text', label: 'Secondary', desc: 'Section labels and metadata' },
	{ key: 'textMuted', group: 'Text', label: 'Muted', desc: 'Descriptions and placeholders' },
	{ key: 'textFaint', group: 'Text', label: 'Faint', desc: 'Disabled items and subtle hints' },
	{ key: 'accentDanger', group: 'Status', label: 'Danger', desc: 'Errors, delete actions, and alerts' },
	{ key: 'accentWarning', group: 'Status', label: 'Warning', desc: 'Archive banners and conflict notices' },
	{ key: 'accentSuccess', group: 'Status', label: 'Success', desc: 'Healthy status and clean Git state' },
	{ key: 'accentInfo', group: 'Status', label: 'Info', desc: 'Drag targets and selection rings' },
];

export const BLUR_DEFAULTS = {
	enabled: true,
	windowEnabled: false,
	window: 16,
	modal: 24,
	canvas: 0,
	md: 12,
	lg: 16,
	xl: 24,
};

export const BLUR_FIELDS = [
	{ key: 'window', label: 'Window blur', desc: 'Backdrop blur applied to the app window frame', min: 0, max: 48, step: 2 },
	{ key: 'modal', label: 'Modal blur', desc: 'Backdrop blur applied to modals, popups, and floating dialogs', min: 0, max: 48, step: 2 },
	{ key: 'canvas', label: 'Canvas blur', desc: 'Backdrop blur applied to main panels, sidebars, toolbars, and canvas surfaces', min: 0, max: 48, step: 2 },
	{ key: 'md', label: 'Medium blur', desc: 'Dropdowns, context menus, and lightboxes', min: 0, max: 32, step: 1 },
	{ key: 'lg', label: 'Large blur', desc: 'Alerts and floating notifications', min: 0, max: 40, step: 1 },
	{ key: 'xl', label: 'Extra-large blur', desc: 'Modals, popups, and toolbar overlays', min: 0, max: 48, step: 2 },
];

export const ANIM_DEFAULTS = {
	enabled: true,
	pulse: true,
	scale: 1,
	fast: 100,
	normal: 150,
	slow: 200,
	slower: 300,
};

export const ANIM_FIELDS = [
	{ key: 'scale', label: 'Animation speed', desc: 'Multiplier for transition durations across the app', min: 0.25, max: 2, step: 0.05, unit: '×' },
	{ key: 'fast', label: 'Fast duration', desc: 'Slider handles and quick state changes', min: 0, max: 400, step: 10, unit: 'ms' },
	{ key: 'normal', label: 'Normal duration', desc: 'Hover states, buttons, and sidebar dividers', min: 0, max: 500, step: 10, unit: 'ms' },
	{ key: 'slow', label: 'Slow duration', desc: 'Switches, tabs, and modal transitions', min: 0, max: 600, step: 10, unit: 'ms' },
	{ key: 'slower', label: 'Slower duration', desc: 'Sticky headers and larger layout shifts', min: 0, max: 800, step: 20, unit: 'ms' },
];

const COLOR_RE = /^(transparent|#[0-9a-fA-F]{3,4}|#[0-9a-fA-F]{6}|#[0-9a-fA-F]{8}|rgba?\([^)]+\))$/;

export function parseColor(raw, fallback = { r: 0, g: 0, b: 0, a: 1 }) {
	const str = String(raw ?? '').trim().toLowerCase();
	if (str === 'transparent') return { r: 0, g: 0, b: 0, a: 0 };
	if (/^#[0-9a-f]{3,4}$/.test(str)) {
		const r = parseInt(str[1] + str[1], 16);
		const g = parseInt(str[2] + str[2], 16);
		const b = parseInt(str[3] + str[3], 16);
		const a = str.length === 5 ? parseInt(str[4] + str[4], 16) / 255 : 1;
		return { r, g, b, a };
	}
	if (/^#[0-9a-f]{6}$/.test(str) || /^#[0-9a-f]{8}$/.test(str)) {
		const r = parseInt(str.slice(1, 3), 16);
		const g = parseInt(str.slice(3, 5), 16);
		const b = parseInt(str.slice(5, 7), 16);
		const a = str.length === 9 ? parseInt(str.slice(7, 9), 16) / 255 : 1;
		return { r, g, b, a };
	}
	const m = /^rgba?\(\s*([\d.]+)\s*,\s*([\d.]+)\s*,\s*([\d.]+)(?:\s*,\s*([\d.]+))?\s*\)$/.exec(str);
	if (m) {
		return {
			r: Math.min(255, Math.max(0, Math.round(Number(m[1])))),
			g: Math.min(255, Math.max(0, Math.round(Number(m[2])))),
			b: Math.min(255, Math.max(0, Math.round(Number(m[3])))),
			a: m[4] == null ? 1 : Math.min(1, Math.max(0, Number(m[4]))),
		};
	}
	return fallback;
}

export function rgbaToHex(r, g, b, a = 1) {
	const hex = [r, g, b].map((v) => Math.max(0, Math.min(255, Math.round(v))).toString(16).padStart(2, '0')).join('');
	if (a >= 0.999) return `#${hex}`;
	return `#${hex}${Math.round(Math.max(0, Math.min(1, a)) * 255).toString(16).padStart(2, '0')}`;
}

export function rgbToHsv(r, g, b) {
	const rn = r / 255;
	const gn = g / 255;
	const bn = b / 255;
	const max = Math.max(rn, gn, bn);
	const min = Math.min(rn, gn, bn);
	const diff = max - min;
	let h = 0;
	if (diff !== 0) {
		if (max === rn) h = ((gn - bn) / diff) % 6;
		else if (max === gn) h = (bn - rn) / diff + 2;
		else h = (rn - gn) / diff + 4;
		h = Math.round(h * 60);
		if (h < 0) h += 360;
	}
	return { h, s: max === 0 ? 0 : diff / max, v: max };
}

export function hsvToRgb(h, s, v) {
	const c = v * s;
	const x = c * (1 - Math.abs(((h / 60) % 2) - 1));
	const m = v - c;
	let r = 0;
	let g = 0;
	let b = 0;
	if (h < 60) [r, g, b] = [c, x, 0];
	else if (h < 120) [r, g, b] = [x, c, 0];
	else if (h < 180) [r, g, b] = [0, c, x];
	else if (h < 240) [r, g, b] = [0, x, c];
	else if (h < 300) [r, g, b] = [x, 0, c];
	else [r, g, b] = [c, 0, x];
	return {
		r: Math.round((r + m) * 255),
		g: Math.round((g + m) * 255),
		b: Math.round((b + m) * 255),
	};
}

function cleanColor(val, fallback) {
	if (typeof val !== 'string') return fallback;
	const str = val.trim().toLowerCase();
	return COLOR_RE.test(str) ? str : fallback;
}

function clampNum(val, min, max, fallback, dec = 0) {
	const num = Number(val);
	if (!Number.isFinite(num)) return fallback;
	const out = Math.min(max, Math.max(min, num));
	return dec > 0 ? Number(out.toFixed(dec)) : Math.round(out);
}

function mix(base, target, ratio) {
	const a = parseColor(base);
	const b = parseColor(target);
	const r = a.r + (b.r - a.r) * ratio;
	const g = a.g + (b.g - a.g) * ratio;
	const bl = a.b + (b.b - a.b) * ratio;
	return rgbaToHex(r, g, bl, a.a);
}

export function normalizeTheme(raw = {}) {
	const src = raw && typeof raw === 'object' ? raw : {};
	const out = {};
	for (const key of Object.keys(THEME_DEFAULTS)) {
		out[key] = cleanColor(src[key], THEME_DEFAULTS[key]);
	}
	return out;
}

export function normalizeBlur(raw = {}) {
	const src = raw && typeof raw === 'object' ? raw : {};
	return {
		enabled: typeof src.enabled === 'boolean' ? src.enabled : BLUR_DEFAULTS.enabled,
		windowEnabled: typeof src.windowEnabled === 'boolean' ? src.windowEnabled : BLUR_DEFAULTS.windowEnabled,
		window: clampNum(src.window, 0, 48, BLUR_DEFAULTS.window),
		modal: clampNum(src.modal, 0, 48, BLUR_DEFAULTS.modal),
		canvas: clampNum(src.canvas, 0, 48, BLUR_DEFAULTS.canvas),
		md: clampNum(src.md, 0, 32, BLUR_DEFAULTS.md),
		lg: clampNum(src.lg, 0, 40, BLUR_DEFAULTS.lg),
		xl: clampNum(src.xl, 0, 48, BLUR_DEFAULTS.xl),
	};
}

export function normalizeAnim(raw = {}) {
	const src = raw && typeof raw === 'object' ? raw : {};
	return {
		enabled: typeof src.enabled === 'boolean' ? src.enabled : ANIM_DEFAULTS.enabled,
		pulse: typeof src.pulse === 'boolean' ? src.pulse : ANIM_DEFAULTS.pulse,
		scale: clampNum(src.scale, 0.25, 2, ANIM_DEFAULTS.scale, 2),
		fast: clampNum(src.fast, 0, 400, ANIM_DEFAULTS.fast),
		normal: clampNum(src.normal, 0, 500, ANIM_DEFAULTS.normal),
		slow: clampNum(src.slow, 0, 600, ANIM_DEFAULTS.slow),
		slower: clampNum(src.slower, 0, 800, ANIM_DEFAULTS.slower),
	};
}

export function themeVariables(raw = {}, blurRaw = BLUR_DEFAULTS) {
	const c = normalizeTheme(raw);
	const b = normalizeBlur(blurRaw);
	const white = '#ffffff';
	const black = '#000000';
	return {
		'--color-black': c.bgWindow,
		'--color-modal-bg': c.bgModal,
		'--color-white': c.bgOverlay,
		'--color-zinc-950': c.bgCanvas,
		'--color-zinc-900': c.bgSurface,
		'--color-zinc-800': c.bgRaised,
		'--color-zinc-700': c.bgBorder,
		'--color-zinc-600': c.textFaint,
		'--color-zinc-500': c.textMuted,
		'--color-zinc-400': c.textSecondary,
		'--color-zinc-300': c.textPrimary,
		'--color-zinc-200': c.textStrong,
		'--color-zinc-100': c.textBright,
		'--color-red-100': mix(c.accentDanger, white, 0.72),
		'--color-red-200': mix(c.accentDanger, white, 0.54),
		'--color-red-300': mix(c.accentDanger, white, 0.34),
		'--color-red-400': c.accentDanger,
		'--color-red-500': mix(c.accentDanger, black, 0.14),
		'--color-red-600': mix(c.accentDanger, black, 0.28),
		'--color-amber-100': mix(c.accentWarning, white, 0.72),
		'--color-amber-300': mix(c.accentWarning, white, 0.32),
		'--color-amber-400': c.accentWarning,
		'--color-amber-500': mix(c.accentWarning, black, 0.14),
		'--color-emerald-300': mix(c.accentSuccess, white, 0.34),
		'--color-emerald-400': c.accentSuccess,
		'--color-sky-400': c.accentInfo,
		'--blur-modal': b.enabled ? `${b.modal}px` : '0px',
		'--blur-canvas': b.enabled ? `${b.canvas}px` : '0px',
		'--blur-md': b.enabled ? `${b.md}px` : '0px',
		'--blur-lg': b.enabled ? `${b.lg}px` : '0px',
		'--blur-xl': b.enabled ? `${b.xl}px` : '0px',
	};
}

function buildRuntimeCss(blur, anim) {
	const rules = [];
	const dur = (ms) => (anim.enabled ? `${Math.round(ms * anim.scale)}ms` : '0ms');
	if (!blur.enabled) {
		rules.push('[class*="backdrop-blur"]{backdrop-filter:none!important;-webkit-backdrop-filter:none!important}');
	} else if (blur.canvas > 0) {
		rules.push(`.bg-zinc-950\\/50{backdrop-filter:blur(${blur.canvas}px);-webkit-backdrop-filter:blur(${blur.canvas}px)}`);
	}
	if (!anim.enabled) {
		rules.push('*,*::before,*::after{transition-duration:0ms!important;animation-duration:0.001ms!important;animation-iteration-count:1!important}');
	} else {
		rules.push(`.duration-100{transition-duration:${dur(anim.fast)}!important}`);
		rules.push(`.duration-150{transition-duration:${dur(anim.normal)}!important}`);
		rules.push(`.duration-200{transition-duration:${dur(anim.slow)}!important}`);
		rules.push(`.duration-300{transition-duration:${dur(anim.slower)}!important}`);
		if (!anim.pulse) rules.push('.animate-pulse{animation:none!important}');
	}
	return rules.join('\n');
}

export function applyTheme(rawTheme = {}, rawBlur = BLUR_DEFAULTS, rawAnim = ANIM_DEFAULTS) {
	const theme = normalizeTheme(rawTheme);
	const blur = normalizeBlur(rawBlur);
	const anim = normalizeAnim(rawAnim);
	if (typeof document === 'undefined') return { theme, blur, anim };

	const vars = themeVariables(theme, blur);
	for (const [name, value] of Object.entries(vars)) {
		document.documentElement.style.setProperty(name, value);
	}

	let tag = document.getElementById('files-theme-runtime');
	if (!tag) {
		tag = document.createElement('style');
		tag.id = 'files-theme-runtime';
		document.head.appendChild(tag);
	}
	tag.textContent = buildRuntimeCss(blur, anim);
	return { theme, blur, anim };
}

export default {
	bg: {
		window: THEME_DEFAULTS.bgWindow,
		canvas: THEME_DEFAULTS.bgCanvas,
		surface: THEME_DEFAULTS.bgSurface,
		raised: THEME_DEFAULTS.bgRaised,
		border: THEME_DEFAULTS.bgBorder,
		overlay: THEME_DEFAULTS.bgOverlay,
	},
	text: {
		bright: THEME_DEFAULTS.textBright,
		strong: THEME_DEFAULTS.textStrong,
		primary: THEME_DEFAULTS.textPrimary,
		secondary: THEME_DEFAULTS.textSecondary,
		muted: THEME_DEFAULTS.textMuted,
		faint: THEME_DEFAULTS.textFaint,
	},
	accent: {
		danger: THEME_DEFAULTS.accentDanger,
		warning: THEME_DEFAULTS.accentWarning,
		success: THEME_DEFAULTS.accentSuccess,
		info: THEME_DEFAULTS.accentInfo,
	},
	blur: BLUR_DEFAULTS,
	animations: ANIM_DEFAULTS,
};
