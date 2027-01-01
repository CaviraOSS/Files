import yeah from './00.js';
import coreMaterials from './01.core.js';
import folders from './01.aliases.dir.json';
import files from './01.aliases.json';
import idk from './01.aliases.idk.json';
import { iconState } from './state.svelte.js';

const cache = new Map();
const aliases = {};
const folderMap = index(folders, idk);
const fileMap = index(files, idk);

let extraMaterials = null;
let extraPromise = null;

function ensureExtraIcons() {
    if (extraMaterials || extraPromise || typeof fetch !== 'function') return;
    extraPromise = fetch('/assets/icons-extra.json')
        .then((res) => (res.ok ? res.json() : null))
        .then((data) => {
            extraMaterials = data || {};
            if (data) iconState.rev += 1;
        })
        .catch(() => {
            extraMaterials = {};
        })
        .finally(() => {
            extraPromise = null;
        });
}

function lookupMaterial(name) {
    return coreMaterials[name] || extraMaterials?.[name] || null;
}

function all() {
    const names = [
        ...Object.keys(yeah),
        ...Object.keys(coreMaterials),
        ...(extraMaterials ? Object.keys(extraMaterials) : []),
    ];
    return [...new Set(names)].sort();
}

function get(icon, classes = '') {
    let svg = cache.get(icon);
    if (!svg) {
        const raw = yeah[icon] || yeah[aliases[icon]] || lookupMaterial(icon);
        if (!raw) {
            if (!extraMaterials && icon) {
                void iconState.rev;
                ensureExtraIcons();
            }
            return console.warn(`Icon "${icon}" not found.`), '';
        }
        svg = raw.replace(/\s(width|height)="[^"]*"/g, '').replace(/\s(fill|stroke)="#[^"]+"/g, ' $1="currentColor"');
        cache.set(icon, svg);
    }
    return classes ? svg.replace('<svg', `<svg class="${classes}"`) : svg;
}

function index(groups, extra) {
    const map = {};
    for (const src of [groups, extra]) {
        for (const [icon, names] of Object.entries(src)) {
            for (const name of names) {
                const key = name.toLowerCase();
                if (!map[key]) map[key] = icon;
            }
        }
    }
    return map;
}

function material(icon, classes = '', isDirectory = false) {
    const raw = String(icon ?? '').trim().toLowerCase();
    if (!raw) return null;

    const dot = raw.lastIndexOf('.');
    const ext = !isDirectory && dot > 0 ? raw.slice(dot) : '';
    const base = !isDirectory && dot > 0 && !(raw.startsWith('.') && raw.indexOf('.', 1) === -1)
        ? raw.slice(0, dot)
        : raw;

    const keys = new Set([raw, base, base.replace(/[\s_]+/g, '-')]);
    for (const key of [...keys]) {
        const bare = key.replace(/^\.+/, '');
        if (bare) keys.add(bare);
        for (const form of [key, bare].filter(Boolean)) {
            keys.add(form.endsWith('s') && form.length > 1 ? form.slice(0, -1) : `${form}s`);
        }
    }

    const map = isDirectory ? folderMap : fileMap;
    const match = [...keys].map((k) => map[k]).find(Boolean) ?? (ext ? fileMap[`*${ext}`] : null);
    const candidates = isDirectory
        ? [match && `folder-${match}`, ...[...keys].flatMap((k) => [`folder-${k}`, k]), 'folder']
        : [match && `file-${match}`, match, ...keys];

    for (const name of new Set(candidates.filter(Boolean))) {
        const svg = lookupMaterial(name);
        if (svg) return classes ? svg.replace('<svg', `<svg class="${classes}"`) : svg;
    }

    if (match && !extraMaterials) {
        void iconState.rev;
        ensureExtraIcons();
    }

    return null;
}

export default { get, all, material };
