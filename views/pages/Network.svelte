<script>
	import { onMount } from "svelte";
	import icons from "#lib/icons";
	import PageHeader from "#lib/components/PageHeader.svelte";
	import Button from "#lib/components/Button.svelte";
	import Dropdown from "#lib/components/Dropdown.svelte";
	import Modal from "#lib/components/Modal.svelte";
	import Switch from "#lib/components/Switch.svelte";
	import SearchBar from "#lib/components/SearchBar.svelte";
	import ErrorBanner from "#lib/components/ErrorBanner.svelte";
	import DirPicker from "#lib/components/DirPicker.svelte";
	import { hoverScroll } from "#lib/utils/scroll.js";
	import { isTauri, tauriInvoke } from "#lib/utils/api.js";
	import { showAlert } from "#lib/utils/alerts.svelte.js";
	import { formatDate } from "#lib/utils/format.js";

	let { onOpenHost = () => {} } = $props();

	let hosts = $state([]);
	let loading = $state(true);
	let error = $state("");
	let query = $state("");
	let protoFilter = $state("all");

	let showEditor = $state(false);
	let editingId = $state(null);
	let formLabel = $state("");
	let formGroup = $state("");
	let formProtocol = $state("sftp");
	let formHost = $state("");
	let formPort = $state(22);
	let formUsername = $state("");
	let formAuthType = $state("password");
	let formPassword = $state("");
	let formSavePassword = $state(false);
	let formKeyPath = $state("");
	let formInitialPath = $state("/");
	let formInsecureTls = $state(false);
	let formError = $state("");
	let formBusy = $state(false);
	let showKeyPicker = $state(false);

	let connectPrompt = $state(null);
	let connectPw = $state("");
	let connectErr = $state("");
	let connectBusy = $state(false);
	let connectingId = $state(null);

	let pendingDelete = $state(null);
	let deleteBusy = $state(false);

	const PROTOCOL_OPTIONS = [
		{ id: "sftp", label: "SFTP (SSH)" },
		{ id: "ftp", label: "FTP" },
		{ id: "ftps", label: "FTPS (TLS)" },
		{ id: "scp", label: "SCP (SSH)" },
	];

	const AUTH_OPTIONS = [
		{ id: "password", label: "Password" },
		{ id: "key", label: "SSH Key" },
		{ id: "agent", label: "SSH Agent" },
	];

	const PROTO_FILTERS = [
		{ id: "all", label: "All" },
		{ id: "sftp", label: "SFTP" },
		{ id: "ftp", label: "FTP" },
		{ id: "ftps", label: "FTPS" },
		{ id: "scp", label: "SCP" },
	];

	const isSshProto = $derived(formProtocol === "sftp" || formProtocol === "scp");

	function defaultPortFor(proto) {
		return proto === "ftp" || proto === "ftps" ? 21 : 22;
	}

	function protoBadgeCls(proto) {
		if (proto === "sftp") return "bg-emerald-500/12 text-emerald-300";
		if (proto === "ftps") return "bg-sky-500/12 text-sky-300";
		if (proto === "scp") return "bg-amber-500/12 text-amber-300";
		return "bg-white/8 text-zinc-300";
	}

	function hostPath(h) {
		const raw = (h.initialPath || "/").trim();
		const init = raw.startsWith("/") ? raw : `/${raw}`;
		return `${h.protocol}://${h.id}${init}`;
	}

	const sshCount = $derived(hosts.filter((h) => h.protocol === "sftp" || h.protocol === "scp").length);
	const ftpCount = $derived(hosts.filter((h) => h.protocol === "ftp" || h.protocol === "ftps").length);
	const lastUsedHost = $derived.by(() => {
		const withTs = hosts.filter((h) => h.lastConnectedAt);
		if (!withTs.length) return null;
		return [...withTs].sort((a, b) => (b.lastConnectedAt || 0) - (a.lastConnectedAt || 0))[0];
	});

	const filteredHosts = $derived.by(() => {
		const q = query.trim().toLowerCase();
		return hosts.filter((h) => {
			if (protoFilter !== "all" && h.protocol !== protoFilter) return false;
			if (!q) return true;
			return (
				(h.label || "").toLowerCase().includes(q) ||
				(h.host || "").toLowerCase().includes(q) ||
				(h.username || "").toLowerCase().includes(q) ||
				(h.group || "").toLowerCase().includes(q) ||
				(h.protocol || "").toLowerCase().includes(q)
			);
		});
	});

	const groupedHosts = $derived.by(() => {
		const map = new Map();
		for (const h of filteredHosts) {
			const g = (h.group || "").trim() || "Saved hosts";
			if (!map.has(g)) map.set(g, []);
			map.get(g).push(h);
		}
		return Array.from(map.entries()).sort((a, b) => {
			if (a[0] === "Saved hosts") return 1;
			if (b[0] === "Saved hosts") return -1;
			return a[0].localeCompare(b[0]);
		});
	});

	async function loadHosts() {
		if (!isTauri) {
			loading = false;
			return;
		}
		loading = true;
		error = "";
		try {
			const res = await tauriInvoke("network_hosts_list");
			hosts = Array.isArray(res?.hosts) ? res.hosts : [];
		} catch (err) {
			error = err?.message || String(err || "Failed to load hosts");
		} finally {
			loading = false;
		}
	}

	function openAdd() {
		editingId = null;
		formLabel = "";
		formGroup = "";
		formProtocol = "sftp";
		formHost = "";
		formPort = 22;
		formUsername = "";
		formAuthType = "password";
		formPassword = "";
		formSavePassword = false;
		formKeyPath = "";
		formInitialPath = "/";
		formInsecureTls = false;
		formError = "";
		showEditor = true;
	}

	function openEdit(h) {
		editingId = h.id;
		formLabel = h.label || "";
		formGroup = h.group || "";
		formProtocol = h.protocol || "sftp";
		formHost = h.host || "";
		formPort = h.port || defaultPortFor(h.protocol);
		formUsername = h.username || "";
		formAuthType = h.authType || "password";
		formPassword = "";
		formSavePassword = Boolean(h.savedPassword);
		formKeyPath = h.keyPath || "";
		formInitialPath = h.initialPath || "/";
		formInsecureTls = Boolean(h.insecureTls);
		formError = "";
		showEditor = true;
	}

	function buildPayload() {
		return {
			id: editingId || undefined,
			label: formLabel.trim(),
			group: formGroup.trim(),
			protocol: formProtocol,
			host: formHost.trim(),
			port: Number(formPort) || defaultPortFor(formProtocol),
			username: formUsername.trim(),
			authType: isSshProto ? formAuthType : "password",
			password: formPassword || undefined,
			savePassword: formSavePassword,
			keyPath: isSshProto && formAuthType === "key" ? formKeyPath.trim() : "",
			initialPath: formInitialPath.trim() || "/",
			insecureTls: formProtocol === "ftps" ? formInsecureTls : false,
		};
	}

	async function saveHost(testAfter = false) {
		if (!formHost.trim()) {
			formError = "Hostname or IP address is required.";
			return;
		}
		formBusy = true;
		formError = "";
		try {
			const saved = await tauriInvoke("network_hosts_save", { host: buildPayload() });
			await loadHosts();
			if (testAfter) {
				try {
					await tauriInvoke("network_hosts_test", {
						id: saved.id,
						password: formPassword || null,
					});
					showAlert(`Connected to ${saved.label}`, 2200);
					editingId = saved.id;
					await loadHosts();
				} catch (err) {
					const msg = String(err?.message || err || "");
					formError = msg.includes("AUTH_REQUIRED")
						? "Authentication failed. Check username, password, or SSH key."
						: msg || "Connection test failed.";
				}
			} else {
				showEditor = false;
				showAlert(`Saved ${saved.label}`, 2000);
			}
		} catch (err) {
			formError = err?.message || String(err || "Failed to save host");
		} finally {
			formBusy = false;
		}
	}

	async function connectHost(h) {
		if (connectingId) return;
		if (h.authType === "password" && h.username && !h.hasPassword) {
			connectPrompt = h;
			connectPw = "";
			connectErr = "";
			return;
		}
		connectingId = h.id;
		error = "";
		try {
			await tauriInvoke("network_hosts_test", { id: h.id, password: null });
			onOpenHost(hostPath(h));
		} catch (err) {
			const msg = String(err?.message || err || "");
			if (msg.includes("AUTH_REQUIRED")) {
				connectPrompt = h;
				connectPw = "";
				connectErr = "Authentication required. Enter password to connect.";
			} else {
				error = msg || `Failed to connect to ${h.label}`;
			}
		} finally {
			connectingId = null;
		}
	}

	async function submitConnectPassword() {
		if (!connectPrompt || connectBusy) return;
		connectBusy = true;
		connectErr = "";
		const target = connectPrompt;
		try {
			await tauriInvoke("network_hosts_unlock", { id: target.id, password: connectPw });
			connectPrompt = null;
			connectPw = "";
			await loadHosts();
			onOpenHost(hostPath(target));
		} catch (err) {
			const msg = String(err?.message || err || "");
			connectErr = msg.includes("AUTH_REQUIRED")
				? "Incorrect credentials. Please try again."
				: msg || "Connection failed.";
		} finally {
			connectBusy = false;
		}
	}

	async function confirmDelete() {
		if (!pendingDelete || deleteBusy) return;
		deleteBusy = true;
		try {
			await tauriInvoke("network_hosts_delete", { id: pendingDelete.id });
			showAlert(`Removed ${pendingDelete.label}`, 2000);
			pendingDelete = null;
			await loadHosts();
		} catch (err) {
			error = err?.message || String(err || "Failed to delete host");
		} finally {
			deleteBusy = false;
		}
	}

	onMount(loadHosts);
</script>

<main class="grow flex flex-col gap-1 pb-2 pr-2 min-w-0 select-none overflow-hidden">
	<PageHeader title="Network" icon="wifi">
		<div class="flex items-center gap-2 shrink-0">
			<SearchBar
				bind:value={query}
				placeholder="Search hosts…"
				showFilters={false}
				compact
				class="w-48 sm:w-64" />
			<Button variant="icon" size="icon-sm" aria-label="Refresh" title="Refresh hosts" onclick={loadHosts}>
				{@html icons.get("rotate", "size-3.5")}
			</Button>
			<Button
				variant="pill-primary"
				size="none"
				onclick={openAdd}
				class="px-5 py-2 border border-white/15 text-xs shrink-0">
				{@html icons.get("plus", "size-3.5")}
				<span>Add host</span>
			</Button>
		</div>
	</PageHeader>

	<div use:hoverScroll class="grow min-h-0 flex flex-col gap-5 bg-zinc-950/50 rounded-t-sm rounded-b-2xl p-4">
		{#if error}
			<ErrorBanner error={error} onDismiss={() => (error = "")} class="shrink-0" />
		{/if}

		{#if hosts.length > 0}
			<div class="grid grid-cols-2 lg:grid-cols-4 gap-1 rounded-2xl overflow-hidden shrink-0">
				<div class="px-4 py-3 rounded-sm bg-white/3 flex items-center gap-3 min-w-0">
					<span class="size-8 rounded-xl bg-white/5 flex items-center justify-center text-zinc-300 shrink-0">
						{@html icons.get("wifi", "size-4")}
					</span>
					<div class="flex flex-col min-w-0">
						<span class="text-[11px] text-zinc-500">Total hosts</span>
						<span class="text-sm font-medium text-zinc-100 tabular-nums">{hosts.length}</span>
					</div>
				</div>
				<div class="px-4 py-3 rounded-sm bg-white/3 flex items-center gap-3 min-w-0">
					<span class="size-8 rounded-xl bg-white/5 flex items-center justify-center text-emerald-300 shrink-0">
						{@html icons.get("lock", "size-4")}
					</span>
					<div class="flex flex-col min-w-0">
						<span class="text-[11px] text-zinc-500">SFTP / SCP</span>
						<span class="text-sm font-medium text-zinc-100 tabular-nums">{sshCount}</span>
					</div>
				</div>
				<div class="px-4 py-3 rounded-sm bg-white/3 flex items-center gap-3 min-w-0">
					<span class="size-8 rounded-xl bg-white/5 flex items-center justify-center text-sky-300 shrink-0">
						{@html icons.get("drive", "size-4")}
					</span>
					<div class="flex flex-col min-w-0">
						<span class="text-[11px] text-zinc-500">FTP / FTPS</span>
						<span class="text-sm font-medium text-zinc-100 tabular-nums">{ftpCount}</span>
					</div>
				</div>
				<Button
					variant="raw"
					size="none"
					disabled={!lastUsedHost}
					onclick={() => lastUsedHost && connectHost(lastUsedHost)}
					class="px-4 py-3 rounded-sm bg-white/3 hover:bg-white/10 disabled:opacity-50 disabled:hover:bg-white/3 flex items-center gap-3 min-w-0 text-left transition-colors cursor-pointer">
					<span class="size-8 rounded-xl bg-white/5 flex items-center justify-center text-zinc-300 shrink-0">
						{@html icons.get("play", "size-3.5")}
					</span>
					<div class="flex flex-col min-w-0">
						<span class="text-[11px] text-zinc-500">Quick connect</span>
						<span class="text-sm font-medium text-zinc-100 truncate">{lastUsedHost ? lastUsedHost.label : "None yet"}</span>
					</div>
				</Button>
			</div>
		{/if}

		<div class="flex flex-wrap items-center justify-between gap-2 px-1 shrink-0">
			<span class="text-xs font-medium uppercase tracking-wider text-zinc-400">
				Hosts <span class="text-zinc-500 font-normal">({filteredHosts.length})</span>
			</span>
			<div class="flex items-center gap-1 flex-wrap">
				{#each PROTO_FILTERS as p (p.id)}
					<Button
						variant="raw"
						size="none"
						onclick={() => (protoFilter = p.id)}
						class="px-2.5 py-1 rounded-full text-xs transition-colors cursor-pointer {protoFilter === p.id ? 'bg-white/15 text-white font-medium' : 'bg-white/5 text-zinc-400 hover:bg-white/10 hover:text-zinc-100'}">
						{p.label}
					</Button>
				{/each}
			</div>
		</div>

		{#if loading}
			<div class="grid grid-cols-1 sm:grid-cols-2 lg:grid-cols-3 gap-1 rounded-2xl overflow-hidden">
				{#each [0, 1, 2] as i (i)}
					<div class="h-24 rounded-sm bg-white/3 animate-pulse"></div>
				{/each}
			</div>
		{:else if filteredHosts.length === 0}
			<div class="grow min-h-60 rounded-2xl bg-white/3 flex flex-col items-center justify-center gap-3 p-8 text-center">
				<div class="size-12 rounded-2xl bg-white/5 flex items-center justify-center text-zinc-400">
					{@html icons.get("wifi", "size-6")}
				</div>
				<div class="flex flex-col gap-1 max-w-sm">
					<span class="text-sm font-medium text-zinc-100">
						{hosts.length === 0 ? "No network hosts yet" : "No matching hosts"}
					</span>
					<span class="text-xs text-zinc-500">
						{hosts.length === 0
							? "Add SFTP, FTP, FTPS, or SCP servers to browse, transfer, and open remote projects directly in VS Code or Terminal."
							: "Try a different search query or protocol filter."}
					</span>
				</div>
				{#if hosts.length === 0}
					<Button
						variant="pill-primary"
						size="none"
						onclick={openAdd}
						class="px-5 py-2 border border-white/15 text-xs mt-1">
						{@html icons.get("plus", "size-3.5")}
						<span>Add your first host</span>
					</Button>
				{/if}
			</div>
		{:else}
			<div class="flex flex-col gap-5">
				{#each groupedHosts as [groupName, list] (groupName)}
					<section class="flex flex-col gap-2">
						{#if groupedHosts.length > 1 || groupName !== "Saved hosts"}
							<span class="px-1 text-[11px] font-medium uppercase tracking-wider text-zinc-500">
								{groupName} <span class="text-zinc-600">({list.length})</span>
							</span>
						{/if}
						<div class="grid grid-cols-1 sm:grid-cols-2 lg:grid-cols-3 gap-1 rounded-2xl overflow-hidden">
							{#each list as h (h.id)}
								<!-- svelte-ignore a11y_click_events_have_key_events -->
								<!-- svelte-ignore a11y_no_static_element_interactions -->
								<div
									ondblclick={() => connectHost(h)}
									class="group flex flex-col gap-3 px-4 py-3.5 rounded-sm bg-white/3 hover:bg-white/8 transition-colors min-w-0">
									<div class="flex items-start justify-between gap-3">
										<div class="flex items-center gap-3 min-w-0">
											<span class="size-9 rounded-xl bg-white/5 flex items-center justify-center text-zinc-300 shrink-0">
												{@html icons.get(h.protocol === "ftp" ? "wifi" : "lock", "size-4")}
											</span>
											<div class="flex flex-col min-w-0">
												<span class="text-sm text-zinc-100 truncate">{h.label}</span>
												<span class="text-xs text-zinc-400 truncate">
													{h.username ? `${h.username}@` : ""}{h.host}:{h.port}
												</span>
											</div>
										</div>
										<span class="px-2 py-0.5 rounded-full text-[10px] font-medium uppercase tracking-wide shrink-0 {protoBadgeCls(h.protocol)}">
											{h.protocol}
										</span>
									</div>

									<div class="flex items-center justify-between gap-2 pt-2 border-t border-white/5">
										<span class="text-[11px] text-zinc-500 truncate">
											{#if h.lastConnectedAt}
												{formatDate(h.lastConnectedAt)}
											{:else if h.authType === "key" && (h.protocol === "sftp" || h.protocol === "scp")}
												SSH key
											{:else if h.authType === "agent" && (h.protocol === "sftp" || h.protocol === "scp")}
												SSH agent
											{:else if h.savedPassword}
												Password saved
											{:else}
												Prompt password
											{/if}
										</span>
										<div class="flex items-center gap-1.5 shrink-0">
											<Button
												variant="icon"
												size="icon-sm"
												aria-label="Edit {h.label}"
												title="Edit host"
												onclick={() => openEdit(h)}>
												{@html icons.get("edit", "size-3.5")}
											</Button>
											<Button
												variant="icon"
												size="icon-sm"
												aria-label="Delete {h.label}"
												title="Delete host"
												onclick={() => (pendingDelete = h)}>
												{@html icons.get("trash", "size-3.5")}
											</Button>
											<Button
												variant="pill-primary"
												size="none"
												disabled={connectingId === h.id}
												onclick={() => connectHost(h)}
												class="px-4 py-1.5 border border-white/15 text-xs">
												{connectingId === h.id ? "Connecting…" : "Connect"}
											</Button>
										</div>
									</div>
								</div>
							{/each}
						</div>
					</section>
				{/each}
			</div>
		{/if}
	</div>
</main>

{#if showEditor}
	<Modal
		size="lg"
		z="z-130"
		icon="wifi"
		title={editingId ? "Edit host" : "Add host"}
		subtitle="Connect over SFTP, FTP, FTPS, or SCP"
		closeOnEsc={!showKeyPicker}
		footerClass="justify-between gap-3"
		onClose={() => (showEditor = false)}>
		<div class="px-6 pb-5 flex flex-col gap-3.5 text-xs select-none max-h-[68vh] overflow-y-auto">
			<div class="grid grid-cols-1 sm:grid-cols-2 gap-3">
				<label class="flex flex-col gap-1.5">
					<span class="text-zinc-200 font-medium">Label</span>
					<input
						type="text"
						bind:value={formLabel}
						placeholder="Production Web"
						class="w-full px-3 py-2 rounded-xl bg-white/5 border border-white/10 text-zinc-100 placeholder:text-zinc-500 outline-none focus:bg-white/10 focus:border-white/20 transition-colors" />
				</label>
				<label class="flex flex-col gap-1.5">
					<span class="text-zinc-200 font-medium">Group</span>
					<input
						type="text"
						bind:value={formGroup}
						placeholder="Homelab, Work…"
						class="w-full px-3 py-2 rounded-xl bg-white/5 border border-white/10 text-zinc-100 placeholder:text-zinc-500 outline-none focus:bg-white/10 focus:border-white/20 transition-colors" />
				</label>
			</div>

			<div class="grid grid-cols-[10rem_1fr_5.5rem] gap-2.5 items-end">
				<div class="flex flex-col gap-1.5">
					<span class="text-zinc-200 font-medium">Protocol</span>
					<Dropdown
						bind:selected={formProtocol}
						options={PROTOCOL_OPTIONS}
						innerClass="py-2 rounded-xl bg-white/5 border-white/10"
						onSelect={(val) => {
							const prevDefault = formPort === 21 || formPort === 22;
							if (prevDefault) formPort = defaultPortFor(val);
						}} />
				</div>
				<label class="flex flex-col gap-1.5">
					<span class="text-zinc-200 font-medium">Host / IP</span>
					<input
						type="text"
						bind:value={formHost}
						placeholder="192.168.1.20 or example.com"
						class="w-full px-3 py-2 rounded-xl bg-white/5 border border-white/10 text-zinc-100 placeholder:text-zinc-500 outline-none focus:bg-white/10 focus:border-white/20 transition-colors" />
				</label>
				<label class="flex flex-col gap-1.5">
					<span class="text-zinc-200 font-medium">Port</span>
					<input
						type="number"
						min="1"
						max="65535"
						bind:value={formPort}
						class="w-full px-3 py-2 rounded-xl bg-white/5 border border-white/10 text-zinc-100 outline-none focus:bg-white/10 focus:border-white/20 transition-colors tabular-nums" />
				</label>
			</div>

			<div class="grid grid-cols-1 sm:grid-cols-2 gap-3">
				<label class="flex flex-col gap-1.5">
					<span class="text-zinc-200 font-medium">Username</span>
					<input
						type="text"
						bind:value={formUsername}
						placeholder={isSshProto ? "root" : "anonymous"}
						class="w-full px-3 py-2 rounded-xl bg-white/5 border border-white/10 text-zinc-100 placeholder:text-zinc-500 outline-none focus:bg-white/10 focus:border-white/20 transition-colors" />
				</label>
				{#if isSshProto}
					<div class="flex flex-col gap-1.5">
						<span class="text-zinc-200 font-medium">Authentication</span>
						<Dropdown
							bind:selected={formAuthType}
							options={AUTH_OPTIONS}
							innerClass="py-2 rounded-xl bg-white/5 border-white/10" />
					</div>
				{:else}
					<label class="flex flex-col gap-1.5">
						<span class="text-zinc-200 font-medium">Initial path</span>
						<input
							type="text"
							bind:value={formInitialPath}
							placeholder="/"
							class="w-full px-3 py-2 rounded-xl bg-white/5 border border-white/10 text-zinc-100 placeholder:text-zinc-500 outline-none focus:bg-white/10 focus:border-white/20 transition-colors" />
					</label>
				{/if}
			</div>

			{#if !isSshProto || formAuthType === "password"}
				<label class="flex flex-col gap-1.5">
					<span class="text-zinc-200 font-medium">Password</span>
					<input
						type="password"
						bind:value={formPassword}
						placeholder={editingId && formSavePassword ? "Saved — leave blank to keep" : "Optional — leave blank to prompt"}
						class="w-full px-3 py-2 rounded-xl bg-white/5 border border-white/10 text-zinc-100 placeholder:text-zinc-500 outline-none focus:bg-white/10 focus:border-white/20 transition-colors" />
				</label>
				<div class="flex items-center justify-between pt-0.5">
					<div class="flex flex-col">
						<span class="text-zinc-200">Save password</span>
						<span class="text-[11px] text-zinc-500">Store in local app database for one-click connect</span>
					</div>
					<Switch bind:checked={formSavePassword} />
				</div>
			{:else if formAuthType === "key"}
				<div class="flex flex-col gap-1.5">
					<span class="text-zinc-200 font-medium">SSH private key</span>
					<div class="flex items-center gap-2">
						<div class="grow min-w-0 px-3 py-2 rounded-xl bg-white/5 border border-white/10 text-zinc-300 truncate">
							{formKeyPath || "No key selected"}
						</div>
						<Button
							variant="pill"
							size="none"
							onclick={() => (showKeyPicker = true)}
							class="px-5 py-2 border border-white/10 text-xs font-medium text-zinc-200 shrink-0">
							Browse…
						</Button>
					</div>
				</div>
			{/if}

			{#if isSshProto}
				<label class="flex flex-col gap-1.5">
					<span class="text-zinc-200 font-medium">Initial remote path</span>
					<input
						type="text"
						bind:value={formInitialPath}
						placeholder="/"
						class="w-full px-3 py-2 rounded-xl bg-white/5 border border-white/10 text-zinc-100 placeholder:text-zinc-500 outline-none focus:bg-white/10 focus:border-white/20 transition-colors" />
				</label>
			{/if}

			{#if formProtocol === "ftps"}
				<div class="flex items-center justify-between pt-0.5">
					<div class="flex flex-col">
						<span class="text-zinc-200">Allow self-signed TLS certificate</span>
						<span class="text-[11px] text-zinc-500">Skip certificate authority verification for homelab FTPS</span>
					</div>
					<Switch bind:checked={formInsecureTls} />
				</div>
			{/if}

			{#if formError}
				<div class="px-3.5 py-2 rounded-xl bg-rose-500/12 border border-rose-500/20 text-rose-200">{formError}</div>
			{/if}
		</div>

		{#snippet footer()}
			<Button
				variant="pill"
				size="none"
				disabled={formBusy}
				onclick={() => saveHost(true)}
				class="px-5 py-2 border border-white/10 text-xs font-medium text-zinc-200">
				{formBusy ? "Testing…" : "Test connection"}
			</Button>
			<div class="flex items-center gap-2 shrink-0">
				<Button
					variant="pill"
					size="none"
					disabled={formBusy}
					onclick={() => (showEditor = false)}
					class="px-5 py-2 border border-white/10 text-xs font-medium text-zinc-200">
					Cancel
				</Button>
				<Button
					variant="pill-primary"
					size="none"
					disabled={formBusy || !formHost.trim()}
					onclick={() => saveHost(false)}
					class="px-5 py-2 border border-white/15 text-xs">
					{formBusy ? "Saving…" : editingId ? "Save changes" : "Save host"}
				</Button>
			</div>
		{/snippet}
	</Modal>
{/if}

{#if showKeyPicker}
	<DirPicker
		mode="file"
		title="Select SSH private key"
		subtitle="Choose an identity file such as id_ed25519 or id_rsa."
		confirmLabel="Use key"
		onSelect={(chosen) => {
			if (chosen) formKeyPath = chosen;
			showKeyPicker = false;
		}}
		onClose={() => (showKeyPicker = false)} />
{/if}

{#if connectPrompt}
	<Modal
		size="md"
		z="z-130"
		icon="lock"
		title="Connect to {connectPrompt.label}"
		subtitle="{connectPrompt.protocol.toUpperCase()} · {connectPrompt.username ? `${connectPrompt.username}@` : ''}{connectPrompt.host}:{connectPrompt.port}"
		footerClass="justify-end gap-2"
		onClose={() => (connectPrompt = null)}>
		<form
			id="net-connect-form"
			onsubmit={(e) => {
				e.preventDefault();
				submitConnectPassword();
			}}
			class="px-6 pb-5 flex flex-col gap-3 text-xs select-none">
			<label class="flex flex-col gap-1.5">
				<span class="text-zinc-400">Password</span>
				<input
					type="password"
					bind:value={connectPw}
					placeholder="Enter password"
					class="w-full px-3.5 py-2 rounded-xl bg-white/5 border border-white/10 text-zinc-100 placeholder:text-zinc-500 outline-none focus:bg-white/10 focus:border-white/20 transition-colors" />
			</label>
			{#if connectErr}
				<div class="px-3.5 py-2 rounded-xl bg-rose-500/12 border border-rose-500/20 text-rose-200">{connectErr}</div>
			{/if}
		</form>
		{#snippet footer()}
			<Button
				variant="pill"
				size="none"
				disabled={connectBusy}
				onclick={() => (connectPrompt = null)}
				class="px-5 py-2 border border-white/10 text-xs font-medium text-zinc-200">
				Cancel
			</Button>
			<Button
				variant="pill-primary"
				size="none"
				type="submit"
				form="net-connect-form"
				disabled={connectBusy}
				class="px-5 py-2 border border-white/15 text-xs">
				{connectBusy ? "Connecting…" : "Connect"}
			</Button>
		{/snippet}
	</Modal>
{/if}

{#if pendingDelete}
	<Modal
		size="sm"
		z="z-130"
		title="Delete host?"
		subtitle="Remove {pendingDelete.label} ({pendingDelete.host}) from saved network hosts."
		footerClass="justify-end gap-2"
		onClose={() => (pendingDelete = null)}>
		{#snippet footer()}
			<Button
				variant="pill"
				size="none"
				disabled={deleteBusy}
				onclick={() => (pendingDelete = null)}
				class="px-5 py-2 border border-white/10 text-xs font-medium text-zinc-200">
				Cancel
			</Button>
			<Button
				variant="danger"
				size="none"
				disabled={deleteBusy}
				onclick={confirmDelete}
				class="px-5 py-2 border border-red-500/25 text-xs font-medium">
				{deleteBusy ? "Deleting…" : "Delete"}
			</Button>
		{/snippet}
	</Modal>
{/if}
