import * as Websites from '@haruneko/engine/websites/_index';
import type { MangaPlugin } from '@haruneko/engine/providers/MangaPlugin';

interface WebsiteSummary {
    id: string;
    title: string;
    url: string;
    tags: string[];
}

interface MangaSummary {
    id: string;
    title: string;
    url: string;
}

interface ChapterSummary {
    id: string;
    title: string;
}

interface PageSummary {
    index: number;
    url: string;
}

interface ImagePayload {
    mimeType: string;
    dataBase64: string;
}

function bytesToBase64(bytes: Uint8Array): string {
    let binary = '';
    const chunk = 0x8000;
    for (let i = 0; i < bytes.length; i += chunk) {
        binary += String.fromCharCode(...bytes.subarray(i, i + chunk));
    }
    return btoa(binary);
}

const registry = new Map<string, MangaPlugin>();
const initialized = new Set<string>();

for (const exported of Object.values(Websites)) {
    if (typeof exported !== 'function') continue;
    try {
        const plugin = new (exported as new () => MangaPlugin)();
        if (plugin && typeof plugin.Identifier === 'string') {
            registry.set(plugin.Identifier, plugin);
        }
    } catch {
        // Skip non-plugin exports or constructors requiring desktop-only globals.
    }
}

async function getPlugin(websiteId: string): Promise<MangaPlugin> {
    const plugin = registry.get(websiteId);
    if (!plugin) {
        throw new Error(`HaruNeko website not found: ${websiteId}`);
    }
    if (!initialized.has(websiteId)) {
        if (typeof plugin.Initialize === 'function') {
            await plugin.Initialize();
        }
        initialized.add(websiteId);
    }
    return plugin;
}

const bridge = {
    ping(): { ok: boolean; websiteCount: number } {
        return { ok: true, websiteCount: registry.size };
    },

    listWebsites(): WebsiteSummary[] {
        const out: WebsiteSummary[] = [];
        for (const plugin of registry.values()) {
            out.push({
                id: plugin.Identifier,
                title: plugin.Title,
                url: plugin.URI?.href ?? '',
                tags: (plugin.Tags ?? []).map((t) => String(t.Identifier ?? t.Title ?? '')),
            });
        }
        out.sort((a, b) => a.title.localeCompare(b.title));
        return out;
    },

    async getMangaFromUrl(websiteId: string, url: string): Promise<MangaSummary | null> {
        const plugin = await getPlugin(websiteId);
        const manga = await plugin.TryGetEntry(url);
        if (!manga) return null;
        return {
            id: manga.Identifier,
            title: manga.Title,
            url,
        };
    },

    async fetchMangas(websiteId: string): Promise<MangaSummary[]> {
        const plugin = await getPlugin(websiteId);
        await plugin.Update();
        return plugin.Entries.Value.map((m) => ({
            id: m.Identifier,
            title: m.Title,
            url: m.Identifier,
        }));
    },

    async fetchChapters(websiteId: string, mangaId: string, mangaTitle: string): Promise<ChapterSummary[]> {
        const plugin = await getPlugin(websiteId);
        const manga = plugin.CreateEntry(mangaId, mangaTitle);
        await manga.Update();
        return manga.Entries.Value.map((ch) => ({
            id: ch.Identifier,
            title: ch.Title,
        }));
    },

    async fetchPages(
        websiteId: string,
        mangaId: string,
        mangaTitle: string,
        chapterId: string,
        chapterTitle: string,
    ): Promise<PageSummary[]> {
        const plugin = await getPlugin(websiteId);
        const manga = plugin.CreateEntry(mangaId, mangaTitle);
        const chapter = manga.CreateEntry(chapterId, chapterTitle);
        await chapter.Update();
        return chapter.Entries.Value.map((page, index) => ({
            index,
            url: (page as unknown as { Link?: URL }).Link?.href ?? '',
        }));
    },

    async fetchImage(
        websiteId: string,
        mangaId: string,
        mangaTitle: string,
        chapterId: string,
        chapterTitle: string,
        pageIndex: number,
    ): Promise<ImagePayload> {
        const plugin = await getPlugin(websiteId);
        const manga = plugin.CreateEntry(mangaId, mangaTitle);
        const chapter = manga.CreateEntry(chapterId, chapterTitle);
        await chapter.Update();
        const page = chapter.Entries.Value[pageIndex];
        if (!page) {
            throw new Error(`Page index ${pageIndex} out of bounds`);
        }
        const blob = await page.Fetch(1, new AbortController().signal);
        const buf = new Uint8Array(await blob.arrayBuffer());
        return {
            mimeType: blob.type || 'image/jpeg',
            dataBase64: bytesToBase64(buf),
        };
    },
};

(window as unknown as Record<string, unknown>).__dmangaHaruNeko = bridge;
