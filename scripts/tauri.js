import { execFileSync, spawn, spawnSync } from "node:child_process";
import { readFileSync } from "node:fs";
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
	for (const pid of findPids(port)) {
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

function devPort() {
	try {
		const cfg = JSON.parse(readFileSync(path.join(root, "tauri", "tauri.conf.json"), "utf8"));
		const url = cfg?.build?.devUrl;
		if (url) {
			const parsed = new URL(url);
			return Number(parsed.port) || (parsed.protocol === "https:" ? 443 : 80);
		}
	} catch {}
	return 0;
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

const env = { ...process.env, PUBLIC_APP_HOST: "" };
if (target) env.TAURI_ENV_TARGET_TRIPLE = target;

const isWin = process.platform === "win32";
const npmBin = isWin ? "npm.cmd" : "npm";
const npxBin = isWin ? "npx.cmd" : "npx";
const spawnOpts = isWin ? { shell: true } : {};

let views;
if (mode === "dev") {
	const port = devPort();
	if (port) await freePort(port);
	views = spawn(npmBin, ["run", "views:dev"], { cwd: root, env, stdio: "inherit", ...spawnOpts });
} else {
	const build = spawnSync(npmBin, ["run", "views:build"], { cwd: root, env, stdio: "inherit", ...spawnOpts });
	if (build.error) throw build.error;
	if (build.status) process.exit(build.status);
}

const cmd = ["tauri", mode, ...rest];
if (features.length) cmd.push("--features", features.join(","));
if (target) cmd.push("--target", target);

const result = spawnSync(npxBin, cmd, { cwd: path.join(root, "tauri"), env, stdio: "inherit", ...spawnOpts });
views?.kill();
if (result.error) throw result.error;
process.exitCode = result.status ?? 1;
