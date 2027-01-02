<script>
	import { onMount, tick } from "svelte";
	import icons from "#lib/icons";
	import Button from "#lib/components/Button.svelte";
	import { terminalStore } from "#lib/utils/terminalStore.svelte.js";

	let {
		cwd = "/",
		fullMode = false,
		inSplit = false,
		termId = null,
		onClose = () => {},
		class: cls = "",
	} = $props();

	let draggingResize = $state(false);
	let htmlOutput = $state("");
	let focused = $state(true);
	let bodyEl = $state(null);
	let termWrapEl = $state(null);
	let measureEl = $state(null);
	let resizeTimer = null;
	let rafPending = false;

	const currentId = $derived(fullMode ? termId : terminalStore.activeDockId);
	const currentSession = $derived(terminalStore.getSession(currentId));
	const dockTabs = $derived(terminalStore.dockSessions);

	function calcGrid() {
		if (!bodyEl) return { cols: 90, rows: 14 };
		const cw = measureEl ? measureEl.getBoundingClientRect().width / 10 : 7.4;
		const ch = 18;
		const rect = bodyEl.getBoundingClientRect();
		const cols = Math.max(24, Math.floor((rect.width - 24) / Math.max(cw, 5)));
		const rows = Math.max(5, Math.floor((rect.height - 16) / ch));
		return { cols, rows };
	}

	function scheduleRender() {
		if (rafPending) return;
		rafPending = true;
		requestAnimationFrame(() => {
			rafPending = false;
			const emu = terminalStore.getTerm(currentId);
			htmlOutput = emu ? emu.renderHtml(focused) : "";
			if (bodyEl) bodyEl.scrollTop = bodyEl.scrollHeight;
		});
	}

	async function newDockTab() {
		const { cols, rows } = calcGrid();
		await terminalStore.createSession(cwd, cols, rows, "dock");
		scheduleRender();
		await tick();
		termWrapEl?.focus();
	}

	function handleKeydown(e) {
		if (e.key === "F4") return;
		if (e.ctrlKey && e.shiftKey && e.key.toLowerCase() === "v") {
			e.preventDefault();
			navigator.clipboard?.readText?.().then((txt) => terminalStore.write(currentId, txt)).catch(() => {});
			return;
		}
		if (e.ctrlKey && !e.shiftKey && e.key.toLowerCase() === "c") {
			const sel = window.getSelection?.()?.toString?.() || "";
			if (sel) {
				e.preventDefault();
				navigator.clipboard?.writeText?.(sel).catch(() => {});
				return;
			}
			e.preventDefault();
			terminalStore.write(currentId, "\x03");
			return;
		}
		if (e.ctrlKey && !e.shiftKey && e.key.toLowerCase() === "v") {
			e.preventDefault();
			navigator.clipboard?.readText?.().then((txt) => terminalStore.write(currentId, txt)).catch(() => {});
			return;
		}
		if (e.ctrlKey && !e.altKey && !e.metaKey && e.key.length === 1) {
			const code = e.key.toLowerCase().charCodeAt(0);
			if (code >= 97 && code <= 122) {
				e.preventDefault();
				e.stopPropagation();
				terminalStore.write(currentId, String.fromCharCode(code - 96));
				return;
			}
		}

		let seqOut = null;
		switch (e.key) {
			case "Enter": seqOut = "\r"; break;
			case "Backspace": seqOut = "\x7f"; break;
			case "Tab": seqOut = "\t"; break;
			case "Escape": seqOut = "\x1b"; break;
			case "ArrowUp": seqOut = "\x1b[A"; break;
			case "ArrowDown": seqOut = "\x1b[B"; break;
			case "ArrowRight": seqOut = "\x1b[C"; break;
			case "ArrowLeft": seqOut = "\x1b[D"; break;
			case "Home": seqOut = "\x1b[H"; break;
			case "End": seqOut = "\x1b[F"; break;
			case "PageUp": seqOut = "\x1b[5~"; break;
			case "PageDown": seqOut = "\x1b[6~"; break;
			case "Delete": seqOut = "\x1b[3~"; break;
			default:
				if (!e.ctrlKey && !e.altKey && !e.metaKey && e.key.length === 1) {
					seqOut = e.key;
				}
		}
		if (seqOut !== null) {
			e.preventDefault();
			e.stopPropagation();
			terminalStore.write(currentId, seqOut);
		}
	}

	function syncResize() {
		clearTimeout(resizeTimer);
		resizeTimer = setTimeout(() => {
			if (!bodyEl) return;
			const { cols, rows } = calcGrid();
			if (fullMode && currentId) {
				terminalStore.resize(currentId, cols, rows);
			} else {
				for (const s of terminalStore.dockSessions) {
					terminalStore.resize(s.id, cols, rows);
				}
			}
			scheduleRender();
		}, 40);
	}

	function onDragResizeStart(e) {
		e.preventDefault();
		draggingResize = true;
		const startY = e.clientY;
		const startH = terminalStore.dockHeight;
		const onMove = (ev) => {
			const maxH = Math.floor(window.innerHeight * 0.72);
			terminalStore.dockHeight = Math.max(140, Math.min(maxH, startH + (startY - ev.clientY)));
			terminalStore.dockMaximized = false;
			syncResize();
		};
		const onUp = () => {
			draggingResize = false;
			window.removeEventListener("pointermove", onMove);
			window.removeEventListener("pointerup", onUp);
			syncResize();
		};
		window.addEventListener("pointermove", onMove);
		window.addEventListener("pointerup", onUp);
	}

	function onTermTabDragStart(e, id) {
		terminalStore.draggingId = id;
		if (e.dataTransfer) {
			e.dataTransfer.setData("application/x-cavira-terminal", id);
			e.dataTransfer.setData("text/plain", id);
			e.dataTransfer.effectAllowed = "move";
		}
	}

	function onTermTabDragEnd() {
		terminalStore.draggingId = null;
	}

	$effect(() => {
		currentId;
		scheduleRender();
	});

	onMount(() => {
		terminalStore.ensureInit();
		const unsub = terminalStore.subscribe((changedId) => {
			if (changedId === currentId) scheduleRender();
		});

		const ro = new ResizeObserver(syncResize);
		if (bodyEl) ro.observe(bodyEl);

		tick().then(() => {
			if (!fullMode && terminalStore.dockSessions.length === 0) {
				newDockTab();
			} else {
				syncResize();
				scheduleRender();
				termWrapEl?.focus();
			}
		});

		return () => {
			unsub();
			ro.disconnect();
			clearTimeout(resizeTimer);
		};
	});
</script>

<div
	style:height={fullMode ? undefined : terminalStore.dockMaximized ? "58vh" : `${terminalStore.dockHeight}px`}
	class="{fullMode ? (inSplit ? 'grow min-w-0 min-h-0 rounded-xl' : 'grow min-h-0 mr-2 mb-2 rounded-2xl') : 'shrink-0 rounded-sm'} flex flex-col bg-zinc-950/50 overflow-hidden {cls}">
	{#if !fullMode}
		<!-- svelte-ignore a11y_no_static_element_interactions -->
		<div
			onpointerdown={onDragResizeStart}
			ondblclick={() => { terminalStore.dockMaximized = false; terminalStore.dockHeight = 260; syncResize(); }}
			title="Drag to resize · Double-click to reset"
			class="h-1.5 w-full cursor-row-resize shrink-0 flex items-center justify-center group hover:bg-white/5 transition-colors">
			<div class="w-10 h-0.5 rounded-full {draggingResize ? 'bg-zinc-300' : 'bg-white/10 group-hover:bg-white/30'} transition-colors"></div>
		</div>
	{/if}

	<div class="h-10 px-2.5 flex items-center justify-between gap-2 border-b border-white/5 shrink-0 select-none">
		<div class="flex items-center gap-1 min-w-0 overflow-x-auto scrollbar-none">
			<span class="text-zinc-400 px-1 shrink-0">{@html icons.get("terminal", "size-4")}</span>
			{#if fullMode}
				{#if currentSession}
					<div class="flex items-center gap-1.5 px-2.5 py-1 rounded-full bg-white/10 text-xs text-white truncate">
						{#if currentSession.kind === "ssh"}
							<span class="size-1.5 rounded-full bg-emerald-400 shrink-0"></span>
						{:else if currentSession.kind === "smb"}
							<span class="size-1.5 rounded-full bg-amber-400 shrink-0"></span>
						{:else if currentSession.kind === "s3"}
							<span class="size-1.5 rounded-full bg-purple-400 shrink-0"></span>
						{:else if currentSession.kind === "webdav"}
							<span class="size-1.5 rounded-full bg-cyan-400 shrink-0"></span>
						{:else if currentSession.kind === "adb"}
							<span class="size-1.5 rounded-full bg-sky-400 shrink-0"></span>
						{/if}
						<span class="truncate">{currentSession.title}{currentSession.exited ? " (exited)" : ""}</span>
					</div>
				{/if}
			{:else}
				{#each dockTabs as s (s.id)}
					{@const active = s.id === terminalStore.activeDockId}
					<div
						role="tab"
						tabindex="0"
						aria-selected={active}
						draggable="true"
						ondragstart={(e) => onTermTabDragStart(e, s.id)}
						ondragend={onTermTabDragEnd}
						title="Drag to tab bar to open full mode"
						class="group flex items-center gap-1 pl-2.5 pr-1 py-1 rounded-full text-xs transition-colors shrink-0 cursor-grab active:cursor-grabbing {active ? 'bg-white/12 text-white' : 'bg-white/4 text-zinc-400 hover:bg-white/8 hover:text-zinc-200'}">
						<button
							type="button"
							onclick={() => {
								terminalStore.activeDockId = s.id;
								scheduleRender();
								termWrapEl?.focus();
							}}
							class="flex items-center gap-1.5 cursor-pointer max-w-44 truncate">
							{#if s.kind === "ssh"}
								<span class="size-1.5 rounded-full bg-emerald-400 shrink-0"></span>
							{:else if s.kind === "smb"}
								<span class="size-1.5 rounded-full bg-amber-400 shrink-0"></span>
							{:else if s.kind === "s3"}
								<span class="size-1.5 rounded-full bg-purple-400 shrink-0"></span>
							{:else if s.kind === "webdav"}
								<span class="size-1.5 rounded-full bg-cyan-400 shrink-0"></span>
							{:else if s.kind === "adb"}
								<span class="size-1.5 rounded-full bg-sky-400 shrink-0"></span>
							{/if}
							<span class="truncate">{s.title}{s.exited ? " (exited)" : ""}</span>
						</button>
						<button
							type="button"
							aria-label="Kill terminal"
							onclick={(e) => {
								e.stopPropagation();
								terminalStore.kill(s.id);
								if (terminalStore.dockSessions.length === 0) onClose();
							}}
							class="p-1 rounded-full text-zinc-500 hover:text-white hover:bg-white/15 cursor-pointer">
							{@html icons.get("x", "size-3")}
						</button>
					</div>
				{/each}
				<Button
					variant="raw"
					size="none"
					title="New terminal in current directory"
					aria-label="New terminal"
					onclick={newDockTab}
					class="p-1.5 rounded-md text-zinc-400 hover:bg-zinc-900 hover:text-white transition-colors shrink-0 cursor-pointer">
					{@html icons.get("plus", "size-4")}
				</Button>
			{/if}
		</div>

		<div class="flex items-center gap-0.5 shrink-0">
			<Button
				variant="raw"
				size="none"
				title="Clear terminal"
				aria-label="Clear terminal"
				onclick={() => {
					if (currentId) terminalStore.clear(currentId);
					termWrapEl?.focus();
				}}
				class="p-1.5 rounded-md text-zinc-400 hover:bg-zinc-900 hover:text-white transition-colors shrink-0 cursor-pointer">
				{@html icons.get("trash", "size-4")}
			</Button>
			{#if !fullMode}
				<Button
					variant="raw"
					size="none"
					title={terminalStore.dockMaximized ? "Restore panel size" : "Maximize panel"}
					aria-label="Toggle size"
					onclick={() => { terminalStore.dockMaximized = !terminalStore.dockMaximized; syncResize(); }}
					class="p-1.5 rounded-md text-zinc-400 hover:bg-zinc-900 hover:text-white transition-colors shrink-0 cursor-pointer">
					{@html icons.get("arrowTop", `size-4 transition-transform ${terminalStore.dockMaximized ? "rotate-180" : ""}`)}
				</Button>
				<Button
					variant="raw"
					size="none"
					title="Hide terminal (F4)"
					aria-label="Hide terminal"
					onclick={onClose}
					class="p-1.5 rounded-md text-zinc-400 hover:bg-zinc-900 hover:text-white transition-colors shrink-0 cursor-pointer">
					{@html icons.get("x", "size-4")}
				</Button>
			{:else if inSplit}
				<Button
					variant="raw"
					size="none"
					title="Close panel (Ctrl+Shift+W)"
					aria-label="Close terminal panel"
					onclick={onClose}
					class="p-1.5 rounded-md text-zinc-400 hover:bg-zinc-900 hover:text-white transition-colors shrink-0 cursor-pointer">
					{@html icons.get("x", "size-4")}
				</Button>
			{/if}
		</div>
	</div>

	<!-- svelte-ignore a11y_no_noninteractive_tabindex -->
	<!-- svelte-ignore a11y_no_static_element_interactions -->
	<div
		bind:this={termWrapEl}
		tabindex="0"
		onfocus={() => { focused = true; scheduleRender(); }}
		onblur={() => { focused = false; scheduleRender(); }}
		onkeydown={handleKeydown}
		onclick={() => termWrapEl?.focus()}
		class="grow min-h-0 outline-none relative cursor-text">
		<span bind:this={measureEl} class="pointer-events-none opacity-0 fixed -top-96 font-mono text-[12.5px]">MMMMMMMMMM</span>
		<div bind:this={bodyEl} class="w-full h-full overflow-auto px-3 py-2 select-text">
			{#if currentSession}
				<pre class="font-mono text-[12.5px] leading-[18px] text-zinc-200 whitespace-pre m-0">{@html htmlOutput}</pre>
			{:else}
				<div class="h-full flex items-center justify-center text-xs text-zinc-500">Terminal session ended</div>
			{/if}
		</div>
	</div>
</div>
