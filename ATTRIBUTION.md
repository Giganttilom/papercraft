# Attribution & Asset Licensing

This document records the licensing status of PaperCraft's source code, brand assets, bundled third-party materials, and key workspace dependencies. For the full Cargo/Gradle inventory and preserved upstream notices, see [THIRD-PARTY-LICENSES.md](THIRD-PARTY-LICENSES.md) and [NOTICE](NOTICE).

## Source Code

PaperCraft's original source code and repository documentation are dual-licensed under your choice of either:

- **MIT License** — [LICENSE-MIT](LICENSE-MIT)
- **Apache License, Version 2.0** — [LICENSE-APACHE](LICENSE-APACHE)

See [NOTICE](NOTICE) for the top-level copyright and redistribution notice.

---

## Brand Assets & Trademarks (Not Open Source)

The **Alyx Labs**, **PaperCraft**, **Paper Craft**, and **PaperCraft Server** names, wordmarks, official domains (`papercraft.ink`, `web.papercraft.ink`), bundle identifiers (`com.alyxlabs.*`), and visual brand assets below are **proprietary trademarks and brand assets of Alyx Labs**. They are **not** open source and are governed strictly by [apps/papercraft/assets/branding/LICENSE-brand.txt](apps/papercraft/assets/branding/LICENSE-brand.txt):

| Asset / Mark | Location | Terms |
|---|---|---|
| Canonical logo & derived desktop/web icons | [`apps/papercraft/assets/branding/`](apps/papercraft/assets/branding/) (`logo.png`, `papercraft-*.png`, `papercraft-256.rgba`, `papercraft.ico`, `papercraft.icns`) | Proprietary brand asset — see [`LICENSE-brand.txt`](apps/papercraft/assets/branding/LICENSE-brand.txt) |
| Welcome banner brand illustration | [`crates/ui-egui/assets/illustrations/welcome-sea.png`](crates/ui-egui/assets/illustrations/welcome-sea.png) | Proprietary brand asset — see [`LICENSE-brand.txt`](apps/papercraft/assets/branding/LICENSE-brand.txt) |

---

## Bundled Third-Party Assets & Math Stack

All third-party assets and math/typography libraries embedded in the repository or compiled binaries retain their respective upstream licenses:

| Component | Repository Path / Crate | Author / Source | License | License Notice |
|---|---|---|---|---|
| **Roboto** font family (`Regular`, `Bold`, `Italic`, `BoldItalic`) | `crates/compose/assets/fonts/Roboto-*.ttf` | Google / Roboto authors | `Apache-2.0` | [`crates/compose/assets/fonts/LICENSE`](crates/compose/assets/fonts/LICENSE) |
| **Bricolage Grotesque** (`Bold`) | `crates/ui-egui/assets/fonts/BricolageGrotesque-Bold.ttf` | The Bricolage Grotesque Project Authors (`https://github.com/ateliertriay/bricolage`) | `OFL-1.1` | [`crates/ui-egui/assets/fonts/OFL.txt`](crates/ui-egui/assets/fonts/OFL.txt) |
| **Lucide** outline SVG icons (`lucide-static` v1.72.0) | `crates/ui-egui/assets/icons/lucide/*.svg` | Lucide Icons and Contributors (`https://lucide.dev/`) | `ISC` | [`crates/ui-egui/assets/icons/lucide/LICENSE`](crates/ui-egui/assets/icons/lucide/LICENSE), [`docs/ICONOGRAPHY.md`](docs/ICONOGRAPHY.md) |
| **Feather**-derived icons within Lucide | Listed inside `crates/ui-egui/assets/icons/lucide/LICENSE` | Cole Bemis (Feather project) | `MIT` | [`crates/ui-egui/assets/icons/lucide/LICENSE`](crates/ui-egui/assets/icons/lucide/LICENSE) |
| **Ubuntu-Light** font | Embedded via `epaint_default_fonts` v0.37.0 (`egui` / `eframe` `default_fonts` feature) | Canonical Ltd. / Ubuntu font contributors (`https://design.ubuntu.com/font`) | `Ubuntu-font-1.0` | Upstream `epaint_default_fonts` `UFL.txt` ([`NOTICE`](NOTICE)) |
| **Hack-Regular** font | Embedded via `epaint_default_fonts` v0.37.0 | Source Foundry Authors (`https://github.com/source-foundry/Hack`), Bitstream Vera & DejaVu contributors | `MIT` & Bitstream Vera License | Upstream `epaint_default_fonts` `Hack-Regular.txt` ([`THIRD-PARTY-LICENSES.md`](THIRD-PARTY-LICENSES.md)) |
| **egui-icons** (subset of `emoji-icon-font`) | Embedded via `epaint_default_fonts` v0.37.0 | John Slegers (`https://github.com/jslegers/emoji-icon-font`) | `MIT` | Upstream `epaint_default_fonts` `emoji-icon-font-mit-license.txt` |
| **NotoEmoji-Regular** *(optional, not enabled)* | `epaint_default_fonts` v0.37.0 (`monochrome_emoji_fonts` feature) | Google / Noto Authors | `OFL-1.1` | Declared in `epaint_default_fonts` metadata; feature disabled in PaperCraft |
| **RaTeX** math typesetting crates (`ratex-parser`, `ratex-layout`, `ratex-svg`, `ratex-types`, `ratex-font`, `ratex-font-loader`, `ratex-lexer`, `ratex-unicode-font` v0.1.16) | `crates/compose` via Cargo dependencies | RaTeX Contributors (`https://github.com/erweixin/RaTeX`) | `MIT` | Upstream `LICENSE` in `ratex-*` crates |
| **KaTeX** math metrics & symbol heritage | Ported into `ratex-font` / `ratex-parser` / `ratex-layout` | KaTeX Contributors (`https://katex.org/`, `https://github.com/KaTeX/KaTeX`) | `MIT` | [`THIRD-PARTY-LICENSES.md`](THIRD-PARTY-LICENSES.md) |
| **KaTeX Fonts** (`KaTeX_*.ttf` math typography) | Embedded via `ratex-katex-fonts` v0.1.16 (`crates/compose`) | KaTeX Contributors (`https://katex.org/`) | `OFL-1.1` | Upstream `ratex-katex-fonts` `fonts/OFL.txt` & `fonts/FONT_NOTICE.txt` |
| **mhchem** (`\ce`, `\pu`, `\tripledash`) | Pure-Rust port of KaTeX `mhchem` 3.3.0 in `ratex-parser` (`mhchem` feature) | Martin Hensel & KaTeX Contributors | `MIT` | [`THIRD-PARTY-LICENSES.md`](THIRD-PARTY-LICENSES.md) |

---

## Distribution & Documentation Badges

Repository README and Android distribution badges (not compiled into application binaries):

| Component | Repository Path | Author / Source | License | Notes |
|---|---|---|---|---|
| **Get it on F-Droid** badge | [`distribution/android/fdroid/badge_fdroid.png`](distribution/android/fdroid/badge_fdroid.png) | F-Droid Project (`https://f-droid.org/docs/Badges/`, `https://gitlab.com/fdroid/artwork`) | `CC-BY-SA-3.0` | Official `get-it-on.png` trimmed of outer transparent padding (`564×168` px) to align with the Obtainium badge |
| **Get it on Obtainium** badge | [`distribution/android/obtainium/badge_obtainium.png`](distribution/android/obtainium/badge_obtainium.png) | Obtainium Project (`https://github.com/ImranR98/Obtainium`) | Upstream project badge (`GPL-3.0` repo) | Documentation link badge used solely in `README.md` |

---

## Rust Crate & Runtime Dependencies

All Cargo dependencies declared in [Cargo.toml](Cargo.toml) and [Cargo.lock](Cargo.lock) (including `egui`/`eframe`, `hayro` with PDFium/Foxit and Adobe CMap notices, `resvg`/`tiny-skia`, `fontdue`, `image`, `zip`, `lz4_flex`, `yrs`, `redb`, `axum`, `tokio`, `argon2`, `ureq`/`rustls`/`ring`, `winit`, and `wasm-bindgen`) are governed by their own permissive open-source licenses, verified against [deny.toml](deny.toml), and cataloged in [THIRD-PARTY-LICENSES.md](THIRD-PARTY-LICENSES.md).
