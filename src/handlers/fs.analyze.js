import { readFile } from 'node:fs/promises';
import path from 'node:path';
import { cacheDir, fmtBytes } from '../utils/shared.js';

const OUTPUT_FILE = path.join(cacheDir('meta'), 'home.json');

const CATEGORIES = [
  {
    name: 'npm / node_modules',
    match: (p) =>
      p.includes('/node_modules') ||
      p.includes('/.npm') ||
      p.includes('/.cache/npm'),
  },
  {
    name: 'pnpm',
    match: (p) =>
      p.includes('/.local/share/pnpm') ||
      p.includes('/.pnpm-store') ||
      p.includes('/.cache/pnpm'),
  },
  {
    name: 'Yarn',
    match: (p) =>
      p.includes('/.yarn') ||
      p.includes('/.cache/yarn'),
  },
  {
    name: 'Bun',
    match: (p) => p.includes('/.bun'),
  },
  {
    name: 'yay / paru (AUR)',
    match: (p) =>
      p.includes('/.cache/yay') ||
      p.includes('/.cache/paru'),
  },
  {
    name: 'pacman (in /home)',
    match: (p) => p.includes('/pacman'),
  },
  {
    name: 'Git repositories (.git)',
    match: (p) => p.endsWith('/.git') || p.includes('/.git/'),
  },
  {
    name: 'Python (pip / venv / conda)',
    match: (p) =>
      p.includes('/.cache/pip') ||
      p.includes('/site-packages') ||
      p.includes('/.venv') ||
      p.includes('/venv/') ||
      p.includes('/miniconda') ||
      p.includes('/anaconda'),
  },
  {
    name: 'Rust (cargo / rustup)',
    match: (p) =>
      p.includes('/.cargo') ||
      p.includes('/.rustup') ||
      p.includes('/target/debug') ||
      p.includes('/target/release'),
  },
  {
    name: 'Go (pkg / cache)',
    match: (p) =>
      p.includes('/go/pkg') ||
      p.includes('/.cache/go-build'),
  },
  {
    name: 'Java / Android (gradle / m2)',
    match: (p) =>
      p.includes('/.gradle') ||
      p.includes('/.m2/repository'),
  },
  {
    name: 'Flatpak / Snap',
    match: (p) =>
      p.includes('/.local/share/flatpak') ||
      p.includes('/.var/app') ||
      p.includes('/snap/'),
  },
  {
    name: 'Other ~/.cache',
    match: (p) => p.includes('/.cache'),
  },
];

function formatBytes(bytes) {
  return fmtBytes(bytes, 2);
}

export async function analyzeStorage(jsonPath = OUTPUT_FILE) {
  const start = performance.now();
  const index = JSON.parse(await readFile(jsonPath, 'utf8'));

  const totals = new Map(
    CATEGORIES.map((c) => [c.name, { bytes: 0, files: 0, dirs: 0 }])
  );
  const seenInodes = new Set();
  const mediaTotals = new Map([
    ['videos', { bytes: 0, files: 0, dirs: new Set(), extensions: ['.mp4', '.mkv', '.avi', '.mov', '.webm', '.m4v', '.wmv', '.flv', '.mpeg', '.mpg', '.ts'] }],
    ['photos', { bytes: 0, files: 0, dirs: new Set(), extensions: ['.jpg', '.jpeg', '.png', '.gif', '.webp', '.bmp', '.tif', '.tiff', '.svg', '.heic', '.heif', '.raw'] }],
    ['audio', { bytes: 0, files: 0, dirs: new Set(), extensions: ['.mp3', '.flac', '.wav', '.ogg', '.opus', '.m4a', '.aac', '.wma', '.m3u', '.m3u8', '.pls'] }],
    ['archives', { bytes: 0, files: 0, dirs: new Set(), extensions: ['.zip', '.rar', '.7z', '.tar', '.gz', '.xz', '.bz2', '.iso', '.deb', '.rpm', '.apk'] }],
    ['docs', { bytes: 0, files: 0, dirs: new Set(), extensions: ['.pdf', '.doc', '.docx', '.txt', '.md', '.rtf', '.odt', '.xls', '.xlsx', '.csv', '.ppt', '.pptx', '.epub'] }],
    ['other', { bytes: 0, files: 0, dirs: new Set(), extensions: [] }],
  ]);

  let grandTotalBytes = 0;
  let grandTotalFiles = 0;
  let hardlinksSkipped = 0;

  for (const dirPath in index) {
    const entry = index[dirPath];
    const files = entry.files;

    // Match directory against categories once
    let matchedBucket = null;
    for (let i = 0; i < CATEGORIES.length; i++) {
      if (CATEGORIES[i].match(dirPath)) {
        matchedBucket = totals.get(CATEGORIES[i].name);
        matchedBucket.dirs++;
        break;
      }
    }

    for (const fileName in files) {
      const st = files[fileName];
      grandTotalFiles++;

      if (st.ino && seenInodes.has(st.ino)) {
        hardlinksSkipped++;
        continue;
      }
      if (st.ino) seenInodes.add(st.ino);

      const size = st.size || 0;
      grandTotalBytes += size;

      if (matchedBucket) {
        matchedBucket.bytes += size;
        matchedBucket.files++;
      }

      const lowerName = fileName.toLowerCase();
      let mediaBucket = null;
      for (const [id, media] of mediaTotals) {
        if (id !== 'other' && media.extensions.some((ext) => lowerName.endsWith(ext))) {
          mediaBucket = mediaTotals.get(id);
          break;
        }
      }
      mediaBucket ??= mediaTotals.get('other');
      mediaBucket.bytes += size;
      mediaBucket.files++;
      mediaBucket.dirs.add(dirPath);
    }
  }

  const rows = Array.from(totals.entries())
    .filter(([, stats]) => stats.bytes > 0)
    .sort((a, b) => b[1].bytes - a[1].bytes)
    .map(([category, stats]) => ({
      Category: category,
      Size: formatBytes(stats.bytes),
      '% of /home': `${((stats.bytes / (grandTotalBytes || 1)) * 100).toFixed(1)}%`,
      Files: stats.files.toLocaleString(),
      Dirs: stats.dirs.toLocaleString(),
    }));

  const elapsedMs = (performance.now() - start).toFixed(1);

  const mediaCategories = Array.from(mediaTotals.entries()).map(([id, stats]) => ({
    id,
    bytes: stats.bytes,
    files: stats.files,
    dirs: stats.dirs.size,
  }));

  const devCacheCategories = rows.map((row) => ({
    category: row.Category,
    bytes: Array.from(totals.entries()).find(([name]) => name === row.Category)?.[1].bytes ?? 0,
    files: Array.from(totals.entries()).find(([name]) => name === row.Category)?.[1].files ?? 0,
    dirs: Array.from(totals.entries()).find(([name]) => name === row.Category)?.[1].dirs ?? 0,
  }));

  return {
    rows,
    mediaCategories,
    devCacheCategories,
    grandTotalBytes,
    grandTotalFiles,
    hardlinksSkipped,
    elapsedMs,
  };
}