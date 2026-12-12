# NixHub

**NixHub** is a responsive, browser-based open-cinema discovery and playback experience by NIXLEK. It searches films hosted by the Internet Archive and enables playback/download actions only when the item's metadata identifies an openly licensed or public-domain work.

## Features

- Responsive desktop and mobile layout.
- Live search across the Internet Archive movie catalog.
- Feature-film, silent-era, documentary and animation filters.
- Popularity and year sorting.
- Film detail view with original-source and rights information.
- In-page HTML5 playback and direct file downloads when an explicit open licence is identified and a compatible video file is available.
- No account, paid API key, database or backend required.

## Run locally

Open `index.html` in a browser, or serve this folder with any static web server:

```bash
python -m http.server 8080
```

Then visit `http://localhost:8080`.

## Deploy with Cloudflare Pages

Create a Pages project connected to this repository and set the **Root directory** to `web`. No build command is required; the output directory is `.`.

## Content, licensing and downloads

NixHub does not host or upload films. It uses the public Internet Archive Advanced Search API and Item Metadata API. Rights are checked against the item's `licenseurl` / `rights` metadata. If an explicit public-domain or Creative Commons signal is not present, NixHub disables in-site playback and direct downloads and links to the original item page instead.

A metadata label is not a substitute for a user's own legal review. Rights can vary by country and may not cover every restoration, soundtrack, subtitle, or derivative file. Check the source item's rights statement before reuse or redistribution. Internet Archive availability is not a guarantee of uninterrupted playback or download.

## APIs

- [Internet Archive Advanced Search](https://archive.org/advancedsearch.php)
- [Internet Archive Item Metadata API](https://archive.org/metadata/)

## Credits

- Media, item metadata and hosting: [Internet Archive](https://archive.org/).
- Project design and implementation: **NIXLEK**.

NixHub is an independent project and is not affiliated with or endorsed by the Internet Archive.
