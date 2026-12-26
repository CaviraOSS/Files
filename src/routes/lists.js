import crypto from 'crypto';
import fs from 'fs/promises';
import os from 'os';
import path from 'path';
import { execFile } from 'child_process';
import { promisify } from 'util';
import { listMtpDevices, mountMtp, unmountMtp } from '../utils/mtp.js';
import { listAdbDevices } from '../utils/adb.js';
import { cacheDir, fmtShort, sha256 } from '../utils/shared.js';

const SMART_CACHE = cacheDir('smart');

const exec = promisify(execFile);
const IS_WIN = process.platform === 'win32';
const HOME = os.homedir();
const USER = os.userInfo().username || path.basename(HOME);
const UNITS = { B: 1 / 1048576, K: 0.001, M: 1, G: 1024, T: 1048576, P: 1073741824 };
const SUFFIXES = ['B', 'K', 'M', 'G', 'T', 'P'];
const EXT = new Set(['ext2', 'ext3', 'ext4', 'btrfs', 'xfs', 'f2fs', 'zfs', 'nilfs2', 'reiserfs', 'bcachefs']);
const WIN = new Set(['ntfs', 'exfat', 'refs']);
const FAT = new Set(['vfat', 'fat32', 'fat', 'msdos']);
const SYS = ['/boot', '/boot/efi', '/efi', '/swap', '/var/log', '/nix', '/recovery', '/snap'];
const HIDE = /recovery|reserved|oem|diag|efi|boot|msr|bios|esp|swap|system|restore|lenovo_part|hp_tools|dellutility/i;
const TYPES = new Set([
    'c12a7328-f81f-11d2-ba4b-00a0c93ec93b', 'e3c9e316-0b5c-4db8-817d-f92df00215ae',
    'de94bba4-06d1-4d40-a16a-bfd50179d6ac', '21686148-6449-6e6f-744e-656564454649',
    '0657fd6d-a4ab-43c4-84e5-0933c84b4f4f', '0x27', '0xef', '0x82', '0x12', '0xde',
]);
const COLS = 'NAME,KNAME,PATH,FSTYPE,FSVER,SIZE,FSUSED,FSAVAIL,FSUSE%,MOUNTPOINT,MOUNTPOINTS,LABEL,PARTLABEL,UUID,PARTUUID,PTTYPE,PARTTYPE,PARTTYPENAME,PARTFLAGS,RO,RM,HOTPLUG,ROTA,MODEL,VENDOR,SERIAL,TRAN,TYPE,STATE,PKNAME';
const ARGS = ['-b', '-o', COLS, '-J'];
const CONFIG = path.resolve('./app/config/places.json');

const num = (val) => (val != null ? Number(val) : null);
const bool = (val) => val === true || val === 1 || val === '1' || val === 'true';
const trim = (val) => val?.trim() || '';
const pick = (dev, par, key) => trim(dev[key]) || trim(par?.[key]) || null;

const mb = (val) => {
    if (!val) return 0;
    if (typeof val === 'number') return val / 1048576;
    const match = String(val).trim().toUpperCase().match(/^([\d.]+)([BKMGTPE]?)$/);
    return match ? parseFloat(match[1]) * (UNITS[match[2] || 'B'] ?? 1) : 0;
};

function fmt(val) {
    return fmtShort(val);
}

async function smartDevices() {
    if (!LINUX) return [];
    try {
        const { stdout } = await exec('smartctl', ['--scan-open', '-j'], { timeout: 3000, maxBuffer: 1048576 });
        const json = JSON.parse(stdout || '{}');
        const list = Array.isArray(json.devices) ? json.devices : [];
        return list
            .filter((d) => typeof d?.name === 'string' && d.name.startsWith('/dev/'))
            .map((d) => ({
                path: d.name,
                type: d.type || null,
                protocol: d.protocol || d.type?.toUpperCase() || null,
                openError: d.open_error || null,
            }));
    } catch {
        return [];
    }
}

function matchSmart(node, list) {
    if (!node || !list.length) return null;
    const base = /^\/dev\/nvme\d+/.test(node) ? node.replace(/n\d+(?:p\d+)?$/, '') : node;
    return list.find((s) => s.path === node || s.path === base) || null;
}

export function parseSmartJson(json, device, protocol = null) {
    const msgs = Array.isArray(json?.smartctl?.messages) ? json.smartctl.messages : [];
    const errMsgs = msgs.filter((m) => m.severity === 'error').map((m) => m.string).filter(Boolean);
    const permDenied = errMsgs.some((m) => /permission denied/i.test(m));
    if (errMsgs.length && !json?.device && !json?.model_name) {
        return {
            ok: false,
            device,
            protocol,
            permissionDenied: permDenied,
            error: errMsgs[0],
            hint: permDenied ? 'Use Request access to authenticate via the system prompt (PolicyKit) and read SMART telemetry.' : null,
            messages: msgs,
        };
    }

    const nvmeLog = json?.nvme_smart_health_information_log || null;
    const ataTable = Array.isArray(json?.ata_smart_attributes?.table) ? json.ata_smart_attributes.table : null;
    const dataUnit = 512 * 1000;
    const selfRaw = json?.nvme_self_test_log?.table || json?.ata_smart_self_test_log?.standard?.table || [];
    const sector = json?.logical_block_size
        ? `${json.logical_block_size} B${json.physical_block_size ? ` / ${json.physical_block_size} B` : ''}`
        : null;
    const speed = json?.interface_speed?.current?.string || json?.interface_speed?.max?.string || null;

    return {
        ok: true,
        device,
        protocol: json?.device?.protocol || protocol || null,
        model: json?.model_name || json?.scsi_model_name || null,
        family: json?.model_family || null,
        serial: json?.serial_number || null,
        firmware: json?.firmware_version || null,
        capacityBytes: json?.user_capacity?.bytes ?? null,
        capacity: fmt(json?.user_capacity?.bytes) || null,
        sectorSize: sector,
        interfaceSpeed: speed,
        version: json?.nvme_version?.string || json?.sata_version?.string || json?.ata_version?.string || null,
        formFactor: json?.form_factor?.name || null,
        rotationRate: typeof json?.rotation_rate === 'number' ? json.rotation_rate : null,
        passed: typeof json?.smart_status?.passed === 'boolean' ? json.smart_status.passed : null,
        temperature: json?.temperature?.current ?? nvmeLog?.temperature ?? null,
        powerOnHours: json?.power_on_time?.hours ?? nvmeLog?.power_on_hours ?? null,
        powerCycles: json?.power_cycle_count ?? nvmeLog?.power_cycles ?? null,
        nvme: nvmeLog ? {
            ...nvmeLog,
            criticalWarning: nvmeLog.critical_warning ?? 0,
            percentageUsed: nvmeLog.percentage_used ?? null,
            availableSpare: nvmeLog.available_spare ?? null,
            availableSpareThreshold: nvmeLog.available_spare_threshold ?? null,
            dataRead: nvmeLog.data_units_read != null ? fmt(nvmeLog.data_units_read * dataUnit) : null,
            dataWritten: nvmeLog.data_units_written != null ? fmt(nvmeLog.data_units_written * dataUnit) : null,
            unsafeShutdowns: nvmeLog.unsafe_shutdowns ?? null,
            mediaErrors: nvmeLog.media_errors ?? null,
            numErrLogEntries: nvmeLog.num_err_log_entries ?? null,
            controllerBusyTime: nvmeLog.controller_busy_time ?? null,
        } : null,
        ata: ataTable ? ataTable.map((a) => ({
            id: a.id,
            name: a.name,
            value: a.value,
            worst: a.worst,
            thresh: a.thresh,
            raw: a.raw?.string ?? String(a.raw?.value ?? ''),
            type: a.flags?.prefailure ? 'Pre-fail' : 'Old_age',
            updated: a.flags?.updated_online ? 'Always' : 'Offline',
            prefail: Boolean(a.flags?.prefailure),
            whenFailed: a.when_failed || '',
            failed: Boolean(a.when_failed),
        })) : null,
        selfTests: Array.isArray(selfRaw) ? selfRaw.map((t) => ({
            type: t.type?.string || t.self_test_code?.string || 'Test',
            status: t.status?.string || t.self_test_result?.string || '—',
            hours: t.lifetime_hours ?? t.power_on_hours ?? null,
            remaining: t.status?.remaining_percent ?? null,
        })) : [],
        messages: msgs,
        raw: json,
    };
}

function smartCacheFile(device) {
    return path.join(SMART_CACHE, `${sha256(device)}.json`);
}

async function readSmartCache(device) {
    try {
        const saved = JSON.parse(await fs.readFile(smartCacheFile(device), 'utf8'));
        return saved?.data?.ok ? saved : null;
    } catch {
        return null;
    }
}

async function writeSmartCache(device, data) {
    if (!data?.ok) return null;
    const fetchedAt = new Date().toISOString();
    await fs.mkdir(SMART_CACHE, { recursive: true });
    await fs.writeFile(smartCacheFile(device), JSON.stringify({ fetchedAt, data }), 'utf8');
    return fetchedAt;
}

async function readSmart(device, { elevated = false, refresh = false } = {}) {
    if (!LINUX) throw new Error('SMART inspection is only supported on Linux');
    if (typeof device !== 'string' || !device.startsWith('/dev/')) throw new Error('Invalid device path');
    const list = await smartDevices();
    const match = matchSmart(device, list);
    if (!match) throw new Error(`Device does not support SMART or was not detected: ${device}`);

    const cached = await readSmartCache(match.path);
    if (cached && !elevated && !refresh) {
        return { ...cached.data, cached: true, fetchedAt: cached.fetchedAt };
    }

    const smartArgs = ['-a', '-j', ...(match.type ? ['-d', match.type] : []), match.path];
    const cmd = elevated ? 'pkexec' : 'smartctl';
    const args = elevated ? ['/usr/bin/smartctl', ...smartArgs] : smartArgs;
    let stdout = '';
    try {
        ({ stdout } = await exec(cmd, args, { timeout: elevated ? 60000 : 10000, maxBuffer: 4 * 1024 * 1024 }));
    } catch (err) {
        // smartctl uses bitmask exit codes and still prints valid JSON on warnings/failing drives/permission errors.
        if (err.stdout?.trim().startsWith('{')) {
            stdout = err.stdout;
        } else if (elevated && err.code === 126) {
            return { ok: false, device: match.path, protocol: match.protocol, permissionDenied: true, cancelled: true, error: 'Authentication was cancelled.', hint: 'Use Request access to try again via the system prompt (PolicyKit).' };
        } else if (elevated && err.code === 127) {
            return { ok: false, device: match.path, protocol: match.protocol, permissionDenied: true, error: err.stderr?.trim() || 'Authentication failed or was denied.', hint: 'Use Request access to try again via the system prompt (PolicyKit).' };
        } else {
            throw new Error(err.stderr?.trim() || err.message || 'smartctl failed');
        }
    }

    const parsed = parseSmartJson(JSON.parse(stdout || '{}'), match.path, match.protocol);
    if (parsed.ok) {
        const fetchedAt = await writeSmartCache(match.path, parsed);
        return { ...parsed, cached: false, fetchedAt };
    }
    if (cached && parsed.permissionDenied && !elevated) {
        return { ...cached.data, cached: true, fetchedAt: cached.fetchedAt, refreshNeedsAuth: true };
    }
    return parsed;
}

async function drives(smart = []) {
    if (!LINUX) return [];
    try {
        const { stdout } = await exec('lsblk', ARGS, { timeout: 3000, maxBuffer: 2097152 });
        const { blockdevices: list } = JSON.parse(stdout);
        if (!Array.isArray(list)) return [];

        const map = new Map();
        const walk = (devs, par = null) => {
            for (const dev of devs) {
                const name = dev.name || '';
                const node = dev.path || `/dev/${dev.kname || name}`;

                const kind = (dev.fstype || '').toLowerCase();
                const mounts = Array.isArray(dev.mountpoints) ? dev.mountpoints.filter(Boolean) : (dev.mountpoint ? [dev.mountpoint] : []);
                const mount = mounts[0] || '';
                const ptype = dev.parttype?.toLowerCase() || '';
                const isSwap = kind === 'swap' || mount === '[SWAP]' || name.startsWith('zram') || ptype === '0657fd6d-a4ab-43c4-84e5-0933c84b4f4f' || ptype === '0x82';

                if (dev.type !== 'loop' && !name.startsWith('loop') && dev.fstype && !isSwap && !map.has(node)) {
                    const label = trim(dev.label);
                    const plabel = trim(dev.partlabel);
                    const pname = trim(dev.parttypename);
                    const uuid = dev.uuid || null;
                    const megs = mb(dev.size);
                    const size = fmt(dev.size) || 'Unknown';
                    const rota = bool(dev.rota ?? par?.rota);
                    const tran = dev.tran || par?.tran || 'internal';
                    const parent = dev.pkname || par?.name;
                    const parentPath = parent ? `/dev/${parent}` : null;
                    const smartHit = matchSmart(parentPath || node, smart);
                    const system = EXT.has(kind) ? 'Linux'
                        : (WIN.has(kind) || (uuid && !uuid.includes('-'))) ? 'Windows'
                            : (kind === 'apfs' || kind === 'hfsplus') ? 'macOS' : null;
                    const hidden = TYPES.has(ptype) || SYS.some((sys) => mount === sys || mount.startsWith(`${sys}/`)) ||
                        (FAT.has(kind) && megs < 1024 && !label.toLowerCase().includes('data')) ||
                        (kind === 'ntfs' && megs < 2048 && (!label || HIDE.test(label))) ||
                        [label, plabel, pname].some((val) => HIDE.test(val));
                    const display = mount === '/' ? 'Internal Storage (/)'
                        : system === 'Windows' ? `Windows Drive (${size})`
                            : system === 'Linux' ? `Linux Partition (${size})`
                                : label || plabel || `Drive ${name} (${size})`;

                    map.set(node, {
                        name: label || plabel || trim(dev.model) || name,
                        display, path: mount || null, mountpoints: mounts, isMounted: Boolean(mount),
                        detectedOS: system, hideFromUI: hidden, deviceNode: node,
                        parentDevice: parentPath,
                        smartSupported: Boolean(smartHit),
                        smartDevice: smartHit?.path || null,
                        smartProtocol: smartHit?.protocol || null,
                        size, sizeBytes: Number(dev.size) || 0,
                        fsUsed: fmt(dev.fsused), fsUsedBytes: num(dev.fsused),
                        fsAvail: fmt(dev.fsavail), fsAvailBytes: num(dev.fsavail),
                        fsUsePercent: dev['fsuse%'] || null, fsType: dev.fstype, fsVersion: dev.fsver || null,
                        label: label || null, partitionLabel: plabel || null,
                        partitionType: ptype || null, partitionTypeName: pname || null,
                        partitionTableType: pick(dev, par, 'pttype'), partitionFlags: dev.partflags || null,
                        uuid, partitionUuid: dev.partuuid || null,
                        model: pick(dev, par, 'model'), vendor: pick(dev, par, 'vendor'), serial: pick(dev, par, 'serial'),
                        readOnly: bool(dev.ro), removable: bool(dev.rm), hotplug: bool(dev.hotplug ?? par?.hotplug),
                        rotational: rota, mediaType: tran === 'nvme' ? 'NVMe' : rota ? 'HDD' : 'SSD',
                        transport: tran, type: dev.type, state: pick(dev, par, 'state') || 'running',
                    });
                }

                if (Array.isArray(dev.children)) walk(dev.children, dev);
            }
        };

        walk(list);
        return [...map.values()];
    } catch (err) {
        console.error('lsblk error:', err.message);
        return [];
    }
}

async function places(cfg, cache = new Map()) {
    const rows = await Promise.all(Object.entries(cfg).map(async ([key, item]) => {
        const raw = item?.path?.linux;
        if (!raw) return null;
        const target = raw.replaceAll('$USER', USER);
        const dir = path.dirname(target);
        if (!cache.has(dir)) cache.set(dir, fs.readdir(dir).catch(() => []));
        const expr = new RegExp(`^${path.basename(target)}$`);
        const hit = (await cache.get(dir)).find((entry) => expr.test(entry));
        return hit ? [key, { icon: item.icon, path: path.join(dir, hit) }] : null;
    }));
    return Object.fromEntries(rows.filter(Boolean));
}

async function swaps() {
    if (!LINUX) return [];
    try {
        const raw = await fs.readFile('/proc/swaps', 'utf8');
        return raw.split(/\r?\n/).slice(1).filter(Boolean).map((line) => {
            const [file, type, sizeKb, usedKb, prio] = line.trim().split(/\s+/);
            const sizeBytes = (Number(sizeKb) || 0) * 1024;
            const usedBytes = (Number(usedKb) || 0) * 1024;
            const availBytes = Math.max(0, sizeBytes - usedBytes);
            const pct = sizeBytes > 0 ? Math.min(100, (usedBytes / sizeBytes) * 100) : 0;
            return {
                path: file,
                type: type || 'unknown',
                isFile: type === 'file',
                priority: Number(prio) || 0,
                size: fmt(sizeBytes) || '0B',
                sizeBytes,
                used: fmt(usedBytes) || '0B',
                usedBytes,
                avail: fmt(availBytes) || '0B',
                availBytes,
                usePercent: `${pct.toFixed(pct > 0 && pct < 1 ? 1 : 0)}%`,
            };
        });
    } catch (err) {
        console.error('swaps error:', err.message);
        return [];
    }
}

const LINUX = process.platform === 'linux';

async function winDrives() {
    try {
        const script = 'Get-CimInstance Win32_LogicalDisk | Select-Object DeviceID,VolumeName,FileSystem,Size,FreeSpace,DriveType | ConvertTo-Json -Compress';
        const { stdout } = await exec('powershell', ['-NoProfile', '-Command', script], { timeout: 5000, maxBuffer: 2097152 });
        const raw = stdout.trim();
        if (!raw) return [];
        const parsed = JSON.parse(raw);
        const rows = Array.isArray(parsed) ? parsed : [parsed];
        return rows.filter((d) => d?.DeviceID).map((d) => {
            const id = String(d.DeviceID).trim();
            const vol = String(d.VolumeName || '').trim();
            const dtype = Number(d.DriveType) || 0;
            const total = Number(d.Size) || 0;
            const free = Number(d.FreeSpace) || 0;
            const used = Math.max(0, total - free);
            const mount = `${id}/`;
            const removable = dtype === 2;
            const mediaType = dtype === 2 ? 'Removable' : dtype === 3 ? 'Fixed' : dtype === 4 ? 'Network' : dtype === 5 ? 'Optical' : 'Disk';
            return {
                name: vol || id,
                display: vol ? `${vol} (${id})` : (id.toUpperCase() === 'C:' ? `Local Disk (${id})` : `Drive (${id})`),
                path: mount, mountpoints: [mount], isMounted: total > 0 || dtype !== 5,
                detectedOS: id.toUpperCase() === 'C:' ? 'Windows' : null,
                hideFromUI: false, deviceNode: id, parentDevice: null,
                smartSupported: false, smartDevice: null, smartProtocol: null,
                size: fmt(total) || 'Unknown', sizeBytes: total,
                fsUsed: fmt(used), fsUsedBytes: used, fsAvail: fmt(free), fsAvailBytes: free,
                fsUsePercent: total > 0 ? `${Math.round((used / total) * 100)}%` : null,
                fsType: String(d.FileSystem || ''), fsVersion: null,
                label: vol || null, partitionLabel: null, partitionType: null, partitionTypeName: null,
                partitionTableType: null, partitionFlags: null, uuid: null, partitionUuid: null,
                model: null, vendor: null, serial: null,
                readOnly: dtype === 5, removable, hotplug: removable, rotational: false,
                mediaType, transport: removable ? 'usb' : dtype === 4 ? 'network' : 'internal',
                type: 'part', state: 'running',
            };
        });
    } catch { return []; }
}

async function winSwaps() {
    try {
        const script = 'Get-CimInstance Win32_PageFileUsage | Select-Object Name,AllocatedBaseSize,CurrentUsage | ConvertTo-Json -Compress';
        const { stdout } = await exec('powershell', ['-NoProfile', '-Command', script], { timeout: 5000 });
        const raw = stdout.trim();
        if (!raw) return [];
        const parsed = JSON.parse(raw);
        const rows = Array.isArray(parsed) ? parsed : [parsed];
        return rows.filter((s) => s?.Name).map((s) => {
            const sizeBytes = (Number(s.AllocatedBaseSize) || 0) * 1024 * 1024;
            const usedBytes = (Number(s.CurrentUsage) || 0) * 1024 * 1024;
            const availBytes = Math.max(0, sizeBytes - usedBytes);
            const pct = sizeBytes > 0 ? Math.min(100, (usedBytes / sizeBytes) * 100) : 0;
            return {
                path: String(s.Name).replaceAll('\\', '/'), type: 'file', isFile: true, priority: 0,
                size: fmt(sizeBytes) || '0B', sizeBytes, used: fmt(usedBytes) || '0B', usedBytes,
                avail: fmt(availBytes) || '0B', availBytes, usePercent: `${pct.toFixed(0)}%`,
            };
        });
    } catch { return []; }
}

async function winPlaces(cfg) {
    const out = {};
    for (const [key, item] of Object.entries(cfg || {})) {
        const raw = item?.path?.win32;
        if (!raw) continue;
        const target = raw.replaceAll('$HOME', HOME).replaceAll('$USER', USER);
        const exists = await fs.stat(target).then((s) => s.isDirectory(), () => false);
        if (exists) out[key] = { icon: item.icon, path: target.replaceAll('\\', '/') };
    }
    return out;
}

app.get('/api/v1/places', async (_req, res) => {
    try {
        if (IS_WIN) {
            const [raw, list, swap, adb] = await Promise.all([fs.readFile(CONFIG, 'utf8'), winDrives(), winSwaps(), listAdbDevices()]);
            return res.json({ places: await winPlaces(JSON.parse(raw)), user: { home: HOME.replaceAll('\\', '/'), name: USER }, drives: list, swaps: swap, mtp: [], adb });
        }
        if (!LINUX) return res.json({});
        const smart = await smartDevices();
        const [raw, list, swap, mtp, adb] = await Promise.all([fs.readFile(CONFIG, 'utf8'), drives(smart), swaps(), listMtpDevices(), listAdbDevices()]);
        return res.json({ places: await places(JSON.parse(raw)), user: { home: HOME, name: USER }, drives: list, swaps: swap, mtp, adb });
    } catch (err) {
        console.error('Places API error:', err.message);
        return res.status(500).json({ error: 'Invalid or missing configuration file' });
    }
});

async function findMountBlockers(mountpoints) {
    const seen = new Set();
    const out = [];
    for (const mnt of mountpoints) {
        if (!mnt) continue;
        try {
            const { stdout } = await exec('lsof', ['-F', 'pcuL', '+f', '--', mnt], { timeout: 5000 });
            let pid = null, cmd = '', user = '';
            const flush = async () => {
                if (!pid || seen.has(pid)) return;
                seen.add(pid);
                let cmdline = null;
                try {
                    const raw = await fs.readFile(`/proc/${pid}/cmdline`, 'utf8');
                    cmdline = raw.split('\0').filter(Boolean).join(' ').trim() || null;
                } catch {}
                out.push({ pid, command: cmd || `PID ${pid}`, cmdline, user, isSelf: pid === process.pid });
            };
            for (const line of stdout.split(/\r?\n/)) {
                if (line.startsWith('p')) { await flush(); pid = parseInt(line.slice(1), 10) || null; cmd = ''; user = ''; }
                else if (line.startsWith('c')) cmd = line.slice(1).trim();
                else if (line.startsWith('L')) user = line.slice(1).trim();
                else if (line.startsWith('u') && !user) user = line.slice(1).trim();
            }
            await flush();
        } catch {}
        if (!out.length) {
            try {
                const res = await exec('fuser', ['-m', mnt], { timeout: 5000 }).catch((e) => ({ stdout: e.stdout || '', stderr: e.stderr || '' }));
                for (const tok of `${res.stdout} ${res.stderr}`.split(/\s+/)) {
                    const pid = parseInt(tok.replace(/\D+$/, ''), 10);
                    if (!pid || seen.has(pid)) continue;
                    seen.add(pid);
                    let cmd = `PID ${pid}`;
                    let cmdline = null;
                    try { cmd = (await fs.readFile(`/proc/${pid}/comm`, 'utf8')).trim() || cmd; } catch {}
                    try { cmdline = (await fs.readFile(`/proc/${pid}/cmdline`, 'utf8')).split('\0').filter(Boolean).join(' ').trim() || null; } catch {}
                    out.push({ pid, command: cmd, cmdline, user: '', isSelf: pid === process.pid });
                }
            } catch {}
        }
    }
    return out.slice(0, 20);
}

app.post('/api/v1/places', async (req, res) => {
    try {
        const { action, uri, path: target, device, elevated, refresh } = req.body || {};
        if (action === 'kill-blockers') {
            if (!LINUX || process.env.NATIVE_APP !== 'true' || !['127.0.0.1', '::1', '::ffff:127.0.0.1'].includes(req.socket.remoteAddress)) return res.status(403).json({ error: 'Desktop only' });
            const drive = (await drives()).find(d => d.deviceNode === device);
            const mounts = drive ? [...new Set([...(drive.mountpoints || []), drive.path].filter(Boolean))] : [];
            const requested = Array.isArray(req.body?.pids)
                ? req.body.pids.map((p) => Number(p)).filter((p) => Number.isInteger(p) && p > 1)
                : (await findMountBlockers(mounts)).map((b) => b.pid);
            const sig = req.body?.force ? 'SIGKILL' : 'SIGTERM';
            const killed = [];
            const failed = [];
            for (const pid of requested) {
                if (pid <= 1 || pid === process.pid) continue;
                try { process.kill(pid, sig); killed.push(pid); }
                catch { failed.push(pid); }
            }
            if (killed.length) await new Promise((r) => setTimeout(r, 350));
            const remaining = mounts.length ? await findMountBlockers(mounts) : [];
            return res.json({ ok: true, killed, failed, blockers: remaining });
        }
        if (action === 'mount-block' || action === 'unmount-block') {
            if (!LINUX || process.env.NATIVE_APP !== 'true' || !['127.0.0.1', '::1', '::ffff:127.0.0.1'].includes(req.socket.remoteAddress)) return res.status(403).json({ error: 'Desktop only' });
            const drive = (await drives()).find(d => d.deviceNode === device);
            if (!drive || drive.hideFromUI || drive.mountpoints.some(p => p === '/' || !p.startsWith('/run/media/') && !p.startsWith('/media/') && !p.startsWith('/mnt/'))) return res.status(400).json({ error: 'Invalid or protected drive' });
            const mounting = action === 'mount-block';
            const ntfsMode = req.body?.ntfsMode || '';
            if (mounting === drive.isMounted) return res.status(409).json({ error: 'Drive state changed; refresh and retry' });
            if (mounting && ntfsMode) {
                const label = String(drive.label || drive.uuid || path.basename(drive.deviceNode)).replace(/[^a-zA-Z0-9._-]/g, '_');
                const base = await fs.access('/run/media').then(() => `/run/media/${USER}`, () => `/media/${USER}`);
                const mnt = `${base}/${label}`;
                let mountedPath = null;
                if (ntfsMode === 'ro') {
                    try {
                        const { stdout } = await exec('udisksctl', ['mount', '-b', drive.deviceNode, '-o', 'ro'], { timeout: 120000 });
                        mountedPath = stdout.split(' at ')[1]?.trim().replace(/\.$/, '') || null;
                    } catch {
                        await exec('pkexec', ['sh', '-c', `mkdir -p '${mnt.replace(/'/g, "'\\''")}' && mount -t ntfs-3g -o ro '${drive.deviceNode.replace(/'/g, "'\\''")}' '${mnt.replace(/'/g, "'\\''")}'`], { timeout: 120000 });
                        mountedPath = mnt;
                    }
                } else if (ntfsMode === 'ntfsfix') {
                    await exec('pkexec', ['ntfsfix', '-d', drive.deviceNode], { timeout: 120000 });
                    const { stdout } = await exec('udisksctl', ['mount', '-b', drive.deviceNode], { timeout: 120000 });
                    mountedPath = stdout.split(' at ')[1]?.trim().replace(/\.$/, '') || null;
                } else if (ntfsMode === 'remove_hiberfile') {
                    const uid = typeof process.getuid === 'function' ? process.getuid() : 1000;
                    const gid = typeof process.getgid === 'function' ? process.getgid() : 1000;
                    await exec('pkexec', ['sh', '-c', `mkdir -p '${mnt.replace(/'/g, "'\\''")}' && ntfs-3g -o remove_hiberfile,uid=${uid},gid=${gid},umask=0022 '${drive.deviceNode.replace(/'/g, "'\\''")}' '${mnt.replace(/'/g, "'\\''")}'`], { timeout: 120000 });
                    mountedPath = mnt;
                } else {
                    return res.status(400).json({ error: 'Invalid NTFS mount mode' });
                }
                return res.json({ ok: true, drives: await drives(await smartDevices()), mountedPath });
            }
            try {
                const { stdout } = await exec('udisksctl', [mounting ? 'mount' : 'unmount', '-b', drive.deviceNode], { timeout: 120000 });
                const mountedPath = mounting ? (stdout.split(' at ')[1]?.trim().replace(/\.$/, '') || null) : null;
                return res.json({ ok: true, drives: await drives(await smartDevices()), mountedPath });
            } catch (err) {
                const msg = err.stderr?.trim() || err.message || '';
                if (mounting && String(drive.fsType || '').toLowerCase() === 'ntfs' && /hibernat|windows is cached|unclean|dirty|wrong fs type|bad superblock|metadata kept/i.test(msg)) {
                    const hasBin = async (b) => exec('which', [b]).then(() => true, () => false);
                    return res.json({ ok: false, ntfsBlocked: true, device: drive.deviceNode, error: msg, hasNtfs3g: await hasBin('ntfs-3g'), hasNtfsfix: await hasBin('ntfsfix') });
                }
                if (!mounting && /busy|in use|errorunmounting/i.test(msg)) {
                    const mounts = [...new Set([...(drive.mountpoints || []), drive.path].filter(Boolean))];
                    const blockers = await findMountBlockers(mounts);
                    return res.json({ ok: false, unmountBusy: true, device: drive.deviceNode, mountpoints: mounts, error: msg, blockers });
                }
                throw err;
            }
        }
        if (action === 'mount') return res.json({ ok: true, ...(await mountMtp(uri)) });
        if (action === 'unmount') return res.json({ ok: true, ...(await unmountMtp(uri || target)) });
        if (action === 'smart') return res.json(await readSmart(device, { elevated: Boolean(elevated), refresh: Boolean(refresh) }));
        return res.status(400).json({ error: 'Invalid action' });
    } catch (err) {
        console.error('Places POST error:', err.message);
        return res.status(500).json({ error: err.stderr?.trim() || err.message });
    }
});