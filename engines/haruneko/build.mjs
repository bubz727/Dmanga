import fs from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import * as esbuild from 'esbuild';

const __dirname = path.dirname(fileURLToPath(import.meta.url));
const harunekoDir = process.env.HARUNEKO_SRC_DIR || path.resolve(__dirname, '.haruneko-src');
const engineDir = path.join(harunekoDir, 'web', 'src', 'engine');
const outFile = path.resolve(__dirname, 'dist', 'haruneko-engine.js');

if (!fs.existsSync(engineDir)) {
    console.error(`HaruNeko engine source not found at: ${engineDir}`);
    console.error('Clone manga-download/haruneko first or set HARUNEKO_SRC_DIR.');
    process.exit(1);
}

/** @type {esbuild.Plugin} */
const dmangaHaruNekoPlugin = {
    name: 'dmanga-haruneko-bridge',
    setup(build) {
        // Resolve `@haruneko/engine/*` to the cloned HaruNeko engine directory.
        build.onResolve({ filter: /^@haruneko\/engine\// }, (args) => {
            const rel = args.path.slice('@haruneko/engine/'.length);
            const full = path.join(engineDir, rel);
            for (const candidate of [full, `${full}.ts`, `${full}.js`, path.join(full, 'index.ts')]) {
                if (fs.existsSync(candidate) && fs.statSync(candidate).isFile()) {
                    return { path: candidate };
                }
            }
            return { path: full };
        });

        // Swap HaruNeko's Electron/NW.js FetchProvider for Dmanga's CDP localhost proxy provider.
        build.onResolve({ filter: /platform\/FetchProvider(\.ts)?$/ }, () => ({
            path: path.resolve(__dirname, 'src', 'dmanga-fetch-provider.ts'),
        }));

        // Support Vite-style `?raw` imports (e.g. `*.proto?raw` for MangaPlus/ComicFuz/etc.).
        build.onResolve({ filter: /\?raw$/ }, (args) => {
            const clean = args.path.replace(/\?raw$/, '');
            const resolved = path.resolve(args.resolveDir, clean);
            return { path: resolved, namespace: 'dmanga-raw-text' };
        });
        build.onLoad({ filter: /.*/, namespace: 'dmanga-raw-text' }, (args) => ({
            contents: fs.readFileSync(args.path, 'utf8'),
            loader: 'text',
        }));

        // Replace BackgroundTimers with native setTimeout/setInterval (no inline Worker needed).
        build.onResolve({ filter: /BackgroundTimers(\.ts)?$/ }, (args) => ({
            path: args.path,
            namespace: 'dmanga-timers-stub',
        }));
        build.onLoad({ filter: /.*/, namespace: 'dmanga-timers-stub' }, () => ({
            contents: `
                export async function Delay(ms, variance = 0) {
                    const delay = variance > 0 && variance < ms ? ms - variance + 2 * variance * Math.random() : ms;
                    return new Promise((resolve) => setTimeout(resolve, delay));
                }
                export function SetTimeout(cb, ms) { return Promise.resolve(setTimeout(cb, ms)); }
                export function ClearTimeout(id) { clearTimeout(id); }
                export function SetInterval(cb, ms) { return Promise.resolve(setInterval(cb, ms)); }
                export function ClearInterval(id) { clearInterval(id); }
            `,
            loader: 'js',
        }));

        // Stub out unused desktop-only exporters (pdfkit/jszip) and Svelte frontend modules.
        build.onResolve({ filter: /(^|\/)(exporters\/|frontend\/|svelte$|pdfkit$|jszip$)/ }, (args) => ({
            path: args.path,
            namespace: 'dmanga-stub',
        }));
        build.onLoad({ filter: /.*/, namespace: 'dmanga-stub' }, () => ({
            contents: `
                export default {};
                export const Info = { ID: 'dmanga', Label: 'Dmanga' };
                export const FrontendList = [];
                export const MangaExportFormat = { FolderWithImages: 'folder' };
                export function CreateChapterExportRegistry() { return {}; }
                export class MangaExporter {}
                export function mount() {}
            `,
            loader: 'js',
        }));

        // Strip website icon assets (*.webp, *.png, *.jpg, *.svg) to keep the headless bundle tiny.
        build.onResolve({ filter: /\.(webp|png|jpe?g|gif|svg|ico)(\?.*)?$/i }, (args) => ({
            path: args.path,
            namespace: 'dmanga-empty-asset',
        }));
        build.onLoad({ filter: /.*/, namespace: 'dmanga-empty-asset' }, () => ({
            contents: 'export default "";',
            loader: 'js',
        }));
    },
};

fs.mkdirSync(path.dirname(outFile), { recursive: true });

await esbuild.build({
    entryPoints: [path.resolve(__dirname, 'src', 'entry.ts')],
    bundle: true,
    format: 'esm',
    platform: 'browser',
    target: ['chrome120'],
    minify: true,
    outfile: outFile,
    plugins: [dmangaHaruNekoPlugin],
    logLevel: 'info',
});

const sizeKb = (fs.statSync(outFile).size / 1024).toFixed(1);
console.log(`Built ${outFile} (${sizeKb} KB)`);
