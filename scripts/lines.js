import fs from 'fs';
import path from 'path';
const t = Date.now();
const exclude = new Set("node_modules .git dist build _app out .vscode .svelte-kit vendor logs cache data tmp fonts downloads subs target".split(" "));
const excludeExt = new Set("png jpg jpeg gif webp mp4 mp3 ogg wav flac m4a aac heic heif tiff bmp ico svg json m3u8 pem txt noext lock icns".split(" "));
const extMap = { js: "JavaScript", cpp: "C++", ts: "TypeScript", json: "JSON", css: "CSS", html: "HTML", svelte: "Svelte", rs: "Rust" };
let byExt = {}, files = 0;

scan(".");
console.log("=".repeat(55), "\nTotal lines:", Object.values(byExt).reduce((a, b) => a + b, 0), `\n${'-'.repeat(55)}`);
Object.entries(byExt).sort((a, b) => b[1] - a[1]).slice(0, 5).forEach(([e, n]) => console.log(`${extMap[e] || e}:`, n));
console.log("=".repeat(55), "\nScanned", files, "files in", Date.now() - t, "ms");

function scan(dir) {
    let entries = fs.readdirSync(dir, { withFileTypes: true });
    for (let entry of entries) {
        if (exclude.has(entry.name)) continue;
        if (entry.isDirectory()) {
            scan(path.join(dir, entry.name));
        } else if (entry.isFile()) {
            let ext = path.extname(entry.name).slice(1) || "noext";
            if (excludeExt.has(ext)) continue;
            try {
                let buf = fs.readFileSync(path.join(dir, entry.name));
                let lines = 0;
                for (let i = 0; i < buf.length; i++) {
                    if (buf[i] === 10) lines++;
                }
                byExt[ext] = (byExt[ext] || 0) + lines;
                files++;
            } catch (e) { }
        }
    }
}