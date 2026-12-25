<script>
	let { title, type = "text", class: classes, value = $bindable("") } = $props();
	const id = `input-${Math.random().toString(36).substr(2, 9)}`;
</script>

<div class="relative w-full bg-white/5 border border-white/10 shadow-sm rounded-full {classes}">
	<input type={type} id={id} placeholder=" " bind:value={value} class="peer w-full px-5 pt-6 pb-3 bg-transparent outline-none text-white" />
	<label
		for={id}
		class="absolute left-5 pointer-events-none transition-all duration-200 text-zinc-400
               text-xs top-1.5
               peer-placeholder-shown:text-base peer-placeholder-shown:top-1/2 peer-placeholder-shown:-translate-y-1/2
               peer-focus:text-xs peer-focus:top-2 peer-focus:-translate-y-0"
	>
		{title}
	</label>
</div>