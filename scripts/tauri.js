import { chmodSync, copyFileSync, cpSync, existsSync, mkdirSync, readFileSync, rmSync } from "node:fs";
import { execFileSync, spawnSync, spawn } from "node:child_process";
import net from "node:net";
import path from "node:path";
import { fileURLToPath } from "node:url";

const root = path.resolve(path.dirname(fileURLToPath(import.meta.url)), "..");
const args = process.argv.slice(2);
const mode = args.shift();
if (!["dev", "build"].includes(mode)) throw new Error("Usage: node scripts/tauri.js <dev|build> [-f a,b] [-t triple]");

function portFree(port) {
	return new Promise((resolve) => {
		const srv = net.createServer();
		srv.once("error", () => resolve(false));
		srv.once("listening", () => srv.close(() => resolve(true)));
		srv.listen(port, "127.0.0.1");
	});
}

function findPids(port) {
	const win = process.platform === "win32";
	const cmds = win
		? [["cmd", ["/c", `netstat -ano | findstr :${port} | findstr LISTENING`]]]
		: [
				["lsof", ["-nP", "-t", `-iTCP:${port}`, "-sTCP:LISTEN"]],
				["fuser", ["-n", "tcp", String(port)]],
			];
	for (const [bin, cmdArgs] of cmds) {
		try {
			const raw = execFileSync(bin, cmdArgs, { stdio: ["ignore", "pipe", "ignore"], encoding: "utf8" });
			const nums = win
				? raw.split(/\r?\n/).map((line) => Number(line.trim().split(/\s+/).pop()))
				: raw.trim().split(/\s+/).map(Number);
			const pids = [...new Set(nums.filter((pid) => Number.isInteger(pid) && pid > 0 && pid !== process.pid))];
			if (pids.length) return pids;
		} catch {}
	}
	return [];
}

async function freePort(port) {
	if (!port || (await portFree(port))) return;
	const win = process.platform === "win32";
	const pids = findPids(port);
	for (const pid of pids) {
		console.log(`Killing process ${pid} on port ${port}...`);
		try {
			if (win) execFileSync("taskkill", ["/F", "/PID", String(pid)], { stdio: "ignore" });
			else process.kill(pid, "SIGKILL");
		} catch {}
	}
	const end = Date.now() + 2000;
	while (Date.now() < end) {
		if (await portFree(port)) return;
		await new Promise((r) => setTimeout(r, 50));
	}
}

function readEnvPort(file) {
	try {
		const raw = readFileSync(file, "utf8");
		for (const line of raw.split(/\r?\n/)) {
			const match = /^\s*(?:export\s+)?APP_PORT\s*=\s*["']?(\d+)["']?/.exec(line);
			if (match) return Number(match[1]);
		}
	} catch {}
	return 0;
}

function devPorts() {
	const list = [];
	const backend = readEnvPort(path.join(root, ".env"));
	if (backend > 0) list.push(backend);
	try {
		const cfg = JSON.parse(readFileSync(path.join(root, "tauri", "tauri.conf.json"), "utf8"));
		const url = cfg?.build?.devUrl;
		if (url) {
			const parsed = new URL(url);
			const dev = Number(parsed.port) || (parsed.protocol === "https:" ? 443 : 80);
			if (dev > 0 && !list.includes(dev)) list.push(dev);
		}
	} catch {}
	return list;
}

const features = [];
let target;
const rest = [];

for (let i = 0; i < args.length; i += 1) {
	const flag = args[i];
	if (flag === "-f" || flag === "--features") {
		features.push(...(args[++i] || "").split(",").map((item) => item.trim()).filter(Boolean));
	} else if (flag.startsWith("--features=")) {
		features.push(...flag.slice(11).split(",").map((item) => item.trim()).filter(Boolean));
	} else if (flag === "-t" || flag === "--target") {
		target = args[++i];
	} else if (flag.startsWith("--target=")) {
		target = flag.slice(9);
	} else {
		rest.push(flag);
	}
}

const host = execFileSync("rustc", ["-vV"], { encoding: "utf8" }).match(/^host: (.+)$/m)?.[1];
if (!host) throw new Error("Unable to determine Rust host target");
target = target || process.env.TAURI_ENV_TARGET_TRIPLE || host;

const source = process.env.NODE_SIDECAR_PATH || process.execPath;
if (!process.env.NODE_SIDECAR_PATH && target !== host) {
	throw new Error(`Cross-compiling requires NODE_SIDECAR_PATH (${target})`);
}

function stageDeps() {
	const stage = path.join(root, "tauri", ".bundle", "node_modules");
	rmSync(stage, { recursive: true, force: true });
	mkdirSync(stage, { recursive: true });
	const pkg = JSON.parse(readFileSync(path.join(root, "package.json"), "utf8"));
	const lock = JSON.parse(readFileSync(path.join(root, "package-lock.json"), "utf8"));
	const queue = Object.keys(pkg.dependencies || {});
	const seen = new Set();
	while (queue.length) {
		const name = queue.shift();
		if (seen.has(name)) continue;
		const entry = lock.packages?.[`node_modules/${name}`];
		if (!entry) continue;
		const src = path.join(root, "node_modules", name);
		if (!existsSync(src)) continue;
		seen.add(name);
		const dst = path.join(stage, name);
		mkdirSync(path.dirname(dst), { recursive: true });
		cpSync(src, dst, { recursive: true, dereference: true });
		for (const dep of Object.keys({ ...(entry.dependencies || {}), ...(entry.optionalDependencies || {}) })) {
			queue.push(dep);
		}
	}
}

const binaries = path.join(root, "tauri", "binaries");
const destination = path.join(binaries, `node-${target}`);
mkdirSync(binaries, { recursive: true });
copyFileSync(source, destination);
chmodSync(destination, 0o755);
stageDeps();

const env = { ...process.env, PUBLIC_APP_HOST: "", TAURI_ENV_TARGET_TRIPLE: target };

let views;
if (mode === "dev") {
	for (const port of devPorts()) await freePort(port);
	views = spawn("npm", ["run", "views:dev"], { cwd: root, env, stdio: "inherit" });
} else {
	const build = spawnSync("npm", ["run", "views:build"], { cwd: root, env, stdio: "inherit" });
	if (build.error) throw build.error;
	if (build.status) process.exit(build.status);
}

const cmd = ["tauri", mode, ...rest];
if (features.length) cmd.push("--features", features.join(","));
if (target) cmd.push("--target", target);

const result = spawnSync("npx", cmd, { cwd: path.join(root, "tauri"), env, stdio: "inherit" });
views?.kill();
if (result.error) throw result.error;
process.exitCode = result.status ?? 1;