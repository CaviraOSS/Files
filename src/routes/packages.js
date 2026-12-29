import fs from 'node:fs/promises';
import { constants as fsConst } from 'node:fs';
import path from 'node:path';
import { execFile } from 'node:child_process';
import { promisify } from 'util';

const exec = promisify(execFile);
const CATALOG_PATH = new URL('../../app/config/plugins.json', import.meta.url);
const IS_WIN = process.platform === 'win32';
const EXTS = IS_WIN ? ['.exe', '.cmd', '.bat', ''] : [''];

const MANAGERS = [
    { id: 'pacman', label: 'pacman (Arch)', os: 'linux', bin: 'pacman', prefix: 'sudo pacman -S --needed', sudo: true },
    { id: 'apt', label: 'apt (Debian / Ubuntu)', os: 'linux', bin: 'apt-get', prefix: 'sudo apt install -y', sudo: true },
    { id: 'dnf', label: 'dnf (Fedora / RHEL)', os: 'linux', bin: 'dnf', prefix: 'sudo dnf install -y', sudo: true },
    { id: 'zypper', label: 'zypper (openSUSE)', os: 'linux', bin: 'zypper', prefix: 'sudo zypper install -y', sudo: true },
    { id: 'apk', label: 'apk (Alpine)', os: 'linux', bin: 'apk', prefix: 'sudo apk add', sudo: true },
    { id: 'xbps', label: 'xbps (Void)', os: 'linux', bin: 'xbps-install', prefix: 'sudo xbps-install -Sy', sudo: true },
    { id: 'emerge', label: 'emerge (Gentoo)', os: 'linux', bin: 'emerge', prefix: 'sudo emerge', sudo: true },
    { id: 'nix', label: 'nix-env (Nix)', os: 'linux', bin: 'nix-env', prefix: 'nix-env -iA', sudo: false },
    { id: 'brew', label: 'Homebrew (macOS / Linux)', os: 'macos', bin: 'brew', prefix: 'brew install', sudo: false },
    { id: 'winget', label: 'winget (Windows)', os: 'windows', bin: 'winget', prefix: 'winget install -e --id', sudo: false },
    { id: 'choco', label: 'Chocolatey (Windows)', os: 'windows', bin: 'choco', prefix: 'choco install -y', sudo: false },
    { id: 'scoop', label: 'Scoop (Windows)', os: 'windows', bin: 'scoop', prefix: 'scoop install', sudo: false },
];

function hostOs() {
    if (IS_WIN) return 'windows';
    if (process.platform === 'darwin') return 'macos';
    return 'linux';
}

async function existsFile(target) {
    try {
        await fs.access(target, fsConst.F_OK);
        return true;
    } catch {
        return false;
    }
}

async function findBin(name) {
    const dirs = (process.env.PATH || '').split(path.delimiter).filter(Boolean);
    if (!IS_WIN) {
        for (const extra of ['/usr/sbin', '/sbin', '/usr/local/bin', '/usr/bin']) {
            if (!dirs.includes(extra)) dirs.push(extra);
        }
    }
    for (const dir of dirs) {
        for (const ext of EXTS) {
            const full = path.join(dir, name + ext);
            if (await existsFile(full)) return full;
        }
    }
    return null;
}

async function findPathsPresence(bins = [], paths = []) {
    for (const b of bins) {
        const found = await findBin(b);
        if (found) return found;
    }
    for (const p of paths) {
        if (await existsFile(p)) return p;
    }
    return null;
}

async function findPluginPresence(spec) {
    return findPathsPresence(spec.bins || [], spec.paths || []);
}

function formatCmd(mgr, pkg) {
    if (mgr.id === 'nix') {
        const args = pkg.split(/\s+/).filter(Boolean).map((p) => `nixpkgs.${p}`).join(' ');
        return `${mgr.prefix} ${args}`;
    }
    return `${mgr.prefix} ${pkg}`;
}

function buildInstallArgs(mgr, pkg) {
    const pkgs = pkg.split(/\s+/).filter(Boolean);
    if (mgr.id === 'pacman') return ['-S', '--needed', '--noconfirm', ...pkgs];
    if (mgr.id === 'apt' || mgr.id === 'dnf' || mgr.id === 'zypper' || mgr.id === 'choco') return ['install', '-y', ...pkgs];
    if (mgr.id === 'apk') return ['add', ...pkgs];
    if (mgr.id === 'xbps') return ['-Sy', ...pkgs];
    if (mgr.id === 'emerge') return [...pkgs];
    if (mgr.id === 'nix') return ['-iA', ...pkgs.map((p) => `nixpkgs.${p}`)];
    if (mgr.id === 'brew' || mgr.id === 'scoop') return ['install', ...pkgs];
    if (mgr.id === 'winget') return ['install', '-e', '--id', ...pkgs, '--accept-package-agreements', '--accept-source-agreements'];
    return pkgs;
}

async function readCatalog() {
    const raw = await fs.readFile(CATALOG_PATH, 'utf8');
    return JSON.parse(raw);
}

app.get('/api/v1/packages', async (_req, res) => {
    try {
        const specs = await readCatalog();
        const osName = hostOs();
        const managers = await Promise.all(
            MANAGERS.map(async (m) => ({
                id: m.id,
                label: m.label,
                os: m.os,
                detected: Boolean(await findBin(m.bin)),
            }))
        );
        const detected = managers.filter((m) => m.detected);
        const detectedMgr =
            detected.find((m) => m.os === osName)?.id ||
            detected[0]?.id ||
            (osName === 'windows' ? 'winget' : osName === 'macos' ? 'brew' : 'pacman');

        const plugins = await Promise.all(
            specs.map(async (spec) => {
                const providers = await Promise.all(
                    (spec.providers || []).map(async (prov) => {
                        const pfound = await findPathsPresence(prov.bins || [], prov.paths || []);
                        const pcommands = {};
                        for (const m of MANAGERS) {
                            const pkg = prov.packages?.[m.id];
                            if (pkg) pcommands[m.id] = formatCmd(m, pkg);
                        }
                        return {
                            id: prov.id,
                            name: prov.name,
                            description: prov.description || '',
                            bins: prov.bins || [],
                            installed: Boolean(pfound),
                            foundPath: pfound,
                            packages: prov.packages || {},
                            commands: pcommands,
                            defaultPackage: prov.packages?.[detectedMgr] || null,
                            defaultCommand: pcommands[detectedMgr] || null,
                        };
                    })
                );
                const anyProvFound = providers.find((p) => p.installed)?.foundPath || null;
                const found = anyProvFound || (await findPluginPresence(spec));
                const commands = {};
                for (const m of MANAGERS) {
                    const pkg = spec.packages?.[m.id];
                    if (pkg) commands[m.id] = formatCmd(m, pkg);
                }
                const nativeBuiltin = osName === 'windows' && (spec.id === 'ntfs-3g' || spec.id === 'mtp');
                return {
                    id: spec.id,
                    name: spec.name,
                    feature: spec.feature,
                    description: spec.description,
                    bins: spec.bins || [],
                    installed: Boolean(found) || nativeBuiltin,
                    foundPath: found,
                    nativeBuiltin,
                    packages: spec.packages || {},
                    commands,
                    providers,
                    defaultManager: detectedMgr,
                    defaultPackage: spec.packages?.[detectedMgr] || null,
                    defaultCommand: commands[detectedMgr] || null,
                };
            })
        );

        res.json({ os: osName, detectedManager: detectedMgr, managers, plugins });
    } catch (err) {
        res.status(500).json({ error: err.message });
    }
});

app.post('/api/v1/packages/install', async (req, res) => {
    try {
        const id = String(req.body?.id || '').trim();
        const reqMgr = String(req.body?.manager || '').trim();
        const specs = await readCatalog();
        let spec = null;
        for (const s of specs) {
            if (s.id === id) { spec = s; break; }
            const prov = (s.providers || []).find((p) => p.id === id);
            if (prov) { spec = prov; break; }
        }
        if (!spec) return res.status(404).json({ error: `Unknown plugin: ${id}` });

        let mgr = reqMgr ? MANAGERS.find((m) => m.id === reqMgr) : null;
        if (!mgr) {
            for (const m of MANAGERS) {
                if (await findBin(m.bin)) { mgr = m; break; }
            }
        }
        if (!mgr) return res.status(400).json({ error: 'Unsupported or missing package manager' });

        const mgrBin = await findBin(mgr.bin);
        if (!mgrBin) return res.status(400).json({ error: `${mgr.label} is not installed on this system` });

        const pkg = spec.packages?.[mgr.id];
        if (!pkg) return res.status(400).json({ error: `${spec.name} is not mapped for ${mgr.label}` });

        const args = buildInstallArgs(mgr, pkg);
        let cmd = mgrBin;
        let finalArgs = args;
        if (mgr.sudo && !IS_WIN) {
            const pkexec = await findBin('pkexec');
            if (!pkexec) return res.status(400).json({ error: 'pkexec is unavailable; run the install command in a terminal' });
            cmd = pkexec;
            finalArgs = [mgrBin, ...args];
        }

        const { stdout, stderr } = await exec(cmd, finalArgs, { timeout: 300000 });
        res.json({
            ok: true,
            id,
            manager: mgr.id,
            package: pkg,
            output: (stdout || stderr || '').trim(),
        });
    } catch (err) {
        const msg = err?.stderr?.trim() || err?.stdout?.trim() || err?.message || 'Installation failed';
        res.status(500).json({ error: err?.code === 126 ? 'Authorization cancelled' : msg });
    }
});
