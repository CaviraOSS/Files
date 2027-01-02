<script>
	import Modal from "#lib/components/Modal.svelte";
	import Button from "#lib/components/Button.svelte";
	import Slider from "#lib/components/Slider.svelte";
	import { tauriInvoke } from "#lib/utils/api.js";
	import { showAlert } from "#lib/utils/alerts.svelte.js";

	let {
		paths = [],
		directory = "/",
		onClose = () => {},
		onCreated = () => {},
	} = $props();

	const FORMATS = [
		{ id: "zip", label: "ZIP", ext: ".zip", password: true },
		{ id: "tar.zst", label: "TAR.ZST", ext: ".tar.zst", password: false },
		{ id: "tar.gz", label: "TAR.GZ", ext: ".tar.gz", password: false },
		{ id: "tar.xz", label: "TAR.XZ", ext: ".tar.xz", password: false },
		{ id: "7z", label: "7Z", ext: ".7z", password: true },
	];

	const SPLITS = [
		{ mb: 0, label: "None" },
		{ mb: 10, label: "10 MB" },
		{ mb: 25, label: "25 MB" },
		{ mb: 100, label: "100 MB" },
		{ mb: 500, label: "500 MB" },
		{ mb: 1024, label: "1 GB" },
	];

	const defaultBase = $derived.by(() => {
		if (paths.length === 1) {
			const name = paths[0].split(/[\\/]/).filter(Boolean).pop() || "archive";
			const dot = name.lastIndexOf(".");
			return dot > 0 ? name.slice(0, dot) : name;
		}
		return directory.split(/[\\/]/).filter(Boolean).pop() || "archive";
	});

	let format = $state("zip");
	let archiveName = $state("");
	let level = $state(6);
	let splitMb = $state(0);
	let password = $state("");
	let busy = $state(false);
	let errorMsg = $state("");

	$effect(() => {
		if (!archiveName) archiveName = defaultBase;
	});

	const activeFmt = $derived(FORMATS.find((f) => f.id === format) ?? FORMATS[0]);
	const levelLabel = $derived(
		level === 0 ? "Store (no compression)" : level <= 3 ? "Fast" : level <= 6 ? "Balanced" : level <= 8 ? "High" : "Maximum",
	);

	async function create() {
		const clean = (archiveName.trim() || defaultBase).replace(/\.(zip|7z|tar\.zst|tar\.gz|tar\.xz)$/i, "");
		if (!clean || busy) return;
		const dest = `${directory === "/" ? "" : directory}/${clean}${activeFmt.ext}`;
		busy = true;
		errorMsg = "";
		try {
			await tauriInvoke("archive_create", {
				paths,
				dest,
				format,
				level,
				splitMb: splitMb > 0 ? Number(splitMb) : null,
				password: activeFmt.password && password ? password : null,
			});
			showAlert(`Created ${clean}${activeFmt.ext}${splitMb > 0 ? " (split)" : ""}`, 2800);
			onCreated(dest);
			onClose();
		} catch (err) {
			errorMsg = err?.message || "Failed to create archive";
		} finally {
			busy = false;
		}
	}
</script>

<Modal
	size="md"
	z="z-130"
	icon="archive"
	title="Create Archive"
	subtitle={`Compress ${paths.length} selected item${paths.length === 1 ? "" : "s"}`}
	{onClose}>
	<form
		onsubmit={(e) => {
			e.preventDefault();
			create();
		}}
		class="px-6 pb-5 flex flex-col gap-4 text-xs select-none">
		<label class="flex flex-col gap-1.5">
			<span class="text-zinc-400">Archive name</span>
			<div class="flex items-center rounded-xl bg-white/5 focus-within:bg-white/10 transition-colors overflow-hidden">
				<input type="text" bind:value={archiveName} class="grow px-3 py-2 bg-transparent text-zinc-100 outline-none" />
				<span class="pr-3 text-zinc-500">{activeFmt.ext}</span>
			</div>
		</label>

		<div class="flex flex-col gap-1.5">
			<span class="text-zinc-400">Format</span>
			<div class="flex flex-wrap gap-1">
				{#each FORMATS as f (f.id)}
					<Button
						variant="raw"
						size="none"
						onclick={() => (format = f.id)}
						class="px-3 py-1.5 rounded-full transition-colors cursor-pointer {format === f.id ? 'bg-white/15 text-white' : 'bg-white/5 text-zinc-400 hover:bg-white/10 hover:text-zinc-200'}">
						{f.label}
					</Button>
				{/each}
			</div>
		</div>

		<div class="rounded-2xl bg-white/3 p-3.5 flex flex-col gap-2">
			<div class="flex items-center justify-between">
				<span class="text-zinc-400">Compression level</span>
				<span class="text-zinc-200 tabular-nums">{level} · {levelLabel}</span>
			</div>
			<Slider defaultValue={6} min={0} max={9} step={1} bind:value={level} />
		</div>

		<div class="flex flex-col gap-1.5">
			<span class="text-zinc-400">Split into volumes</span>
			<div class="flex flex-wrap gap-1">
				{#each SPLITS as s (s.mb)}
					<Button
						variant="raw"
						size="none"
						onclick={() => (splitMb = s.mb)}
						class="px-2.5 py-1 rounded-full transition-colors cursor-pointer {splitMb === s.mb ? 'bg-white/15 text-white' : 'bg-white/5 text-zinc-400 hover:bg-white/10 hover:text-zinc-200'}">
						{s.label}
					</Button>
				{/each}
			</div>
		</div>

		{#if activeFmt.password}
			<label class="flex flex-col gap-1.5">
				<span class="text-zinc-400">Password (optional)</span>
				<input
					type="password"
					bind:value={password}
					placeholder="Leave empty for no encryption"
					class="px-3 py-2 rounded-xl bg-white/5 text-zinc-100 placeholder:text-zinc-500 outline-none focus:bg-white/10 transition-colors" />
			</label>
		{/if}

		{#if errorMsg}
			<div class="px-3.5 py-2 rounded-xl bg-rose-500/12 border border-rose-500/20 text-rose-200">{errorMsg}</div>
		{/if}

		<div class="flex justify-end gap-2 pt-1">
			<Button variant="default" size="sm" onclick={onClose}>Cancel</Button>
			<Button variant="primary" size="sm" type="submit" disabled={busy}>
				{busy ? "Compressing…" : "Create archive"}
			</Button>
		</div>
	</form>
</Modal>
