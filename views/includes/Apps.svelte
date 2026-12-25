<script>
	import icons from "#lib/icons";
	import Modal from "#lib/components/Modal.svelte";
	import Button from "#lib/components/Button.svelte";
	import { apiFetchAllApps, apiSetDefaultAppsList } from "#lib/utils/files.js";

	let {
		open = $bindable(false),
		ext = "",
		associatedApps = [],
		onSaved = () => {},
	} = $props();

	let installedApps = $state([]);
	let loading = $state(false);
	let search = $state("");
	let workingList = $state([]);
	let saving = $state(false);

	$effect(() => {
		if (!open) return;
		workingList = [...associatedApps];
		search = "";
		if (installedApps.length === 0) {
			loading = true;
			apiFetchAllApps()
				.then((apps) => (installedApps = apps))
				.finally(() => (loading = false));
		}
	});

	const filteredInstalled = $derived.by(() => {
		const q = search.trim().toLowerCase();
		const assignedIds = new Set(workingList.map((a) => a.id));
		return installedApps.filter((a) => {
			if (assignedIds.has(a.id)) return false;
			if (q && !a.name.toLowerCase().includes(q) && !a.command.toLowerCase().includes(q)) return false;
			return true;
		});
	});

	function moveUp(idx) {
		if (idx <= 0) return;
		const copy = [...workingList];
		[copy[idx - 1], copy[idx]] = [copy[idx], copy[idx - 1]];
		workingList = copy;
	}

	function moveDown(idx) {
		if (idx >= workingList.length - 1) return;
		const copy = [...workingList];
		[copy[idx], copy[idx + 1]] = [copy[idx + 1], copy[idx]];
		workingList = copy;
	}

	function removeApp(id) {
		workingList = workingList.filter((a) => a.id !== id);
	}

	function addApp(app) {
		workingList = [...workingList, app];
	}

	async function save() {
		saving = true;
		try {
			const updated = await apiSetDefaultAppsList(ext, workingList);
			onSaved(updated);
			open = false;
		} finally {
			saving = false;
		}
	}
</script>

<Modal
	bind:open
	size="lg"
	z="z-[120]"
	title="Application preference order (.{ext})"
	subtitle="Top application is used as the default when opening .{ext} files"
	class="max-h-[82vh] text-xs"
	footerClass="justify-end gap-2">
	<div class="grid grid-cols-1 md:grid-cols-2 divide-y md:divide-y-0 md:divide-x divide-white/5 min-h-0 grow overflow-hidden">
		<div class="flex flex-col p-4 gap-2.5 min-h-0 overflow-hidden">
			<span class="text-xs font-medium text-zinc-400">
				Preferred order ({workingList.length})
			</span>
			<div class="overflow-y-auto flex flex-col gap-1.5 grow pr-1">
				{#if workingList.length === 0}
					<div class="m-auto text-zinc-500 text-center py-8">Using system default.<br />Add apps from the right panel.</div>
				{/if}
				{#each workingList as app, idx (app.id)}
					<div class="flex items-center justify-between gap-2 bg-white/5 px-3 py-2 rounded-xl">
						<div class="flex flex-col min-w-0">
							<span class="text-zinc-200 font-medium truncate">
								{#if idx === 0}<span class="text-xs px-1.5 py-0.5 rounded bg-white/15 text-white mr-1.5">Default</span>{/if}
								{app.name}
							</span>
							<span class="text-xs text-zinc-500 truncate">{app.command}</span>
						</div>
						<div class="flex items-center gap-1 shrink-0">
							<Button variant="default" size="none" title="Move up" disabled={idx === 0} onclick={() => moveUp(idx)} class="p-1 rounded hover:bg-white/15 disabled:opacity-30">↑</Button>
							<Button variant="default" size="none" title="Move down" disabled={idx === workingList.length - 1} onclick={() => moveDown(idx)} class="p-1 rounded hover:bg-white/15 disabled:opacity-30">↓</Button>
							<Button variant="default" size="none" title="Remove" onclick={() => removeApp(app.id)} class="p-1 rounded hover:bg-red-500/20 text-zinc-400 hover:text-red-400">✕</Button>
						</div>
					</div>
				{/each}
			</div>
		</div>

		<div class="flex flex-col p-4 gap-2.5 min-h-0 overflow-hidden">
			<span class="text-xs font-medium text-zinc-400">Installed applications</span>
			<input
				type="text"
				placeholder="Search installed apps…"
				bind:value={search}
				class="w-full px-3 py-1.5 rounded-xl bg-white/5 text-zinc-100 placeholder:text-zinc-500 focus:outline-none focus:bg-white/10 transition-colors" />
			<div class="overflow-y-auto flex flex-col gap-1 grow pr-1">
				{#if loading}
					<div class="m-auto text-zinc-500 py-8">Scanning installed apps…</div>
				{:else if filteredInstalled.length === 0}
					<div class="m-auto text-zinc-500 py-8">No applications found</div>
				{:else}
					{#each filteredInstalled as app (app.id)}
						<Button
							variant="raw"
							size="none"
							onclick={() => addApp(app)}
							class="w-full flex items-center justify-between gap-2 px-3 py-2 rounded-xl bg-white/3 hover:bg-white/10 text-left transition-colors cursor-pointer">
							<div class="flex flex-col min-w-0">
								<span class="text-zinc-200 truncate">{app.name}</span>
								<span class="text-xs text-zinc-500 truncate">{app.command}</span>
							</div>
							<span class="text-zinc-400 shrink-0">+ Add</span>
						</Button>
					{/each}
				{/if}
			</div>
		</div>
	</div>

	{#snippet footer()}
		<Button variant="default" size="sm" onclick={() => (open = false)}>Cancel</Button>
		<Button variant="primary" size="sm" disabled={saving} onclick={save}>
			{saving ? "Saving…" : "Save changes"}
		</Button>
	{/snippet}
</Modal>