import { createReadStream, createWriteStream } from 'node:fs';
import { access, lstat, mkdir, readdir, readFile, rename, writeFile } from 'node:fs/promises';
import { spawn } from 'node:child_process';
import { dirname } from 'node:path';
import { createInterface } from 'node:readline';

const ROOT = '/home';
const LIST = './files.txt';
const OUTPUT = './app/cache/meta/home.json';
const CONCURRENCY = 128;
const INTERVAL = 1000;

function pack(st) {
	return {
		size: st.size,
		mtimeMs: st.mtimeMs,
		ctimeMs: st.ctimeMs,
		birthtimeMs: st.birthtimeMs,
		mode: st.mode,
		uid: st.uid,
		gid: st.gid,
		ino: st.ino,
	};
}

function join(dir, name) {
	return dir === '/' ? `/${name}` : `${dir}/${name}`;
}

function duration(secs) {
	if (!Number.isFinite(secs) || secs < 0) return '--';
	const total = Math.ceil(secs);
	if (total < 60) return `${total}s`;
	const mins = Math.floor(total / 60);
	if (mins < 60) return `${mins}m ${total % 60}s`;
	return `${Math.floor(mins / 60)}h ${mins % 60}m`;
}

function count(obj) {
	let n = 0;
	for (const key in obj) {
		if (Object.hasOwn(obj, key)) n++;
	}
	return n;
}

async function exists(target) {
	try {
		await access(target);
		return true;
	} catch {
		return false;
	}
}

function listFiles(root, out) {
	return new Promise((resolve, reject) => {
		const stream = createWriteStream(out);
		const child = spawn('find', [root, '(', '-type', 'f', '-o', '-type', 'l', ')'], {
			stdio: ['ignore', 'pipe', 'ignore'],
		});

		let closed = false;
		let ended = false;
		let failed = false;

		function fail(err) {
			if (failed) return;
			failed = true;
			stream.destroy();
			child.kill();
			reject(err);
		}

		function done() {
			if (!failed && closed && ended) resolve();
		}

		child.stdout.pipe(stream);
		child.on('error', fail);
		stream.on('error', fail);
		child.on('close', (code) => {
			if (code !== 0 && code !== 1) return fail(new Error(`find exited with code ${code}`));
			closed = true;
			done();
		});
		stream.on('finish', () => {
			ended = true;
			done();
		});
	});
}

async function group(list, root) {
	const dirs = new Map();
	const subdirs = new Map();
	let total = 0;

	function link(child) {
		let cur = child;
		while (cur.length > root.length && cur !== '/') {
			const slash = cur.lastIndexOf('/');
			const parent = slash > 0 ? cur.slice(0, slash) : '/';
			let set = subdirs.get(parent);
			if (!set) {
				set = new Set();
				subdirs.set(parent, set);
			}
			if (set.has(cur)) break;
			set.add(cur);
			cur = parent;
		}
	}

	const rl = createInterface({
		input: createReadStream(list, { encoding: 'utf8', highWaterMark: 1024 * 1024 }),
		crlfDelay: Infinity,
	});

	for await (const line of rl) {
		if (!line) continue;
		const slash = line.lastIndexOf('/');
		const dir = slash > 0 ? line.slice(0, slash) : '/';
		const name = line.slice(slash + 1);
		let names = dirs.get(dir);
		if (!names) {
			names = [];
			dirs.set(dir, names);
			link(dir);
		}
		names.push(name);
		total++;
	}

	for (const parent of subdirs.keys()) {
		if (!dirs.has(parent)) dirs.set(parent, []);
	}

	return { dirs, subdirs, total };
}

function limiter(max) {
	let active = 0;
	let head = 0;
	const waiters = [];

	function next() {
		active--;
		if (head < waiters.length) {
			const wake = waiters[head++];
			if (head === waiters.length) {
				waiters.length = 0;
				head = 0;
			} else if (head > 1024 && head * 2 >= waiters.length) {
				waiters.splice(0, head);
				head = 0;
			}
			active++;
			wake();
		}
	}

	return async function run(fn) {
		if (active >= max) await new Promise((resolve) => waiters.push(resolve));
		else active++;
		try {
			return await fn();
		} finally {
			next();
		}
	};
}

async function statOne(dir, name, files, stats, run) {
	try {
		const st = await run(() => lstat(join(dir, name)));
		files[name] = pack(st);
	} catch {
		stats.errors++;
	} finally {
		stats.scanned++;
	}
}

async function initial(dirs, subdirs, total) {
	const index = Object.create(null);
	const stats = { scanned: 0, errors: 0 };
	const totalDirs = dirs.size;
	const iter = dirs.entries();
	const run = limiter(CONCURRENCY);
	const start = performance.now();

	function render() {
		const elapsed = (performance.now() - start) / 1000;
		const pct = total > 0 ? (stats.scanned / total) * 100 : 100;
		const rate = elapsed > 0 ? stats.scanned / elapsed : 0;
		const eta = rate > 0 ? (total - stats.scanned) / rate : 0;
		const width = 28;
		const fill = Math.round((pct / 100) * width);
		const bar = '█'.repeat(fill) + '░'.repeat(width - fill);
		process.stdout.write(
			`\r\x1b[K[${bar}] ${pct.toFixed(1)}% | ${stats.scanned.toLocaleString()}/${total.toLocaleString()} files | ${Math.round(rate).toLocaleString()}/s | EST: ${duration(eta)}`
		);
	}

	const timer = setInterval(render, INTERVAL);

	async function worker() {
		while (true) {
			const next = iter.next();
			if (next.done) return;
			const [dir, names] = next.value;
			let st;
			try {
				st = await run(() => lstat(dir));
			} catch {
				stats.errors += names.length;
				stats.scanned += names.length;
				continue;
			}
			const files = Object.create(null);
			const len = names.length;
			if (len) {
				const jobs = new Array(len);
				for (let i = 0; i < len; i++) jobs[i] = statOne(dir, names[i], files, stats, run);
				await Promise.all(jobs);
			}
			const children = subdirs.get(dir);
			index[dir] = {
				mtimeMs: st.mtimeMs,
				subdirs: children ? Array.from(children) : [],
				files,
			};
		}
	}

	const workers = new Array(Math.min(CONCURRENCY, Math.max(1, totalDirs)));
	for (let i = 0; i < workers.length; i++) workers[i] = worker();
	await Promise.all(workers);

	clearInterval(timer);
	render();
	process.stdout.write('\n');

	return { index, dirs: totalDirs, skipped: 0, scanned: stats.scanned, errors: stats.errors };
}

async function incremental(root, old) {
	const index = Object.create(null);
	const queue = [root];
	const stats = { scanned: 0, dirs: 0, skipped: 0, errors: 0 };
	const run = limiter(CONCURRENCY);
	let active = 0;

	function render() {
		process.stdout.write(`\r\x1b[KTotal files scanned: ${stats.scanned.toLocaleString()}`);
	}

	const timer = setInterval(render, INTERVAL);

	await new Promise((resolve) => {
		function drain() {
			while (active < CONCURRENCY && queue.length) {
				const dir = queue.pop();
				active++;
				scan(dir).finally(() => {
					active--;
					if (!queue.length && !active) resolve();
					else drain();
				});
			}
		}

		async function scan(dir) {
			let st;
			try {
				st = await run(() => lstat(dir));
			} catch {
				stats.errors++;
				return;
			}
			if (!st.isDirectory()) return;

			const cached = old[dir];
			if (
				cached &&
				typeof cached.mtimeMs === 'number' &&
				cached.mtimeMs === st.mtimeMs &&
				Array.isArray(cached.subdirs) &&
				cached.files &&
				typeof cached.files === 'object'
			) {
				index[dir] = cached;
				stats.skipped++;
				stats.scanned += count(cached.files);
				for (let i = 0; i < cached.subdirs.length; i++) queue.push(cached.subdirs[i]);
				return;
			}

			let entries;
			try {
				entries = await run(() => readdir(dir, { withFileTypes: true }));
			} catch {
				stats.errors++;
				return;
			}

			stats.dirs++;
			const files = Object.create(null);
			const subdirs = [];
			const jobs = [];

			for (let i = 0; i < entries.length; i++) {
				const entry = entries[i];
				if (entry.isDirectory()) {
					const full = join(dir, entry.name);
					subdirs.push(full);
					queue.push(full);
				} else if (entry.isFile() || entry.isSymbolicLink()) {
					jobs.push(statOne(dir, entry.name, files, stats, run));
				}
			}

			if (jobs.length) await Promise.all(jobs);
			index[dir] = { mtimeMs: st.mtimeMs, subdirs, files };
		}

		drain();
	});

	clearInterval(timer);
	render();
	process.stdout.write('\n');

	return { index, dirs: stats.dirs, skipped: stats.skipped, scanned: stats.scanned, errors: stats.errors };
}

async function readCache(file) {
	if (!(await exists(file))) return null;
	try {
		const data = JSON.parse(await readFile(file, 'utf8'));
		return data && typeof data === 'object' ? data : null;
	} catch {
		return null;
	}
}

async function main() {
	const start = performance.now();
	const old = await readCache(OUTPUT);
	let result;

	if (!old) {
		console.log(`1/3 Running find ${ROOT} -> ${LIST}...`);
		await listFiles(ROOT, LIST);
		console.log(`2/3 Indexing ${LIST}...`);
		const { dirs, subdirs, total } = await group(LIST, ROOT);
		console.log(`3/3 Scanning ${total.toLocaleString()} files across ${dirs.size.toLocaleString()} directories...`);
		result = await initial(dirs, subdirs, total);
	} else {
		result = await incremental(ROOT, old);
	}

	await mkdir(dirname(OUTPUT), { recursive: true });
	const tmp = `${OUTPUT}.${process.pid}.tmp`;
	await writeFile(tmp, JSON.stringify(result.index));
	await rename(tmp, OUTPUT);

	const elapsed = ((performance.now() - start) / 1000).toFixed(2);
	console.log(
		`Done in ${elapsed}s | Dirs scanned: ${result.dirs.toLocaleString()} | Dirs cached: ${result.skipped.toLocaleString()} | Errors: ${result.errors.toLocaleString()}`
	);
}

main().catch((err) => {
	console.error('\nFatal error:', err);
	process.exit(1);
});
