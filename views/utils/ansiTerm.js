const ANSI_16 = [
	"#18181b", "#f87171", "#4ade80", "#facc15", "#60a5fa", "#c084fc", "#22d3ee", "#e4e4e7",
	"#71717a", "#fca5a5", "#86efac", "#fde047", "#93c5fd", "#d8b4fe", "#67e8f9", "#ffffff",
];

function color256(n) {
	if (n < 16) return ANSI_16[n];
	if (n >= 232) {
		const v = 8 + (n - 232) * 10;
		return `rgb(${v},${v},${v})`;
	}
	const idx = n - 16;
	const r = Math.floor(idx / 36);
	const g = Math.floor((idx % 36) / 6);
	const b = idx % 6;
	const steps = [0, 95, 135, 175, 215, 255];
	return `rgb(${steps[r]},${steps[g]},${steps[b]})`;
}

function escHtml(s) {
	return s.replace(/&/g, "&amp;").replace(/</g, "&lt;").replace(/>/g, "&gt;");
}

function makeStyle() {
	return { fg: "", bg: "", bold: false, dim: false, italic: false, underline: false, inverse: false };
}

function styleEq(a, b) {
	return a.fg === b.fg && a.bg === b.bg && a.bold === b.bold && a.dim === b.dim && a.italic === b.italic && a.underline === b.underline && a.inverse === b.inverse;
}

function styleKey(s) {
	let css = "";
	const fg = s.inverse ? s.bg || "#09090b" : s.fg;
	const bg = s.inverse ? s.fg || "#e4e4e7" : s.bg;
	if (fg) css += `color:${fg};`;
	if (bg) css += `background:${bg};`;
	if (s.bold) css += "font-weight:600;";
	if (s.dim) css += "opacity:0.6;";
	if (s.italic) css += "font-style:italic;";
	if (s.underline) css += "text-decoration:underline;";
	return css;
}

export class AnsiTerm {
	constructor(cols = 80, rows = 18, maxScrollback = 800) {
		this.cols = cols;
		this.rows = rows;
		this.maxScrollback = maxScrollback;
		this.scrollback = [];
		this.screen = this._blankScreen(cols, rows);
		this.altScreen = null;
		this.cx = 0;
		this.cy = 0;
		this.saved = { cx: 0, cy: 0 };
		this.scrollTop = 0;
		this.scrollBottom = rows - 1;
		this.style = makeStyle();
		this.buf = "";
		this.title = "";
		this.onTitle = null;
	}

	_blankLine(cols = this.cols) {
		return Array.from({ length: cols }, () => ({ ch: " ", st: makeStyle() }));
	}

	_blankScreen(cols, rows) {
		return Array.from({ length: rows }, () => this._blankLine(cols));
	}

	clear() {
		this.scrollback = [];
		this.screen = this._blankScreen(this.cols, this.rows);
		this.cx = 0;
		this.cy = 0;
	}

	resize(cols, rows) {
		cols = Math.max(20, Math.min(400, cols | 0));
		rows = Math.max(5, Math.min(200, rows | 0));
		if (cols === this.cols && rows === this.rows) return;
		const next = this._blankScreen(cols, rows);
		const copyRows = Math.min(rows, this.screen.length);
		const startRow = Math.max(0, this.screen.length - rows);
		for (let r = 0; r < copyRows; r++) {
			const src = this.screen[startRow + r];
			const dst = next[r];
			const n = Math.min(cols, src.length);
			for (let c = 0; c < n; c++) dst[c] = src[c];
		}
		this.screen = next;
		this.cols = cols;
		this.rows = rows;
		this.cx = Math.min(this.cx, cols - 1);
		this.cy = Math.max(0, Math.min(rows - 1, this.cy - startRow));
		this.scrollTop = 0;
		this.scrollBottom = rows - 1;
	}

	_scrollUp() {
		const removed = this.screen.splice(this.scrollTop, 1)[0];
		if (!this.altScreen && this.scrollTop === 0 && removed) {
			this.scrollback.push(removed);
			if (this.scrollback.length > this.maxScrollback) {
				this.scrollback.splice(0, this.scrollback.length - this.maxScrollback);
			}
		}
		this.screen.splice(this.scrollBottom, 0, this._blankLine(this.cols));
	}

	_scrollDown() {
		this.screen.splice(this.scrollBottom, 1);
		this.screen.splice(this.scrollTop, 0, this._blankLine(this.cols));
	}

	_newline() {
		if (this.cy >= this.scrollBottom) {
			this._scrollUp();
		} else {
			this.cy += 1;
		}
	}

	_putChar(ch) {
		if (this.cx >= this.cols) {
			this.cx = 0;
			this._newline();
		}
		const line = this.screen[this.cy];
		if (line) {
			line[this.cx] = { ch, st: { ...this.style } };
		}
		this.cx += 1;
	}

	_applySgr(params) {
		if (!params.length) params = [0];
		for (let i = 0; i < params.length; i++) {
			const p = params[i] || 0;
			if (p === 0) this.style = makeStyle();
			else if (p === 1) this.style.bold = true;
			else if (p === 2) this.style.dim = true;
			else if (p === 3) this.style.italic = true;
			else if (p === 4) this.style.underline = true;
			else if (p === 7) this.style.inverse = true;
			else if (p === 22) { this.style.bold = false; this.style.dim = false; }
			else if (p === 23) this.style.italic = false;
			else if (p === 24) this.style.underline = false;
			else if (p === 27) this.style.inverse = false;
			else if (p >= 30 && p <= 37) this.style.fg = ANSI_16[p - 30];
			else if (p === 39) this.style.fg = "";
			else if (p >= 40 && p <= 47) this.style.bg = ANSI_16[p - 40];
			else if (p === 49) this.style.bg = "";
			else if (p >= 90 && p <= 97) this.style.fg = ANSI_16[8 + (p - 90)];
			else if (p >= 100 && p <= 107) this.style.bg = ANSI_16[8 + (p - 100)];
			else if (p === 38 || p === 48) {
				const isFg = p === 38;
				const mode = params[i + 1];
				if (mode === 5 && params[i + 2] !== undefined) {
					const col = color256(params[i + 2]);
					if (isFg) this.style.fg = col;
					else this.style.bg = col;
					i += 2;
				} else if (mode === 2 && params[i + 4] !== undefined) {
					const col = `rgb(${params[i + 2]},${params[i + 3]},${params[i + 4]})`;
					if (isFg) this.style.fg = col;
					else this.style.bg = col;
					i += 4;
				}
			}
		}
	}

	_handleCsi(seq, final) {
		const isPrivate = seq.startsWith("?");
		const raw = isPrivate ? seq.slice(1) : seq;
		const params = raw === "" ? [] : raw.split(";").map((x) => (x === "" ? 0 : parseInt(x, 10) || 0));
		const n1 = params[0] || 0;
		const n1Def = params.length && params[0] ? params[0] : 1;

		if (isPrivate) {
			if (final === "h" && (n1 === 1049 || n1 === 47 || n1 === 1047)) {
				if (!this.altScreen) {
					this.altScreen = { screen: this.screen, cx: this.cx, cy: this.cy };
					this.screen = this._blankScreen(this.cols, this.rows);
					this.cx = 0;
					this.cy = 0;
				}
			} else if (final === "l" && (n1 === 1049 || n1 === 47 || n1 === 1047)) {
				if (this.altScreen) {
					this.screen = this.altScreen.screen;
					this.cx = this.altScreen.cx;
					this.cy = this.altScreen.cy;
					this.altScreen = null;
				}
			}
			return;
		}

		switch (final) {
			case "m":
				this._applySgr(params);
				break;
			case "A":
				this.cy = Math.max(this.scrollTop, this.cy - n1Def);
				break;
			case "B":
				this.cy = Math.min(this.scrollBottom, this.cy + n1Def);
				break;
			case "C":
				this.cx = Math.min(this.cols - 1, this.cx + n1Def);
				break;
			case "D":
				this.cx = Math.max(0, this.cx - n1Def);
				break;
			case "G":
				this.cx = Math.max(0, Math.min(this.cols - 1, n1Def - 1));
				break;
			case "d":
				this.cy = Math.max(0, Math.min(this.rows - 1, n1Def - 1));
				break;
			case "H":
			case "f": {
				const r = (params[0] || 1) - 1;
				const c = (params[1] || 1) - 1;
				this.cy = Math.max(0, Math.min(this.rows - 1, r));
				this.cx = Math.max(0, Math.min(this.cols - 1, c));
				break;
			}
			case "J": {
				if (n1 === 2 || n1 === 3) {
					if (n1 === 3) this.scrollback = [];
					this.screen = this._blankScreen(this.cols, this.rows);
				} else if (n1 === 0) {
					for (let c = this.cx; c < this.cols; c++) this.screen[this.cy][c] = { ch: " ", st: makeStyle() };
					for (let r = this.cy + 1; r < this.rows; r++) this.screen[r] = this._blankLine(this.cols);
				} else if (n1 === 1) {
					for (let r = 0; r < this.cy; r++) this.screen[r] = this._blankLine(this.cols);
					for (let c = 0; c <= this.cx && c < this.cols; c++) this.screen[this.cy][c] = { ch: " ", st: makeStyle() };
				}
				break;
			}
			case "K": {
				const line = this.screen[this.cy];
				if (!line) break;
				if (n1 === 0) {
					for (let c = this.cx; c < this.cols; c++) line[c] = { ch: " ", st: makeStyle() };
				} else if (n1 === 1) {
					for (let c = 0; c <= this.cx && c < this.cols; c++) line[c] = { ch: " ", st: makeStyle() };
				} else if (n1 === 2) {
					this.screen[this.cy] = this._blankLine(this.cols);
				}
				break;
			}
			case "P": {
				const line = this.screen[this.cy];
				if (!line) break;
				line.splice(this.cx, n1Def);
				while (line.length < this.cols) line.push({ ch: " ", st: makeStyle() });
				break;
			}
			case "@": {
				const line = this.screen[this.cy];
				if (!line) break;
				for (let k = 0; k < n1Def; k++) line.splice(this.cx, 0, { ch: " ", st: makeStyle() });
				line.length = this.cols;
				break;
			}
			case "L":
				for (let k = 0; k < n1Def; k++) {
					this.screen.splice(this.scrollBottom, 1);
					this.screen.splice(this.cy, 0, this._blankLine(this.cols));
				}
				break;
			case "M":
				for (let k = 0; k < n1Def; k++) {
					this.screen.splice(this.cy, 1);
					this.screen.splice(this.scrollBottom, 0, this._blankLine(this.cols));
				}
				break;
			case "S":
				for (let k = 0; k < n1Def; k++) this._scrollUp();
				break;
			case "T":
				for (let k = 0; k < n1Def; k++) this._scrollDown();
				break;
			case "r": {
				const top = (params[0] || 1) - 1;
				const bot = (params[1] || this.rows) - 1;
				this.scrollTop = Math.max(0, Math.min(this.rows - 1, top));
				this.scrollBottom = Math.max(this.scrollTop, Math.min(this.rows - 1, bot));
				this.cx = 0;
				this.cy = this.scrollTop;
				break;
			}
			case "s":
				this.saved = { cx: this.cx, cy: this.cy };
				break;
			case "u":
				this.cx = this.saved.cx;
				this.cy = this.saved.cy;
				break;
			default:
				break;
		}
	}

	write(chunk) {
		const s = this.buf + chunk;
		this.buf = "";
		let i = 0;
		while (i < s.length) {
			const code = s.charCodeAt(i);
			if (code === 0x1b) {
				if (i + 1 >= s.length) {
					this.buf = s.slice(i);
					break;
				}
				const next = s[i + 1];
				if (next === "[") {
					let j = i + 2;
					while (j < s.length) {
						const ch = s.charCodeAt(j);
						if (ch >= 0x40 && ch <= 0x7e) break;
						j++;
					}
					if (j >= s.length) {
						this.buf = s.slice(i);
						break;
					}
					this._handleCsi(s.slice(i + 2, j), s[j]);
					i = j + 1;
				} else if (next === "]") {
					let end = -1;
					let skip = 1;
					for (let j = i + 2; j < s.length; j++) {
						if (s.charCodeAt(j) === 0x07) {
							end = j;
							skip = 1;
							break;
						}
						if (s.charCodeAt(j) === 0x1b && s[j + 1] === "\\") {
							end = j;
							skip = 2;
							break;
						}
					}
					if (end === -1) {
						this.buf = s.slice(i);
						break;
					}
					const payload = s.slice(i + 2, end);
					const sep = payload.indexOf(";");
					if (sep !== -1) {
						const kind = payload.slice(0, sep);
						if (kind === "0" || kind === "2") {
							this.title = payload.slice(sep + 1);
							if (this.onTitle) this.onTitle(this.title);
						}
					}
					i = end + skip;
				} else if (next === "(" || next === ")" || next === "#" || next === "*" || next === "+") {
					if (i + 2 >= s.length) {
						this.buf = s.slice(i);
						break;
					}
					i += 3;
				} else if (next === "M") {
					if (this.cy <= this.scrollTop) this._scrollDown();
					else this.cy -= 1;
					i += 2;
				} else if (next === "7") {
					this.saved = { cx: this.cx, cy: this.cy };
					i += 2;
				} else if (next === "8") {
					this.cx = this.saved.cx;
					this.cy = this.saved.cy;
					i += 2;
				} else {
					i += 2;
				}
			} else if (code === 0x0d) {
				this.cx = 0;
				i++;
			} else if (code === 0x0a) {
				this._newline();
				i++;
			} else if (code === 0x08) {
				this.cx = Math.max(0, this.cx - 1);
				i++;
			} else if (code === 0x09) {
				this.cx = Math.min(this.cols - 1, (Math.floor(this.cx / 8) + 1) * 8);
				i++;
			} else if (code === 0x07) {
				i++;
			} else if (code >= 0x20) {
				this._putChar(s[i]);
				i++;
			} else {
				i++;
			}
		}
	}

	_renderLine(line, cursorCol = -1) {
		let last = line.length - 1;
		while (last >= 0 && line[last].ch === " " && !line[last].st.bg && !line[last].st.inverse && last !== cursorCol) {
			last--;
		}
		if (last < 0) return " ";
		let out = "";
		let runText = "";
		let runCss = null;

		const flush = () => {
			if (!runText) return;
			const safe = escHtml(runText);
			out += runCss ? `<span style="${runCss}">${safe}</span>` : safe;
			runText = "";
		};

		for (let c = 0; c <= last; c++) {
			const cell = line[c];
			const isCur = c === cursorCol;
			const css = isCur ? "background:rgba(255,255,255,0.85);color:#09090b;border-radius:1px;" : styleKey(cell.st);
			if (css !== runCss) {
				flush();
				runCss = css;
			}
			runText += cell.ch;
		}
		flush();
		return out;
	}

	renderHtml(showCursor = true) {
		const lines = [];
		if (!this.altScreen) {
			for (let i = 0; i < this.scrollback.length; i++) {
				lines.push(this._renderLine(this.scrollback[i], -1));
			}
		}
		for (let r = 0; r < this.screen.length; r++) {
			const cur = showCursor && r === this.cy ? Math.min(this.cx, this.cols - 1) : -1;
			lines.push(this._renderLine(this.screen[r], cur));
		}
		return lines.join("\n");
	}
}
