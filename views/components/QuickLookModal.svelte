<script>
	import { onMount } from "svelte";
	import icons from "#lib/icons";
	import Button from "#lib/components/Button.svelte";
	import { tauriInvoke, isMediaStreamReady, ensureMediaStream } from "#lib/utils/api.js";
	import { isVideoFile } from "#lib/utils/media.js";
	import {
		getItemFullPath,
		getRawFileUrl,
		getMediaUrl,
		isSupportedImage,
		isAudioFile,
		getAudioCoverUrl,
		getFileExtension,
		getFileType,
		formatSize,
		formatDate,
		apiOpenWithApp,
	} from "#lib/utils/files.js";
	import { copyText } from "#lib/utils/format.js";
	import { highlightCode, detectLanguage } from "#lib/utils/highlight.js";
	import { showAlert } from "#lib/utils/alerts.svelte.js";

	let {
		item = $bindable(null),
		items = [],
		directory = "/",
		onClose = () => {},
		onNavigate = () => {},
		onOpenFull = () => {},
	} = $props();

	let streamReady = $state(isMediaStreamReady());
	let textState = $state({ loading: false, text: "", binary: false, truncated: false, lines: 0, error: "" });
	let videoEl = $state(null);
	let showFind = $state(false);
	let findQuery = $state("");
	let findCase = $state(false);
	let findIndex = $state(0);
	let findInputEl = $state(null);
	let textBodyEl = $state(null);

	const fullPath = $derived(item ? getItemFullPath(item, directory) : "");
	const ext = $derived(item ? getFileExtension(item) : "");
	const isImg = $derived(item ? isSupportedImage(item) : false);
	const isVid = $derived(item ? isVideoFile(item) : false);
	const isAud = $derived(item ? isAudioFile(item) : false);
	const isPdf = $derived(ext === "pdf" || (item?.mime || "").toLowerCase() === "application/pdf");
	const isTextCandidate = $derived(
		Boolean(item && !item.isDirectory && !isImg && !isVid && !isAud && !isPdf),
	);
	const highlightedHtml = $derived.by(() => {
		if (textState.binary || !textState.text) return "";
		const base = textState.text.length <= 150000 ? highlightCode(textState.text, ext) : "";
		if (!findQuery) return base;
		const esc = findQuery.replace(/[.*+?^${}()|[\]\\]/g, "\\$&");
		const flags = findCase ? "g" : "gi";
		const re = new RegExp(esc, flags);
		let idx = 0;
		const source = textState.text;
		let out = "";
		let last = 0;
		for (const m of source.matchAll(re)) {
			const start = m.index ?? 0;
			if (start > last) out += source.slice(last, start).replace(/&/g, "&amp;").replace(/</g, "&lt;").replace(/>/g, "&gt;");
			const active = idx === findIndex;
			const cls = active ? "bg-amber-400/50 text-white rounded px-0.5" : "bg-amber-400/20 text-amber-100 rounded px-0.5";
			out += `<mark data-ql-match="${idx}" class="${cls}">${m[0].replace(/&/g, "&amp;").replace(/</g, "&lt;").replace(/>/g, "&gt;")}</mark>`;
			idx += 1;
			last = start + m[0].length;
		}
		if (last < source.length) out += source.slice(last).replace(/&/g, "&amp;").replace(/</g, "&lt;").replace(/>/g, "&gt;");
		return out;
	});
	const findCount = $derived.by(() => {
		if (!findQuery || !textState.text) return 0;
		const esc = findQuery.replace(/[.*+?^${}()|[\]\\]/g, "\\$&");
		const matches = textState.text.match(new RegExp(esc, findCase ? "g" : "gi"));
		return matches ? matches.length : 0;
	});
	function stepFind(delta) {
		if (!findCount) return;
		findIndex = (findIndex + delta + findCount) % findCount;
		requestAnimationFrame(() => {
			const el = textBodyEl?.querySelector(`[data-ql-match="${findIndex}"]`);
			el?.scrollIntoView?.({ block: "center", behavior: "smooth" });
		});
	}
	const codeLang = $derived(detectLanguage(ext));

	const idx = $derived(item ? items.findIndex((x) => (x.path || x.name) === (item.path || item.name)) : -1);
	const canPrev = $derived(idx > 0);
	const canNext = $derived(idx >= 0 && idx < items.length - 1);

	function step(delta) {
		const nextIdx = idx + delta;
		if (nextIdx < 0 || nextIdx >= items.length) return;
		item = items[nextIdx];
		onNavigate(items[nextIdx]);
	}

	$effect(() => {
		const cur = item;
		const p = fullPath;
		if (!cur || !isTextCandidate || !p) {
			textState = { loading: false, text: "", binary: false, truncated: false, lines: 0, error: "" };
			return;
		}
		let alive = true;
		textState = { loading: true, text: "", binary: false, truncated: false, lines: 0, error: "" };
		tauriInvoke("quick_look_text", { path: p, maxBytes: 256 * 1024 })
			.then((res) => {
				if (!alive) return;
				textState = {
					loading: false,
					text: res?.text || "",
					binary: Boolean(res?.binary),
					truncated: Boolean(res?.truncated),
					lines: res?.lines || 0,
					error: "",
				};
			})
			.catch((err) => {
				if (!alive) return;
				textState = { loading: false, text: "", binary: false, truncated: false, lines: 0, error: err?.message || "Preview unavailable" };
			});
		return () => {
			alive = false;
		};
	});

	onMount(() => {
		if (!streamReady) ensureMediaStream().finally(() => (streamReady = true));
		const onKey = (e) => {
			if ((e.ctrlKey || e.metaKey) && e.key.toLowerCase() === "f" && isTextCandidate && !textState.binary) {
				e.preventDefault();
				e.stopPropagation();
				showFind = true;
				requestAnimationFrame(() => findInputEl?.focus());
				return;
			}
			if (e.target?.closest?.("input, textarea, select")) {
				if (e.key === "Escape") {
					e.preventDefault();
					showFind = false;
					findQuery = "";
				} else if (e.key === "Enter" && e.target === findInputEl) {
					e.preventDefault();
					stepFind(e.shiftKey ? -1 : 1);
				}
				return;
			}
			if (e.key === "Escape" || e.key === " ") {
				e.preventDefault();
				onClose();
			} else if (e.key === "ArrowLeft" || e.key === "ArrowUp") {
				if (canPrev) {
					e.preventDefault();
					step(-1);
				}
			} else if (e.key === "ArrowRight" || e.key === "ArrowDown") {
				if (canNext) {
					e.preventDefault();
					step(1);
				}
			} else if (e.key === "Enter") {
				e.preventDefault();
				onOpenFull(item);
				onClose();
			}
		};
		window.addEventListener("keydown", onKey, true);
		return () => {
			if (videoEl) {
				try {
					videoEl.pause();
					videoEl.removeAttribute("src");
					videoEl.load();
				} catch {}
			}
			window.removeEventListener("keydown", onKey, true);
		};
	});
</script>

{#if item}
	<!-- svelte-ignore a11y_click_events_have_key_events -->
	<!-- svelte-ignore a11y_no_static_element_interactions -->
	<div
		onclick={onClose}
		class="fixed inset-0 z-[135] bg-black/75 backdrop-blur-xl flex items-center justify-center p-6 select-none">
		<div
			onclick={(e) => e.stopPropagation()}
			class="w-full max-w-4xl max-h-[85vh] rounded-2xl bg-zinc-950/92 border border-white/10 shadow-2xl flex flex-col overflow-hidden">
			<div class="h-12 px-4 flex items-center justify-between gap-3 border-b border-white/5 shrink-0">
				<div class="flex items-center gap-2.5 min-w-0">
					<span class="shrink-0">{@html icons.material(item.name, "size-5", item.isDirectory) || icons.get(item.isDirectory ? "folder" : "textFile", "size-5 text-zinc-400")}</span>
					<span class="text-sm font-medium text-zinc-100 truncate">{item.name}</span>
					{#if !item.isDirectory}
						<span class="text-xs text-zinc-500 tabular-nums shrink-0">{formatSize(item.size)}</span>
					{/if}
				</div>
				<div class="flex items-center gap-1 shrink-0">
					{#if canPrev}
						<Button variant="icon-ghost" size="icon-xs" aria-label="Previous" onclick={() => step(-1)}>
							{@html icons.get("chevronLeft", "size-4")}
						</Button>
					{/if}
					{#if canNext}
						<Button variant="icon-ghost" size="icon-xs" aria-label="Next" onclick={() => step(1)}>
							{@html icons.get("chevronRight", "size-4")}
						</Button>
					{/if}
					{#if isTextCandidate && !textState.binary}
						<Button
							variant="icon"
							size="icon-sm"
							active={showFind}
							aria-label="Search in file"
							title="Search in file (Ctrl+F)"
							onclick={() => {
								showFind = !showFind;
								if (showFind) requestAnimationFrame(() => findInputEl?.focus());
							}}>
							{@html icons.get("search", "size-3.5")}
						</Button>
					{/if}
					{#if !textState.binary && textState.text}
						<Button
							variant="ghost"
							size="xs"
							onclick={() => {
								copyText(textState.text);
								showAlert("Copied preview text", 1800);
							}}>
							Copy
						</Button>
					{/if}
					<Button
						variant="default"
						size="xs"
						onclick={() => {
							onOpenFull(item);
							onClose();
						}}>
						Open
					</Button>
					<Button
						variant="icon-ghost"
						size="icon-xs"
						aria-label="Open external"
						title="Open with default app"
						onclick={() => apiOpenWithApp(fullPath, null).catch(() => {})}>
						{@html icons.get("arrowTop", "size-3.5 rotate-45")}
					</Button>
					<Button variant="icon-ghost" size="icon-xs" aria-label="Close" onclick={onClose}>
						{@html icons.get("x", "size-4")}
					</Button>
				</div>
			</div>

			{#if showFind && isTextCandidate && !textState.binary}
				<div class="px-4 py-2 border-b border-white/5 bg-zinc-900/60 flex items-center gap-2 text-xs shrink-0">
					<span class="text-zinc-500">{@html icons.get("search", "size-3.5")}</span>
					<input
						bind:this={findInputEl}
						type="text"
						bind:value={findQuery}
						oninput={() => (findIndex = 0)}
						placeholder="Find in file…"
						class="grow bg-transparent text-zinc-100 placeholder:text-zinc-500 outline-none" />
					{#if findQuery}
						<span class="text-zinc-500 tabular-nums shrink-0">{findCount > 0 ? `${findIndex + 1} / ${findCount}` : "0 matches"}</span>
					{/if}
					<Button variant="raw" size="none" onclick={() => (findCase = !findCase)} class="px-2 py-0.5 rounded-full text-[11px] cursor-pointer {findCase ? 'bg-white/15 text-white' : 'bg-white/5 text-zinc-400'}">Aa</Button>
					<Button variant="icon-ghost" size="icon-xs" onclick={() => stepFind(-1)}>{@html icons.get("chevronLeft", "size-3.5")}</Button>
					<Button variant="icon-ghost" size="icon-xs" onclick={() => stepFind(1)}>{@html icons.get("chevronRight", "size-3.5")}</Button>
					<Button variant="icon-ghost" size="icon-xs" onclick={() => { showFind = false; findQuery = ""; }}>{@html icons.get("x", "size-3.5")}</Button>
				</div>
			{/if}

			<div class="grow min-h-72 max-h-[calc(85vh-6rem)] overflow-auto flex items-center justify-center bg-black/30">
				{#if isImg}
					<img src={getRawFileUrl(item, directory)} alt={item.name} class="max-w-full max-h-[calc(85vh-7rem)] object-contain p-3" />
				{:else if isVid && streamReady}
					<video bind:this={videoEl} src={getMediaUrl(item, directory)} controls preload="metadata" playsinline class="max-w-full max-h-[calc(85vh-7rem)] bg-black">
						<track kind="captions" />
					</video>
				{:else if isAud && streamReady}
					<div class="p-8 flex flex-col items-center gap-4 w-full max-w-md">
						<div class="size-40 rounded-2xl bg-white/5 overflow-hidden flex items-center justify-center">
							<img src={getAudioCoverUrl(item, directory)} alt={item.name} class="w-full h-full object-cover" onerror={(e) => (e.currentTarget.style.display = "none")} />
						</div>
						<audio src={getMediaUrl(item, directory)} controls preload="metadata" class="w-full">
							<track kind="captions" />
						</audio>
					</div>
				{:else if isPdf}
					<iframe src={getRawFileUrl(item, directory)} title={item.name} class="w-full h-[calc(85vh-6rem)] bg-zinc-900 border-0"></iframe>
				{:else if isTextCandidate}
					{#if textState.loading}
						<div class="text-xs text-zinc-500">Loading preview…</div>
					{:else if !textState.binary && !textState.error && textState.text}
						<div bind:this={textBodyEl} class="w-full h-full p-4 select-text overflow-auto self-start">
							{#if findQuery}
								<pre class="text-xs leading-relaxed text-zinc-200 whitespace-pre-wrap break-words font-sans">{@html highlightedHtml}</pre>
							{:else if highlightedHtml && codeLang !== "plain"}
								<pre class="text-xs leading-relaxed text-zinc-200 whitespace-pre-wrap break-words font-sans">{@html highlightedHtml}</pre>
							{:else}
								<pre class="text-xs leading-relaxed text-zinc-200 whitespace-pre-wrap break-words font-sans">{textState.text}</pre>
							{/if}
							{#if textState.truncated}
								<div class="mt-3 pt-2 border-t border-white/5 text-[11px] text-zinc-500">Preview truncated at 256 KiB. Open the file to view the rest.</div>
							{/if}
						</div>
					{:else}
						<div class="p-10 flex flex-col items-center gap-2.5 text-center">
							<span class="size-12 rounded-2xl bg-white/5 flex items-center justify-center">{@html icons.material(item.name, "size-7", false) || icons.get("textFile", "size-6 text-zinc-400")}</span>
							<div class="text-sm text-zinc-100">{item.name}</div>
							<div class="text-xs text-zinc-500">{getFileType(item)} · {formatSize(item.size)}</div>
							{#if item.modifiedAt}
								<div class="text-xs text-zinc-600">{formatDate(item.modifiedAt, true)}</div>
							{/if}
						</div>
					{/if}
				{:else}
					<div class="p-10 flex flex-col items-center gap-2.5 text-center">
						<span class="size-12 rounded-2xl bg-white/5 flex items-center justify-center">{@html icons.material(item.name, "size-7", item.isDirectory) || icons.get("folder", "size-6 text-zinc-400")}</span>
						<div class="text-sm text-zinc-100">{item.name}</div>
						<div class="text-xs text-zinc-500">{getFileType(item)}</div>
					</div>
				{/if}
			</div>

			<div class="h-8 px-4 border-t border-white/5 flex items-center justify-between text-[11px] text-zinc-500 shrink-0">
				<span>Space / Esc to close · ← → to navigate · Enter to open</span>
				{#if idx >= 0}
					<span class="tabular-nums">{idx + 1} / {items.length}</span>
				{/if}
			</div>
		</div>
	</div>
{/if}
