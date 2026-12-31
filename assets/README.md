# RustyHistorian artwork

Copyright 2026 Dimitrios Zografos. Original project artwork, diagrams, synthetic fixtures and console captures are distributed under [Apache-2.0](../LICENSE). The project uses system fonts. No font files, external icon packs or tracking pixels are included.

| Asset | Use |
|---|---|
| [Mark](brand/mark.svg) and [small icon](brand/favicon.svg) | Three interlocking traces on a dark tile. Both console views embed the mark directly from this source at build time. |
| [Light background](brand/wordmark.svg) and [dark background](brand/wordmark-dark.svg) | Preserve the aspect ratio. Give the image the alternative text RustyHistorian. |
| [Social preview](brand/social.png), [WebP](brand/social.webp) and [vector](brand/social.svg) | Use the 1280 × 640 PNG for repository previews. Preserve the artwork's original proportions. |
| [Version](badges/version.svg), [license](badges/license.svg), [API](badges/api.svg) | Static local labels linked to the changelog, license and API. Recheck on every version change. |
| [Operations](../docs/images/admin.png) and [Compare history](../docs/images/history.png) | Captures from the 1.0.0-rc.1 embedded UI, using synthetic pressure values. |
| [Native desktop tour](../docs/desktop-preview.md) | Nine Windows screenshots from the RC2 development client connected to an isolated local service with synthetic process data. The screenshots use temporary loopback ports. |

For a new embedded console capture, run the [quick start](../examples/quickstart.mjs) with the verified binary, OpenSSL and `--capture`. It loads console assets and API responses through mTLS and writes self-contained pages under the new lab's screens directory. Render only those pages offline in an isolated browser profile. Use English at 1440 × 859 for Operations and 1440 × 832 for History. Inspect for paths, credentials, personal details and real data. Only the reviewed PNGs belong in documentation. Never copy a lab, its HTML or browser profile. The screenshots illustrate the views. Certificate selection in an installed browser is a separate test.
