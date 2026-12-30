<script>
	import { onDestroy, tick } from "svelte";
	import { SvelteMap, SvelteSet } from "svelte/reactivity";
	import icons from "#lib/icons";
	import Button from "#lib/components/Button.svelte";
	import { isVideoFile } from "#lib/utils/media.js";
	import { isTauri, tauriInvoke } from "#lib/utils/api.js";
	import { getItemFullPath, getRawFileUrl, getThumbnailUrl, isSupportedImage, isAudioFile, isApkFile, isRemotePath, getAudioCoverUrl, getFileType, formatSize, formatDate, INTERNAL_DRAG_TYPE, extractDropPaths, extractDropUrls, setActiveDrag, getActiveDrag, clearActiveDrag } from "#lib/utils/files.js";
	import { hoverScroll } from "#lib/utils/scroll.js";

	let {
		directory = "/",
		viewMode = "grid",
		allItems = [],
		isLoading = false,
		searchQuery = "",
		sortKey = "name",
		sortDir = 1,
		groupBy = "none",
		showExtensions = true,
		showThumbnails = true,
		showApkIcons = true,
		showHoverPreviews = true,
		loopGifs = false,
		showHiddenBadges = true,
		selectedKeys = $bindable(new Set()),
		focusedKey = $bindable(null),
		gridCols = $bindable(4),
		explorerEl = $bindable(null),
		onItemClick = () => {},
		onItemDoubleClick = () => {},
		onItemMiddleClick = () => {},
		onContextMenu = () => {},
		onToggleSort = () => {},
		onFileDrop = () => {},
		onDropItems = () => {},
		onDropMenu = () => {},
		gridDisplaySize = 150,
	} = $props();

	const VIDEO_THUMBNAIL_POSITIONS = [0.12, 0.32, 0.52, 0.72, 0.9];

	let gridEl = $state(null);
	let marquee = $state(null);
	let isDraggingOver = $state(false);
	let draggingPaths = $state([]);
	let dropTargetKey = $state(null);
	let dragAction = $state(null);
	let springTimer = null;
	let springKey = null;
	let externalDragFired = false;

	function clearSpring() {
		clearTimeout(springTimer);
		springTimer = null;
		springKey = null;
	}
	let autoScrollTimer = null;
	let autoScrollTimestamp = 0;
	let autoScrollDirection = 0;
	let autoScrollIntensity = 0;
	let autoScrollElement = null;

	const audioCoverErrors = new SvelteSet();
	const imageThumbErrors = new SvelteMap();
	const videoThumbErrors = new SvelteSet();
	const apkThumbErrors = new SvelteSet();
	const apkThumbLoaded = new SvelteSet();
	const visibleThumbKeys = new SvelteSet();
	let thumbObserver = null;

	function getThumbObserver() {
		if (thumbObserver || typeof IntersectionObserver === "undefined") return thumbObserver;
		thumbObserver = new IntersectionObserver(
			(entries) => {
				for (const entry of entries) {
					const k = entry.target.dataset.thumbKey;
					if (!k) continue;
					if (entry.isIntersecting) {
						visibleThumbKeys.add(k);
						thumbObserver.unobserve(entry.target);
					}
				}
			},
			{ root: explorerEl || null, rootMargin: "1200px 0px" },
		);
		return thumbObserver;
	}

	function observeThumb(node, key) {
		if (!key) return {};
		const obs = getThumbObserver();
		if (obs && !visibleThumbKeys.has(key)) obs.observe(node);
		else if (!obs) visibleThumbKeys.add(key);
		return {
			update(nextKey) {
				if (nextKey && obs && !visibleThumbKeys.has(nextKey)) obs.observe(node);
			},
			destroy() {
				thumbObserver?.unobserve(node);
			},
		};
	}

	$effect(() => {
		directory;
		visibleThumbKeys.clear();
		imageThumbErrors.clear();
		videoThumbErrors.clear();
		audioCoverErrors.clear();
		apkThumbErrors.clear();
		apkThumbLoaded.clear();
		thumbObserver?.disconnect();
		thumbObserver = null;
	});
	let mtpImgAllowed = $state(new Set());
	let mtpImgLoaded = new Set();
	let mtpImgQueue = [];
	let mtpActiveKey = null;
	let mtpQueueTimer = null;
	let mtpStallTimer = null;
	let mtpToken = 0;

	function stopMtpImages() {
		mtpToken += 1;
		clearTimeout(mtpQueueTimer);
		clearTimeout(mtpStallTimer);
		mtpQueueTimer = null;
		mtpStallTimer = null;
		if (mtpActiveKey && !mtpImgLoaded.has(mtpActiveKey)) {
			const next = new Set(mtpImgAllowed);
			next.delete(mtpActiveKey);
			mtpImgAllowed = next;
		}
		mtpImgQueue = [];
		mtpActiveKey = null;
	}

	function pumpMtpQueue(token) {
		if (token !== mtpToken) return;
		if (mtpActiveKey || !mtpImgQueue.length) return;
		const key = mtpImgQueue.shift();
		mtpActiveKey = key;
		const next = new Set(mtpImgAllowed);
		next.add(key);
		mtpImgAllowed = next;
		clearTimeout(mtpStallTimer);
		mtpStallTimer = setTimeout(() => finishMtpImage(key, false), 2500);
	}

	function finishMtpImage(key, ok = true) {
		if (ok) mtpImgLoaded.add(key);
		if (mtpActiveKey !== key) return;
		clearTimeout(mtpStallTimer);
		mtpStallTimer = null;
		mtpActiveKey = null;
		pumpMtpQueue(mtpToken);
	}

	$effect(() => {
		const isMtp = inMtp;
		const loading = isLoading;
		const items = allItems;
		const mode = viewMode;
		const thumbs = showThumbnails;
		const apks = showApkIcons;
		stopMtpImages();
		if (!isMtp || loading || (!thumbs && !apks)) return;
		const token = mtpToken;
		const pending = items
			.filter((it) => !it.isDirectory && ((thumbs && mode === "grid" && isSupportedImage(it)) || (apks && isApkFile(it))))
			.map((it) => it.path || it.name)
			.filter((k) => !mtpImgLoaded.has(k) && imageThumbErrors.get(k) !== "both" && !apkThumbErrors.has(k));
		if (!pending.length) return;
		mtpImgQueue = pending;
		mtpQueueTimer = setTimeout(() => pumpMtpQueue(token), 120);
		return () => stopMtpImages();
	});
	let videoFrames = $state({});
	let videoFrameIndices = $state({});
	let hoveredVideoKey = null;
	let activeVideoTask = null;
	let frameCycleTimer = null;
	let frameCycleKey = null;

	function isGifFile(item) {
		return item.extension?.toLowerCase() === ".gif" || item.mime === "image/gif" || item.name?.toLowerCase().endsWith(".gif");
	}

	function displayName(item) {
		if (showExtensions || item.isDirectory || !item.name) return item.name;
		const dot = item.name.lastIndexOf(".");
		return dot > 0 ? item.name.slice(0, dot) : item.name;
	}

	function dateBucket(val) {
		if (!val) return "Unknown date";
		const d = new Date(val);
		if (Number.isNaN(d.getTime())) return "Unknown date";
		const diff = (Date.now() - d.getTime()) / 86_400_000;
		if (diff < 1) return "Today";
		if (diff < 2) return "Yesterday";
		if (diff < 7) return "This week";
		if (diff < 30) return "This month";
		return d.toLocaleDateString("en-IN", { month: "long", year: "numeric" });
	}

	function groupLabel(item) {
		if (groupBy === "name") {
			const first = (item.name || "").replace(/^\./, "").trim().charAt(0).toUpperCase();
			if (!first) return "Other";
			if (/[0-9]/.test(first)) return "0–9";
			if (/[A-Z]/.test(first)) return first;
			return "Other";
		}
		if (groupBy === "type") return item.isDirectory ? "Folders" : getFileType(item);
		if (groupBy === "extension") {
			if (item.isDirectory) return "Folders";
			const dot = item.name?.lastIndexOf(".") ?? -1;
			return dot > 0 ? item.name.slice(dot).toLowerCase() : "No extension";
		}
		if (groupBy === "date") return dateBucket(item.mtime || item.modifiedAt || item.updatedAt);
		if (groupBy === "created") return dateBucket(item.birthtime || item.createdAt || item.ctime);
		if (groupBy === "accessed") return dateBucket(item.atime || item.accessedAt);
		if (groupBy === "size") {
			if (item.isDirectory) return "Folders";
			const s = item.size || 0;
			if (s === 0) return "Empty";
			if (s < 100 * 1024) return "Tiny (< 100 KB)";
			if (s < 1024 * 1024) return "Small (100 KB–1 MB)";
			if (s < 100 * 1024 * 1024) return "Medium (1–100 MB)";
			return "Large (> 100 MB)";
		}
		if (groupBy === "permissions") return item.permissions || item.mode || "Unknown";
		if (groupBy === "owner") {
			const who = item.owner ?? item.uid;
			return who !== null && who !== undefined && who !== "" ? `Owner ${who}` : "Unknown owner";
		}
		return "";
	}

	const groupedSections = $derived.by(() => {
		if (groupBy === "none") return [{ label: "", items: allItems }];
		const map = new Map();
		for (const item of allItems) {
			const label = groupLabel(item);
			if (!map.has(label)) map.set(label, []);
			map.get(label).push(item);
		}
		return [...map].map(([label, items]) => ({ label, items }));
	});

	let lastViewMode = null;
	$effect(() => {
		const mode = viewMode;
		if (lastViewMode === null) {
			lastViewMode = mode;
			return;
		}
		if (mode === lastViewMode) return;
		lastViewMode = mode;
		const target = focusedKey || [...selectedKeys][0];
		if (!target || !mode) return;
		tick().then(() => {
			const el = explorerEl?.querySelector(`[data-item-key="${CSS.escape(target)}"]`);
			if (el) el.scrollIntoView({ block: "nearest", inline: "nearest" });
		});
	});

	$effect(() => {
		if (viewMode !== "grid" || !gridEl) return;
		const minW = Math.max(100, gridDisplaySize || 150);
		const updateCols = (w) => {
			gridCols = Math.max(1, Math.floor((w + 12) / (minW + 12)));
		};
		updateCols(gridEl.clientWidth);
		const obs = new ResizeObserver(([e]) => updateCols(e.contentRect.width));
		obs.observe(gridEl);
		return () => obs.disconnect();
	});

	$effect(() => {
		directory;
		return () => stopVideoPreview(hoveredVideoKey);
	});

	function handleMarqueeStart(e) {
		if (e.button !== 0 || e.target.closest("[data-item-key]") || !explorerEl) return;
		const additive = e.ctrlKey || e.metaKey || e.shiftKey;
		const baseSelection = additive ? new Set(selectedKeys) : new Set();
		if (!additive) selectedKeys = new Set();

		const toContent = (clientX, clientY) => {
			const er = explorerEl.getBoundingClientRect();
			return {
				x: clientX - er.left + explorerEl.scrollLeft,
				y: clientY - er.top + explorerEl.scrollTop,
			};
		};

		let lastClientX = e.clientX;
		let lastClientY = e.clientY;
		const start = toContent(e.clientX, e.clientY);
		marquee = { startX: start.x, startY: start.y, curX: start.x, curY: start.y };

		const updateSelection = () => {
			if (!marquee || !explorerEl) return;
			const cur = toContent(lastClientX, lastClientY);
			marquee = { ...marquee, curX: cur.x, curY: cur.y };
			const left = Math.min(marquee.startX, cur.x);
			const right = Math.max(marquee.startX, cur.x);
			const top = Math.min(marquee.startY, cur.y);
			const bottom = Math.max(marquee.startY, cur.y);
			const er = explorerEl.getBoundingClientRect();
			const sx = explorerEl.scrollLeft;
			const sy = explorerEl.scrollTop;

			const next = new Set(baseSelection);
			const nodes = explorerEl.querySelectorAll("[data-item-key]");
			for (const node of nodes) {
				const r = node.getBoundingClientRect();
				const nLeft = r.left - er.left + sx;
				const nRight = r.right - er.left + sx;
				const nTop = r.top - er.top + sy;
				const nBottom = r.bottom - er.top + sy;
				if (nRight >= left && nLeft <= right && nBottom >= top && nTop <= bottom) {
					next.add(node.dataset.itemKey);
				}
			}
			selectedKeys = next;
			if (next.size > 0) focusedKey = [...next].at(-1);
		};

		const onMove = (ev) => {
			lastClientX = ev.clientX;
			lastClientY = ev.clientY;
			updateSelection();
		};

		const onScroll = () => {
			updateSelection();
		};

		const el = explorerEl;
		const onUp = () => {
			marquee = null;
			window.removeEventListener("pointermove", onMove);
			window.removeEventListener("pointerup", onUp);
			el.removeEventListener("scroll", onScroll);
		};

		window.addEventListener("pointermove", onMove);
		window.addEventListener("pointerup", onUp);
		el.addEventListener("scroll", onScroll, { passive: true });
	}

	function waitForVideoEvent(video, eventName, task) {
		return new Promise((resolve, reject) => {
			const cleanup = () => {
				video.removeEventListener(eventName, onReady);
				video.removeEventListener("error", onError);
				if (task.cancelWait === cancel) task.cancelWait = null;
			};
			const onReady = () => {
				cleanup();
				resolve();
			};
			const onError = () => {
				cleanup();
				reject(new Error("Decode failed"));
			};
			const cancel = () => {
				cleanup();
				reject(new Error("Cancelled"));
			};
			task.cancelWait = cancel;
			video.addEventListener(eventName, onReady, { once: true });
			video.addEventListener("error", onError, { once: true });
		});
	}

	function discardVideo(task) {
		if (task.released) return;
		task.released = true;
		task.cancelWait?.();
		task.video.pause();
		task.video.removeAttribute("src");
		task.video.load();
		if (activeVideoTask === task) activeVideoTask = null;
	}

	function startFrameCycle(itemKey) {
		clearInterval(frameCycleTimer);
		frameCycleKey = itemKey;
		videoFrameIndices = { ...videoFrameIndices, [itemKey]: 0 };
		frameCycleTimer = setInterval(() => {
			const frames = videoFrames[itemKey] || [];
			if (hoveredVideoKey !== itemKey || frames.length < 2) return;
			const currentIndex = videoFrameIndices[itemKey] || 0;
			videoFrameIndices = { ...videoFrameIndices, [itemKey]: (currentIndex + 1) % frames.length };
		}, 850);
	}

	let hoverPreviewTimer = null;

	function stopVideoPreview(itemKey) {
		clearTimeout(hoverPreviewTimer);
		hoverPreviewTimer = null;
		if (!itemKey) return;
		if (activeVideoTask?.key === itemKey) {
			activeVideoTask.cancelled = true;
			discardVideo(activeVideoTask);
		}
		if (frameCycleKey === itemKey) {
			clearInterval(frameCycleTimer);
			frameCycleTimer = null;
			frameCycleKey = null;
		}
		if (hoveredVideoKey === itemKey) hoveredVideoKey = null;
	}

	function getDraggedPaths(item, itemKey) {
		const draggedItems = selectedKeys.has(itemKey) ? allItems.filter((entry) => selectedKeys.has(entry.path || entry.name)) : [item];
		return draggedItems.map((entry) => getItemFullPath(entry, directory));
	}

	function handleDragModifierKeyUp(e) {
		if (["Shift", "Control", "Meta"].includes(e.key)) dragAction = getDropAction(e);
	}

	function toFileUri(path) {
		const norm = String(path || "").replace(/\\/g, "/");
		if (/^[a-zA-Z]:/.test(norm)) {
			const [drive, ...rest] = norm.split("/");
			return `file:///${drive}/${rest.map(encodeURIComponent).join("/")}`;
		}
		const clean = norm.startsWith("/") ? norm : `/${norm}`;
		return `file://${clean.split("/").map(encodeURIComponent).join("/")}`;
	}

	async function buildDragIconBytes(item, count) {
		try {
			const label = count > 1 ? `${count} items` : String(item?.name || "File");
			const svgMarkup = item?.isDirectory
				? icons.material(item.name || "folder", "size-5", true) || icons.get("folder", "size-5")
				: icons.material(item.name || "file", "size-5", false) || icons.get("textFile", "size-5");
			const font = "500 13px Inter, system-ui, sans-serif";
			const measureCanvas = document.createElement("canvas");
			const mctx = measureCanvas.getContext("2d");
			mctx.font = font;
			const maxTextW = 190;
			let text = label;
			while (text.length > 3 && mctx.measureText(text).width > maxTextW) {
				text = `${text.slice(0, -2)}…`;
			}
			const textW = Math.ceil(mctx.measureText(text).width);
			const h = 44;
			const padX = 8;
			const previewSize = 30;
			const gap = 9;
			const badgeExtra = count > 1 ? 26 : 0;
			const w = Math.min(276, padX + previewSize + gap + textW + badgeExtra + 12);

			const dpr = 2;
			const canvas = document.createElement("canvas");
			canvas.width = w * dpr;
			canvas.height = h * dpr;
			const ctx = canvas.getContext("2d");
			ctx.scale(dpr, dpr);

			ctx.beginPath();
			ctx.roundRect(0.5, 0.5, w - 1, h - 1, 12);
			ctx.fillStyle = "rgba(24, 24, 27, 0.96)";
			ctx.fill();
			ctx.strokeStyle = "rgba(255, 255, 255, 0.14)";
			ctx.lineWidth = 1;
			ctx.stroke();

			let drewPreview = false;
			const canThumb =
				!item?.isDirectory &&
				(isSupportedImage(item) || isVideoFile(item) || isAudioFile(item) || String(item?.name || "").toLowerCase().endsWith(".apk"));
			if (canThumb) {
				const thumbSrc = isAudioFile(item) ? getAudioCoverUrl(item, directory) : getThumbnailUrl(item, directory);
				if (thumbSrc) {
					const thumbImg = new Image();
					thumbImg.crossOrigin = "anonymous";
					const loaded = await new Promise((resolve) => {
						const timer = setTimeout(() => resolve(false), 300);
						thumbImg.onload = () => {
							clearTimeout(timer);
							resolve(thumbImg.naturalWidth > 0);
						};
						thumbImg.onerror = () => {
							clearTimeout(timer);
							resolve(false);
						};
						thumbImg.src = thumbSrc;
					});
					if (loaded) {
						try {
							const px = padX;
							const py = (h - previewSize) / 2;
							ctx.save();
							ctx.beginPath();
							ctx.roundRect(px, py, previewSize, previewSize, 7);
							ctx.clip();
							const sw = thumbImg.naturalWidth;
							const sh = thumbImg.naturalHeight;
							const scale = Math.max(previewSize / sw, previewSize / sh);
							const dw = sw * scale;
							const dh = sh * scale;
							ctx.drawImage(thumbImg, px + (previewSize - dw) / 2, py + (previewSize - dh) / 2, dw, dh);
							ctx.restore();
							drewPreview = true;
						} catch {}
					}
				}
			}

			if (!drewPreview) {
				const match = svgMarkup?.match(/<svg[\s\S]*?<\/svg>/i);
				if (match) {
					let rawSvg = match[0].replace(/currentColor/g, "#d4d4d8");
					rawSvg = rawSvg.replace(/\s(?:width|height)="[^"]*"/gi, "");
					if (!/xmlns=/.test(rawSvg)) {
						rawSvg = rawSvg.replace("<svg", '<svg xmlns="http://www.w3.org/2000/svg"');
					}
					rawSvg = rawSvg.replace("<svg", '<svg width="48" height="48"');
					const img = new Image();
					await new Promise((resolve) => {
						const timer = setTimeout(() => resolve(), 150);
						img.onload = () => {
							clearTimeout(timer);
							resolve();
						};
						img.onerror = () => {
							clearTimeout(timer);
							resolve();
						};
						img.src = `data:image/svg+xml;charset=utf-8,${encodeURIComponent(rawSvg)}`;
					});
					if (img.complete && img.naturalWidth > 0) {
						const iconSize = 24;
						ctx.drawImage(img, padX + (previewSize - iconSize) / 2, (h - iconSize) / 2, iconSize, iconSize);
					}
				}
			}

			ctx.font = font;
			ctx.fillStyle = "#f4f4f5";
			ctx.textBaseline = "middle";
			ctx.fillText(text, padX + previewSize + gap, h / 2 + 0.5);

			if (count > 1) {
				const badgeText = `${count}`;
				ctx.font = "600 11px Inter, system-ui, sans-serif";
				const bw = Math.max(20, Math.ceil(ctx.measureText(badgeText).width) + 10);
				const bx = w - bw - 8;
				const by = (h - 18) / 2;
				ctx.beginPath();
				ctx.roundRect(bx, by, bw, 18, 9);
				ctx.fillStyle = "rgba(255, 255, 255, 0.16)";
				ctx.fill();
				ctx.fillStyle = "#ffffff";
				ctx.textAlign = "center";
				ctx.fillText(badgeText, bx + bw / 2, h / 2 + 0.5);
			}

			const blob = await new Promise((resolve) => canvas.toBlob(resolve, "image/png"));
			if (!blob) return null;
			return Array.from(new Uint8Array(await blob.arrayBuffer()));
		} catch {
			return null;
		}
	}

	function startItemDrag(e, item, itemKey) {
		draggingPaths = getDraggedPaths(item, itemKey);
		setActiveDrag(draggingPaths);
		dragAction = null;
		clearSpring();
		stopAutoScroll();
		const localPaths = draggingPaths.filter((p) => !isRemotePath(p) && !p.includes("!/"));
		if (isTauri && localPaths.length) {
			e.preventDefault();
			const count = draggingPaths.length;
			buildDragIconBytes(item, count)
				.then((iconBytes) => tauriInvoke("start_external_drag", { paths: localPaths, iconBytes }))
				.catch(() => {
					clearActiveDrag();
				});
			return;
		}
		window.addEventListener("keyup", handleDragModifierKeyUp);
		window.addEventListener("dragover", handleWindowDragOver, true);
		e.dataTransfer.effectAllowed = "copyMove";
		e.dataTransfer.setData(INTERNAL_DRAG_TYPE, JSON.stringify(draggingPaths));
		if (localPaths.length) {
			const uris = localPaths.map(toFileUri).join("\r\n");
			e.dataTransfer.setData("text/uri-list", uris);
		} else {
			e.dataTransfer.setData("text/plain", draggingPaths.join("\n") || item.name);
		}
		if (draggingPaths.length === 1 && !item.isDirectory) {
			try {
				const raw = getRawFileUrl(item, directory);
				const abs = raw ? new URL(raw, window.location.href).href : "";
				if (abs) {
					const mime = item.mimeType || item.mime || "application/octet-stream";
					const safe = String(item.name || "file").replace(/[:\r\n]/g, "_");
					e.dataTransfer.setData("DownloadURL", `${mime}:${safe}:${abs}`);
				}
			} catch {}
		}
	}

	function endItemDrag() {
		draggingPaths = [];
		clearActiveDrag();
		dragAction = null;
		clearSpring();
		stopAutoScroll();
		if (typeof window === "undefined") return;
		window.removeEventListener("keyup", handleDragModifierKeyUp);
		window.removeEventListener("dragover", handleWindowDragOver, true);
	}

	function handleWindowDragOver(e) {
		updateAutoScroll(e);
	}

	function isInternalDrag(e) {
		const types = Array.from(e.dataTransfer?.types ?? []);
		return draggingPaths.length > 0 || getActiveDrag().length > 0 || types.includes(INTERNAL_DRAG_TYPE);
	}

	function isSameOrChildPath(parent, candidate) {
		if (parent === candidate) return true;
		const separator = parent.includes("\\") && !parent.includes("/") ? "\\" : "/";
		return candidate.startsWith(`${parent.replace(/[\\/]+$/, "")}${separator}`);
	}

	function canDropOn(item) {
		const targetPath = getItemFullPath(item, directory);
		return !draggingPaths.some((sourcePath) => isSameOrChildPath(sourcePath, targetPath));
	}

	function handleDirectoryDragOver(e, item, itemKey) {
		if (!isInternalDrag(e)) return;
		e.preventDefault();
		e.stopPropagation();
		updateAutoScroll(e);
		const allowed = canDropOn(item);
		dragAction = allowed ? getDropAction(e) : null;
		e.dataTransfer.dropEffect = allowed ? (dragAction === "link" ? "link" : dragAction === "move" ? "move" : "copy") : "none";
		dropTargetKey = allowed ? itemKey : null;
		if (allowed && springKey !== itemKey) {
			clearSpring();
			springKey = itemKey;
			springTimer = setTimeout(() => {
				if (dropTargetKey === itemKey && draggingPaths.length > 0 && item.isDirectory) {
					clearSpring();
					onItemDoubleClick({}, item);
				}
			}, 500);
		} else if (!allowed && springKey === itemKey) {
			clearSpring();
		}
	}

	function handleDirectoryDragLeave(e, itemKey) {
		e.stopPropagation();
		if (!e.currentTarget.contains(e.relatedTarget) && dropTargetKey === itemKey) {
			dropTargetKey = null;
			if (springKey === itemKey) clearSpring();
		}
	}

	function getDropAction(e) {
		if (e.shiftKey && (e.ctrlKey || e.metaKey)) return "link";
		if (e.ctrlKey || e.metaKey) return "copy";
		if (e.shiftKey) return "move";
		return null;
	}

	async function handleDirectoryDrop(e, item) {
		clearSpring();
		e.preventDefault();
		e.stopPropagation();
		stopAutoScroll();
		dropTargetKey = null;
		const destPath = getItemFullPath(item, directory);
		if (isInternalDrag(e)) {
			const parsed = extractDropPaths(e);
			const paths = parsed.length ? parsed : draggingPaths;
			if (paths.length && canDropOn(item)) {
				const action = getDropAction(e) || dragAction;
				if (action) {
					await onDropItems({ action, paths, destPath });
					return;
				}
				onDropMenu({
					targetType: "drop",
					paths,
					destPath,
					x: e.clientX,
					y: e.clientY,
				});
				return;
			}
		}
		const urls = extractDropUrls(e);
		if (urls.length) {
			onDropMenu({
				targetType: "drop-url",
				urls,
				destPath,
				inFolder: true,
				x: e.clientX,
				y: e.clientY,
			});
		}
	}

	function stopAutoScroll() {
		autoScrollDirection = 0;
		autoScrollIntensity = 0;
		autoScrollTimestamp = 0;
		autoScrollElement = null;
		if (autoScrollTimer !== null) clearInterval(autoScrollTimer);
		autoScrollTimer = null;
	}

	function scrollWhileDragging() {
		if (!autoScrollElement || !autoScrollDirection) {
			stopAutoScroll();
			return;
		}

		const timestamp = performance.now();
		if (!autoScrollTimestamp) autoScrollTimestamp = timestamp;
		const elapsed = Math.min(timestamp - autoScrollTimestamp, 32);
		autoScrollTimestamp = timestamp;
		const previousScrollTop = autoScrollElement.scrollTop;
		autoScrollElement.scrollTop += autoScrollDirection * 7 * autoScrollIntensity * (elapsed / 16.67);
		if (autoScrollElement.scrollTop === previousScrollTop) {
			stopAutoScroll();
			return;
		}
	}

	function updateAutoScroll(e) {
		if (!draggingPaths.length || !explorerEl) return stopAutoScroll();

		const bounds = explorerEl.getBoundingClientRect();
		const edgeSize = Math.min(96, Math.max(48, bounds.height * 0.18));
		let direction = 0;
		let intensity = 0;
		if (e.clientY < bounds.top + edgeSize) {
			direction = -1;
			const outsideDistance = Math.max(0, bounds.top - e.clientY);
			const outsideRatio = outsideDistance / edgeSize;
			intensity = outsideDistance ? Math.min(8, 1 + outsideRatio + outsideRatio * outsideRatio) : ((bounds.top + edgeSize - e.clientY) / edgeSize) ** 2;
		} else if (e.clientY > bounds.bottom - edgeSize) {
			direction = 1;
			const outsideDistance = Math.max(0, e.clientY - bounds.bottom);
			const outsideRatio = outsideDistance / edgeSize;
			intensity = outsideDistance ? Math.min(8, 1 + outsideRatio + outsideRatio * outsideRatio) : ((e.clientY - (bounds.bottom - edgeSize)) / edgeSize) ** 2;
		}

		if (!direction) return stopAutoScroll();

		const preferredElement = viewMode === "grid" && gridEl ? gridEl : explorerEl;
		const canScroll = (element) => {
			if (!element || element.scrollHeight <= element.clientHeight + 1) return false;
			const overflowY = window.getComputedStyle(element).overflowY;
			if (overflowY === "visible" || overflowY === "clip") return false;
			return direction < 0 ? element.scrollTop > 0 : element.scrollTop + element.clientHeight < element.scrollHeight - 1;
		};
		autoScrollElement = canScroll(preferredElement) ? preferredElement : preferredElement !== explorerEl && canScroll(explorerEl) ? explorerEl : null;
		if (!autoScrollElement) return stopAutoScroll();

		autoScrollDirection = direction;
		autoScrollIntensity = intensity;
		if (autoScrollTimer === null) {
			autoScrollTimestamp = performance.now();
			autoScrollTimer = setInterval(scrollWhileDragging, 16);
		}
	}

	onDestroy(endItemDrag);

	const inMtp = $derived(isRemotePath(directory));

	async function loadVideoPreview(item, itemKey) {
		if (inMtp || !showHoverPreviews || !showThumbnails || !isVideoFile(item) || hoveredVideoKey === itemKey) return;
		if (hoveredVideoKey) stopVideoPreview(hoveredVideoKey);
		if (activeVideoTask) stopVideoPreview(activeVideoTask.key);

		hoveredVideoKey = itemKey;
		const frames = [...(videoFrames[itemKey] || [])];
		if (frames.length >= VIDEO_THUMBNAIL_POSITIONS.length) {
			startFrameCycle(itemKey);
			return;
		}
		if (frames.length) startFrameCycle(itemKey);

		if (isTauri) {
			clearTimeout(hoverPreviewTimer);
			hoverPreviewTimer = setTimeout(async () => {
				hoverPreviewTimer = null;
				if (hoveredVideoKey !== itemKey) return;
				try {
					const fullPath = getItemFullPath(item, directory);
					const nativeFrames = await tauriInvoke("video_preview_frames", {
						path: fullPath,
						positions: VIDEO_THUMBNAIL_POSITIONS,
					});
					if (hoveredVideoKey !== itemKey) return;
					if (Array.isArray(nativeFrames) && nativeFrames.length) {
						videoFrames = { ...videoFrames, [itemKey]: nativeFrames };
						startFrameCycle(itemKey);
					}
				} catch {}
			}, 150);
			return;
		}

		const video = document.createElement("video");
		video.crossOrigin = "anonymous";
		video.preload = "metadata";
		video.muted = true;
		video.playsInline = true;
		const task = { key: itemKey, video, cancelled: false, cancelWait: null };
		activeVideoTask = task;

		try {
			const metadataLoaded = waitForVideoEvent(video, "loadedmetadata", task);
			video.src = getRawFileUrl(item, directory);
			video.load();
			await metadataLoaded;
			if (task.cancelled || !Number.isFinite(video.duration) || video.duration <= 0) return;

			const canvas = document.createElement("canvas");
			const ctx = canvas.getContext("2d");
			if (!ctx) return;
			const ratio = video.videoWidth > 0 && video.videoHeight > 0 ? video.videoWidth / video.videoHeight : 16 / 9;
			canvas.width = Math.max(1, ratio >= 16 / 9 ? 240 : Math.round(135 * ratio));
			canvas.height = Math.max(1, ratio >= 16 / 9 ? Math.round(240 / ratio) : 135);

			for (const pos of VIDEO_THUMBNAIL_POSITIONS.slice(frames.length)) {
				const seeked = waitForVideoEvent(video, "seeked", task);
				video.currentTime = video.duration * pos;
				await seeked;
				if (task.cancelled) return;
				ctx.drawImage(video, 0, 0, canvas.width, canvas.height);
				frames.push(canvas.toDataURL("image/jpeg", 0.65));
				videoFrames = { ...videoFrames, [itemKey]: [...frames] };
				if (frames.length === 1) startFrameCycle(itemKey);
			}
		} catch {
		} finally {
			discardVideo(task);
		}
	}

	const gridIconPx = $derived.by(() => {
		const base = Math.max(100, gridDisplaySize || 150);
		return Math.round(Math.min(72, Math.max(24, (base * 40) / 150)));
	});
	const gridIconClass = $derived(`w-[${gridIconPx}px] h-[${gridIconPx}px]`);
	const apkIconClass = $derived(`w-[${Math.round(gridIconPx * 1.2)}px] h-[${Math.round(gridIconPx * 1.2)}px]`);
</script>

<!-- svelte-ignore a11y_no_static_element_interactions -->
<div
	bind:this={explorerEl}
	onpointerdown={handleMarqueeStart}
	oncontextmenu={(e) => onContextMenu(e, "directory", null)}
	ondragover={(e) => {
		e.preventDefault();
		isDraggingOver = true;
		updateAutoScroll(e);
	}}
	ondragleave={(e) => {
		const bounds = e.currentTarget.getBoundingClientRect();
		if (e.clientX < bounds.left || e.clientX > bounds.right || e.clientY < bounds.top || e.clientY > bounds.bottom) {
			isDraggingOver = false;
			stopAutoScroll();
		}
	}}
	ondrop={(e) => {
		e.preventDefault();
		isDraggingOver = false;
		stopAutoScroll();
		const paths = extractDropPaths(e);
		if (paths.length) {
			onDropMenu({ targetType: "drop", paths, destPath: directory, x: e.clientX, y: e.clientY });
			return;
		}
		const urls = extractDropUrls(e);
		if (urls.length) {
			onDropMenu({ targetType: "drop-url", urls, destPath: directory, x: e.clientX, y: e.clientY });
			return;
		}
		if (e.dataTransfer?.files?.length) onFileDrop(e.dataTransfer.files);
	}}
	class="relative grow min-h-0 bg-zinc-950/50 rounded-sm overflow-auto flex flex-col gap-4 p-4 pr-1 min-w-0 outline-none">
	{#if isLoading}
		<div class="m-auto text-sm text-zinc-500">Loading...</div>
	{:else if allItems.length === 0}
		<div class="m-auto text-sm text-zinc-500">{searchQuery ? "No matching items" : "Folder is empty"}</div>
	{:else if viewMode === "grid"}
		<div bind:this={gridEl} class="flex flex-col gap-4">
			{#each groupedSections as section (section.label)}
				{#if section.label}
					<div class="flex items-center gap-2 px-1 text-xs font-medium text-zinc-400">
						<span>{section.label}</span>
						<span class="text-zinc-600 tabular-nums">{section.items.length}</span>
					</div>
				{/if}
				<div class="grid gap-3 grid-cols-[repeat(auto-fill,minmax({gridDisplaySize}px,1fr))]">
					{#each section.items as item (item.path || item.name)}
						{@const itemKey = item.path || item.name}
						{@const isSelected = selectedKeys.has(itemKey)}
						{@const isFocused = focusedKey === itemKey}
						{@const videoFrame = videoFrames[itemKey]?.[videoFrameIndices[itemKey] || 0]}
						<Button
							variant="raw"
							size="none"
							data-item-key={itemKey}
							draggable="true"
							ondragstart={(e) => startItemDrag(e, item, itemKey)}
							ondragend={endItemDrag}
							ondragover={(e) => item.isDirectory && handleDirectoryDragOver(e, item, itemKey)}
							ondragleave={(e) => item.isDirectory && handleDirectoryDragLeave(e, itemKey)}
							ondrop={(e) => item.isDirectory && handleDirectoryDrop(e, item)}
							onclick={(e) => {
								if (inMtp) stopMtpImages();
								onItemClick(e, item, itemKey);
							}}
							onauxclick={(e) => {
								if (e.button === 1) {
									e.preventDefault();
									e.stopPropagation();
									if (inMtp) stopMtpImages();
									onItemMiddleClick(e, item, itemKey);
								}
							}}
							ondblclick={(e) => {
								if (inMtp) stopMtpImages();
								onItemDoubleClick(e, item);
							}}
							oncontextmenu={(e) => onContextMenu(e, item.isDirectory ? "folder" : "file", item)}
							onmouseenter={() => !item.isDirectory && loadVideoPreview(item, itemKey)}
							onmouseleave={() => !item.isDirectory && stopVideoPreview(itemKey)}
							class="group flex flex-col items-center gap-2 p-2 rounded-xl text-center border border-transparent outline-none {isSelected ? 'bg-white/15 border-white/10 text-white' : 'hover:bg-white/5 text-zinc-300'} {isFocused
								? ' border-white/5'
								: ''} {dropTargetKey === itemKey ? 'ring-2 ring-inset ring-sky-400 bg-sky-400/15' : ''}">
							<div use:observeThumb={itemKey} data-thumb-key={itemKey} class="w-full h-auto aspect-video rounded-lg bg-white/5 flex items-center justify-center overflow-hidden relative shrink-0">
								{#if item.isDirectory}
									<span class="text-zinc-300" style:width="{gridIconPx}px" style:height="{gridIconPx}px">
										{@html icons.material(item.name, "w-full h-full -mt-1", true) || icons.get(item.icon || "folder", "w-full h-full")}
									</span>
								{:else if isVideoFile(item)}
									{#if !inMtp && showThumbnails && videoFrame}
										<img src={videoFrame} alt="" decoding="async" class="w-full h-full object-cover object-center" />
									{:else if !inMtp && showThumbnails && visibleThumbKeys.has(itemKey) && !videoThumbErrors.has(itemKey)}
										<img src={getThumbnailUrl(item, directory)} alt={item.name} loading="lazy" decoding="async" onerror={() => videoThumbErrors.add(itemKey)} class="w-full h-full object-cover object-center" />
									{:else}
										<span class="text-zinc-400 flex flex-col items-center gap-1">
											<span style:width="{gridIconPx}px" style:height="{gridIconPx}px" class="flex items-center justify-center">
												{@html icons.get(item.icon || "textFile", "w-full h-full")}
											</span>
											<span class="text-xs font-medium uppercase tracking-widest">Video</span>
										</span>
									{/if}
									<span class="absolute inset-0 flex items-center justify-center pointer-events-none">
										{@html icons.get("play", "size-6 fill-current shadow-md")}
									</span>
								{:else if isAudioFile(item)}
									{#if !inMtp && showThumbnails && visibleThumbKeys.has(itemKey) && !audioCoverErrors.has(itemKey)}
										<img src={getAudioCoverUrl(item, directory)} alt={item.name} loading="lazy" decoding="async" onerror={() => audioCoverErrors.add(itemKey)} class="w-full h-full object-cover object-center" />
									{:else}
										<span class="text-zinc-400" style:width="{gridIconPx}px" style:height="{gridIconPx}px">
											{@html icons.get("music", "w-full h-full")}
										</span>
									{/if}
									<span class="absolute inset-0 flex items-center justify-center pointer-events-none">
										{@html icons.get("play", "size-6 fill-current shadow-md")}
									</span>
								{:else if isSupportedImage(item)}
									{@const allowImg = !inMtp || mtpImgAllowed.has(itemKey) || mtpImgLoaded.has(itemKey)}
									{@const errState = imageThumbErrors.get(itemKey)}
									{#if showThumbnails && visibleThumbKeys.has(itemKey) && allowImg && errState !== "both"}
										{@const rawGif = loopGifs && isGifFile(item)}
										<img
											src={rawGif || errState === "thumb" ? getRawFileUrl(item, directory) : getThumbnailUrl(item, directory)}
											alt={item.name}
											loading="lazy"
											decoding="async"
											onload={() => inMtp && finishMtpImage(itemKey, true)}
											onerror={() => {
												imageThumbErrors.set(itemKey, rawGif || errState === "thumb" ? "both" : "thumb");
												if (inMtp) finishMtpImage(itemKey, false);
											}}
											class="w-full h-full object-cover object-center" />
									{:else}
										<span class="text-zinc-400" style:width="{gridIconPx}px" style:height="{gridIconPx}px">
											{@html icons.material(item.name, "w-full h-full -mt-1", false) || icons.get(item.icon || "picture", "w-full h-full")}
										</span>
									{/if}
								{:else if isApkFile(item)}
									{@const allowApk = !inMtp || mtpImgAllowed.has(itemKey) || mtpImgLoaded.has(itemKey)}
									{#if !apkThumbLoaded.has(itemKey)}
										<span class="text-zinc-400" style:width="{gridIconPx}px" style:height="{gridIconPx}px">
											{@html icons.material(item.name, "w-full h-full -mt-1", false) || icons.get(item.icon || "textFile", "w-full h-full")}
										</span>
									{/if}
									{#if showApkIcons && visibleThumbKeys.has(itemKey) && allowApk && !apkThumbErrors.has(itemKey)}
										<img
											src={getThumbnailUrl(item, directory)}
											alt={item.name}
											loading="lazy"
											decoding="async"
											onload={() => {
												apkThumbLoaded.add(itemKey);
												if (inMtp) finishMtpImage(itemKey, true);
											}}
											onerror={() => {
												apkThumbErrors.add(itemKey);
												if (inMtp) finishMtpImage(itemKey, false);
											}}
											style:width="{Math.round(gridIconPx * 1.2)}px"
											style:height="{Math.round(gridIconPx * 1.2)}px"
											class="object-contain rounded-lg transition-opacity duration-150 {apkThumbLoaded.has(itemKey) ? 'opacity-100' : 'opacity-0 absolute'}" />
									{/if}
								{:else}
									<span class="text-zinc-400" style:width="{gridIconPx}px" style:height="{gridIconPx}px">
										{@html icons.material(item.name, "w-full h-full -mt-1", false) || icons.get(item.icon || (item.isSymbolicLink ? "urlLink" : "textFile"), "w-full h-full")}
									</span>
								{/if}
								{#if showHiddenBadges && (item.isHidden || item.name?.startsWith("."))}
									<span class="absolute top-1.5 right-1.5 text-[11px] px-1.5 py-0.5 rounded bg-zinc-950/80 text-zinc-400">Hidden</span>
								{/if}
							</div>
							<span class="w-full truncate text-xs font-medium" title={item.name}>{displayName(item)}</span>
						</Button>
					{/each}
				</div>
			{/each}
		</div>
	{:else if viewMode === "columns"}
		<div class="flex flex-col gap-4">
			{#each groupedSections as section (section.label)}
				{#if section.label}
					<div class="flex items-center gap-2 px-1 text-xs font-medium text-zinc-400">
						<span>{section.label}</span>
						<span class="text-zinc-600 tabular-nums">{section.items.length}</span>
					</div>
				{/if}
				<div class="grid grid-cols-[repeat(auto-fill,minmax(14rem,1fr))] gap-1">
					{#each section.items as item (item.path || item.name)}
						{@const itemKey = item.path || item.name}
						{@const isSelected = selectedKeys.has(itemKey)}
						<Button
							variant="raw"
							size="none"
							data-item-key={itemKey}
							draggable="true"
							ondragstart={(e) => startItemDrag(e, item, itemKey)}
							ondragend={endItemDrag}
							ondragover={(e) => item.isDirectory && handleDirectoryDragOver(e, item, itemKey)}
							ondragleave={(e) => item.isDirectory && handleDirectoryDragLeave(e, itemKey)}
							ondrop={(e) => item.isDirectory && handleDirectoryDrop(e, item)}
							onclick={(e) => {
								if (inMtp) stopMtpImages();
								onItemClick(e, item, itemKey);
							}}
							onauxclick={(e) => {
								if (e.button === 1) {
									e.preventDefault();
									e.stopPropagation();
									if (inMtp) stopMtpImages();
									onItemMiddleClick(e, item, itemKey);
								}
							}}
							ondblclick={(e) => {
								if (inMtp) stopMtpImages();
								onItemDoubleClick(e, item);
							}}
							oncontextmenu={(e) => onContextMenu(e, item.isDirectory ? "folder" : "file", item)}
							class="w-full px-2.5 py-1.5 rounded-lg flex items-center gap-2.5 text-left text-xs transition-colors outline-none {isSelected ? 'bg-white/15 text-white' : 'hover:bg-white/5 text-zinc-300'} {dropTargetKey === itemKey ? 'ring-2 ring-inset ring-sky-400 bg-sky-400/15' : ''}">
							<span class="shrink-0 relative size-4 flex items-center justify-center text-zinc-400">
								{#if !isApkFile(item) || !apkThumbLoaded.has(itemKey)}
									{@html icons.material(item.name, "size-4", item.isDirectory ? true : false) || icons.get(item.icon || (item.isDirectory ? "folder" : isSupportedImage(item) ? "picture" : "textFile"), "size-4")}
								{/if}
								{#if isApkFile(item) && showApkIcons && (!inMtp || mtpImgLoaded.has(itemKey)) && !apkThumbErrors.has(itemKey)}
									<img
										src={getThumbnailUrl(item, directory)}
										alt=""
										loading="lazy"
										decoding="async"
										onload={() => apkThumbLoaded.add(itemKey)}
										onerror={() => apkThumbErrors.add(itemKey)}
										class="size-4 object-contain rounded-sm {apkThumbLoaded.has(itemKey) ? '' : 'hidden'}" />
								{/if}
							</span>
							<span class="truncate font-medium min-w-0 grow" title={item.name}>{displayName(item)}</span>
							{#if showHiddenBadges && (item.isHidden || item.name?.startsWith("."))}
								<span class="text-[11px] px-1 py-0.5 rounded bg-white/5 text-zinc-500 shrink-0">Hidden</span>
							{/if}
						</Button>
					{/each}
				</div>
			{/each}
		</div>
	{:else}
		<table class="w-full text-left border-collapse text-sm">
			<thead class="sticky -top-4 z-10 bg-zinc-950/90 backdrop-blur-md text-xs tracking-wider text-zinc-400 border-b border-white/10">
				<tr>
					<th class="py-2.5 pl-4 pr-2 font-medium w-2/5">
						<Button variant="raw" size="none" onclick={() => onToggleSort("name")} class="hover:text-white cursor-pointer">Name {sortKey === "name" ? (sortDir === 1 ? "↑" : "↓") : ""}</Button>
					</th>
					<th class="py-2.5 px-3 font-medium hidden md:table-cell">
						<Button variant="raw" size="none" onclick={() => onToggleSort("modified")} class="hover:text-white cursor-pointer">Modified {sortKey === "modified" ? (sortDir === 1 ? "↑" : "↓") : ""}</Button>
					</th>
					<th class="py-2.5 px-3 font-medium hidden sm:table-cell">
						<Button variant="raw" size="none" onclick={() => onToggleSort("type")} class="hover:text-white cursor-pointer">Type {sortKey === "type" ? (sortDir === 1 ? "↑" : "↓") : ""}</Button>
					</th>
					<th class="py-2.5 px-3 font-medium hidden lg:table-cell">
						<Button variant="raw" size="none" onclick={() => onToggleSort("permissions")} class="hover:text-white cursor-pointer">Permissions {sortKey === "permissions" ? (sortDir === 1 ? "↑" : "↓") : ""}</Button>
					</th>
					<th class="py-2.5 pl-3 pr-4 font-medium text-right">
						<Button variant="raw" size="none" onclick={() => onToggleSort("size")} class="hover:text-white cursor-pointer">Size {sortKey === "size" ? (sortDir === 1 ? "↑" : "↓") : ""}</Button>
					</th>
				</tr>
			</thead>
			<tbody class="divide-y divide-white/5">
				{#each groupedSections as section (section.label)}
					{#if section.label}
						<tr class="bg-white/3">
							<td colspan="5" class="py-1.5 px-4 text-xs font-medium text-zinc-400">
								{section.label} <span class="text-zinc-600 tabular-nums ml-1">{section.items.length}</span>
							</td>
						</tr>
					{/if}
					{#each section.items as item (item.path || item.name)}
						{@const itemKey = item.path || item.name}
						{@const isSelected = selectedKeys.has(itemKey)}
						<tr
							data-item-key={itemKey}
							draggable="true"
							ondragstart={(e) => startItemDrag(e, item, itemKey)}
							ondragend={endItemDrag}
							ondragover={(e) => item.isDirectory && handleDirectoryDragOver(e, item, itemKey)}
							ondragleave={(e) => item.isDirectory && handleDirectoryDragLeave(e, itemKey)}
							ondrop={(e) => item.isDirectory && handleDirectoryDrop(e, item)}
							onclick={(e) => {
								if (inMtp) stopMtpImages();
								onItemClick(e, item, itemKey);
							}}
							onauxclick={(e) => {
								if (e.button === 1) {
									e.preventDefault();
									e.stopPropagation();
									if (inMtp) stopMtpImages();
									onItemMiddleClick(e, item, itemKey);
								}
							}}
							ondblclick={(e) => {
								if (inMtp) stopMtpImages();
								onItemDoubleClick(e, item);
							}}
							oncontextmenu={(e) => onContextMenu(e, item.isDirectory ? "folder" : "file", item)}
							class="cursor-pointer transition-colors {isSelected ? 'bg-white/15 text-white' : 'hover:bg-white/5 text-zinc-300'} {dropTargetKey === itemKey ? 'bg-sky-400/15 text-white' : ''}">
							<td class="py-2 pl-4 pr-2 max-w-0 w-2/5">
								<div class="flex items-center gap-3">
									<span class="shrink-0 relative size-5 flex items-center justify-center text-zinc-400">
										{#if !isApkFile(item) || !apkThumbLoaded.has(itemKey)}
											{@html icons.material(item.name, "size-5", item.isDirectory ? true : false) || icons.get(item.icon || (item.isDirectory ? "folder" : isSupportedImage(item) ? "picture" : "textFile"), "size-5")}
										{/if}
										{#if isApkFile(item) && showApkIcons && (!inMtp || mtpImgLoaded.has(itemKey)) && !apkThumbErrors.has(itemKey)}
											<img
												src={getThumbnailUrl(item, directory)}
												alt=""
												loading="lazy"
												decoding="async"
												onload={() => apkThumbLoaded.add(itemKey)}
												onerror={() => apkThumbErrors.add(itemKey)}
												class="size-5 object-contain rounded-sm {apkThumbLoaded.has(itemKey) ? '' : 'hidden'}" />
										{/if}
									</span>
									<span class="truncate font-medium" title={item.name}>{displayName(item)}</span>
									{#if showHiddenBadges && (item.isHidden || item.name?.startsWith("."))}
										<span class="text-[11px] px-1.5 py-0.5 rounded bg-white/5 text-zinc-500 shrink-0">Hidden</span>
									{/if}
								</div>
							</td>
							<td class="py-2 px-3 text-xs text-zinc-400 whitespace-nowrap hidden md:table-cell">
								{formatDate(item.mtime || item.modifiedAt || item.updatedAt)}
							</td>
							<td class="py-2 px-3 text-xs text-zinc-400 whitespace-nowrap hidden sm:table-cell">{getFileType(item)}</td>
							<td class="py-2 px-3 text-xs tabular-nums text-zinc-500 whitespace-nowrap hidden lg:table-cell">
								{item.permissions || item.mode || (item.owner ? `${item.owner}:${item.group || ""}` : "—")}
							</td>
							<td class="py-2 pl-3 pr-4 text-xs text-zinc-400 text-right whitespace-nowrap tabular-nums">
								{item.isDirectory ? "—" : formatSize(item.size)}
							</td>
						</tr>
					{/each}
				{/each}
			</tbody>
		</table>
	{/if}

	{#if marquee}
		<div
			class="absolute pointer-events-none z-40 border border-white/40 bg-white/10 rounded-sm"
			style:left={`${Math.min(marquee.startX, marquee.curX)}px`}
			style:top={`${Math.min(marquee.startY, marquee.curY)}px`}
			style:width={`${Math.abs(marquee.curX - marquee.startX)}px`}
			style:height={`${Math.abs(marquee.curY - marquee.startY)}px`}>
		</div>
	{/if}
</div>
