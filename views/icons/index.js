import yeah from './00.js';
import materials from './01.js';
import folders from './01.aliases.dir.json';
import files from './01.aliases.json';
import idk from './01.aliases.idk.json';

const svgs = import.meta.glob('./*.svg', { query: '?raw', import: 'default', eager: true });

const cache = new Map();
const aliases = {};
const folderMap = index(merge(structuredClone(folders), idk));
const fileMap = index(merge(structuredClone(files), idk));

function all() {
    const names = [
        ...Object.keys(svgs).map((p) => p.slice(2, -4)),
        ...Object.keys(yeah),
        ...Object.keys(materials),
    ];
    return [...new Set(names)].sort();
}

function get(icon, classes = '') {
    let svg = cache.get(icon);
    if (!svg) {
        const raw = yeah[icon] || yeah[aliases[icon]] || svgs[`./${icon}.svg`] || materials[icon];
        if (!raw) return console.warn(`Icon "${icon}" not found.`), '';
        svg = raw.replace(/\s(width|height)="[^"]*"/g, '').replace(/\s(fill|stroke)="#[^"]+"/g, ' $1="currentColor"');
        cache.set(icon, svg);
    }
    return classes ? svg.replace('<svg', `<svg class="${classes}"`) : svg;
}

function index(groups) {
    const map = {};
    for (const [icon, names] of Object.entries(groups)) {
        for (const name of names) {
            const key = name.toLowerCase();
            if (!map[key]) map[key] = icon;
        }
    }
    return map;
}

function merge(target, source) {
    for (const [key, list] of Object.entries(source)) {
        const bucket = (target[key] ??= []);
        for (const item of list) if (!bucket.includes(item)) bucket.push(item);
    }
    return target;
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
        const svg = materials[name];
        if (svg) return classes ? svg.replace('<svg', `<svg class="${classes}"`) : svg;
    }

    return null;
}

export default { get, all, material };
