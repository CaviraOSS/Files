<script>
    const SIZES = { xs: 12, sm: 14, md: 16, lg: 20, xl: 24 };
    const GEOMETRY = { labelGap: 0.5, radius: 0.3, radioDot: 0.5, checkmark: 0.72, labelFont: 0.875 };

    let { 
        checked = $bindable(false), 
        group = $bindable(undefined), 
        disabled = false,
        type = 'checkbox',
        value = undefined,
        name = undefined,
        size = 'md',
        class: classes = '',
        children,
        onchange = undefined,
        ...rest
    } = $props();

    
    const isRadio = type === 'radio';
    const isChecked = $derived(
        group !== undefined 
            ? (isRadio ? group === value : Array.isArray(group) && group.includes(value))
            : checked
    );

    const px = $derived(typeof size === 'number' ? size : (SIZES[size] ?? 16));
    const geometry = GEOMETRY;

    function handleClick(e) {
        if (disabled) return;
        e.preventDefault();

        if (isRadio) {
            group !== undefined ? (group = isChecked ? undefined : value) : (checked = !checked);
        } else if (group !== undefined && Array.isArray(group)) {
            group = isChecked ? group.filter((v) => v !== value) : [...group, value];
        } else {
            checked = !checked;
        }

        if (onchange) {
            onchange(e);
        }
    }
</script>

<!-- svelte-ignore a11y_click_events_have_key_events -->
<!-- svelte-ignore a11y_no_noninteractive_element_interactions -->
<!-- svelte-ignore a11y_no_noninteractive_tabindex -->
<label 
    class="inline-flex items-center select-none {disabled ? 'opacity-40 cursor-not-allowed' : 'cursor-pointer'} {classes}"
    style="gap: {Math.round(px * geometry.labelGap)}px;"
    onclick={handleClick}
>
    <input 
        type={isRadio ? 'radio' : 'checkbox'} 
        class="sr-only" 
        tabindex="-1"
        {disabled} 
        {name}
        {value}
        checked={isChecked}
        {...rest}
    />

    <div
        tabindex={disabled ? -1 : 0}
        role={isRadio ? 'radio' : 'checkbox'}
        aria-checked={isChecked}
        onkeydown={(e) => (e.key === ' ' || e.key === 'Enter') && (e.preventDefault(), handleClick(e))}
        class="relative shrink-0 flex items-center justify-center bg-zinc-950 border border-zinc-700 
               transition-all duration-150 ease-out outline-none hover:border-zinc-500
               focus-visible:ring-2 focus-visible:ring-zinc-400 focus-visible:ring-offset-2 focus-visible:ring-offset-zinc-950
               {isChecked ? 'border-zinc-500 bg-zinc-900' : ''}
               {disabled ? 'opacity-40 cursor-not-allowed' : 'cursor-pointer'}"
        style="width: {px}px; height: {px}px; 
               {isRadio ? `border-radius: 50%` : `border-radius: ${Math.round(px * geometry.radius)}px`};"
    >
        {#if isRadio}
            <span
                class="rounded-full bg-white transition-transform duration-150 ease-out {isChecked ? 'scale-100' : 'scale-0'}"
                style="width: {Math.round(px * geometry.radioDot)}px; height: {Math.round(px * geometry.radioDot)}px;"
            ></span>
        {:else}
            <svg 
                class="stroke-white stroke-[2.5] fill-none transition-all duration-150 ease-out {isChecked ? 'opacity-100 scale-100' : 'opacity-0 scale-75'}" 
                style="width: {Math.round(px * geometry.checkmark)}px; height: {Math.round(px * geometry.checkmark)}px;"
                viewBox="0 0 24 24"
            >
                <path stroke-linecap="round" stroke-linejoin="round" d="m4.5 12.75 6 6 9-13.5" />
            </svg>
        {/if}
    </div>

    {#if children}
        <span class="text-zinc-300" style="font-size: {Math.round(px * geometry.labelFont)}px;">
            {@render children()}
        </span>
    {/if}
</label>