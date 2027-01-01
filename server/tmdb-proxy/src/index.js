/**
 * MovieBox Nixlek TMDB API relay.
 *
 * Required secret: TMDB_API_KEY (set with: npx wrangler secret put TMDB_API_KEY)
 * Public endpoint: https://<worker>.<account>.workers.dev
 *
 * Only the TMDB catalogue endpoints used by MovieBox are exposed. The TMDB
 * credential is injected server-side and is never returned to the caller.
 */

const TMDB_ORIGIN = "https://api.themoviedb.org";
const ALLOWED_QUERY = new Set([
  "query",
  "year",
  "first_air_date_year",
  "append_to_response",
  "language",
  "page",
]);

function json(body, status = 200, extraHeaders = {}) {
  return new Response(JSON.stringify(body), {
    status,
    headers: {
      "content-type": "application/json; charset=utf-8",
      "cache-control": "no-store",
      "access-control-allow-origin": "*",
      "access-control-allow-methods": "GET, OPTIONS",
      "access-control-allow-headers": "accept, content-type",
      ...extraHeaders,
    },
  });
}

function isAllowedPath(pathname) {
  return (
    pathname === "/3/search/movie" ||
    pathname === "/3/search/tv" ||
    /^\/3\/(movie|tv)\/[1-9][0-9]{0,11}$/.test(pathname)
  );
}

function cacheTtl(pathname) {
  return pathname.startsWith("/3/search/") ? 300 : 1800;
}

export default {
  async fetch(request, env, ctx) {
    if (request.method === "OPTIONS") {
      return new Response(null, {
        status: 204,
        headers: {
          "access-control-allow-origin": "*",
          "access-control-allow-methods": "GET, OPTIONS",
          "access-control-allow-headers": "accept, content-type",
          "access-control-max-age": "86400",
        },
      });
    }

    if (request.method !== "GET") {
      return json({ error: "method_not_allowed" }, 405, { allow: "GET, OPTIONS" });
    }

    if (!env.TMDB_API_KEY || !env.TMDB_API_KEY.trim()) {
      return json({ error: "proxy_not_configured" }, 503);
    }

    const incoming = new URL(request.url);
    if (!isAllowedPath(incoming.pathname)) {
      return json({ error: "endpoint_not_allowed" }, 404);
    }

    const target = new URL(incoming.pathname, TMDB_ORIGIN);
    for (const [name, value] of incoming.searchParams) {
      if (name === "api_key" || !ALLOWED_QUERY.has(name)) {
        continue;
      }
      if (value.length > 256) {
        return json({ error: "query_value_too_long" }, 400);
      }
      target.searchParams.append(name, value);
    }
    target.searchParams.set("api_key", env.TMDB_API_KEY);

    const cacheKey = new Request(target.toString(), { method: "GET" });
    const cache = caches.default;
    const cached = await cache.match(cacheKey);
    if (cached) {
      const response = new Response(cached.body, cached);
      response.headers.set("access-control-allow-origin", "*");
      response.headers.set("x-moviebox-tmdb-cache", "HIT");
      return response;
    }

    let upstream;
    try {
      upstream = await fetch(target.toString(), {
        method: "GET",
        headers: { accept: "application/json" },
      });
    } catch {
      return json({ error: "tmdb_upstream_unavailable" }, 502);
    }

    const headers = new Headers({
      "content-type": upstream.headers.get("content-type") || "application/json",
      "cache-control": `public, max-age=${cacheTtl(incoming.pathname)}`,
      "access-control-allow-origin": "*",
      "access-control-allow-methods": "GET, OPTIONS",
      "access-control-allow-headers": "accept, content-type",
      "x-moviebox-tmdb-cache": "MISS",
    });
    const response = new Response(upstream.body, {
      status: upstream.status,
      headers,
    });

    if (upstream.ok) {
      const stored = response.clone();
      ctx.waitUntil(cache.put(cacheKey, stored));
    }
    return response;
  },
};
