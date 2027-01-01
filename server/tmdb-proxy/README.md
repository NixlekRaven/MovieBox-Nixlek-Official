# MovieBox Nixlek TMDB proxy (Cloudflare Workers)

This small Worker keeps the TMDB API key on the server. The MovieBox terminal
calls this Worker; the Worker injects the key before calling TMDB.

## Cost

The Worker is designed for Cloudflare's Workers Free plan. Current documented
allowance: 100,000 incoming Worker requests per day. This is a free-tier quota,
not an unlimited or permanent price guarantee. If the quota is exceeded,
Cloudflare may reject further requests until the daily reset. No paid plan,
custom domain, KV, or database is required.

## One-time deployment

1. Create/sign in to a Cloudflare account and open a terminal with Node.js/npm.
2. Install Wrangler: `npm install --global wrangler`.
3. From this directory, sign in: `wrangler login`.
4. Add the TMDB API key as a Worker secret (paste it only into the local prompt):
   `wrangler secret put TMDB_API_KEY`.
5. Deploy: `wrangler deploy`.
6. Copy the generated `https://moviebox-nixlek-tmdb.<your-subdomain>.workers.dev`
   URL. Until that URL is built into the next MovieBox binary, set it as
   `MOVIEBOX_TMDB_PROXY_URL` when launching the terminal.

   PowerShell:
   ```powershell
   $env:MOVIEBOX_TMDB_PROXY_URL = "https://moviebox-nixlek-tmdb.<your-subdomain>.workers.dev"
   .\\moviebox-nixlek.exe
   ```

   Command Prompt:
   ```bat
   set MOVIEBOX_TMDB_PROXY_URL=https://moviebox-nixlek-tmdb.<your-subdomain>.workers.dev
   moviebox-nixlek.exe
   ```

Do not put the key in this repository, a config file, a command-line argument,
a GitHub issue, or the terminal application's settings. If the key was ever
committed or embedded in a distributed executable, rotate it in TMDB.

## API surface

Only these GET endpoints are forwarded:

- `/3/search/movie`
- `/3/search/tv`
- `/3/movie/{numeric-id}`
- `/3/tv/{numeric-id}`

Unknown paths, unsupported query parameters, and non-GET methods are rejected.
Successful responses are cached at Cloudflare's edge (search: 5 minutes;
details: 30 minutes). The proxy never returns the TMDB key.

## Notes

- This is a thin credential-hiding relay, not a guarantee of unlimited TMDB
  availability. TMDB's own API terms, rate limits, and key policies still apply.
- The public Worker URL can be called by anyone. Its strict route allowlist,
  caching, and Cloudflare's free daily request quota limit the exposed surface.
