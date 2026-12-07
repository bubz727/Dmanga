import { FetchProvider } from '@haruneko/engine/platform/FetchProviderCommon';
import type { FeatureFlags } from '@haruneko/engine/FeatureFlags';

declare global {
    interface Window {
        __DMANGA_TOKEN__: string;
    }
}

interface ProxyFetchResponse {
    status: number;
    statusText: string;
    url: string;
    headers: Record<string, string>;
    bodyBase64: string;
    error?: string;
}

interface WindowScriptResponse {
    result?: string | null;
    error?: string | null;
}

const nativeFetch = globalThis.fetch.bind(globalThis);

function bytesToBase64(bytes: Uint8Array): string {
    let binary = '';
    const chunk = 0x8000;
    for (let i = 0; i < bytes.length; i += chunk) {
        binary += String.fromCharCode(...bytes.subarray(i, i + chunk));
    }
    return btoa(binary);
}

function base64ToBytes(b64: string): Uint8Array {
    const binary = atob(b64);
    const out = new Uint8Array(binary.length);
    for (let i = 0; i < binary.length; i++) {
        out[i] = binary.charCodeAt(i);
    }
    return out;
}

/**
 * Headless FetchProvider implementation for Dmanga's hidden Chromium CDP runtime.
 * Routes all cross-origin requests through Dmanga's authenticated localhost proxy
 * (`src/haruneko/proxy.rs`) so custom Referer/Origin/Cookie headers work without CORS errors.
 */
export class DmangaFetchProvider extends FetchProvider {
    public Initialize(_featureFlags?: FeatureFlags): void {
        // No browser extension hooks needed; Rust proxy handles headers and cookies.
    }

    public async Fetch(request: Request): Promise<Response> {
        const headers: Record<string, string> = {};
        request.headers.forEach((value, key) => {
            headers[key] = value;
        });

        let bodyBase64: string | undefined;
        if (request.method !== 'GET' && request.method !== 'HEAD') {
            const buf = await request.clone().arrayBuffer();
            if (buf.byteLength > 0) {
                bodyBase64 = bytesToBase64(new Uint8Array(buf));
            }
        }

        const proxyResp = await nativeFetch('/api/fetch', {
            method: 'POST',
            headers: {
                'Content-Type': 'application/json',
                'X-Dmanga-Token': window.__DMANGA_TOKEN__ ?? '',
            },
            body: JSON.stringify({
                url: request.url,
                method: request.method,
                headers,
                bodyBase64,
            }),
        });

        const payload = (await proxyResp.json()) as ProxyFetchResponse;
        if (!proxyResp.ok) {
            throw new Error(payload.error ?? `Proxy fetch failed (${proxyResp.status})`);
        }

        const bodyBytes = payload.bodyBase64 ? base64ToBytes(payload.bodyBase64) : new Uint8Array(0);
        const respHeaders = new Headers();
        for (const [k, v] of Object.entries(payload.headers ?? {})) {
            try {
                respHeaders.set(k, v);
            } catch {
                // Ignore headers rejected by the Fetch API constructor.
            }
        }

        const response = new Response(bodyBytes, {
            status: payload.status,
            statusText: payload.statusText,
            headers: respHeaders,
        });
        Object.defineProperty(response, 'url', { value: payload.url || request.url });
        return response;
    }

    public async FetchWindowScript<T>(
        request: Request,
        script: string,
        delay = 0,
        _timeout = 60_000,
    ): Promise<T> {
        const headers: Record<string, string> = {};
        request.headers.forEach((value, key) => {
            headers[key] = value;
        });

        const evalScript = script.trim() ? script : 'null';
        const proxyResp = await nativeFetch('/api/window-script', {
            method: 'POST',
            headers: {
                'Content-Type': 'application/json',
                'X-Dmanga-Token': window.__DMANGA_TOKEN__ ?? '',
            },
            body: JSON.stringify({
                url: request.url,
                headers,
                script: evalScript,
                delayMs: delay,
            }),
        });

        const payload = (await proxyResp.json()) as WindowScriptResponse;
        if (!proxyResp.ok || payload.error) {
            throw new Error(payload.error ?? `Window script failed (${proxyResp.status})`);
        }
        if (payload.result === undefined || payload.result === null) {
            return undefined as T;
        }
        return JSON.parse(payload.result) as T;
    }

    public async FetchWindowPreloadScript<T>(
        request: Request,
        preload: () => void,
        script: string,
        delay = 0,
        timeout = 60_000,
    ): Promise<T> {
        const combined = `(async () => { (${preload.toString()})(); return (${script}); })()`;
        return this.FetchWindowScript<T>(request, combined, delay, timeout);
    }
}

const instance = new DmangaFetchProvider();

// Route all external `fetch()` calls (including FetchProto / FetchRegex and direct connector
// fetches) through Dmanga's CORS-free localhost proxy while keeping same-origin `/api/*` native.
globalThis.fetch = ((input: RequestInfo | URL, init?: RequestInit) => {
    const req = input instanceof Request ? input : new Request(input, init);
    if (req.url.startsWith(window.location.origin)) {
        return nativeFetch(req);
    }
    return instance.Fetch(req);
}) as typeof globalThis.fetch;

export function SetupFetchProvider(featureFlags: FeatureFlags): void {
    instance.Initialize(featureFlags);
}

export const Fetch: typeof instance.Fetch = (request) => instance.Fetch(request);
export const FetchHTML: typeof instance.FetchHTML = (request) => instance.FetchHTML(request);
export const FetchRegex: typeof instance.FetchRegex = (request, regex) => instance.FetchRegex(request, regex);
export const FetchJSON: typeof instance.FetchJSON = (request) => instance.FetchJSON(request);
export const FetchCSS: typeof instance.FetchCSS = (request, query) => instance.FetchCSS(request, query);
export const FetchProto: typeof instance.FetchProto = (request, schema, messageTypePath) =>
    instance.FetchProto(request, schema, messageTypePath);
export const FetchGraphQL: typeof instance.FetchGraphQL = (request, operationName, query, variables, extensions) =>
    instance.FetchGraphQL(request, operationName, query, variables, extensions);
export const FetchNextJS: typeof instance.FetchNextJS = (request, predicate) =>
    instance.FetchNextJS(request, predicate);
export const FetchNextProps: typeof instance.FetchNextProps = (request) => instance.FetchNextProps(request);
export const FetchWindowScript: typeof instance.FetchWindowScript = (request, script, delay?, timeout?) =>
    instance.FetchWindowScript(request, script, delay, timeout);
export const FetchWindowPreloadScript: typeof instance.FetchWindowPreloadScript = (
    request,
    preload,
    script,
    delay = 0,
    timeout = 60_000,
) => instance.FetchWindowPreloadScript(request, preload, script, delay, timeout);
