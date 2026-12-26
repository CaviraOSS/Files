<script>
	import Modal from "#lib/components/Modal.svelte";
	import Button from "#lib/components/Button.svelte";
	import icons from "#lib/icons";

	let {
		info = null,
		busy = false,
		onKillAll = () => {},
		onRetry = () => {},
		onClose = () => {},
	} = $props();

	const blockers = $derived(Array.isArray(info?.blockers) ? info.blockers : []);
	const killable = $derived(blockers.filter((p) => !p.isSelf && p.pid > 1));
</script>

{#if info}
	<Modal
		size="md"
		z="z-130"
		icon="caution"
		iconClass="text-amber-400"
		iconWrapClass="bg-amber-500/10 border-amber-500/20"
		title="Drive is currently in use"
		subtitle={info.drive?.display || info.device || "Mounted volume"}
		bodyClass="px-6 pb-4 flex flex-col gap-3.5 text-xs"
		onClose={() => !busy && onClose()}>
		<p class="text-zinc-300 leading-relaxed">
			Cannot unmount right now because one or more processes still hold open files or directories on this drive.
		</p>

		{#if info.error}
			<div class="px-3.5 py-2.5 rounded-xl bg-red-500/10 border border-red-500/15 text-red-300 leading-relaxed break-words select-text flex items-start gap-2.5">
				<span class="shrink-0 mt-0.5 text-red-400">{@html icons.get("warning", "size-3.5")}</span>
				<span class="min-w-0">{info.error}</span>
			</div>
		{/if}

		{#if blockers.length > 0}
			<div class="flex flex-col gap-1">
				{#each blockers as proc (`${proc.pid}-${proc.command}`)}
					<div class="px-4 py-3 rounded-sm first:rounded-t-2xl last:rounded-b-2xl bg-white/5 flex items-center justify-between gap-3">
						<div class="min-w-0">
							<div class="flex items-center gap-2">
								<span class="text-sm font-medium text-zinc-100 truncate">{proc.command}</span>
								{#if proc.isSelf}
									<span class="px-2 py-0.5 rounded-full bg-amber-500/15 text-amber-300 text-xs shrink-0">This app</span>
								{/if}
							</div>
							{#if proc.cmdline}
								<div class="text-xs text-zinc-400 mt-0.5 truncate" title={proc.cmdline}>{proc.cmdline}</div>
							{/if}
						</div>
						<div class="text-right shrink-0 tabular-nums">
							<div class="text-xs text-zinc-300">PID {proc.pid}</div>
							{#if proc.user}
								<div class="text-xs text-zinc-500">{proc.user}</div>
							{/if}
						</div>
					</div>
				{/each}
			</div>
		{:else}
			<div class="px-4 py-3 rounded-2xl bg-white/5 text-zinc-400 leading-relaxed">
				Could not identify the specific process holding this drive. Close any open terminals, editors, or media players accessing it and try again.
			</div>
		{/if}

		{#snippet footer()}
			<Button variant="pill" size="none" disabled={busy} onclick={onClose} class="px-5 py-2 border border-white/10 text-xs font-medium text-zinc-200">Cancel</Button>
			<div class="flex items-center gap-2">
				{#if killable.length > 0}
					<Button variant="danger" size="none" disabled={busy} onclick={() => onKillAll(killable.map((p) => p.pid))} class="px-5 py-2 rounded-full border border-red-500/20 text-xs font-medium">
						{busy ? "Stopping…" : killable.length === 1 ? "Kill process" : `Kill all (${killable.length})`}
					</Button>
				{/if}
				<Button variant="pill-primary" size="none" disabled={busy} onclick={onRetry} class="px-5 py-2 border border-white/15 text-xs">
					{busy ? "Unmounting…" : "Retry unmount"}
				</Button>
			</div>
		{/snippet}
	</Modal>
{/if}
