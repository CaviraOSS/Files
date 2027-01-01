<script>
	let { progress = 0, max = 100, strokeWidth = 3, speed = 40, amplitude = 3.7, wavelength = 40, paused = false, class: className = "" } = $props();

	let containerWidth = $state(240);

	const ratio = $derived(Math.min(1, Math.max(0, max > 0 ? progress / max : 0)));
	const pct = $derived(ratio * 100);
	const repeatCount = $derived(Math.max(3, Math.ceil(containerWidth / wavelength) + 2));
	const totalSvgWidth = $derived(repeatCount * wavelength);

	const cyclePath = $derived(`M0 5 C${wavelength * 0.15388} ${5 - amplitude} ${wavelength * 0.34612} ${5 - amplitude} ${wavelength * 0.5} 5 C${wavelength * 0.65388} ${5 + amplitude} ${wavelength * 0.84612} ${5 + amplitude} ${wavelength} 5`);
</script>

<div role="progressbar" aria-valuemin="0" aria-valuemax={max} aria-valuenow={Math.round(ratio * max)} bind:clientWidth={containerWidth} class="relative w-full h-3 flex items-center select-none {className}">
	{#if pct >= 100 || paused}
		<div class="bg-white rounded-full transition-all duration-150" style:height="{strokeWidth}px" style:width="{paused ? pct : 100}%"></div>
		<div class="bg-white/5 rounded-full" style:height="{strokeWidth}px" style:width="{paused ? 100 - pct : 0}%"></div>
	{:else}
		{#if pct > 0}
			<div class="relative h-full overflow-hidden flex items-center shrink-0 transition-[width] duration-150 ease-out" style:width="{pct}%">
				<svg class="h-2.5 shrink-0" style:width="{totalSvgWidth}px" viewBox="0 0 {totalSvgWidth} 10" fill="none">
					<g>
						{#if !paused && speed > 0}
							<animateTransform attributeName="transform" type="translate" from="0 0" to="-{wavelength} 0" dur="{wavelength / speed}s" repeatCount="indefinite" />
						{/if}
						{#each { length: repeatCount } as _, i}
							<path d={cyclePath} transform="translate({i * wavelength}, 0)" stroke="white" stroke-width={strokeWidth} stroke-linecap="round" />
						{/each}
					</g>
				</svg>
			</div>
		{/if}

		<div class="grow bg-zinc-500 rounded-full transition-all duration-150 ease-out {pct > 0 ? 'ml-1' : ''}" style:height="{strokeWidth}px"></div>
		<div class="ml-1 rounded-full bg-white shrink-0" style:width="{strokeWidth}px" style:height="{strokeWidth}px"></div>
	{/if}
</div>