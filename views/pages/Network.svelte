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
	let formShare = $state("");
	let formDomain = $state("");
	let formBucket = $state("");
	let formRegion = $state("us-east-1");
	let formPathStyle = $state(false);
	let formUseTls = $state(true);
	let formEndpointPath = $state("");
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
		{ id: "smb", label: "SMB / Samba" },
		{ id: "s3", label: "S3 / Compatible" },
		{ id: "webdav", label: "WebDAV" },
	];

	const AUTH_OPTIONS = [
		{ id: "password", label: "Password" },
		{ id: "key", label: "SSH Key" },
		{ id: "agent", label: "SSH Agent" },
	];

	const PROTO_LABELS = {
		sftp: "SFTP",
		ftp: "FTP",
		ftps: "FTPS",
		scp: "SCP",
		smb: "SMB",
		s3: "S3",
		webdav: "WebDAV",
	};

	const PROTO_ORDER = ["sftp", "scp", "smb", "s3", "webdav", "ftps", "ftp"];

	const isSshProto = $derived(formProtocol === "sftp" || formProtocol === "scp");
	const isSmbProto = $derived(formProtocol === "smb");
	const isS3Proto = $derived(formProtocol === "s3");
	const isDavProto = $derived(formProtocol === "webdav");

	function defaultPortFor(proto, useTls = true) {
		if (proto === "ftp" || proto === "ftps") return 21;
		if (proto === "smb") return 445;
		if (proto === "s3") return useTls ? 443 : 9000;
		if (proto === "webdav") return useTls ? 443 : 80;
		return 22;
	}

	function protoBadgeCls(proto) {
		if (proto === "sftp") return "bg-emerald-500/12 text-emerald-300";
		if (proto === "ftps") return "bg-sky-500/12 text-sky-300";
		if (proto === "scp") return "bg-amber-500/12 text-amber-300";
		if (proto === "smb") return "bg-orange-500/12 text-orange-300";
		if (proto === "s3") return "bg-purple-500/12 text-purple-300";
		if (proto === "webdav") return "bg-cyan-500/12 text-cyan-300";
		return "bg-white/8 text-zinc-300";
	}

	function protoIcon(proto) {
		if (proto === "s3") return "drive";
		if (proto === "smb") return "folder";
		if (proto === "webdav") return "urlLink";
		if (proto === "ftp") return "wifi";
		return "lock";
	}

	function hostSubtitle(h) {
		if (h.protocol === "s3") {
			return `${h.bucket ? `${h.bucket} · ` : ""}${h.host}`;
		}
		if (h.protocol === "smb") {
			const user = h.username ? `${h.username}@` : "";
			const sh = h.share ? `/${h.share}` : "";
			return `${user}${h.host}${sh}`;
		}
		return `${h.username ? `${h.username}@` : ""}${h.host}:${h.port}`;
	}

	function hostPath(h) {
		const raw = (h.initialPath || "/").trim();
		const init = raw.startsWith("/") ? raw : `/${raw}`;
		return `${h.protocol}://${h.id}${init}`;
	}

	// Only show protocol filter pills for protocols that actually exist in saved hosts.
	const availableProtoFilters = $derived.by(() => {
		const present = new Set(hosts.map((h) => h.protocol));
		const list = PROTO_ORDER.filter((p) => present.has(p)).map((id) => ({
			id,
			label: PROTO_LABELS[id] || id.toUpperCase(),
		}));
		return list.length > 0 ? [{ id: "all", label: "All" }, ...list] : [];
	});

	$effect(() => {
		if (protoFilter !== "all" && !hosts.some((h) => h.protocol === protoFilter)) {
			protoFilter = "all";
		}
	});

	const sshCount = $derived(hosts.filter((h) => h.protocol === "sftp" || h.protocol === "scp").length);
	const shareCount = $derived(hosts.filter((h) => h.protocol === "smb" || h.protocol === "webdav" || h.protocol === "ftp" || h.protocol === "ftps").length);
	const s3Count = $derived(hosts.filter((h) => h.protocol === "s3").length);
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
				(h.bucket || "").toLowerCase().includes(q) ||
				(h.share || "").toLowerCase().includes(q) ||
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
		formShare = "";
		formDomain = "";
		formBucket = "";
		formRegion = "us-east-1";
		formPathStyle = false;
		formUseTls = true;
		formEndpointPath = "";
		formError = "";
		showEditor = true;
	}

	function openEdit(h) {
		editingId = h.id;
		formLabel = h.label || "";
		formGroup = h.group || "";
		formProtocol = h.protocol || "sftp";
		formHost = h.host || "";
		formPort = h.port || defaultPortFor(h.protocol, h.useTls ?? true);
		formUsername = h.username || "";
		formAuthType = h.authType || "password";
		formPassword = "";
		formSavePassword = Boolean(h.savedPassword);
		formKeyPath = h.keyPath || "";
		formInitialPath = h.initialPath || "/";
		formInsecureTls = Boolean(h.insecureTls);
		formShare = h.share || "";
		formDomain = h.domain || "";
		formBucket = h.bucket || "";
		formRegion = h.region || "us-east-1";
		formPathStyle = Boolean(h.pathStyle);
		formUseTls = h.useTls ?? true;
		formEndpointPath = h.endpointPath || "";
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
			port: Number(formPort) || defaultPortFor(formProtocol, formUseTls),
			username: formUsername.trim(),
			authType: isSshProto ? formAuthType : "password",
			password: formPassword || undefined,
			savePassword: formSavePassword,
			keyPath: isSshProto && formAuthType === "key" ? formKeyPath.trim() : "",
			initialPath: formInitialPath.trim() || "/",
			insecureTls: formProtocol === "ftps" || formProtocol === "webdav" || formProtocol === "s3" ? formInsecureTls : false,
			share: isSmbProto ? formShare.trim() : "",
			domain: isSmbProto ? formDomain.trim() : "",
			bucket: isS3Proto ? formBucket.trim() : "",
			region: isS3Proto ? formRegion.trim() || "us-east-1" : "",
			pathStyle: isS3Proto ? formPathStyle : false,
			useTls: isS3Proto || isDavProto ? formUseTls : true,
			endpointPath: isDavProto ? formEndpointPath.trim() : "",
		};
	}

	async function saveHost(testAfter = false) {
		if (!formHost.trim()) {
			formError = isS3Proto ? "S3 endpoint host is required." : "Hostname or IP address is required.";
			return;
		}
		if (isS3Proto && !formBucket.trim()) {
			formError = "Bucket name is required for S3.";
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
						? "Authentication failed. Check your credentials."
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

		<div class="flex flex-wrap items-center justify-between gap-2 px-1 shrink-0">
			<span class="text-xs font-medium uppercase tracking-wider text-zinc-400">
				Hosts <span class="text-zinc-500 font-normal">({filteredHosts.length})</span>
			</span>
			{#if availableProtoFilters.length > 2}
				<div class="flex items-center gap-1 flex-wrap">
					{#each availableProtoFilters as p (p.id)}
						<Button
							variant="raw"
							size="none"
							onclick={() => (protoFilter = p.id)}
							class="px-2.5 py-1 rounded-full text-xs transition-colors cursor-pointer {protoFilter === p.id ? 'bg-white/15 text-white font-medium' : 'bg-white/5 text-zinc-400 hover:bg-white/10 hover:text-zinc-100'}">
							{p.label}
						</Button>
					{/each}
				</div>
			{/if}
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
							? "Add SFTP, FTP, FTPS, SCP, SMB, S3, or WebDAV servers to browse, transfer, and open remote files directly inside Cavira Files."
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
									class="group flex flex-col gap-3 px-4 py-3.5 rounded-sm {list.length < 3 ? 'last:rounded-r-2xl' : ''} bg-white/3 hover:bg-white/8 transition-colors min-w-0">
									<div class="flex items-start justify-between gap-3">
										<div class="flex items-center gap-3 min-w-0">
											<span class="size-9 rounded-xl bg-white/5 flex items-center justify-center text-zinc-300 shrink-0">
												{@html icons.get(protoIcon(h.protocol), "size-4")}
											</span>
											<div class="flex flex-col min-w-0">
												<span class="text-sm text-zinc-100 truncate">{h.label}</span>
												<span class="text-xs text-zinc-400 truncate">{hostSubtitle(h)}</span>
											</div>
										</div>
										<span class="px-2 py-0.5 rounded-full text-[10px] font-medium uppercase tracking-wide shrink-0 {protoBadgeCls(h.protocol)}">
											{PROTO_LABELS[h.protocol] || h.protocol}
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
												Credentials saved
											{:else}
												Prompt credentials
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
		subtitle="Connect over SFTP, FTP, FTPS, SCP, SMB, S3, or WebDAV"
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
						placeholder={isS3Proto ? "Backups Bucket" : isSmbProto ? "Home NAS" : "Production Web"}
						class="w-full px-3 py-2 rounded-xl bg-white/5 border border-white/10 text-zinc-100 placeholder:text-zinc-500 outline-none focus:bg-white/10 focus:border-white/20 transition-colors" />
				</label>
				<label class="flex flex-col gap-1.5">
					<span class="text-zinc-200 font-medium">Group</span>
					<input
						type="text"
						bind:value={formGroup}
						placeholder="Homelab, Cloud, Work…"
						class="w-full px-3 py-2 rounded-xl bg-white/5 border border-white/10 text-zinc-100 placeholder:text-zinc-500 outline-none focus:bg-white/10 focus:border-white/20 transition-colors" />
				</label>
			</div>

			<div class="grid grid-cols-[11rem_1fr_5.5rem] gap-2.5 items-end">
				<div class="flex flex-col gap-1.5">
					<span class="text-zinc-200 font-medium">Protocol</span>
					<Dropdown
						bind:selected={formProtocol}
						options={PROTOCOL_OPTIONS}
						innerClass="py-2 rounded-xl bg-white/5 border-white/10"
						onSelect={(val) => {
							formPort = defaultPortFor(val, formUseTls);
						}} />
				</div>
				<label class="flex flex-col gap-1.5">
					<span class="text-zinc-200 font-medium">{isS3Proto ? "Endpoint host" : "Host / IP"}</span>
					<input
						type="text"
						bind:value={formHost}
						placeholder={isS3Proto ? "s3.amazonaws.com" : "192.168.1.20 or example.com"}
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

			{#if isSmbProto}
				<div class="grid grid-cols-1 sm:grid-cols-2 gap-3">
					<label class="flex flex-col gap-1.5">
						<span class="text-zinc-200 font-medium">Share name</span>
						<input
							type="text"
							bind:value={formShare}
							placeholder="Leave blank to list shares"
							class="w-full px-3 py-2 rounded-xl bg-white/5 border border-white/10 text-zinc-100 placeholder:text-zinc-500 outline-none focus:bg-white/10 focus:border-white/20 transition-colors" />
					</label>
					<label class="flex flex-col gap-1.5">
						<span class="text-zinc-200 font-medium">Domain / Workgroup</span>
						<input
							type="text"
							bind:value={formDomain}
							placeholder="Optional (e.g. WORKGROUP)"
							class="w-full px-3 py-2 rounded-xl bg-white/5 border border-white/10 text-zinc-100 placeholder:text-zinc-500 outline-none focus:bg-white/10 focus:border-white/20 transition-colors" />
					</label>
				</div>
			{/if}

			{#if isS3Proto}
				<div class="grid grid-cols-1 sm:grid-cols-2 gap-3">
					<label class="flex flex-col gap-1.5">
						<span class="text-zinc-200 font-medium">Bucket</span>
						<input
							type="text"
							bind:value={formBucket}
							placeholder="my-bucket"
							class="w-full px-3 py-2 rounded-xl bg-white/5 border border-white/10 text-zinc-100 placeholder:text-zinc-500 outline-none focus:bg-white/10 focus:border-white/20 transition-colors" />
					</label>
					<label class="flex flex-col gap-1.5">
						<span class="text-zinc-200 font-medium">Region</span>
						<input
							type="text"
							bind:value={formRegion}
							placeholder="us-east-1"
							class="w-full px-3 py-2 rounded-xl bg-white/5 border border-white/10 text-zinc-100 placeholder:text-zinc-500 outline-none focus:bg-white/10 focus:border-white/20 transition-colors" />
					</label>
				</div>
			{/if}

			{#if isDavProto}
				<label class="flex flex-col gap-1.5">
					<span class="text-zinc-200 font-medium">Base path</span>
					<input
						type="text"
						bind:value={formEndpointPath}
						placeholder="/remote.php/dav/files/user"
						class="w-full px-3 py-2 rounded-xl bg-white/5 border border-white/10 text-zinc-100 placeholder:text-zinc-500 outline-none focus:bg-white/10 focus:border-white/20 transition-colors" />
				</label>
			{/if}

			<div class="grid grid-cols-1 sm:grid-cols-2 gap-3">
				<label class="flex flex-col gap-1.5">
					<span class="text-zinc-200 font-medium">{isS3Proto ? "Access Key ID" : "Username"}</span>
					<input
						type="text"
						bind:value={formUsername}
						placeholder={isS3Proto ? "AKIA…" : isSshProto ? "root" : isSmbProto ? "guest" : "user"}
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
					<span class="text-zinc-200 font-medium">{isS3Proto ? "Secret Access Key" : "Password"}</span>
					<input
						type="password"
						bind:value={formPassword}
						placeholder={editingId && formSavePassword ? "Saved — leave blank to keep" : "Optional — leave blank to prompt"}
						class="w-full px-3 py-2 rounded-xl bg-white/5 border border-white/10 text-zinc-100 placeholder:text-zinc-500 outline-none focus:bg-white/10 focus:border-white/20 transition-colors" />
				</label>
				<div class="flex items-center justify-between pt-0.5">
					<div class="flex flex-col">
						<span class="text-zinc-200">{isS3Proto ? "Save secret key" : "Save password"}</span>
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

			{#if isS3Proto || isDavProto}
				<div class="flex items-center justify-between pt-0.5">
					<div class="flex flex-col">
						<span class="text-zinc-200">Use HTTPS / TLS</span>
						<span class="text-[11px] text-zinc-500">Disable only for plain HTTP local servers</span>
					</div>
					<Switch bind:checked={formUseTls} />
				</div>
			{/if}

			{#if isS3Proto}
				<div class="flex items-center justify-between pt-0.5">
					<div class="flex flex-col">
						<span class="text-zinc-200">Path-style URLs</span>
						<span class="text-[11px] text-zinc-500">Enable for MinIO, self-hosted S3, and IP endpoints</span>
					</div>
					<Switch bind:checked={formPathStyle} />
				</div>
			{/if}

			{#if formProtocol === "ftps" || isDavProto || isS3Proto}
				<div class="flex items-center justify-between pt-0.5">
					<div class="flex flex-col">
						<span class="text-zinc-200">Allow self-signed TLS certificate</span>
						<span class="text-[11px] text-zinc-500">Skip certificate authority verification for homelab servers</span>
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
		subtitle="{(PROTO_LABELS[connectPrompt.protocol] || connectPrompt.protocol).toUpperCase()} · {hostSubtitle(connectPrompt)}"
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
				<span class="text-zinc-400">{connectPrompt.protocol === "s3" ? "Secret Access Key" : "Password"}</span>
				<input
					type="password"
					bind:value={connectPw}
					placeholder={connectPrompt.protocol === "s3" ? "Enter secret key" : "Enter password"}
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
