import '@haruneko/engine/ArrayExtensions';
import '@haruneko/engine/RegExpSafe';

// Provide minimal HakuNeko global expected by engine helpers such as ImageDescrambler.
const globalSettingsDefaults: Record<string, unknown> = {
    'descrambling-format': 'image/jpeg',
    'descrambling-quality': 95,
    UserAgent: null,
    'captcha-token': null,
    language: 'enUS',
};
const globalSettingsScope = {
    Get(key: string) {
        return { Value: globalSettingsDefaults[key] ?? null };
    },
};
(globalThis as unknown as Record<string, unknown>).HakuNeko = {
    SettingsManager: {
        OpenScope: () => globalSettingsScope,
    },
    ItemflagManager: {
        LoadContainerFlags: async () => {},
        GetUnFlaggedItems: async () => [],
    },
};

import * as Websites from '@haruneko/engine/websites/_index';
import {
    Chapter,
    Manga,
    type MangaPlugin,
    type MangaScraper,
    type Page,
} from '@haruneko/engine/providers/MangaPlugin';
import { Priority } from '@haruneko/engine/taskpool/TaskPool';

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

const registry = new Map<string, MangaScraper>();
const initialized = new Set<string>();
const pageCache = new Map<string, Page[]>();
const MAX_CACHED_CHAPTERS = 16;

function cachePages(key: string, pages: Page[]): void {
    if (pageCache.has(key)) {
        pageCache.delete(key);
    } else if (pageCache.size >= MAX_CACHED_CHAPTERS) {
        const oldest = pageCache.keys().next().value;
        if (oldest !== undefined) pageCache.delete(oldest);
    }
    pageCache.set(key, pages);
}

for (const exported of Object.values(Websites)) {
    if (typeof exported !== 'function') continue;
    try {
        const scraper = new (exported as new () => MangaScraper)();
        if (scraper && typeof scraper.Identifier === 'string') {
            registry.set(scraper.Identifier, scraper);
        }
    } catch {
        // Skip non-scraper exports or constructors requiring desktop-only globals.
    }
}

function fakePlugin(scraper: MangaScraper): MangaPlugin {
    return {
        Identifier: scraper.Identifier,
        Title: scraper.Title,
        URI: scraper.URI,
        Settings: scraper.Settings,
    } as unknown as MangaPlugin;
}

async function getScraper(websiteId: string): Promise<MangaScraper> {
    const scraper = registry.get(websiteId);
    if (!scraper) {
        throw new Error(`HaruNeko website not found: ${websiteId}`);
    }
    // Only invoke Initialize() when the connector explicitly overrides it; the base
    // MediaScraper.Initialize() opens a full browser window for sites that don't need one.
    if (!initialized.has(websiteId)) {
        const proto = Object.getPrototypeOf(scraper);
        if (proto && Object.prototype.hasOwnProperty.call(proto, 'Initialize')) {
            await scraper.Initialize();
        }
        initialized.add(websiteId);
    }
    return scraper;
}

const bridge = {
    ping(): { ok: boolean; websiteCount: number } {
        return { ok: true, websiteCount: registry.size };
    },

    listWebsites(): WebsiteSummary[] {
        const out: WebsiteSummary[] = [];
        for (const scraper of registry.values()) {
            out.push({
                id: scraper.Identifier,
                title: scraper.Title,
                url: scraper.URI?.href ?? '',
                tags: (scraper.Tags ?? []).map((t) => String(t.Identifier ?? t.Title ?? '')),
            });
        }
        out.sort((a, b) => a.title.localeCompare(b.title));
        return out;
    },

    async getMangaFromUrl(websiteId: string, url: string): Promise<MangaSummary | null> {
        const scraper = await getScraper(websiteId);
        if (!scraper.ValidateMangaURL(url)) {
            return null;
        }
        const manga = await scraper.FetchManga(fakePlugin(scraper), url);
        if (!manga) return null;
        return {
            id: manga.Identifier,
            title: manga.Title,
            url,
        };
    },

    async fetchMangas(websiteId: string): Promise<MangaSummary[]> {
        const scraper = await getScraper(websiteId);
        const mangas = await scraper.FetchMangas(fakePlugin(scraper));
        return mangas.map((m) => ({
            id: m.Identifier,
            title: m.Title,
            url: m.Identifier,
        }));
    },

    async fetchChapters(websiteId: string, mangaId: string, mangaTitle: string): Promise<ChapterSummary[]> {
        const scraper = await getScraper(websiteId);
        const manga = new Manga(scraper, fakePlugin(scraper), mangaId, mangaTitle);
        const chapters = await scraper.FetchChapters(manga);
        return chapters.map((ch) => ({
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
        const scraper = await getScraper(websiteId);
        const manga = new Manga(scraper, fakePlugin(scraper), mangaId, mangaTitle);
        const chapter = new Chapter(scraper, manga, chapterId, chapterTitle);
        const pages = await scraper.FetchPages(chapter);
        cachePages(`${websiteId}\0${mangaId}\0${chapterId}`, pages);
        return pages.map((page, index) => ({
            index,
            url: page.Link?.href ?? '',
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
        const scraper = await getScraper(websiteId);
        const cacheKey = `${websiteId}\0${mangaId}\0${chapterId}`;
        let pages = pageCache.get(cacheKey);
        if (!pages) {
            const manga = new Manga(scraper, fakePlugin(scraper), mangaId, mangaTitle);
            const chapter = new Chapter(scraper, manga, chapterId, chapterTitle);
            pages = await scraper.FetchPages(chapter);
            cachePages(cacheKey, pages);
        }
        const page = pages[pageIndex];
        if (!page) {
            throw new Error(`Page index ${pageIndex} out of bounds`);
        }
        const blob = await scraper.FetchImage(page, Priority.Normal, new AbortController().signal);
        const buf = new Uint8Array(await blob.arrayBuffer());
        return {
            mimeType: blob.type || 'image/jpeg',
            dataBase64: bytesToBase64(buf),
        };
    },
};

(window as unknown as Record<string, unknown>).__dmangaHaruNeko = bridge;
