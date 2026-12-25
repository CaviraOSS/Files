import fs from 'fs';
import path from 'path';

const ufs = utils.fs;
const BUILD = './build';
const PUBLIC = './public';
const THEME_FILE = './public/theme.txt';
const THEMES_DIR = './app/themes';
const DEFAULT_THEME = './app/themes/default';

let htmlFile = '';
let htmlMtime = -1;
let htmlBody = '';

function readHtml(file) {
	const stat = fs.statSync(file);
	if (file !== htmlFile || stat.mtimeMs !== htmlMtime) {
		htmlFile = file;
		htmlMtime = stat.mtimeMs;
		htmlBody = fs.readFileSync(file, 'utf8');
	}
	return htmlBody;
}

function moveDir(src, dst) {
	fs.mkdirSync(dst, { recursive: true });
	for (const file of ufs.listAllFiles(src)) {
		const target = path.join(dst, path.relative(src, file));
		fs.mkdirSync(path.dirname(target), { recursive: true });
		if (fs.existsSync(target)) fs.unlinkSync(target);
		try {
			fs.renameSync(file, target);
		} catch {
			fs.copyFileSync(file, target);
			fs.unlinkSync(file);
		}
	}
	fs.rmSync(src, { recursive: true, force: true });
}

export default async function registerRouter() {
	const theme = fs.existsSync(THEME_FILE) ? fs.readFileSync(THEME_FILE, 'utf8').trim() || 'default' : 'default';
	const themeDir = path.resolve(THEMES_DIR, theme);
	const themeHtml = path.join(themeDir, 'index.html');
	const publicHtml = path.join(PUBLIC, 'index.html');

	if (fs.existsSync(themeDir)) app.use(app.static('/', themeDir));

	app.use(async (req, res, next) => {
		if (req.method !== 'GET' || req.path.startsWith('/api/') || req.path.startsWith('/assets/')) return next();
		try {
			const file = fs.existsSync(themeHtml) ? themeHtml : publicHtml;
			res.writeHead(200, { 'Content-Type': 'text/html' });
			return res.end(readHtml(file));
		} catch (err) {
			console.error(err);
			res.writeHead(500, { 'Content-Type': 'text/plain' });
			res.end(`500 Internal Server Error: ${err.message}`);
		}
	});

	if (process.env.NATIVE_APP !== 'true' && fs.existsSync(BUILD)) {
		try {
			moveDir(BUILD, DEFAULT_THEME);
		} catch (err) {
			console.error('Error moving build files:', err);
		}
	}

	if (!fs.existsSync(THEME_FILE)) {
		try {
			fs.mkdirSync(PUBLIC, { recursive: true });
			fs.writeFileSync(THEME_FILE, 'default\n', 'utf8');
		} catch (err) {
			console.error('Error initializing default theme:', err);
		}
	}
}
