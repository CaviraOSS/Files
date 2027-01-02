<script>
	import Modal from "#lib/components/Modal.svelte";
	import Button from "#lib/components/Button.svelte";
	import Switch from "#lib/components/Switch.svelte";
	import icons from "#lib/icons";
	import { tauriInvoke } from "#lib/utils/api.js";
	import { getItemFullPath } from "#lib/utils/files.js";
	import { showAlert } from "#lib/utils/alerts.svelte.js";

	let {
		items = [],
		directory = "/",
		onClose = () => {},
		onRenamed = () => {},
	} = $props();

	let mode = $state("template");
	let template = $state("{name}_{n:03}{ext}");
	let startNum = $state(1);
	let stepNum = $state(1);
	let findStr = $state("");
	let replaceStr = $state("");
	let useRegex = $state(false);
	let caseSensitive = $state(false);
	let prefix = $state("");
	let suffix = $state("");
	let caseMode = $state("keep");
	let keepExt = $state(true);
	let applying = $state(false);
	let errorMsg = $state("");
	let showGuide = $state(false);

	const VARS = [
		{ token: "{name}", desc: "Original file name without extension" },
		{ token: "{ext}", desc: "File extension including dot (e.g. .png)" },
		{ token: "{n}", desc: "Sequence number (1, 2, 3…)" },
		{ token: "{n:03}", desc: "Zero-padded number (001, 002, 003…)" },
		{ token: "{parent}", desc: "Current folder name" },
		{ token: "{date}", desc: "Modified date (YYYY-MM-DD)" },
	];

	const CASES = [
		{ id: "keep", label: "Keep" },
		{ id: "lower", label: "lower" },
		{ id: "upper", label: "UPPER" },
		{ id: "title", label: "Title" },
	];

	function splitName(item) {
		const full = item.name || "";
		if (item.isDirectory || !full.includes(".") || (full.startsWith(".") && full.indexOf(".", 1) === -1)) {
			return { base: full, ext: "" };
		}
		const idx = full.lastIndexOf(".");
		return { base: full.slice(0, idx), ext: full.slice(idx) };
	}

	function applyCase(str, modeVal) {
		if (modeVal === "lower") return str.toLowerCase();
		if (modeVal === "upper") return str.toUpperCase();
		if (modeVal === "title") {
			return str.replace(/\b\w/g, (c) => c.toUpperCase());
		}
		return str;
	}

	function padNum(n, spec) {
		if (!spec) return String(n);
		const width = Math.max(1, Math.min(8, Number(spec) || 1));
		return String(n).padStart(width, "0");
	}

	const parentName = $derived(directory.split(/[\\/]/).filter(Boolean).pop() || "root");

	const preview = $derived.by(() => {
		let regex = null;
		let regexErr = "";
		if (mode === "replace" && useRegex && findStr) {
			try {
				regex = new RegExp(findStr, caseSensitive ? "g" : "gi");
			} catch (e) {
				regexErr = e.message || "Invalid regular expression";
			}
		}

		const rows = items.map((item, idx) => {
			const from = getItemFullPath(item, directory);
			const dir = from.slice(0, from.lastIndexOf("/")) || "/";
			const { base, ext } = splitName(item);
			const seq = Number(startNum) + idx * Math.max(1, Number(stepNum) || 1);
			const d = item.modifiedAt ? new Date(item.modifiedAt) : new Date();
			const dateStr = Number.isNaN(d.getTime()) ? "" : d.toISOString().slice(0, 10);

			let nextName = item.name;
			if (mode === "template") {
				nextName = template
					.replace(/\{name\}/g, base)
					.replace(/\{ext\}/g, ext)
					.replace(/\{parent\}/g, parentName)
					.replace(/\{date\}/g, dateStr)
					.replace(/\{n(?::(\d+))?\}/g, (_, w) => padNum(seq, w));
			} else if (mode === "replace") {
				const target = keepExt ? base : item.name;
				let out = target;
				if (findStr) {
					if (useRegex && regex) {
						out = target.replace(regex, replaceStr);
					} else if (!useRegex) {
						if (caseSensitive) out = target.split(findStr).join(replaceStr);
						else {
							const esc = findStr.replace(/[.*+?^${}()|[\]\\]/g, "\\$&");
							out = target.replace(new RegExp(esc, "gi"), replaceStr);
						}
					}
				}
				nextName = keepExt ? `${out}${ext}` : out;
			} else if (mode === "affix") {
				nextName = keepExt ? `${prefix}${base}${suffix}${ext}` : `${prefix}${item.name}${suffix}`;
			}

			if (caseMode !== "keep") {
				if (keepExt && ext) {
					const dot = nextName.lastIndexOf(".");
					if (dot > 0) {
						nextName = applyCase(nextName.slice(0, dot), caseMode) + nextName.slice(dot);
					} else {
						nextName = applyCase(nextName, caseMode);
					}
				} else {
					nextName = applyCase(nextName, caseMode);
				}
			}

			const to = dir === "/" ? `/${nextName}` : `${dir}/${nextName}`;
			return {
				from,
				to,
				oldName: item.name,
				newName: nextName,
				changed: nextName !== item.name,
				invalid: !nextName.trim() || nextName.includes("/") || nextName === "." || nextName === "..",
			};
		});

		const counts = new Map();
		for (const r of rows) counts.set(r.newName, (counts.get(r.newName) || 0) + 1);
		const withDup = rows.map((r) => ({ ...r, duplicate: (counts.get(r.newName) || 0) > 1 }));
		return {
			rows: withDup,
			regexErr,
			changedCount: withDup.filter((r) => r.changed).length,
			hasError: Boolean(regexErr) || withDup.some((r) => r.invalid || r.duplicate),
		};
	});

	async function applyRename() {
		if (preview.hasError || preview.changedCount === 0 || applying) return;
		applying = true;
		errorMsg = "";
		try {
			const payload = preview.rows.map((r) => ({ from: r.from, to: r.to }));
			const res = await tauriInvoke("batch_rename", { items: payload });
			const count = res?.renamed?.length || 0;
			showAlert(`Renamed ${count} item${count === 1 ? "" : "s"}`, 2500);
			onRenamed(res?.renamed || []);
			onClose();
		} catch (err) {
			errorMsg = err?.message || "Batch rename failed";
		} finally {
			applying = false;
		}
	}
</script>

<Modal
	size="xl"
	z="z-130"
	icon="penWrite"
	title="Batch Rename"
	subtitle={`Rename ${items.length} selected items at once`}
	footerClass="grid grid-cols-2 gap-2"
	{onClose}>
	<div class="px-6 pb-5 flex flex-col gap-4 text-xs select-none">
		<div class="flex items-center gap-1 bg-white/5 p-1 rounded-full w-fit">
			{#each [
				{ id: "template", label: "Template & Sequence" },
				{ id: "replace", label: "Find & Replace" },
				{ id: "affix", label: "Prefix & Suffix" },
			] as tab (tab.id)}
				<Button
					variant="raw"
					size="none"
					onclick={() => (mode = tab.id)}
					class="px-3 py-1.5 rounded-full text-xs transition-colors cursor-pointer {mode === tab.id ? 'bg-white/15 text-white' : 'text-zinc-400 hover:text-zinc-200'}">
					{tab.label}
				</Button>
			{/each}
		</div>

		<div class="rounded-2xl bg-white/3 p-4 flex flex-col gap-3">
			{#if mode === "template"}
				<div class="flex flex-col gap-1.5">
					<span class="text-zinc-400">Pattern</span>
					<input
						type="text"
						bind:value={template}
						class="w-full px-3 py-2 rounded-xl bg-white/5 text-zinc-100 outline-none focus:bg-white/10 transition-colors" />
					<div class="flex flex-wrap gap-1.5 text-[11px] text-zinc-500">
						{#each ["{name}", "{ext}", "{n:03}", "{n}", "{parent}", "{date}"] as token}
							<Button
								variant="raw"
								size="none"
								onclick={() => (template += token)}
								class="px-2 py-0.5 rounded-full bg-white/5 hover:bg-white/10 text-zinc-300 cursor-pointer transition-colors">
								{token}
							</Button>
						{/each}
					</div>
				</div>
				<div class="grid grid-cols-2 gap-3">
					<label class="flex flex-col gap-1">
						<span class="text-zinc-400">Start number</span>
						<input type="number" bind:value={startNum} class="px-3 py-1.5 rounded-xl bg-white/5 text-zinc-100 outline-none focus:bg-white/10" />
					</label>
					<label class="flex flex-col gap-1">
						<span class="text-zinc-400">Step</span>
						<input type="number" min="1" bind:value={stepNum} class="px-3 py-1.5 rounded-xl bg-white/5 text-zinc-100 outline-none focus:bg-white/10" />
					</label>
				</div>
			{:else if mode === "replace"}
				<div class="grid grid-cols-1 sm:grid-cols-2 gap-3">
					<label class="flex flex-col gap-1">
						<span class="text-zinc-400">Find</span>
						<input type="text" bind:value={findStr} placeholder={useRegex ? "(\\d+)" : "Text to find"} class="px-3 py-2 rounded-xl bg-white/5 text-zinc-100 placeholder:text-zinc-500 outline-none focus:bg-white/10" />
					</label>
					<label class="flex flex-col gap-1">
						<span class="text-zinc-400">Replace with</span>
						<input type="text" bind:value={replaceStr} placeholder={useRegex ? "$1_" : "Replacement"} class="px-3 py-2 rounded-xl bg-white/5 text-zinc-100 placeholder:text-zinc-500 outline-none focus:bg-white/10" />
					</label>
				</div>
				<div class="flex flex-wrap items-center gap-5 pt-1">
					<label class="flex items-center gap-2 text-zinc-300 cursor-pointer"><Switch bind:checked={useRegex} /><span>Regex</span></label>
					<label class="flex items-center gap-2 text-zinc-300 cursor-pointer"><Switch bind:checked={caseSensitive} /><span>Case sensitive</span></label>
					<label class="flex items-center gap-2 text-zinc-300 cursor-pointer"><Switch bind:checked={keepExt} /><span>Keep extension</span></label>
				</div>
			{:else}
				<div class="grid grid-cols-1 sm:grid-cols-2 gap-3">
					<label class="flex flex-col gap-1">
						<span class="text-zinc-400">Prefix</span>
						<input type="text" bind:value={prefix} placeholder="Added before name" class="px-3 py-2 rounded-xl bg-white/5 text-zinc-100 placeholder:text-zinc-500 outline-none focus:bg-white/10" />
					</label>
					<label class="flex flex-col gap-1">
						<span class="text-zinc-400">Suffix</span>
						<input type="text" bind:value={suffix} placeholder="Added after name" class="px-3 py-2 rounded-xl bg-white/5 text-zinc-100 placeholder:text-zinc-500 outline-none focus:bg-white/10" />
					</label>
				</div>
				<label class="flex items-center gap-2 text-zinc-300 cursor-pointer pt-1"><Switch bind:checked={keepExt} /><span>Keep extension</span></label>
			{/if}

			<div class="flex items-center justify-between gap-2 pt-2 border-t border-white/5">
				<span class="text-zinc-400">Case transform</span>
				<div class="flex items-center gap-1">
					{#each CASES as c (c.id)}
						<Button
							variant="raw"
							size="none"
							onclick={() => (caseMode = c.id)}
							class="px-2.5 py-1 rounded-full transition-colors cursor-pointer {caseMode === c.id ? 'bg-white/15 text-white' : 'bg-white/5 text-zinc-400 hover:bg-white/10'}">
							{c.label}
						</Button>
					{/each}
				</div>
			</div>
		</div>

		{#if preview.regexErr || errorMsg}
			<div class="px-3.5 py-2 rounded-xl bg-rose-500/12 border border-rose-500/20 text-rose-200">{preview.regexErr || errorMsg}</div>
		{/if}

		<div class="max-h-64 overflow-y-auto flex flex-col gap-1 rounded-2xl overflow-hidden">
			{#each preview.rows as row (row.from)}
				<div class="px-3.5 py-2 rounded-sm bg-white/3 grid grid-cols-[1fr_auto_1fr] items-center gap-2.5 min-w-0 {row.invalid || row.duplicate ? 'bg-rose-500/12' : ''}">
					<span class="text-zinc-400 truncate">{row.oldName}</span>
					<span class="text-zinc-600 shrink-0">→</span>
					<div class="flex items-center justify-between gap-2 min-w-0">
						<span class="truncate {row.invalid || row.duplicate ? 'text-rose-200' : row.changed ? 'text-zinc-100' : 'text-zinc-500'}">{row.newName || "(empty)"}</span>
						{#if row.duplicate}
							<span class="px-1.5 py-0.5 rounded-full bg-rose-500/20 text-rose-200 text-[10px] shrink-0">Duplicate</span>
						{:else if row.invalid}
							<span class="px-1.5 py-0.5 rounded-full bg-rose-500/20 text-rose-200 text-[10px] shrink-0">Invalid</span>
						{/if}
					</div>
				</div>
			{/each}
		</div>

		<div class="flex items-center justify-between gap-2 pt-1">
			<span class="text-zinc-500 tabular-nums">{preview.changedCount} of {items.length} will change</span>
			<Button
				variant="raw"
				size="none"
				onclick={() => (showGuide = !showGuide)}
				class="inline-flex items-center gap-1.5 px-2.5 py-1 rounded-full bg-white/5 hover:bg-white/10 text-zinc-300 hover:text-white transition-colors cursor-pointer">
				{@html icons.get("info", "size-3.5")}
				<span>{showGuide ? "Hide variables" : "Variables & guide"}</span>
			</Button>
		</div>

		{#if showGuide}
			<div class="rounded-2xl bg-white/3 p-3.5 flex flex-col gap-2">
				<div class="grid grid-cols-1 sm:grid-cols-2 gap-1.5">
					{#each VARS as v (v.token)}
						<div class="flex items-center gap-2 min-w-0">
							<Button
								variant="raw"
								size="none"
								onclick={() => {
									mode = "template";
									template += v.token;
								}}
								class="px-2 py-0.5 rounded-full bg-white/8 hover:bg-white/15 text-zinc-100 shrink-0 cursor-pointer transition-colors">
								{v.token}
							</Button>
							<span class="text-[11px] text-zinc-400 truncate">{v.desc}</span>
						</div>
					{/each}
				</div>
				<div class="text-[11px] text-zinc-500 pt-1.5 border-t border-white/5">
					Example: <span class="text-zinc-300">trip_{"{n:03}"}_{"{date}"}{"{ext}"}</span> → <span class="text-zinc-300">trip_001_2027-01-02.jpg</span>. With Regex enabled, use groups like <span class="text-zinc-300">(\d+)</span> and replace with <span class="text-zinc-300">$1</span>.
				</div>
			</div>
		{/if}
	</div>

	{#snippet footer()}
		<Button
			variant="default"
			size="none"
			onclick={onClose}
			disabled={applying}
			class="w-full text-xs font-medium py-2 rounded-xl active:scale-[0.98]">
			Cancel
		</Button>
		<Button
			variant="primary"
			size="none"
			disabled={preview.hasError || preview.changedCount === 0 || applying}
			onclick={applyRename}
			class="w-full text-xs font-medium py-2 rounded-xl active:scale-[0.98] disabled:opacity-35 disabled:pointer-events-none">
			{applying ? "Renaming…" : `Rename ${preview.changedCount}`}
		</Button>
	{/snippet}
</Modal>
