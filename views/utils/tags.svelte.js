import { isTauri, tauriInvoke } from "#lib/utils/api.js";

const DEFAULT_PALETTE = [
	{ id: "red", label: "Red", color: "#f87171" },
	{ id: "orange", label: "Orange", color: "#fb923c" },
	{ id: "yellow", label: "Yellow", color: "#fbbf24" },
	{ id: "green", label: "Green", color: "#34d399" },
	{ id: "blue", label: "Blue", color: "#38bdf8" },
	{ id: "purple", label: "Purple", color: "#c084fc" },
	{ id: "pink", label: "Pink", color: "#f472b6" },
	{ id: "gray", label: "Gray", color: "#a1a1aa" },
];

class TagsStore {
	items = $state({});
	palette = $state(DEFAULT_PALETTE);
	loaded = $state(false);
	activeFilter = $state(null);

	apply(res) {
		if (res?.items && typeof res.items === "object") this.items = res.items;
		if (Array.isArray(res?.palette) && res.palette.length) this.palette = res.palette;
		this.loaded = true;
	}

	async load() {
		if (!isTauri) {
			this.loaded = true;
			return;
		}
		try {
			const res = await tauriInvoke("tags_get");
			this.apply(res);
		} catch {}
	}

	forPath(path) {
		if (!path) return [];
		const list = this.items[path];
		return Array.isArray(list) ? list : [];
	}

	colorOf(tagId) {
		const found = this.palette.find((p) => p.id === tagId);
		return found?.color || "#a1a1aa";
	}

	labelOf(tagId) {
		const found = this.palette.find((p) => p.id === tagId);
		return found?.label || tagId;
	}

	dotsForPath(path) {
		return this.forPath(path).map((id) => ({ id, color: this.colorOf(id), label: this.labelOf(id) }));
	}

	usedTags() {
		const counts = new Map();
		for (const list of Object.values(this.items)) {
			if (!Array.isArray(list)) continue;
			for (const id of list) {
				counts.set(id, (counts.get(id) || 0) + 1);
			}
		}
		return [...counts.entries()].map(([id, count]) => ({
			id,
			count,
			color: this.colorOf(id),
			label: this.labelOf(id),
		}));
	}

	async toggle(paths, tag) {
		if (!isTauri || !paths?.length) return;
		const res = await tauriInvoke("tags_toggle", { paths, tag });
		this.apply(res);
	}

	async clear(paths) {
		if (!isTauri || !paths?.length) return;
		const res = await tauriInvoke("tags_set", { paths, tagsList: [] });
		this.apply(res);
	}

	setFilter(tagId) {
		this.activeFilter = this.activeFilter === tagId ? null : tagId;
	}
}

export const tagsStore = new TagsStore();
