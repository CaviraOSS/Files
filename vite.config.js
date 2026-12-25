import { readFileSync } from 'node:fs';
import { sveltekit } from '@sveltejs/kit/vite';
import { defineConfig } from 'vite';
import adapter from '@sveltejs/adapter-static';

function envPort() {
    try {
        const raw = readFileSync(new URL('./.env', import.meta.url), 'utf8');
        const match = raw.match(/^\s*(?:export\s+)?APP_PORT\s*=\s*["']?(\d+)["']?/m);
        return match ? match[1] : '';
    } catch {
        return '';
    }
}

const nativeAppPort = envPort();

export default defineConfig({
    define: {
        __NATIVE_APP_PORT__: JSON.stringify(nativeAppPort)
    },
    plugins: [sveltekit({
        compilerOptions: {
            // Force runes mode for the project, except for libraries. Can be removed in svelte 6.
            runes: ({ filename }) => (filename.split(/[/\\]/).includes('node_modules') ? undefined : true)
        },
        adapter: adapter({
            pages: 'build',
            assets: 'build',
            fallback: 'index.html',
            precompress: true,
            strict: true
        }),
        prerender: {
            entries: ['*'],
            handleHttpError: 'ignore'
        },
        files: {
            assets: './public',
            routes: './views/pages',
            appTemplate: './views/app.html',
            //lib: './views'
        }
    })
    ],
    server: {
        hmr: { overlay: false },
        host: '0.0.0.0'
    }
});
