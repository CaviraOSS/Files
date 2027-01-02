import { isTauri, tauriInvoke, tauriListen } from "#lib/utils/api.js";
import { AnsiTerm } from "#lib/utils/ansiTerm.js";

let seq = 0;
let initialized = false;
const listeners = new Set();

function notify(id) {
	for (const fn of listeners) fn(id);
}

class TerminalStore {
	sessions = $state([]);
	dockOpen = $state(false);
	activeDockId = $state(null);
	dockHeight = $state(260);
	dockMaximized = $state(false);
	draggingId = $state(null);
	terms = new Map();

	dockSessions = $derived(this.sessions.filter((s) => s.placement !== "tab"));

	subscribe(fn) {
		listeners.add(fn);
		return () => listeners.delete(fn);
	}

	ensureInit() {
		if (initialized || !isTauri) return;
		initialized = true;
		tauriListen("terminal-output", (ev) => {
			const p = ev?.payload;
			if (!p?.id || !p?.data) return;
			const emu = this.terms.get(p.id);
			if (!emu) return;
			emu.write(p.data);
			notify(p.id);
		}).catch(() => {});

		tauriListen("terminal-exit", (ev) => {
			const p = ev?.payload;
			if (!p?.id) return;
			const emu = this.terms.get(p.id);
			if (emu) {
				emu.write(`\r\n\x1b[90m[Process exited${p.code != null ? ` (${p.code})` : ""}]\x1b[0m\r\n`);
			}
			this.sessions = this.sessions.map((s) => (s.id === p.id ? { ...s, exited: true } : s));
			notify(p.id);
		}).catch(() => {});
	}

	getTerm(id) {
		return id ? this.terms.get(id) || null : null;
	}

	getSession(id) {
		return id ? this.sessions.find((s) => s.id === id) || null : null;
	}

	async createSession(cwd = "/", cols = 90, rows = 14, placement = "dock") {
		this.ensureInit();
		seq += 1;
		const id = `term-${Date.now()}-${seq}`;
		const emu = new AnsiTerm(cols, rows);
		emu.onTitle = (title) => {
			if (!title) return;
			this.sessions = this.sessions.map((s) => (s.id === id ? { ...s, subtitle: title } : s));
		};
		this.terms.set(id, emu);
		const isSsh = /^(sftp|scp):\/\//i.test(cwd || "");
		const entry = {
			id,
			title: isSsh ? "SSH" : "Shell",
			kind: isSsh ? "ssh" : "local",
			exited: false,
			cwd,
			placement,
		};
		this.sessions = [...this.sessions, entry];
		if (placement === "dock") {
			this.activeDockId = id;
		}
		notify(id);

		if (isTauri) {
			try {
				const res = await tauriInvoke("terminal_spawn", { id, cwd: cwd || "", cols, rows });
				this.sessions = this.sessions.map((s) =>
					s.id === id ? { ...s, title: res?.title || s.title, kind: res?.kind || s.kind } : s,
				);
			} catch (err) {
				emu.write(`\x1b[31m${err?.message || err || "Failed to spawn terminal"}\x1b[0m\r\n`);
				this.sessions = this.sessions.map((s) => (s.id === id ? { ...s, exited: true } : s));
			}
			notify(id);
		}
		return this.getSession(id);
	}

	promoteToTab(id) {
		const idx = this.sessions.findIndex((s) => s.id === id);
		if (idx < 0) return null;
		const target = this.sessions[idx];
		this.sessions = this.sessions.map((s) => (s.id === id ? { ...s, placement: "tab" } : s));
		if (this.activeDockId === id) {
			const remaining = this.sessions.filter((s) => s.placement !== "tab");
			this.activeDockId = remaining.length ? remaining[remaining.length - 1].id : null;
			if (!remaining.length) this.dockOpen = false;
		}
		return target;
	}

	write(id, data) {
		if (!id || !isTauri || !data) return;
		tauriInvoke("terminal_write", { id, data }).catch(() => {});
	}

	resize(id, cols, rows) {
		const emu = this.terms.get(id);
		if (emu) emu.resize(cols, rows);
		if (isTauri) tauriInvoke("terminal_resize", { id, cols, rows }).catch(() => {});
	}

	clear(id) {
		const emu = this.terms.get(id);
		if (emu) emu.clear();
		this.write(id, "\x0c");
		notify(id);
	}

	kill(id) {
		if (!id) return;
		if (isTauri) tauriInvoke("terminal_kill", { id }).catch(() => {});
		this.terms.delete(id);
		const prevDock = this.sessions.filter((s) => s.placement !== "tab");
		const prevIdx = prevDock.findIndex((s) => s.id === id);
		this.sessions = this.sessions.filter((s) => s.id !== id);
		if (this.activeDockId === id) {
			const nextDock = this.sessions.filter((s) => s.placement !== "tab");
			this.activeDockId = nextDock.length ? nextDock[Math.min(prevIdx, nextDock.length - 1)].id : null;
			if (!nextDock.length) this.dockOpen = false;
		}
		notify(id);
	}
}

export const terminalStore = new TerminalStore();
