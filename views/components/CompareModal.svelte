<script>
	import { onMount } from "svelte";
	import Modal from "#lib/components/Modal.svelte";
	import Button from "#lib/components/Button.svelte";
	import DirPicker from "#lib/components/DirPicker.svelte";
	import icons from "#lib/icons";
	import { tauriInvoke } from "#lib/utils/api.js";
	import { apiFsAction, formatSize, formatDate } from "#lib/utils/files.js";
	import { showAlert } from "#lib/utils/alerts.svelte.js";

	let {
		initialLeft = "/",
		initialRight = "/",
		onClose = () => {},
		onChanged = () => {},
	} = $props();

	let leftDir = $state(initialLeft);
	let rightDir = $state(initialRight);
	let includeHidden = $state(false);
	let loading = $state(false);
	let errorMsg = $state("");
	let filter = $state("all");
	let result = $state(null);
	let pickSide = $state(null);

	const FILTERS = [
		{ id: "all", label: "All" },
		{ id: "different", label: "Different" },
		{ id: "left_only", label: "Left only" },
		{ id: "right_only", label: "Right only" },
		{ id: "same", label: "Same" },
	];

	const filteredRows = $derived.by(() => {
		const rows = result?.rows || [];
		if (filter === "all") return rows;
		if (filter === "same") return rows.filter((r) => r.status === "same" || r.status === "dir_both");
		return rows.filter((r) => r.status === filter);
	});

	async function runCompare() {
		if (!leftDir.trim() || !rightDir.trim() || loading) return;
		loading = true;
		errorMsg = "";
		try {
			result = await tauriInvoke("compare_dirs", {
				left: leftDir.trim(),
				right: rightDir.trim(),
				includeHidden,
			});
		} catch (err) {
			errorMsg = err?.message || "Failed to compare folders";
			result = null;
		} finally {
			loading = false;
		}
	}

	async function syncCopy(srcPath, destDir, name) {
		try {
			await apiFsAction({ action: "copy", paths: [srcPath], dest: destDir });
			showAlert(`Copied ${name}`, 2000);
			onChanged();
			runCompare();
		} catch (err) {
			showAlert(err?.message || "Copy failed", 3500, "error");
		}
	}

	onMount(() => {
		if (leftDir && rightDir && leftDir !== rightDir) runCompare();
	});
</script>

<Modal
	size="xl"
	z="z-130"
	icon="columns"
	title="Compare Folders"
	subtitle="Side-by-side comparison with one-click sync"
	class="!max-w-[92vw] w-[92vw] max-h-[88vh]"
	{onClose}>
	<div class="px-6 pb-5 flex flex-col gap-3 text-xs select-none grow min-h-0">
		<div class="grid grid-cols-1 sm:grid-cols-[1fr_auto_1fr_auto] items-end gap-2">
			<div class="flex flex-col gap-1 min-w-0">
				<span class="text-zinc-400">Left folder</span>
				<Button variant="raw" size="none" onclick={() => (pickSide = "left")} class="px-3 py-2 rounded-xl bg-white/5 hover:bg-white/10 text-zinc-100 flex items-center justify-between gap-2 min-w-0 cursor-pointer transition-colors">
					<span class="truncate">{leftDir}</span>
					<span class="text-zinc-500 shrink-0">{@html icons.get("folder", "size-3.5")}</span>
				</Button>
			</div>
			<Button
				variant="icon"
				size="icon-sm"
				title="Swap folders"
				onclick={() => {
					const t = leftDir;
					leftDir = rightDir;
					rightDir = t;
					runCompare();
				}}>
				<span class="text-xs">⇄</span>
			</Button>
			<div class="flex flex-col gap-1 min-w-0">
				<span class="text-zinc-400">Right folder</span>
				<Button variant="raw" size="none" onclick={() => (pickSide = "right")} class="px-3 py-2 rounded-xl bg-white/5 hover:bg-white/10 text-zinc-100 flex items-center justify-between gap-2 min-w-0 cursor-pointer transition-colors">
					<span class="truncate">{rightDir}</span>
					<span class="text-zinc-500 shrink-0">{@html icons.get("folder", "size-3.5")}</span>
				</Button>
			</div>
			<Button variant="primary" size="sm" disabled={loading} onclick={runCompare}>
				{loading ? "Comparing…" : "Compare"}
			</Button>
		</div>

		{#if errorMsg}
			<div class="px-3.5 py-2 rounded-xl bg-rose-500/12 border border-rose-500/20 text-rose-200">{errorMsg}</div>
		{/if}

		{#if result}
			<div class="flex flex-wrap items-center justify-between gap-2">
				<div class="flex items-center gap-1 flex-wrap">
					{#each FILTERS as f (f.id)}
						<Button
							variant="raw"
							size="none"
							onclick={() => (filter = f.id)}
							class="px-2.5 py-1 rounded-full transition-colors cursor-pointer {filter === f.id ? 'bg-white/15 text-white' : 'bg-white/5 text-zinc-400 hover:bg-white/10'}">
							{f.label}
						</Button>
					{/each}
				</div>
				<div class="flex items-center gap-3 text-zinc-500 tabular-nums">
					<span class="text-amber-300">{result.summary.different} diff</span>
					<span class="text-sky-300">{result.summary.leftOnly} left</span>
					<span class="text-emerald-300">{result.summary.rightOnly} right</span>
					<span>{result.summary.same} same</span>
				</div>
			</div>

			<div class="max-h-[60vh] overflow-y-auto flex flex-col gap-1 rounded-2xl overflow-hidden">
				{#if filteredRows.length === 0}
					<div class="py-10 text-center text-zinc-500 bg-white/3 rounded-2xl">No items match this filter.</div>
				{:else}
					{#each filteredRows as row (row.name)}
						{@const tone =
							row.status === "different"
								? "bg-amber-500/8"
								: row.status === "left_only"
									? "bg-sky-500/8"
									: row.status === "right_only"
										? "bg-emerald-500/8"
										: "bg-white/3"}
						<div class="px-3.5 py-2 rounded-sm grid grid-cols-[1fr_auto_1fr] items-center gap-3 min-w-0 {tone}">
							<div class="flex items-center justify-between gap-2 min-w-0">
								{#if row.left}
									<div class="flex items-center gap-2 min-w-0">
										<span class="shrink-0">{@html icons.material(row.name, "size-4", row.left.isDirectory) || icons.get(row.left.isDirectory ? "folder" : "textFile", "size-4")}</span>
										<span class="truncate text-zinc-100">{row.name}</span>
										{#if row.newer === "left"}
											<span class="px-1.5 py-0.5 rounded-full bg-amber-500/20 text-amber-200 text-[10px] shrink-0">Newer</span>
										{/if}
									</div>
									<span class="text-zinc-500 tabular-nums shrink-0">{row.left.isDirectory ? "Dir" : formatSize(row.left.size)}</span>
								{:else}
									<span class="text-zinc-600">—</span>
								{/if}
							</div>

							<div class="flex items-center gap-1 shrink-0">
								{#if row.left && (row.status === "left_only" || row.status === "different")}
									<Button variant="icon-ghost" size="icon-xs" title="Copy to right" onclick={() => syncCopy(row.left.path, rightDir, row.name)}>
										<span class="text-[11px]">→</span>
									</Button>
								{/if}
								{#if row.right && (row.status === "right_only" || row.status === "different")}
									<Button variant="icon-ghost" size="icon-xs" title="Copy to left" onclick={() => syncCopy(row.right.path, leftDir, row.name)}>
										<span class="text-[11px]">←</span>
									</Button>
								{/if}
							</div>

							<div class="flex items-center justify-between gap-2 min-w-0">
								{#if row.right}
									<div class="flex items-center gap-2 min-w-0">
										<span class="shrink-0">{@html icons.material(row.name, "size-4", row.right.isDirectory) || icons.get(row.right.isDirectory ? "folder" : "textFile", "size-4")}</span>
										<span class="truncate text-zinc-100">{row.name}</span>
										{#if row.newer === "right"}
											<span class="px-1.5 py-0.5 rounded-full bg-amber-500/20 text-amber-200 text-[10px] shrink-0">Newer</span>
										{/if}
									</div>
									<span class="text-zinc-500 tabular-nums shrink-0">{row.right.isDirectory ? "Dir" : formatSize(row.right.size)}</span>
								{:else}
									<span class="text-zinc-600">—</span>
								{/if}
							</div>
						</div>
					{/each}
				{/if}
			</div>
		{/if}
	</div>
</Modal>

{#if pickSide}
	<DirPicker
		value={pickSide === "left" ? leftDir : rightDir}
		title={pickSide === "left" ? "Select left folder" : "Select right folder"}
		confirmLabel="Select folder"
		z="z-150"
		onSelect={(chosen) => {
			if (pickSide === "left") leftDir = chosen;
			else rightDir = chosen;
			pickSide = null;
			runCompare();
		}}
		onClose={() => (pickSide = null)} />
{/if}
