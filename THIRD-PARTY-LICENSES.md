# Third-Party Licenses & Dependency Inventory

PaperCraft's original source code and documentation are dual-licensed under **MIT OR Apache-2.0** ([LICENSE-MIT](LICENSE-MIT), [LICENSE-APACHE](LICENSE-APACHE)). Brand names, wordmarks, domains, and official artwork remain proprietary trademarks of Alyx Labs under [LICENSE-brand.txt](apps/papercraft/assets/branding/LICENSE-brand.txt).

> **Auto-generated Cargo inventory:** Regenerate or verify this file from `Cargo.lock`, `Cargo.toml`, `deny.toml`, and Android Gradle manifests with:
> ```bash
> python -B .github/scripts/generate_third_party_licenses.py
> python -B .github/scripts/generate_third_party_licenses.py --check
> ```

---

## 1. Math, LaTeX & Chemistry Rendering Stack

PaperCraft compiles and renders LaTeX math and chemistry expressions 100% locally in pure Rust/WebAssembly (`crates/compose/src/math.rs`), with no external runtime CDN or JavaScript engine:

| Component | Crates / Origin | Version | Copyright / Authors | License | Source |
|---|---|---|---|---|---|
| **RaTeX** | `ratex-font`, `ratex-font-loader`, `ratex-katex-fonts`, `ratex-layout`, `ratex-lexer`, `ratex-parser`, `ratex-svg`, `ratex-types`, `ratex-unicode-font` | `0.1.16` | RaTeX Contributors | `MIT` | [github.com/erweixin/RaTeX](https://github.com/erweixin/RaTeX) |
| **KaTeX** *(metrics & layout heritage)* | Ported TeX metrics & symbol tables in `ratex-font` / `ratex-parser` / `ratex-layout` | — | KaTeX Contributors | `MIT` | [katex.org](https://katex.org/) · [github.com/KaTeX/KaTeX](https://github.com/KaTeX/KaTeX) |
| **KaTeX Fonts** | 20 `KaTeX_*.ttf` font files embedded via `ratex-katex-fonts` (`embed-fonts` feature) | `0.1.16` | KaTeX Contributors | `OFL-1.1` *(SIL Open Font License 1.1)* | [github.com/KaTeX/KaTeX](https://github.com/KaTeX/KaTeX) |
| **mhchem** | Chemistry parser (`\ce`, `\pu`, `\tripledash`) ported from KaTeX `mhchem` 3.3.0 in `ratex-parser` (`mhchem` feature) | `3.3.0` *(port)* | Martin Hensel & KaTeX Contributors | `MIT` | [github.com/KaTeX/KaTeX](https://github.com/KaTeX/KaTeX) |

### Preserved KaTeX Font Notice (`ratex-katex-fonts/fonts/FONT_NOTICE.txt`)

> KaTeX font files (`KaTeX_*.ttf`) are taken from the KaTeX project (`https://github.com/KaTeX/KaTeX`) and licensed under the SIL Open Font License, Version 1.1 (`OFL-1.1`). KaTeX's own MIT license applies to its software, not to the font binaries.

---

## 2. Bundled Fonts, Icons & Documentation Badges

| Asset | Path / Crate | Author / Copyright Holder | License | Notes |
|---|---|---|---|---|
| **Roboto** (`Regular`, `Bold`, `Italic`, `BoldItalic`) | `crates/compose/assets/fonts/Roboto-*.ttf` | Google / Roboto Authors | `Apache-2.0` | Notice: [`crates/compose/assets/fonts/LICENSE`](crates/compose/assets/fonts/LICENSE) |
| **Bricolage Grotesque** (`Bold`) | `crates/ui-egui/assets/fonts/BricolageGrotesque-Bold.ttf` | Copyright 2022 The Bricolage Grotesque Project Authors | `OFL-1.1` | Notice: [`crates/ui-egui/assets/fonts/OFL.txt`](crates/ui-egui/assets/fonts/OFL.txt) |
| **Lucide Icons** (`lucide-static` v1.72.0) | `crates/ui-egui/assets/icons/lucide/*.svg` | Copyright (c) 2026 Lucide Icons and Contributors | `ISC` | [`crates/ui-egui/assets/icons/lucide/LICENSE`](crates/ui-egui/assets/icons/lucide/LICENSE), [`docs/ICONOGRAPHY.md`](docs/ICONOGRAPHY.md) |
| **Feather**-derived icons in Lucide | Listed in `crates/ui-egui/assets/icons/lucide/LICENSE` | Copyright (c) 2013–present Cole Bemis | `MIT` | Included in [`crates/ui-egui/assets/icons/lucide/LICENSE`](crates/ui-egui/assets/icons/lucide/LICENSE) |
| **Ubuntu-Light** | Embedded via `epaint_default_fonts` v0.37.0 | Canonical Ltd. / Ubuntu font contributors | `Ubuntu-font-1.0` | Bundled via `egui`/`eframe` `default_fonts` |
| **Hack-Regular** | Embedded via `epaint_default_fonts` v0.37.0 | Copyright 2018 Source Foundry Authors; Bitstream Vera Copyright 2003 Bitstream, Inc.; DejaVu contributors | `MIT` & Bitstream Vera License | Bundled via `egui`/`eframe` `default_fonts` |
| **egui-icons** (subset of `emoji-icon-font`) | Embedded via `epaint_default_fonts` v0.37.0 | Copyright (c) 2014 John Slegers | `MIT` | 5 private-use glyphs bundled unconditionally |
| **NotoEmoji-Regular** *(feature-gated)* | `epaint_default_fonts` v0.37.0 (`monochrome_emoji_fonts`) | Google / Noto Authors | `OFL-1.1` | Declared in crate metadata; feature is **not** enabled |
| **Get it on F-Droid** badge *(docs only)* | `distribution/android/fdroid/badge_fdroid.png` | F-Droid Project (`f-droid.org/docs/Badges/`) | `CC-BY-SA-3.0` | Documentation badge only; not compiled into binaries |
| **Get it on Obtainium** badge *(docs only)* | `distribution/android/obtainium/badge_obtainium.png` | Obtainium Project (`github.com/ImranR98/Obtainium`) | Upstream project badge (`GPL-3.0` repo) | Documentation link badge in `README.md` only; not compiled into binaries |

---

## 3. Direct Rust / Cargo Dependencies (`Cargo.toml` & `Cargo.lock`)

| Crate | Locked Version(s) | Authors / Contributors | License | Used By | Repository |
|---|---|---|---|---|---|
| `argon2` | `0.6.0` | RustCrypto Developers | `MIT OR Apache-2.0` | `papercraft-server-cli`, `workspace` | [github.com/RustCrypto/password-hashes](https://github.com/RustCrypto/password-hashes) |
| `axum` | `0.8.9` | Upstream contributors | `MIT` | `papercraft-server-cli`, `workspace` | [github.com/tokio-rs/axum](https://github.com/tokio-rs/axum) |
| `clap` | `4.6.7` | Upstream contributors | `MIT OR Apache-2.0` | `papercraft-cli`, `papercraft-server-cli`, `workspace` | [github.com/clap-rs/clap](https://github.com/clap-rs/clap) |
| `color_quant` | `1.1.0` | nwin | `MIT` | `xtask` | [github.com/image-rs/color_quant.git](https://github.com/image-rs/color_quant.git) |
| `console_error_panic_hook` | `0.1.7` | Nick Fitzgerald | `Apache-2.0/MIT` | `papercraft-web` | [github.com/rustwasm/console_error_panic_hook](https://github.com/rustwasm/console_error_panic_hook) |
| `eframe` | `0.37.0` | Emil Ernerfeldt | `MIT OR Apache-2.0` | `papercraft`, `papercraft-android`, `papercraft-server`, `papercraft-ui-egui`, `papercraft-web`, `workspace` | [github.com/emilk/egui/tree/main/crates/eframe](https://github.com/emilk/egui/tree/main/crates/eframe) |
| `egui` | `0.37.0` | Emil Ernerfeldt | `MIT OR Apache-2.0` | `papercraft`, `papercraft-server`, `papercraft-ui-egui`, `papercraft-web`, `workspace` | [github.com/emilk/egui](https://github.com/emilk/egui) |
| `egui_extras` | `0.37.0` | Dominik Rössler, Emil Ernerfeldt, René Rössler | `MIT OR Apache-2.0` | `papercraft-server`, `papercraft-ui-egui`, `workspace` | [github.com/emilk/egui](https://github.com/emilk/egui) |
| `env_logger` | `0.11.11` | Upstream contributors | `MIT OR Apache-2.0` | `papercraft-server`, `papercraft-server-cli`, `workspace` | [github.com/rust-cli/env_logger](https://github.com/rust-cli/env_logger) |
| `flate2` | `1.1.11` | Alex Crichton, Josh Triplett | `MIT OR Apache-2.0` | `papercraft-compose`, `papercraft-format`, `papercraft-raster`, `workspace` | [github.com/rust-lang/flate2-rs](https://github.com/rust-lang/flate2-rs) |
| `fontdue` | `0.9.5` | Joe Cumbo | `MIT OR Apache-2.0 OR Zlib` | `papercraft-compose` | [github.com/mooman219/fontdue](https://github.com/mooman219/fontdue) |
| `getrandom` | `0.2.17`, `0.3.4`, `0.4.3` | The Rand Project Developers | `MIT OR Apache-2.0` | `papercraft-server-cli`, `workspace` | [github.com/rust-random/getrandom](https://github.com/rust-random/getrandom) |
| `hayro` | `0.9.0` | Laurenz Stampfl | `Apache-2.0 OR MIT` | `papercraft-compose`, `workspace` | [github.com/LaurenzV/hayro](https://github.com/LaurenzV/hayro) |
| `image` | `0.25.10` | The image-rs Developers | `MIT OR Apache-2.0` | `papercraft-compose`, `papercraft-engine`, `papercraft-ui-egui`, `workspace`, `xtask` | [github.com/image-rs/image](https://github.com/image-rs/image) |
| `jni` | `0.22.4` | jni team | `MIT OR Apache-2.0` | `papercraft-tablet` | [github.com/jni-rs/jni-rs](https://github.com/jni-rs/jni-rs) |
| `js-sys` | `0.3.107` | The wasm-bindgen Developers | `MIT OR Apache-2.0` | `papercraft-sync-protocol`, `papercraft-web` | [github.com/wasm-bindgen/wasm-bindgen/tree/master/crates/js-sys](https://github.com/wasm-bindgen/wasm-bindgen/tree/master/crates/js-sys) |
| `log` | `0.4.35` | The Rust Project Developers | `MIT OR Apache-2.0` | `papercraft`, `papercraft-android`, `papercraft-engine`, `papercraft-server`, `papercraft-server-cli`, `papercraft-sync`, `papercraft-tablet`, `papercraft-ui-egui`, `papercraft-updater`, `papercraft-web`, `workspace` | [github.com/rust-lang/log](https://github.com/rust-lang/log) |
| `lz4_flex` | `0.13.2` | Pascal Seitz, Arthur Silva, ticki | `MIT` | `papercraft-engine` | [github.com/pseitz/lz4_flex](https://github.com/pseitz/lz4_flex) |
| `png` | `0.17.16`, `0.18.1` | The image-rs Developers | `MIT OR Apache-2.0` | `xtask` | [github.com/image-rs/image-png](https://github.com/image-rs/image-png) |
| `ratex-layout` | `0.1.16` | Upstream contributors | `MIT` | `papercraft-compose`, `workspace` | [github.com/erweixin/RaTeX](https://github.com/erweixin/RaTeX) |
| `ratex-parser` | `0.1.16` | Upstream contributors | `MIT` | `papercraft-compose`, `workspace` | [github.com/erweixin/RaTeX](https://github.com/erweixin/RaTeX) |
| `ratex-svg` | `0.1.16` | Upstream contributors | `MIT` | `papercraft-compose`, `workspace` | [github.com/erweixin/RaTeX](https://github.com/erweixin/RaTeX) |
| `ratex-types` | `0.1.16` | Upstream contributors | `MIT` | `papercraft-compose`, `workspace` | [github.com/erweixin/RaTeX](https://github.com/erweixin/RaTeX) |
| `redb` | `4.6.0` | Christopher Berner | `MIT OR Apache-2.0` | `papercraft-server-cli`, `workspace` | [github.com/cberner/redb](https://github.com/cberner/redb) |
| `resvg` | `0.45.1` | Upstream contributors | `Apache-2.0 OR MIT` | `papercraft-compose`, `workspace` | [github.com/linebender/resvg](https://github.com/linebender/resvg) |
| `serde` | `1.0.229` | Erick Tryzelaar, David Tolnay | `MIT OR Apache-2.0` | `papercraft-cli`, `papercraft-color`, `papercraft-doc`, `papercraft-engine`, `papercraft-format`, `papercraft-geom`, `papercraft-server`, `papercraft-server-cli`, `papercraft-sync`, `papercraft-sync-protocol`, `papercraft-ui-egui`, `papercraft-updater`, `papercraft-web`, `workspace` | [github.com/serde-rs/serde](https://github.com/serde-rs/serde) |
| `serde_json` | `1.0.154` | Upstream contributors | `MIT OR Apache-2.0` | `papercraft-cli`, `papercraft-engine`, `papercraft-format`, `papercraft-server`, `papercraft-server-cli`, `papercraft-sync`, `papercraft-sync-protocol`, `papercraft-ui-egui`, `papercraft-updater`, `papercraft-web`, `workspace`, `xtask` | [github.com/serde-rs/json](https://github.com/serde-rs/json) |
| `sha2` | `0.11.1` | RustCrypto Developers | `MIT OR Apache-2.0` | `papercraft-engine`, `papercraft-server-cli`, `papercraft-sync`, `papercraft-sync-protocol`, `papercraft-updater`, `workspace`, `xtask` | [github.com/RustCrypto/hashes](https://github.com/RustCrypto/hashes) |
| `thiserror` | `1.0.69`, `2.0.21` | David Tolnay | `MIT OR Apache-2.0` | `papercraft-engine`, `papercraft-format`, `papercraft-raster`, `papercraft-server-cli`, `papercraft-sync`, `papercraft-sync-protocol`, `workspace` | [github.com/dtolnay/thiserror](https://github.com/dtolnay/thiserror) |
| `tokio` | `1.54.1` | Tokio Contributors | `MIT` | `papercraft-server-cli`, `workspace` | [github.com/tokio-rs/tokio](https://github.com/tokio-rs/tokio) |
| `tray-icon` | `0.26.1` | Upstream contributors | `MIT OR Apache-2.0` | `papercraft-server`, `workspace` | [github.com/tauri-apps/tray-icon](https://github.com/tauri-apps/tray-icon) |
| `unicode-normalization` | `0.1.26` | kwantam, Manish Goregaokar | `(MIT OR Apache-2.0) AND Unicode-3.0` | `papercraft-engine` | [github.com/unicode-rs/unicode-normalization](https://github.com/unicode-rs/unicode-normalization) |
| `ureq` | `3.5.2` | Martin Algesten, Jacob Hoffman-Andrews | `MIT OR Apache-2.0` | `papercraft-sync`, `papercraft-updater`, `workspace` | [github.com/algesten/ureq](https://github.com/algesten/ureq) |
| `uuid` | `1.29.2` | Upstream contributors | `Apache-2.0 OR MIT` | `papercraft-engine`, `papercraft-server-cli`, `papercraft-sync`, `papercraft-web`, `workspace` | [github.com/uuid-rs/uuid](https://github.com/uuid-rs/uuid) |
| `wasm-bindgen` | `0.2.130` | The wasm-bindgen Developers | `MIT OR Apache-2.0` | `papercraft-web` | [github.com/wasm-bindgen/wasm-bindgen](https://github.com/wasm-bindgen/wasm-bindgen) |
| `wasm-bindgen-futures` | `0.4.80` | The wasm-bindgen Developers | `MIT OR Apache-2.0` | `papercraft-web` | [github.com/wasm-bindgen/wasm-bindgen/tree/master/crates/futures](https://github.com/wasm-bindgen/wasm-bindgen/tree/master/crates/futures) |
| `web-sys` | `0.3.107` | The wasm-bindgen Developers | `MIT OR Apache-2.0` | `papercraft-web` | [github.com/wasm-bindgen/wasm-bindgen/tree/master/crates/web-sys](https://github.com/wasm-bindgen/wasm-bindgen/tree/master/crates/web-sys) |
| `winit` | `0.30.13` | The winit contributors, Pierre Krieger | `Apache-2.0` | `papercraft-android`, `papercraft-server`, `papercraft-ui-egui`, `workspace` | [github.com/rust-windowing/winit](https://github.com/rust-windowing/winit) |
| `winres` | `0.1.12` | Max Resch | `MIT` | `papercraft (build)`, `papercraft-server (build)` | [github.com/mxre/winres](https://github.com/mxre/winres) |
| `yrs` | `0.28.2` | Kevin Jahns, Bartosz Sypytkowski | `MIT` | `papercraft-engine` | [github.com/y-crdt/y-crdt/](https://github.com/y-crdt/y-crdt/) |
| `zbus` | `5.19.0` | Zeeshan Ali Khan | `MIT` | `papercraft` | [github.com/z-galaxy/zbus/](https://github.com/z-galaxy/zbus/) |
| `zip` | `9.9.0` | Mathijs van de Nes, Marli Frost, Ryan Levick, Chris Hennick | `MIT` | `papercraft-engine` | [github.com/zip-rs/zip2](https://github.com/zip-rs/zip2) |

---

## 4. Transitive Cargo License Summary & Preserved Upstream Notices

All **587** third-party Cargo packages resolved in `Cargo.lock` use permissive, OSI/FSF-compatible licenses verified against [`deny.toml`](deny.toml). No copyleft-only crates are used (dual-licensed `self_cell` `Apache-2.0 OR GPL-2.0-only` and `r-efi` `MIT OR Apache-2.0 OR LGPL-2.1-or-later` are used under `Apache-2.0` / `MIT`).

| SPDX License Expression | Package Count |
|---|---|
| `MIT OR Apache-2.0` | 256 |
| `MIT` | 123 |
| `Apache-2.0 OR MIT` | 71 |
| `MIT/Apache-2.0` | 19 |
| `Unicode-3.0` | 18 |
| `Apache-2.0` | 15 |
| `Zlib OR Apache-2.0 OR MIT` | 11 |
| `MIT OR Apache-2.0 OR Zlib` | 9 |
| `Unlicense OR MIT` | 8 |
| `Apache-2.0 WITH LLVM-exception OR Apache-2.0 OR MIT` | 7 |
| `BSD-3-Clause` | 5 |
| `Zlib` | 4 |
| `(MIT OR Apache-2.0) AND Unicode-3.0` | 3 |
| `Apache-2.0/MIT` | 3 |
| `BSD-3-Clause OR Apache-2.0` | 3 |
| `ISC` | 3 |
| `Apache-2.0 OR ISC OR MIT` | 2 |
| `BSD-2-Clause OR Apache-2.0 OR MIT` | 2 |
| `BSD-3-Clause OR MIT OR Apache-2.0` | 2 |
| `BSL-1.0` | 2 |
| `CDLA-Permissive-2.0` | 2 |
| `MIT OR Apache-2.0 OR LGPL-2.1-or-later` | 2 |
| `MIT OR Zlib OR Apache-2.0` | 2 |
| `Unlicense/MIT` | 2 |
| `(MIT OR Apache-2.0) AND OFL-1.1 AND Ubuntu-font-1.0` | 1 |
| `0BSD OR MIT OR Apache-2.0` | 1 |
| `Apache-2.0 AND ISC` | 1 |
| `Apache-2.0 AND MIT` | 1 |
| `Apache-2.0 OR BSL-1.0` | 1 |
| `Apache-2.0 OR GPL-2.0-only` | 1 |
| `BSD-2-Clause` | 1 |
| `BSD-3-Clause AND MIT` | 1 |
| `BSD-3-Clause/MIT` | 1 |
| `CC0-1.0 OR MIT-0 OR Apache-2.0` | 1 |
| `MIT / Apache-2.0` | 1 |
| `MIT AND BSD-3-Clause` | 1 |
| `Unlicense` | 1 |

### Required Upstream Attribution & Asset Notices

- **`hayro-font` (`assets/LICENSE_FOXIT`)**: Embedded standard Type 1 `.pfb` fallback fonts extracted from PDFium — *Copyright 2014 PDFium Authors; Original code copyright 2014 Foxit Software Inc.* (3-clause BSD-style license).
- **`hayro-cmap` (`assets/LICENSE.txt`)**: Embedded Adobe CMap tables — *Copyright 1990–2023 Adobe* (`BSD-3-Clause`).
- **`hayro-interpret` & `hayro-jpeg2000`**: CMYK, CGATS001, ProPhoto, and LAB ICC profiles sourced from `Compact-ICC-Profiles` (`CC0-1.0`).
- **`ring` & `rustls-webpki`**: *Copyright 2015–2025 Brian Smith* (`ISC`) and BoringSSL components (`Apache-2.0` / `ISC`).
- **`fontdue`**: Incorporates portions from `rust-lang/libm` (`MIT`) and `xi-editor/xi-unicode` (`Apache-2.0`).
- **`rustybuzz`**: Incorporates Universal Shaping Engine tables (`scripts/ms-use/COPYING`, *Copyright (c) Microsoft Corporation*, `MIT`).
- **`cfg_aliases` (`NOTICES.md`)**: Incorporates `target_cfg!` macro portions from `tectonic_cfg_support` (`MIT`).
- **`uds_windows` (`THIRDPARTYNOTICES`)**: Incorporates portions from `rust` (*Copyright 2016 The Rust Project Developers*, `MIT`), `mio` (*Copyright (c) 2014 Carl Lerche*, `MIT`), and `miow` (*Copyright (c) 2014 Alex Crichton*, `MIT`).
- **`atomic-waker`, `crossbeam-channel`, `futures-lite`, `parking` (`LICENSE-THIRD-PARTY`)**: Incorporate portions from `tokio` / `futures-rs` (*Copyright (c) 2016 Alex Crichton / 2017 The Tokio Authors*, `MIT` / `Apache-2.0`).

---

## 5. Android Gradle & Web Runtime Dependencies

### Android (`apps/papercraft-android/android/app/build.gradle.kts`)

| Coordinate | Version | License |
|---|---|---|
| `androidx.games:games-activity` | `4.4.2` | `Apache-2.0` |
| `androidx.appcompat:appcompat` | `1.7.0` | `Apache-2.0` |
| `androidx.core:core-ktx` | `1.15.0` | `Apache-2.0` |
| `androidx.activity:activity-ktx` | `1.9.3` | `Apache-2.0` |
| `org.jetbrains.kotlin.android` *(Gradle plugin / stdlib)* | `2.0.21` | `Apache-2.0` |

### Web (`apps/papercraft-web`)

Compiled 100% from Rust to WebAssembly via `wasm-bindgen`, `js-sys`, `web-sys`, `wasm-bindgen-futures`, and `console_error_panic_hook`, packaged statically by Trunk. Zero npm packages, zero external JavaScript frameworks, and zero external CDN font/math requests at runtime.

---

## 6. Complete `Cargo.lock` Third-Party Crate Inventory (587 packages)

| Crate | Version | License | Repository |
|---|---|---|---|
| `ab_glyph` | `0.2.32` | `Apache-2.0` | [github.com/alexheretic/ab-glyph](https://github.com/alexheretic/ab-glyph) |
| `ab_glyph_rasterizer` | `0.1.10` | `Apache-2.0` | [github.com/alexheretic/ab-glyph](https://github.com/alexheretic/ab-glyph) |
| `accesskit` | `0.25.2` | `MIT OR Apache-2.0` | [github.com/AccessKit/accesskit](https://github.com/AccessKit/accesskit) |
| `adler2` | `2.0.1` | `0BSD OR MIT OR Apache-2.0` | [github.com/oyvindln/adler2](https://github.com/oyvindln/adler2) |
| `ahash` | `0.8.12` | `MIT OR Apache-2.0` | [github.com/tkaitchuck/ahash](https://github.com/tkaitchuck/ahash) |
| `aho-corasick` | `1.1.5` | `Unlicense OR MIT` | [github.com/BurntSushi/aho-corasick](https://github.com/BurntSushi/aho-corasick) |
| `alloc-no-stdlib` | `2.0.4` | `BSD-3-Clause` | [github.com/dropbox/rust-alloc-no-stdlib](https://github.com/dropbox/rust-alloc-no-stdlib) |
| `alloc-stdlib` | `0.2.4` | `BSD-3-Clause` | [github.com/dropbox/rust-alloc-no-stdlib](https://github.com/dropbox/rust-alloc-no-stdlib) |
| `allocator-api2` | `0.2.21` | `MIT OR Apache-2.0` | [github.com/zakarumych/allocator-api2](https://github.com/zakarumych/allocator-api2) |
| `android-activity` | `0.6.1` | `MIT OR Apache-2.0` | [github.com/rust-mobile/android-activity](https://github.com/rust-mobile/android-activity) |
| `android-properties` | `0.2.2` | `MIT` | [github.com/miklelappo/android-properties](https://github.com/miklelappo/android-properties) |
| `android_system_properties` | `0.1.6` | `MIT OR Apache-2.0` | [github.com/nical/android_system_properties](https://github.com/nical/android_system_properties) |
| `anstream` | `1.0.0` | `MIT OR Apache-2.0` | [github.com/rust-cli/anstyle.git](https://github.com/rust-cli/anstyle.git) |
| `anstyle` | `1.0.14` | `MIT OR Apache-2.0` | [github.com/rust-cli/anstyle.git](https://github.com/rust-cli/anstyle.git) |
| `anstyle-parse` | `1.0.0` | `MIT OR Apache-2.0` | [github.com/rust-cli/anstyle.git](https://github.com/rust-cli/anstyle.git) |
| `anstyle-query` | `1.1.5` | `MIT OR Apache-2.0` | [github.com/rust-cli/anstyle.git](https://github.com/rust-cli/anstyle.git) |
| `anstyle-wincon` | `3.0.11` | `MIT OR Apache-2.0` | [github.com/rust-cli/anstyle.git](https://github.com/rust-cli/anstyle.git) |
| `arboard` | `3.7.0` | `MIT OR Apache-2.0` | [github.com/1Password/arboard](https://github.com/1Password/arboard) |
| `arc-swap` | `1.9.5` | `MIT OR Apache-2.0` | [github.com/vorner/arc-swap](https://github.com/vorner/arc-swap) |
| `argon2` | `0.6.0` | `MIT OR Apache-2.0` | [github.com/RustCrypto/password-hashes](https://github.com/RustCrypto/password-hashes) |
| `arrayref` | `0.3.9` | `BSD-2-Clause` | [github.com/droundy/arrayref](https://github.com/droundy/arrayref) |
| `arrayvec` | `0.7.8` | `MIT OR Apache-2.0` | [github.com/bluss/arrayvec](https://github.com/bluss/arrayvec) |
| `as-raw-xcb-connection` | `1.0.1` | `MIT OR Apache-2.0` | [github.com/psychon/as-raw-xcb-connection](https://github.com/psychon/as-raw-xcb-connection) |
| `ash` | `0.38.0+1.3.281` | `MIT OR Apache-2.0` | [github.com/ash-rs/ash](https://github.com/ash-rs/ash) |
| `async-broadcast` | `0.7.2` | `MIT OR Apache-2.0` | [github.com/smol-rs/async-broadcast](https://github.com/smol-rs/async-broadcast) |
| `async-channel` | `2.5.0` | `Apache-2.0 OR MIT` | [github.com/smol-rs/async-channel](https://github.com/smol-rs/async-channel) |
| `async-executor` | `1.14.1` | `Apache-2.0 OR MIT` | [github.com/smol-rs/async-executor](https://github.com/smol-rs/async-executor) |
| `async-io` | `2.6.0` | `Apache-2.0 OR MIT` | [github.com/smol-rs/async-io](https://github.com/smol-rs/async-io) |
| `async-lock` | `3.5.0` | `Apache-2.0 OR MIT` | [github.com/smol-rs/async-lock](https://github.com/smol-rs/async-lock) |
| `async-process` | `2.5.0` | `Apache-2.0 OR MIT` | [github.com/smol-rs/async-process](https://github.com/smol-rs/async-process) |
| `async-recursion` | `1.2.0` | `MIT OR Apache-2.0` | [github.com/dcchut/async-recursion](https://github.com/dcchut/async-recursion) |
| `async-signal` | `0.2.14` | `Apache-2.0 OR MIT` | [github.com/smol-rs/async-signal](https://github.com/smol-rs/async-signal) |
| `async-task` | `4.7.1` | `Apache-2.0 OR MIT` | [github.com/smol-rs/async-task](https://github.com/smol-rs/async-task) |
| `async-trait` | `0.1.92` | `MIT OR Apache-2.0` | [github.com/dtolnay/async-trait](https://github.com/dtolnay/async-trait) |
| `atomic-waker` | `1.1.2` | `Apache-2.0 OR MIT` | [github.com/smol-rs/atomic-waker](https://github.com/smol-rs/atomic-waker) |
| `autocfg` | `1.5.1` | `Apache-2.0 OR MIT` | [github.com/cuviper/autocfg](https://github.com/cuviper/autocfg) |
| `axum` | `0.8.9` | `MIT` | [github.com/tokio-rs/axum](https://github.com/tokio-rs/axum) |
| `axum-core` | `0.5.6` | `MIT` | [github.com/tokio-rs/axum](https://github.com/tokio-rs/axum) |
| `base64` | `0.22.1` | `MIT OR Apache-2.0` | [github.com/marshallpierce/rust-base64](https://github.com/marshallpierce/rust-base64) |
| `base64` | `0.23.1` | `MIT OR Apache-2.0` | [github.com/marshallpierce/rust-base64](https://github.com/marshallpierce/rust-base64) |
| `base64ct` | `1.8.3` | `Apache-2.0 OR MIT` | [github.com/RustCrypto/formats](https://github.com/RustCrypto/formats) |
| `bit-set` | `0.10.0` | `Apache-2.0 OR MIT` | [github.com/contain-rs/bit-set](https://github.com/contain-rs/bit-set) |
| `bit-set` | `0.8.0` | `Apache-2.0 OR MIT` | [github.com/contain-rs/bit-set](https://github.com/contain-rs/bit-set) |
| `bit-vec` | `0.8.0` | `Apache-2.0 OR MIT` | [github.com/contain-rs/bit-vec](https://github.com/contain-rs/bit-vec) |
| `bit-vec` | `0.9.1` | `Apache-2.0 OR MIT` | [github.com/contain-rs/bit-vec](https://github.com/contain-rs/bit-vec) |
| `bitflags` | `1.3.2` | `MIT/Apache-2.0` | [github.com/bitflags/bitflags](https://github.com/bitflags/bitflags) |
| `bitflags` | `2.13.2` | `MIT OR Apache-2.0` | [github.com/bitflags/bitflags](https://github.com/bitflags/bitflags) |
| `blake2` | `0.11.0` | `MIT OR Apache-2.0` | [github.com/RustCrypto/hashes](https://github.com/RustCrypto/hashes) |
| `block-buffer` | `0.12.1` | `MIT OR Apache-2.0` | [github.com/RustCrypto/utils](https://github.com/RustCrypto/utils) |
| `block2` | `0.5.1` | `MIT` | [github.com/madsmtm/objc2](https://github.com/madsmtm/objc2) |
| `block2` | `0.6.2` | `MIT` | [github.com/madsmtm/objc2](https://github.com/madsmtm/objc2) |
| `blocking` | `1.7.0` | `Apache-2.0 OR MIT` | [github.com/smol-rs/blocking](https://github.com/smol-rs/blocking) |
| `brotli` | `8.0.4` | `BSD-3-Clause AND MIT` | [github.com/dropbox/rust-brotli](https://github.com/dropbox/rust-brotli) |
| `brotli-decompressor` | `5.0.3` | `BSD-3-Clause/MIT` | [github.com/dropbox/rust-brotli-decompressor](https://github.com/dropbox/rust-brotli-decompressor) |
| `bumpalo` | `3.20.4` | `MIT OR Apache-2.0` | [github.com/fitzgen/bumpalo](https://github.com/fitzgen/bumpalo) |
| `bytemuck` | `1.25.2` | `Zlib OR Apache-2.0 OR MIT` | [github.com/Lokathor/bytemuck](https://github.com/Lokathor/bytemuck) |
| `bytemuck_derive` | `1.12.1` | `Zlib OR Apache-2.0 OR MIT` | [github.com/Lokathor/bytemuck](https://github.com/Lokathor/bytemuck) |
| `byteorder-lite` | `0.1.0` | `Unlicense OR MIT` | [github.com/image-rs/byteorder-lite](https://github.com/image-rs/byteorder-lite) |
| `bytes` | `1.12.1` | `MIT` | [github.com/tokio-rs/bytes](https://github.com/tokio-rs/bytes) |
| `calloop` | `0.13.0` | `MIT` | [github.com/Smithay/calloop](https://github.com/Smithay/calloop) |
| `calloop-wayland-source` | `0.3.0` | `MIT` | [github.com/smithay/calloop-wayland-source](https://github.com/smithay/calloop-wayland-source) |
| `cc` | `1.11.2` | `MIT OR Apache-2.0` | [github.com/rust-lang/cc-rs](https://github.com/rust-lang/cc-rs) |
| `cfg-if` | `1.0.5` | `MIT OR Apache-2.0` | [github.com/rust-lang/cfg-if](https://github.com/rust-lang/cfg-if) |
| `cfg_aliases` | `0.2.2` | `MIT` | [github.com/katharostech/cfg_aliases](https://github.com/katharostech/cfg_aliases) |
| `cgl` | `0.3.2` | `MIT / Apache-2.0` | [github.com/servo/cgl-rs](https://github.com/servo/cgl-rs) |
| `clap` | `4.6.7` | `MIT OR Apache-2.0` | [github.com/clap-rs/clap](https://github.com/clap-rs/clap) |
| `clap_builder` | `4.6.7` | `MIT OR Apache-2.0` | [github.com/clap-rs/clap](https://github.com/clap-rs/clap) |
| `clap_derive` | `4.6.7` | `MIT OR Apache-2.0` | [github.com/clap-rs/clap](https://github.com/clap-rs/clap) |
| `clap_lex` | `1.1.1` | `MIT OR Apache-2.0` | [github.com/clap-rs/clap](https://github.com/clap-rs/clap) |
| `clipboard-win` | `5.4.1` | `BSL-1.0` | [github.com/DoumanAsh/clipboard-win](https://github.com/DoumanAsh/clipboard-win) |
| `cmov` | `0.5.4` | `Apache-2.0 OR MIT` | [github.com/RustCrypto/utils](https://github.com/RustCrypto/utils) |
| `codespan-reporting` | `0.13.1` | `Apache-2.0` | [github.com/brendanzab/codespan](https://github.com/brendanzab/codespan) |
| `color` | `0.3.3` | `Apache-2.0 OR MIT` | [github.com/linebender/color](https://github.com/linebender/color) |
| `color_quant` | `1.1.0` | `MIT` | [github.com/image-rs/color_quant.git](https://github.com/image-rs/color_quant.git) |
| `colorchoice` | `1.0.5` | `MIT OR Apache-2.0` | [github.com/rust-cli/anstyle.git](https://github.com/rust-cli/anstyle.git) |
| `combine` | `4.6.9` | `MIT` | [github.com/Marwes/combine](https://github.com/Marwes/combine) |
| `concurrent-queue` | `2.5.0` | `Apache-2.0 OR MIT` | [github.com/smol-rs/concurrent-queue](https://github.com/smol-rs/concurrent-queue) |
| `console_error_panic_hook` | `0.1.7` | `Apache-2.0/MIT` | [github.com/rustwasm/console_error_panic_hook](https://github.com/rustwasm/console_error_panic_hook) |
| `const-oid` | `0.10.3` | `Apache-2.0 OR MIT` | [github.com/RustCrypto/formats](https://github.com/RustCrypto/formats) |
| `constant_time_eq` | `0.6.2` | `CC0-1.0 OR MIT-0 OR Apache-2.0` | [codeberg.org/cesarb/constant_time_eq](https://codeberg.org/cesarb/constant_time_eq) |
| `cookie` | `0.18.2` | `MIT OR Apache-2.0` | [github.com/SergioBenitez/cookie-rs](https://github.com/SergioBenitez/cookie-rs) |
| `cookie_store` | `0.22.1` | `MIT OR Apache-2.0` | [github.com/pfernie/cookie_store](https://github.com/pfernie/cookie_store) |
| `core-foundation` | `0.10.1` | `MIT OR Apache-2.0` | [github.com/servo/core-foundation-rs](https://github.com/servo/core-foundation-rs) |
| `core-foundation` | `0.9.4` | `MIT OR Apache-2.0` | [github.com/servo/core-foundation-rs](https://github.com/servo/core-foundation-rs) |
| `core-foundation-sys` | `0.8.7` | `MIT OR Apache-2.0` | [github.com/servo/core-foundation-rs](https://github.com/servo/core-foundation-rs) |
| `core-graphics` | `0.23.2` | `MIT OR Apache-2.0` | [github.com/servo/core-foundation-rs](https://github.com/servo/core-foundation-rs) |
| `core-graphics-types` | `0.1.3` | `MIT OR Apache-2.0` | [github.com/servo/core-foundation-rs](https://github.com/servo/core-foundation-rs) |
| `core_maths` | `0.1.1` | `MIT` | [github.com/robertbastian/core_maths](https://github.com/robertbastian/core_maths) |
| `cpufeatures` | `0.3.1` | `MIT OR Apache-2.0` | [github.com/RustCrypto/utils](https://github.com/RustCrypto/utils) |
| `crc32fast` | `1.5.5` | `MIT OR Apache-2.0` | [github.com/srijs/rust-crc32fast](https://github.com/srijs/rust-crc32fast) |
| `crossbeam-channel` | `0.5.17` | `MIT OR Apache-2.0` | [github.com/crossbeam-rs/crossbeam](https://github.com/crossbeam-rs/crossbeam) |
| `crossbeam-queue` | `0.3.14` | `MIT OR Apache-2.0` | [github.com/crossbeam-rs/crossbeam](https://github.com/crossbeam-rs/crossbeam) |
| `crossbeam-utils` | `0.8.23` | `MIT OR Apache-2.0` | [github.com/crossbeam-rs/crossbeam](https://github.com/crossbeam-rs/crossbeam) |
| `crunchy` | `0.2.4` | `MIT` | [github.com/eira-fransham/crunchy](https://github.com/eira-fransham/crunchy) |
| `crypto-common` | `0.2.2` | `MIT OR Apache-2.0` | [github.com/RustCrypto/traits](https://github.com/RustCrypto/traits) |
| `ctutils` | `0.4.8` | `Apache-2.0 OR MIT` | [github.com/RustCrypto/utils](https://github.com/RustCrypto/utils) |
| `cursor-icon` | `1.2.0` | `MIT OR Apache-2.0 OR Zlib` | [github.com/rust-windowing/cursor-icon](https://github.com/rust-windowing/cursor-icon) |
| `dashmap` | `6.2.1` | `MIT` | [github.com/xacrimon/dashmap](https://github.com/xacrimon/dashmap) |
| `data-url` | `0.3.2` | `MIT OR Apache-2.0` | [github.com/servo/rust-url](https://github.com/servo/rust-url) |
| `deranged` | `0.5.9` | `MIT OR Apache-2.0` | [github.com/jhpratt/deranged](https://github.com/jhpratt/deranged) |
| `digest` | `0.11.3` | `MIT OR Apache-2.0` | [github.com/RustCrypto/traits](https://github.com/RustCrypto/traits) |
| `dispatch` | `0.2.0` | `MIT` | [http://github.com/SSheldon/rust-dispatch](http://github.com/SSheldon/rust-dispatch) |
| `dispatch2` | `0.3.1` | `Zlib OR Apache-2.0 OR MIT` | [github.com/madsmtm/objc2](https://github.com/madsmtm/objc2) |
| `displaydoc` | `0.2.7` | `MIT OR Apache-2.0` | [github.com/yaahc/displaydoc](https://github.com/yaahc/displaydoc) |
| `dlib` | `0.5.3` | `MIT` | [github.com/elinorbgr/dlib](https://github.com/elinorbgr/dlib) |
| `document-features` | `0.2.12` | `MIT OR Apache-2.0` | [github.com/slint-ui/document-features](https://github.com/slint-ui/document-features) |
| `downcast-rs` | `1.2.1` | `MIT/Apache-2.0` | [github.com/marcianx/downcast-rs](https://github.com/marcianx/downcast-rs) |
| `dpi` | `0.1.2` | `Apache-2.0 AND MIT` | [github.com/rust-windowing/winit](https://github.com/rust-windowing/winit) |
| `ecolor` | `0.37.0` | `MIT OR Apache-2.0` | [github.com/emilk/egui](https://github.com/emilk/egui) |
| `eframe` | `0.37.0` | `MIT OR Apache-2.0` | [github.com/emilk/egui/tree/main/crates/eframe](https://github.com/emilk/egui/tree/main/crates/eframe) |
| `egui` | `0.37.0` | `MIT OR Apache-2.0` | [github.com/emilk/egui](https://github.com/emilk/egui) |
| `egui-wgpu` | `0.37.0` | `MIT OR Apache-2.0` | [github.com/emilk/egui/tree/main/crates/egui-wgpu](https://github.com/emilk/egui/tree/main/crates/egui-wgpu) |
| `egui-winit` | `0.37.0` | `MIT OR Apache-2.0` | [github.com/emilk/egui/tree/main/crates/egui-winit](https://github.com/emilk/egui/tree/main/crates/egui-winit) |
| `egui_extras` | `0.37.0` | `MIT OR Apache-2.0` | [github.com/emilk/egui](https://github.com/emilk/egui) |
| `egui_glow` | `0.37.0` | `MIT OR Apache-2.0` | [github.com/emilk/egui/tree/main/crates/egui_glow](https://github.com/emilk/egui/tree/main/crates/egui_glow) |
| `either` | `1.19.0` | `MIT OR Apache-2.0` | [github.com/rayon-rs/either](https://github.com/rayon-rs/either) |
| `emath` | `0.37.0` | `MIT OR Apache-2.0` | [github.com/emilk/egui/tree/main/crates/emath](https://github.com/emilk/egui/tree/main/crates/emath) |
| `endi` | `1.1.1` | `MIT` | [github.com/zeenix/endi](https://github.com/zeenix/endi) |
| `enum-map` | `3.1.0` | `MIT OR Apache-2.0` | [codeberg.org/sugar700/enum-map](https://codeberg.org/sugar700/enum-map) |
| `enum-map-derive` | `1.0.1` | `MIT OR Apache-2.0` | [codeberg.org/sugar700/enum-map](https://codeberg.org/sugar700/enum-map) |
| `enumflags2` | `0.7.12` | `MIT OR Apache-2.0` | [github.com/meithecatte/enumflags2](https://github.com/meithecatte/enumflags2) |
| `enumflags2_derive` | `0.7.12` | `MIT OR Apache-2.0` | [github.com/meithecatte/enumflags2](https://github.com/meithecatte/enumflags2) |
| `env_filter` | `2.0.0` | `MIT OR Apache-2.0` | [github.com/rust-cli/env_logger](https://github.com/rust-cli/env_logger) |
| `env_logger` | `0.11.11` | `MIT OR Apache-2.0` | [github.com/rust-cli/env_logger](https://github.com/rust-cli/env_logger) |
| `epaint` | `0.37.0` | `MIT OR Apache-2.0` | [github.com/emilk/egui/tree/main/crates/epaint](https://github.com/emilk/egui/tree/main/crates/epaint) |
| `epaint_default_fonts` | `0.37.0` | `(MIT OR Apache-2.0) AND OFL-1.1 AND Ubuntu-font-1.0` | [github.com/emilk/egui/tree/main/crates/epaint_default_fonts](https://github.com/emilk/egui/tree/main/crates/epaint_default_fonts) |
| `equivalent` | `1.0.3` | `Apache-2.0 OR MIT` | [github.com/indexmap-rs/equivalent](https://github.com/indexmap-rs/equivalent) |
| `errno` | `0.3.15` | `MIT OR Apache-2.0` | [github.com/lambda-fairy/rust-errno](https://github.com/lambda-fairy/rust-errno) |
| `error-code` | `3.4.0` | `BSL-1.0` | [github.com/DoumanAsh/error-code](https://github.com/DoumanAsh/error-code) |
| `euclid` | `0.22.14` | `MIT OR Apache-2.0` | [github.com/servo/euclid](https://github.com/servo/euclid) |
| `event-listener` | `5.4.2` | `Apache-2.0 OR MIT` | [github.com/smol-rs/event-listener](https://github.com/smol-rs/event-listener) |
| `event-listener-strategy` | `0.5.4` | `Apache-2.0 OR MIT` | [github.com/smol-rs/event-listener-strategy](https://github.com/smol-rs/event-listener-strategy) |
| `fancy-regex` | `0.20.2` | `MIT` | [github.com/fancy-regex/fancy-regex](https://github.com/fancy-regex/fancy-regex) |
| `fastrand` | `2.5.0` | `Apache-2.0 OR MIT` | [github.com/smol-rs/fastrand](https://github.com/smol-rs/fastrand) |
| `fax` | `0.2.7` | `MIT` | [github.com/pdf-rs/fax](https://github.com/pdf-rs/fax) |
| `fdeflate` | `0.3.7` | `MIT OR Apache-2.0` | [github.com/image-rs/fdeflate](https://github.com/image-rs/fdeflate) |
| `fearless_simd` | `0.4.1` | `Apache-2.0 OR MIT` | [github.com/linebender/fearless_simd](https://github.com/linebender/fearless_simd) |
| `fearless_simd` | `0.7.0` | `Apache-2.0 OR MIT` | [github.com/linebender/fearless_simd](https://github.com/linebender/fearless_simd) |
| `fearless_simd` | `1.2.0` | `Apache-2.0 OR MIT` | [github.com/linebender/fearless_simd](https://github.com/linebender/fearless_simd) |
| `find-msvc-tools` | `0.1.15` | `MIT OR Apache-2.0` | [github.com/rust-lang/cc-rs](https://github.com/rust-lang/cc-rs) |
| `fixedbitset` | `0.5.9` | `MIT OR Apache-2.0` | [github.com/petgraph/fixedbitset](https://github.com/petgraph/fixedbitset) |
| `flate2` | `1.1.11` | `MIT OR Apache-2.0` | [github.com/rust-lang/flate2-rs](https://github.com/rust-lang/flate2-rs) |
| `float-cmp` | `0.9.0` | `MIT` | [github.com/mikedilger/float-cmp](https://github.com/mikedilger/float-cmp) |
| `foldhash` | `0.1.5` | `Zlib` | [github.com/orlp/foldhash](https://github.com/orlp/foldhash) |
| `foldhash` | `0.2.0` | `Zlib` | [github.com/orlp/foldhash](https://github.com/orlp/foldhash) |
| `font-types` | `0.12.7` | `MIT OR Apache-2.0` | [github.com/googlefonts/fontations](https://github.com/googlefonts/fontations) |
| `fontconfig-parser` | `0.5.8` | `MIT` | [github.com/Riey/fontconfig-parser](https://github.com/Riey/fontconfig-parser) |
| `fontdb` | `0.23.0` | `MIT` | [github.com/RazrFalcon/fontdb](https://github.com/RazrFalcon/fontdb) |
| `fontdue` | `0.9.5` | `MIT OR Apache-2.0 OR Zlib` | [github.com/mooman219/fontdue](https://github.com/mooman219/fontdue) |
| `foreign-types` | `0.5.0` | `MIT/Apache-2.0` | [github.com/sfackler/foreign-types](https://github.com/sfackler/foreign-types) |
| `foreign-types-macros` | `0.2.4` | `MIT/Apache-2.0` | [github.com/sfackler/foreign-types](https://github.com/sfackler/foreign-types) |
| `foreign-types-shared` | `0.3.1` | `MIT/Apache-2.0` | [github.com/sfackler/foreign-types](https://github.com/sfackler/foreign-types) |
| `form_urlencoded` | `1.2.2` | `MIT OR Apache-2.0` | [github.com/servo/rust-url](https://github.com/servo/rust-url) |
| `futures-channel` | `0.3.34` | `MIT OR Apache-2.0` | [github.com/rust-lang/futures-rs](https://github.com/rust-lang/futures-rs) |
| `futures-core` | `0.3.34` | `MIT OR Apache-2.0` | [github.com/rust-lang/futures-rs](https://github.com/rust-lang/futures-rs) |
| `futures-io` | `0.3.34` | `MIT OR Apache-2.0` | [github.com/rust-lang/futures-rs](https://github.com/rust-lang/futures-rs) |
| `futures-lite` | `2.6.1` | `Apache-2.0 OR MIT` | [github.com/smol-rs/futures-lite](https://github.com/smol-rs/futures-lite) |
| `futures-macro` | `0.3.34` | `MIT OR Apache-2.0` | [github.com/rust-lang/futures-rs](https://github.com/rust-lang/futures-rs) |
| `futures-task` | `0.3.34` | `MIT OR Apache-2.0` | [github.com/rust-lang/futures-rs](https://github.com/rust-lang/futures-rs) |
| `futures-util` | `0.3.34` | `MIT OR Apache-2.0` | [github.com/rust-lang/futures-rs](https://github.com/rust-lang/futures-rs) |
| `gethostname` | `1.1.0` | `Apache-2.0` | [codeberg.org/swsnr/gethostname.rs.git](https://codeberg.org/swsnr/gethostname.rs.git) |
| `getrandom` | `0.2.17` | `MIT OR Apache-2.0` | [github.com/rust-random/getrandom](https://github.com/rust-random/getrandom) |
| `getrandom` | `0.3.4` | `MIT OR Apache-2.0` | [github.com/rust-random/getrandom](https://github.com/rust-random/getrandom) |
| `getrandom` | `0.4.3` | `MIT OR Apache-2.0` | [github.com/rust-random/getrandom](https://github.com/rust-random/getrandom) |
| `gif` | `0.13.3` | `MIT OR Apache-2.0` | [github.com/image-rs/image-gif](https://github.com/image-rs/image-gif) |
| `gif` | `0.14.2` | `MIT OR Apache-2.0` | [github.com/image-rs/image-gif](https://github.com/image-rs/image-gif) |
| `gl_generator` | `0.14.0` | `Apache-2.0` | [github.com/brendanzab/gl-rs/](https://github.com/brendanzab/gl-rs/) |
| `glifo` | `0.3.0` | `Apache-2.0 OR MIT` | [github.com/linebender/vello](https://github.com/linebender/vello) |
| `glifo` | `0.4.0` | `Apache-2.0 OR MIT` | [github.com/linebender/vello](https://github.com/linebender/vello) |
| `glow` | `0.17.0` | `MIT OR Apache-2.0 OR Zlib` | [github.com/grovesNL/glow](https://github.com/grovesNL/glow) |
| `glutin` | `0.32.3` | `Apache-2.0` | [github.com/rust-windowing/glutin](https://github.com/rust-windowing/glutin) |
| `glutin-winit` | `0.5.0` | `MIT` | [github.com/rust-windowing/glutin](https://github.com/rust-windowing/glutin) |
| `glutin_egl_sys` | `0.7.1` | `Apache-2.0` | [github.com/rust-windowing/glutin](https://github.com/rust-windowing/glutin) |
| `glutin_glx_sys` | `0.6.1` | `Apache-2.0` | [github.com/rust-windowing/glutin](https://github.com/rust-windowing/glutin) |
| `glutin_wgl_sys` | `0.6.1` | `Apache-2.0` | [github.com/rust-windowing/glutin](https://github.com/rust-windowing/glutin) |
| `gpu-allocator` | `0.28.0` | `MIT OR Apache-2.0` | [github.com/Traverse-Research/gpu-allocator](https://github.com/Traverse-Research/gpu-allocator) |
| `guillotiere` | `0.7.0` | `MIT/Apache-2.0` | [github.com/nical/guillotiere](https://github.com/nical/guillotiere) |
| `half` | `2.7.1` | `MIT OR Apache-2.0` | [github.com/VoidStarKat/half-rs](https://github.com/VoidStarKat/half-rs) |
| `harfrust` | `0.12.0` | `MIT` | [github.com/harfbuzz/harfrust](https://github.com/harfbuzz/harfrust) |
| `hashbrown` | `0.14.5` | `MIT OR Apache-2.0` | [github.com/rust-lang/hashbrown](https://github.com/rust-lang/hashbrown) |
| `hashbrown` | `0.15.5` | `MIT OR Apache-2.0` | [github.com/rust-lang/hashbrown](https://github.com/rust-lang/hashbrown) |
| `hashbrown` | `0.16.1` | `MIT OR Apache-2.0` | [github.com/rust-lang/hashbrown](https://github.com/rust-lang/hashbrown) |
| `hashbrown` | `0.17.1` | `MIT OR Apache-2.0` | [github.com/rust-lang/hashbrown](https://github.com/rust-lang/hashbrown) |
| `hayro` | `0.9.0` | `Apache-2.0 OR MIT` | [github.com/LaurenzV/hayro](https://github.com/LaurenzV/hayro) |
| `hayro-ccitt` | `0.5.0` | `Apache-2.0 OR MIT` | [github.com/LaurenzV/hayro](https://github.com/LaurenzV/hayro) |
| `hayro-cmap` | `0.1.1` | `Apache-2.0 OR MIT` | [github.com/LaurenzV/hayro](https://github.com/LaurenzV/hayro) |
| `hayro-font` | `0.5.0` | `Apache-2.0 OR MIT` | [github.com/LaurenzV/hayro](https://github.com/LaurenzV/hayro) |
| `hayro-interpret` | `0.9.0` | `Apache-2.0 OR MIT` | [github.com/LaurenzV/hayro](https://github.com/LaurenzV/hayro) |
| `hayro-jbig2` | `0.4.0` | `Apache-2.0 OR MIT` | [github.com/LaurenzV/hayro](https://github.com/LaurenzV/hayro) |
| `hayro-jpeg2000` | `0.5.0` | `Apache-2.0 OR MIT` | [github.com/LaurenzV/hayro](https://github.com/LaurenzV/hayro) |
| `hayro-postscript` | `0.2.0` | `Apache-2.0 OR MIT` | [github.com/LaurenzV/hayro](https://github.com/LaurenzV/hayro) |
| `hayro-syntax` | `0.9.0` | `Apache-2.0 OR MIT` | [github.com/LaurenzV/hayro](https://github.com/LaurenzV/hayro) |
| `heck` | `0.5.0` | `MIT OR Apache-2.0` | [github.com/withoutboats/heck](https://github.com/withoutboats/heck) |
| `hermit-abi` | `0.5.3` | `MIT OR Apache-2.0` | [github.com/hermit-os/hermit-rs](https://github.com/hermit-os/hermit-rs) |
| `hex` | `0.4.3` | `MIT OR Apache-2.0` | [github.com/KokaKiwi/rust-hex](https://github.com/KokaKiwi/rust-hex) |
| `http` | `1.5.0` | `MIT OR Apache-2.0` | [github.com/hyperium/http](https://github.com/hyperium/http) |
| `http-body` | `1.1.0` | `MIT` | [github.com/hyperium/http-body](https://github.com/hyperium/http-body) |
| `http-body-util` | `0.1.5` | `MIT` | [github.com/hyperium/http-body](https://github.com/hyperium/http-body) |
| `httparse` | `1.10.1` | `MIT OR Apache-2.0` | [github.com/seanmonstar/httparse](https://github.com/seanmonstar/httparse) |
| `httpdate` | `1.0.3` | `MIT OR Apache-2.0` | [github.com/pyfisch/httpdate](https://github.com/pyfisch/httpdate) |
| `hybrid-array` | `0.4.15` | `MIT OR Apache-2.0` | [github.com/RustCrypto/hybrid-array](https://github.com/RustCrypto/hybrid-array) |
| `hyper` | `1.12.0` | `MIT` | [github.com/hyperium/hyper](https://github.com/hyperium/hyper) |
| `hyper-util` | `0.1.21` | `MIT` | [github.com/hyperium/hyper-util](https://github.com/hyperium/hyper-util) |
| `icu_collections` | `2.4.0` | `Unicode-3.0` | [github.com/unicode-org/icu4x](https://github.com/unicode-org/icu4x) |
| `icu_locale_core` | `2.4.0` | `Unicode-3.0` | [github.com/unicode-org/icu4x](https://github.com/unicode-org/icu4x) |
| `icu_normalizer` | `2.4.0` | `Unicode-3.0` | [github.com/unicode-org/icu4x](https://github.com/unicode-org/icu4x) |
| `icu_normalizer_data` | `2.4.0` | `Unicode-3.0` | [github.com/unicode-org/icu4x](https://github.com/unicode-org/icu4x) |
| `icu_properties` | `2.4.0` | `Unicode-3.0` | [github.com/unicode-org/icu4x](https://github.com/unicode-org/icu4x) |
| `icu_properties_data` | `2.4.0` | `Unicode-3.0` | [github.com/unicode-org/icu4x](https://github.com/unicode-org/icu4x) |
| `icu_provider` | `2.4.0` | `Unicode-3.0` | [github.com/unicode-org/icu4x](https://github.com/unicode-org/icu4x) |
| `idna` | `1.1.0` | `MIT OR Apache-2.0` | [github.com/servo/rust-url/](https://github.com/servo/rust-url/) |
| `idna_adapter` | `1.2.2` | `Apache-2.0 OR MIT` | [github.com/hsivonen/idna_adapter](https://github.com/hsivonen/idna_adapter) |
| `image` | `0.25.10` | `MIT OR Apache-2.0` | [github.com/image-rs/image](https://github.com/image-rs/image) |
| `image-webp` | `0.2.4` | `MIT OR Apache-2.0` | [github.com/image-rs/image-webp](https://github.com/image-rs/image-webp) |
| `imagesize` | `0.13.0` | `MIT` | [github.com/Roughsketch/imagesize](https://github.com/Roughsketch/imagesize) |
| `indexmap` | `2.14.2` | `Apache-2.0 OR MIT` | [github.com/indexmap-rs/indexmap](https://github.com/indexmap-rs/indexmap) |
| `is_terminal_polyfill` | `1.70.2` | `MIT OR Apache-2.0` | [github.com/polyfill-rs/is_terminal_polyfill](https://github.com/polyfill-rs/is_terminal_polyfill) |
| `itertools` | `0.15.0` | `MIT OR Apache-2.0` | [github.com/rust-itertools/itertools](https://github.com/rust-itertools/itertools) |
| `itoa` | `1.0.19` | `MIT OR Apache-2.0` | [github.com/dtolnay/itoa](https://github.com/dtolnay/itoa) |
| `jiff` | `0.2.46` | `Unlicense OR MIT` | [github.com/BurntSushi/jiff](https://github.com/BurntSushi/jiff) |
| `jiff-core` | `0.1.8` | `Unlicense OR MIT` | [github.com/BurntSushi/jiff](https://github.com/BurntSushi/jiff) |
| `jiff-static` | `0.2.46` | `Unlicense OR MIT` | [github.com/BurntSushi/jiff](https://github.com/BurntSushi/jiff) |
| `jni` | `0.22.4` | `MIT OR Apache-2.0` | [github.com/jni-rs/jni-rs](https://github.com/jni-rs/jni-rs) |
| `jni-macros` | `0.22.4` | `MIT OR Apache-2.0` | [github.com/jni-rs/jni-rs](https://github.com/jni-rs/jni-rs) |
| `jni-sys` | `0.3.1` | `MIT OR Apache-2.0` | [github.com/jni-rs/jni-sys](https://github.com/jni-rs/jni-sys) |
| `jni-sys` | `0.4.1` | `MIT OR Apache-2.0` | [github.com/jni-rs/jni-sys](https://github.com/jni-rs/jni-sys) |
| `jni-sys-macros` | `0.4.1` | `MIT OR Apache-2.0` | [github.com/jni-rs/jni-sys](https://github.com/jni-rs/jni-sys) |
| `jobserver` | `0.1.35` | `MIT OR Apache-2.0` | [github.com/rust-lang/jobserver-rs](https://github.com/rust-lang/jobserver-rs) |
| `js-sys` | `0.3.107` | `MIT OR Apache-2.0` | [github.com/wasm-bindgen/wasm-bindgen/tree/master/crates/js-sys](https://github.com/wasm-bindgen/wasm-bindgen/tree/master/crates/js-sys) |
| `keyboard-types` | `0.8.3` | `MIT OR Apache-2.0` | [github.com/rust-windowing/keyboard-types](https://github.com/rust-windowing/keyboard-types) |
| `khronos-egl` | `6.0.0` | `MIT/Apache-2.0` | [github.com/timothee-haudebourg/khronos-egl](https://github.com/timothee-haudebourg/khronos-egl) |
| `khronos_api` | `3.1.0` | `Apache-2.0` | [github.com/brendanzab/gl-rs/](https://github.com/brendanzab/gl-rs/) |
| `ksni` | `0.3.7` | `Unlicense` | [github.com/iovxw/ksni](https://github.com/iovxw/ksni) |
| `kurbo` | `0.11.3` | `Apache-2.0 OR MIT` | [github.com/linebender/kurbo](https://github.com/linebender/kurbo) |
| `kurbo` | `0.13.1` | `Apache-2.0 OR MIT` | [github.com/linebender/kurbo](https://github.com/linebender/kurbo) |
| `libc` | `0.2.191` | `MIT OR Apache-2.0` | [github.com/rust-lang/libc](https://github.com/rust-lang/libc) |
| `libloading` | `0.8.9` | `ISC` | [github.com/nagisa/rust_libloading/](https://github.com/nagisa/rust_libloading/) |
| `libm` | `0.2.16` | `MIT` | [github.com/rust-lang/compiler-builtins](https://github.com/rust-lang/compiler-builtins) |
| `libredox` | `0.1.25` | `MIT` | [gitlab.redox-os.org/redox-os/libredox.git](https://gitlab.redox-os.org/redox-os/libredox.git) |
| `linebender_resource_handle` | `0.1.1` | `Apache-2.0 OR MIT` | [github.com/linebender/raw_resource_handle](https://github.com/linebender/raw_resource_handle) |
| `linux-raw-sys` | `0.12.1` | `Apache-2.0 WITH LLVM-exception OR Apache-2.0 OR MIT` | [github.com/sunfishcode/linux-raw-sys](https://github.com/sunfishcode/linux-raw-sys) |
| `linux-raw-sys` | `0.4.15` | `Apache-2.0 WITH LLVM-exception OR Apache-2.0 OR MIT` | [github.com/sunfishcode/linux-raw-sys](https://github.com/sunfishcode/linux-raw-sys) |
| `litemap` | `0.8.3` | `Unicode-3.0` | [github.com/unicode-org/icu4x](https://github.com/unicode-org/icu4x) |
| `litrs` | `1.0.1` | `MIT OR Apache-2.0` | [github.com/LukasKalbertodt/litrs](https://github.com/LukasKalbertodt/litrs) |
| `lock_api` | `0.4.14` | `MIT OR Apache-2.0` | [github.com/Amanieu/parking_lot](https://github.com/Amanieu/parking_lot) |
| `log` | `0.4.35` | `MIT OR Apache-2.0` | [github.com/rust-lang/log](https://github.com/rust-lang/log) |
| `lz4_flex` | `0.13.2` | `MIT` | [github.com/pseitz/lz4_flex](https://github.com/pseitz/lz4_flex) |
| `matchit` | `0.8.4` | `MIT AND BSD-3-Clause` | [github.com/ibraheemdev/matchit](https://github.com/ibraheemdev/matchit) |
| `memchr` | `2.8.3` | `Unlicense OR MIT` | [github.com/BurntSushi/memchr](https://github.com/BurntSushi/memchr) |
| `memmap2` | `0.9.11` | `MIT OR Apache-2.0` | [github.com/RazrFalcon/memmap2-rs](https://github.com/RazrFalcon/memmap2-rs) |
| `memoffset` | `0.9.1` | `MIT` | [github.com/Gilnaa/memoffset](https://github.com/Gilnaa/memoffset) |
| `mime` | `0.3.18` | `MIT OR Apache-2.0` | [github.com/hyperium/mime](https://github.com/hyperium/mime) |
| `miniz_oxide` | `0.8.9` | `MIT OR Zlib OR Apache-2.0` | [github.com/Frommi/miniz_oxide/tree/master/miniz_oxide](https://github.com/Frommi/miniz_oxide/tree/master/miniz_oxide) |
| `miniz_oxide` | `0.9.1` | `MIT OR Zlib OR Apache-2.0` | [github.com/Frommi/miniz_oxide/tree/master/miniz_oxide](https://github.com/Frommi/miniz_oxide/tree/master/miniz_oxide) |
| `mio` | `1.2.5` | `MIT` | [github.com/tokio-rs/mio](https://github.com/tokio-rs/mio) |
| `moxcms` | `0.8.1` | `BSD-3-Clause OR Apache-2.0` | [github.com/awxkee/moxcms.git](https://github.com/awxkee/moxcms.git) |
| `muda` | `0.21.2` | `Apache-2.0 OR MIT` | [github.com/tauri-apps/muda](https://github.com/tauri-apps/muda) |
| `naga` | `30.0.2` | `MIT OR Apache-2.0` | [github.com/gfx-rs/wgpu](https://github.com/gfx-rs/wgpu) |
| `naga-types` | `30.0.2` | `MIT OR Apache-2.0` | [github.com/gfx-rs/wgpu](https://github.com/gfx-rs/wgpu) |
| `ndk` | `0.9.0` | `MIT OR Apache-2.0` | [github.com/rust-mobile/ndk](https://github.com/rust-mobile/ndk) |
| `ndk-context` | `0.1.1` | `MIT OR Apache-2.0` | [github.com/rust-windowing/android-ndk-rs](https://github.com/rust-windowing/android-ndk-rs) |
| `ndk-sys` | `0.6.0+11769913` | `MIT OR Apache-2.0` | [github.com/rust-mobile/ndk](https://github.com/rust-mobile/ndk) |
| `nix` | `0.32.0` | `MIT` | [github.com/nix-rust/nix](https://github.com/nix-rust/nix) |
| `nohash-hasher` | `0.2.0` | `Apache-2.0 OR MIT` | [github.com/paritytech/nohash-hasher](https://github.com/paritytech/nohash-hasher) |
| `nom` | `8.0.0` | `MIT` | [github.com/rust-bakery/nom](https://github.com/rust-bakery/nom) |
| `num-conv` | `0.2.2` | `MIT OR Apache-2.0` | [github.com/jhpratt/num-conv](https://github.com/jhpratt/num-conv) |
| `num-traits` | `0.2.19` | `MIT OR Apache-2.0` | [github.com/rust-num/num-traits](https://github.com/rust-num/num-traits) |
| `num_enum` | `0.7.6` | `BSD-3-Clause OR MIT OR Apache-2.0` | [github.com/illicitonion/num_enum](https://github.com/illicitonion/num_enum) |
| `num_enum_derive` | `0.7.6` | `BSD-3-Clause OR MIT OR Apache-2.0` | [github.com/illicitonion/num_enum](https://github.com/illicitonion/num_enum) |
| `objc-sys` | `0.3.5` | `MIT` | [github.com/madsmtm/objc2](https://github.com/madsmtm/objc2) |
| `objc2` | `0.5.3` | `MIT` | [github.com/madsmtm/objc2](https://github.com/madsmtm/objc2) |
| `objc2` | `0.6.5` | `MIT` | [github.com/madsmtm/objc2](https://github.com/madsmtm/objc2) |
| `objc2-app-kit` | `0.2.2` | `MIT` | [github.com/madsmtm/objc2](https://github.com/madsmtm/objc2) |
| `objc2-app-kit` | `0.3.2` | `Zlib OR Apache-2.0 OR MIT` | [github.com/madsmtm/objc2](https://github.com/madsmtm/objc2) |
| `objc2-cloud-kit` | `0.2.2` | `MIT` | [github.com/madsmtm/objc2](https://github.com/madsmtm/objc2) |
| `objc2-contacts` | `0.2.2` | `MIT` | [github.com/madsmtm/objc2](https://github.com/madsmtm/objc2) |
| `objc2-core-data` | `0.2.2` | `MIT` | [github.com/madsmtm/objc2](https://github.com/madsmtm/objc2) |
| `objc2-core-foundation` | `0.3.2` | `Zlib OR Apache-2.0 OR MIT` | [github.com/madsmtm/objc2](https://github.com/madsmtm/objc2) |
| `objc2-core-graphics` | `0.3.2` | `Zlib OR Apache-2.0 OR MIT` | [github.com/madsmtm/objc2](https://github.com/madsmtm/objc2) |
| `objc2-core-image` | `0.2.2` | `MIT` | [github.com/madsmtm/objc2](https://github.com/madsmtm/objc2) |
| `objc2-core-location` | `0.2.2` | `MIT` | [github.com/madsmtm/objc2](https://github.com/madsmtm/objc2) |
| `objc2-encode` | `4.1.0` | `MIT` | [github.com/madsmtm/objc2](https://github.com/madsmtm/objc2) |
| `objc2-foundation` | `0.2.2` | `MIT` | [github.com/madsmtm/objc2](https://github.com/madsmtm/objc2) |
| `objc2-foundation` | `0.3.2` | `MIT` | [github.com/madsmtm/objc2](https://github.com/madsmtm/objc2) |
| `objc2-io-surface` | `0.3.2` | `Zlib OR Apache-2.0 OR MIT` | [github.com/madsmtm/objc2](https://github.com/madsmtm/objc2) |
| `objc2-link-presentation` | `0.2.2` | `MIT` | [github.com/madsmtm/objc2](https://github.com/madsmtm/objc2) |
| `objc2-metal` | `0.2.2` | `MIT` | [github.com/madsmtm/objc2](https://github.com/madsmtm/objc2) |
| `objc2-metal` | `0.3.2` | `Zlib OR Apache-2.0 OR MIT` | [github.com/madsmtm/objc2](https://github.com/madsmtm/objc2) |
| `objc2-quartz-core` | `0.2.2` | `MIT` | [github.com/madsmtm/objc2](https://github.com/madsmtm/objc2) |
| `objc2-quartz-core` | `0.3.2` | `Zlib OR Apache-2.0 OR MIT` | [github.com/madsmtm/objc2](https://github.com/madsmtm/objc2) |
| `objc2-symbols` | `0.2.2` | `MIT` | [github.com/madsmtm/objc2](https://github.com/madsmtm/objc2) |
| `objc2-ui-kit` | `0.2.2` | `MIT` | [github.com/madsmtm/objc2](https://github.com/madsmtm/objc2) |
| `objc2-ui-kit` | `0.3.2` | `Zlib OR Apache-2.0 OR MIT` | [github.com/madsmtm/objc2](https://github.com/madsmtm/objc2) |
| `objc2-uniform-type-identifiers` | `0.2.2` | `MIT` | [github.com/madsmtm/objc2](https://github.com/madsmtm/objc2) |
| `objc2-user-notifications` | `0.2.2` | `MIT` | [github.com/madsmtm/objc2](https://github.com/madsmtm/objc2) |
| `once_cell` | `1.21.4` | `MIT OR Apache-2.0` | [github.com/matklad/once_cell](https://github.com/matklad/once_cell) |
| `once_cell_polyfill` | `1.70.2` | `MIT OR Apache-2.0` | [github.com/polyfill-rs/once_cell_polyfill](https://github.com/polyfill-rs/once_cell_polyfill) |
| `openssl-probe` | `0.2.2` | `MIT OR Apache-2.0` | [github.com/rustls/openssl-probe](https://github.com/rustls/openssl-probe) |
| `orbclient` | `0.3.55` | `MIT` | [gitlab.redox-os.org/redox-os/orbclient](https://gitlab.redox-os.org/redox-os/orbclient) |
| `ordered-float` | `5.5.1` | `MIT` | [github.com/reem/rust-ordered-float](https://github.com/reem/rust-ordered-float) |
| `ordered-stream` | `0.2.0` | `MIT OR Apache-2.0` | [github.com/danieldg/ordered-stream](https://github.com/danieldg/ordered-stream) |
| `os_pipe` | `1.2.3` | `MIT` | [github.com/oconnor663/os_pipe.rs](https://github.com/oconnor663/os_pipe.rs) |
| `owned_ttf_parser` | `0.25.1` | `Apache-2.0` | [github.com/alexheretic/owned-ttf-parser](https://github.com/alexheretic/owned-ttf-parser) |
| `parking` | `2.2.1` | `Apache-2.0 OR MIT` | [github.com/smol-rs/parking](https://github.com/smol-rs/parking) |
| `parking_lot` | `0.12.5` | `MIT OR Apache-2.0` | [github.com/Amanieu/parking_lot](https://github.com/Amanieu/parking_lot) |
| `parking_lot_core` | `0.9.12` | `MIT OR Apache-2.0` | [github.com/Amanieu/parking_lot](https://github.com/Amanieu/parking_lot) |
| `password-hash` | `0.6.1` | `MIT OR Apache-2.0` | [github.com/RustCrypto/traits](https://github.com/RustCrypto/traits) |
| `pastey` | `0.2.3` | `MIT OR Apache-2.0` | [github.com/as1100k/pastey](https://github.com/as1100k/pastey) |
| `peniko` | `0.6.1` | `Apache-2.0 OR MIT` | [github.com/linebender/peniko](https://github.com/linebender/peniko) |
| `percent-encoding` | `2.3.2` | `MIT OR Apache-2.0` | [github.com/servo/rust-url/](https://github.com/servo/rust-url/) |
| `petgraph` | `0.8.3` | `MIT OR Apache-2.0` | [github.com/petgraph/petgraph](https://github.com/petgraph/petgraph) |
| `phc` | `0.6.1` | `Apache-2.0 OR MIT` | [github.com/RustCrypto/formats](https://github.com/RustCrypto/formats) |
| `phf` | `0.13.1` | `MIT` | [github.com/rust-phf/rust-phf](https://github.com/rust-phf/rust-phf) |
| `phf_generator` | `0.13.1` | `MIT` | [github.com/rust-phf/rust-phf](https://github.com/rust-phf/rust-phf) |
| `phf_macros` | `0.13.1` | `MIT` | [github.com/rust-phf/rust-phf](https://github.com/rust-phf/rust-phf) |
| `phf_shared` | `0.13.1` | `MIT` | [github.com/rust-phf/rust-phf](https://github.com/rust-phf/rust-phf) |
| `pic-scale` | `0.7.12` | `BSD-3-Clause OR Apache-2.0` | [github.com/awxkee/pic-scale](https://github.com/awxkee/pic-scale) |
| `pico-args` | `0.5.0` | `MIT` | [github.com/RazrFalcon/pico-args](https://github.com/RazrFalcon/pico-args) |
| `pin-project` | `1.1.13` | `Apache-2.0 OR MIT` | [github.com/taiki-e/pin-project](https://github.com/taiki-e/pin-project) |
| `pin-project-internal` | `1.1.13` | `Apache-2.0 OR MIT` | [github.com/taiki-e/pin-project](https://github.com/taiki-e/pin-project) |
| `pin-project-lite` | `0.2.17` | `Apache-2.0 OR MIT` | [github.com/taiki-e/pin-project-lite](https://github.com/taiki-e/pin-project-lite) |
| `piper` | `0.2.5` | `MIT OR Apache-2.0` | [github.com/smol-rs/piper](https://github.com/smol-rs/piper) |
| `pkg-config` | `0.3.34` | `MIT OR Apache-2.0` | [github.com/rust-lang/pkg-config-rs](https://github.com/rust-lang/pkg-config-rs) |
| `plain` | `0.2.3` | `MIT/Apache-2.0` | [github.com/randomites/plain](https://github.com/randomites/plain) |
| `png` | `0.17.16` | `MIT OR Apache-2.0` | [github.com/image-rs/image-png](https://github.com/image-rs/image-png) |
| `png` | `0.18.1` | `MIT OR Apache-2.0` | [github.com/image-rs/image-png](https://github.com/image-rs/image-png) |
| `polling` | `3.11.0` | `Apache-2.0 OR MIT` | [github.com/smol-rs/polling](https://github.com/smol-rs/polling) |
| `pollster` | `1.0.1` | `Apache-2.0/MIT` | [github.com/zesterer/pollster](https://github.com/zesterer/pollster) |
| `polycool` | `0.4.0` | `MIT OR Apache-2.0` | [github.com/linebender/kurbo](https://github.com/linebender/kurbo) |
| `portable-atomic` | `1.15.0` | `Apache-2.0 OR MIT` | [github.com/taiki-e/portable-atomic](https://github.com/taiki-e/portable-atomic) |
| `portable-atomic-util` | `0.2.8` | `Apache-2.0 OR MIT` | [github.com/taiki-e/portable-atomic-util](https://github.com/taiki-e/portable-atomic-util) |
| `potential_utf` | `0.1.6` | `Unicode-3.0` | [github.com/unicode-org/icu4x](https://github.com/unicode-org/icu4x) |
| `powerfmt` | `0.2.1` | `MIT OR Apache-2.0` | [github.com/jhpratt/powerfmt](https://github.com/jhpratt/powerfmt) |
| `presser` | `0.3.1` | `MIT OR Apache-2.0` | [github.com/EmbarkStudios/presser](https://github.com/EmbarkStudios/presser) |
| `proc-macro-crate` | `3.5.0` | `MIT OR Apache-2.0` | [github.com/bkchr/proc-macro-crate](https://github.com/bkchr/proc-macro-crate) |
| `proc-macro2` | `1.0.107` | `MIT OR Apache-2.0` | [github.com/dtolnay/proc-macro2](https://github.com/dtolnay/proc-macro2) |
| `profiling` | `1.0.18` | `MIT OR Apache-2.0` | [github.com/aclysma/profiling](https://github.com/aclysma/profiling) |
| `pxfm` | `0.1.30` | `BSD-3-Clause OR Apache-2.0` | [github.com/awxkee/pxfm](https://github.com/awxkee/pxfm) |
| `qoi` | `0.4.1` | `MIT/Apache-2.0` | [github.com/aldanor/qoi-rust](https://github.com/aldanor/qoi-rust) |
| `quick-error` | `2.0.1` | `MIT/Apache-2.0` | [http://github.com/tailhook/quick-error](http://github.com/tailhook/quick-error) |
| `quick-xml` | `0.41.0` | `MIT` | [github.com/tafia/quick-xml](https://github.com/tafia/quick-xml) |
| `quote` | `1.0.47` | `MIT OR Apache-2.0` | [github.com/dtolnay/quote](https://github.com/dtolnay/quote) |
| `r-efi` | `5.3.0` | `MIT OR Apache-2.0 OR LGPL-2.1-or-later` | [github.com/r-efi/r-efi](https://github.com/r-efi/r-efi) |
| `r-efi` | `6.0.0` | `MIT OR Apache-2.0 OR LGPL-2.1-or-later` | [github.com/r-efi/r-efi](https://github.com/r-efi/r-efi) |
| `range-alloc` | `0.1.5` | `MIT OR Apache-2.0` | [github.com/gfx-rs/range-alloc](https://github.com/gfx-rs/range-alloc) |
| `ratex-font` | `0.1.16` | `MIT` | [github.com/erweixin/RaTeX](https://github.com/erweixin/RaTeX) |
| `ratex-font-loader` | `0.1.16` | `MIT` | [github.com/erweixin/RaTeX](https://github.com/erweixin/RaTeX) |
| `ratex-katex-fonts` | `0.1.16` | `MIT` | [github.com/erweixin/RaTeX](https://github.com/erweixin/RaTeX) |
| `ratex-layout` | `0.1.16` | `MIT` | [github.com/erweixin/RaTeX](https://github.com/erweixin/RaTeX) |
| `ratex-lexer` | `0.1.16` | `MIT` | [github.com/erweixin/RaTeX](https://github.com/erweixin/RaTeX) |
| `ratex-parser` | `0.1.16` | `MIT` | [github.com/erweixin/RaTeX](https://github.com/erweixin/RaTeX) |
| `ratex-svg` | `0.1.16` | `MIT` | [github.com/erweixin/RaTeX](https://github.com/erweixin/RaTeX) |
| `ratex-types` | `0.1.16` | `MIT` | [github.com/erweixin/RaTeX](https://github.com/erweixin/RaTeX) |
| `ratex-unicode-font` | `0.1.16` | `MIT` | [github.com/erweixin/RaTeX](https://github.com/erweixin/RaTeX) |
| `raw-window-handle` | `0.6.2` | `MIT OR Apache-2.0 OR Zlib` | [github.com/rust-windowing/raw-window-handle](https://github.com/rust-windowing/raw-window-handle) |
| `raw-window-metal` | `1.1.0` | `MIT OR Apache-2.0` | [github.com/rust-windowing/raw-window-metal](https://github.com/rust-windowing/raw-window-metal) |
| `read-fonts` | `0.41.0` | `MIT OR Apache-2.0` | [github.com/googlefonts/fontations](https://github.com/googlefonts/fontations) |
| `read-fonts` | `0.46.0` | `MIT OR Apache-2.0` | [github.com/googlefonts/fontations](https://github.com/googlefonts/fontations) |
| `redb` | `4.6.0` | `MIT OR Apache-2.0` | [github.com/cberner/redb](https://github.com/cberner/redb) |
| `redox_syscall` | `0.4.1` | `MIT` | [gitlab.redox-os.org/redox-os/syscall](https://gitlab.redox-os.org/redox-os/syscall) |
| `redox_syscall` | `0.5.18` | `MIT` | [gitlab.redox-os.org/redox-os/syscall](https://gitlab.redox-os.org/redox-os/syscall) |
| `redox_syscall` | `0.9.5` | `MIT` | [gitlab.redox-os.org/redox-os/kernel](https://gitlab.redox-os.org/redox-os/kernel) |
| `regex` | `1.13.1` | `MIT OR Apache-2.0` | [github.com/rust-lang/regex](https://github.com/rust-lang/regex) |
| `regex-automata` | `0.4.18` | `MIT OR Apache-2.0` | [github.com/rust-lang/regex](https://github.com/rust-lang/regex) |
| `regex-lite` | `0.1.9` | `MIT OR Apache-2.0` | [github.com/rust-lang/regex](https://github.com/rust-lang/regex) |
| `regex-syntax` | `0.8.11` | `MIT OR Apache-2.0` | [github.com/rust-lang/regex](https://github.com/rust-lang/regex) |
| `renderdoc-sys` | `1.1.0` | `MIT OR Apache-2.0` | [github.com/ebkalderon/renderdoc-rs](https://github.com/ebkalderon/renderdoc-rs) |
| `resvg` | `0.45.1` | `Apache-2.0 OR MIT` | [github.com/linebender/resvg](https://github.com/linebender/resvg) |
| `rgb` | `0.8.53` | `MIT` | [github.com/kornelski/rust-rgb](https://github.com/kornelski/rust-rgb) |
| `ring` | `0.17.14` | `Apache-2.0 AND ISC` | [github.com/briansmith/ring](https://github.com/briansmith/ring) |
| `roxmltree` | `0.20.0` | `MIT OR Apache-2.0` | [github.com/RazrFalcon/roxmltree](https://github.com/RazrFalcon/roxmltree) |
| `rustc-hash` | `1.1.0` | `Apache-2.0/MIT` | [github.com/rust-lang-nursery/rustc-hash](https://github.com/rust-lang-nursery/rustc-hash) |
| `rustc-hash` | `2.1.3` | `Apache-2.0 OR MIT` | [github.com/rust-lang/rustc-hash](https://github.com/rust-lang/rustc-hash) |
| `rustc_version` | `0.4.1` | `MIT OR Apache-2.0` | [github.com/djc/rustc-version-rs](https://github.com/djc/rustc-version-rs) |
| `rustix` | `0.38.44` | `Apache-2.0 WITH LLVM-exception OR Apache-2.0 OR MIT` | [github.com/bytecodealliance/rustix](https://github.com/bytecodealliance/rustix) |
| `rustix` | `1.1.6` | `Apache-2.0 WITH LLVM-exception OR Apache-2.0 OR MIT` | [github.com/bytecodealliance/rustix](https://github.com/bytecodealliance/rustix) |
| `rustls` | `0.23.46` | `Apache-2.0 OR ISC OR MIT` | [github.com/rustls/rustls](https://github.com/rustls/rustls) |
| `rustls-native-certs` | `0.8.5` | `Apache-2.0 OR ISC OR MIT` | [github.com/rustls/rustls-native-certs](https://github.com/rustls/rustls-native-certs) |
| `rustls-pki-types` | `1.16.0` | `MIT OR Apache-2.0` | [github.com/rustls/pki-types](https://github.com/rustls/pki-types) |
| `rustls-platform-verifier` | `0.7.1` | `MIT OR Apache-2.0` | [github.com/rustls/rustls-platform-verifier](https://github.com/rustls/rustls-platform-verifier) |
| `rustls-platform-verifier-android` | `0.2.0` | `MIT OR Apache-2.0` | [github.com/rustls/rustls-platform-verifier](https://github.com/rustls/rustls-platform-verifier) |
| `rustls-webpki` | `0.103.17` | `ISC` | [github.com/rustls/webpki](https://github.com/rustls/webpki) |
| `rustversion` | `1.0.23` | `MIT OR Apache-2.0` | [github.com/dtolnay/rustversion](https://github.com/dtolnay/rustversion) |
| `rustybuzz` | `0.20.1` | `MIT` | [github.com/harfbuzz/rustybuzz](https://github.com/harfbuzz/rustybuzz) |
| `ryu` | `1.0.23` | `Apache-2.0 OR BSL-1.0` | [github.com/dtolnay/ryu](https://github.com/dtolnay/ryu) |
| `same-file` | `1.0.6` | `Unlicense/MIT` | [github.com/BurntSushi/same-file](https://github.com/BurntSushi/same-file) |
| `schannel` | `0.1.30` | `MIT` | [github.com/steffengy/schannel-rs](https://github.com/steffengy/schannel-rs) |
| `scoped-tls` | `1.0.1` | `MIT/Apache-2.0` | [github.com/alexcrichton/scoped-tls](https://github.com/alexcrichton/scoped-tls) |
| `scopeguard` | `1.2.0` | `MIT OR Apache-2.0` | [github.com/bluss/scopeguard](https://github.com/bluss/scopeguard) |
| `sctk-adwaita` | `0.10.1` | `MIT` | [github.com/PolyMeilex/sctk-adwaita](https://github.com/PolyMeilex/sctk-adwaita) |
| `security-framework` | `3.7.0` | `MIT OR Apache-2.0` | [github.com/kornelski/rust-security-framework](https://github.com/kornelski/rust-security-framework) |
| `security-framework-sys` | `2.17.0` | `MIT OR Apache-2.0` | [github.com/kornelski/rust-security-framework](https://github.com/kornelski/rust-security-framework) |
| `self_cell` | `1.3.0` | `Apache-2.0 OR GPL-2.0-only` | [github.com/Voultapher/self_cell](https://github.com/Voultapher/self_cell) |
| `semver` | `1.0.28` | `MIT OR Apache-2.0` | [github.com/dtolnay/semver](https://github.com/dtolnay/semver) |
| `send_wrapper` | `0.6.0` | `MIT/Apache-2.0` | [github.com/thk1/send_wrapper](https://github.com/thk1/send_wrapper) |
| `serde` | `1.0.229` | `MIT OR Apache-2.0` | [github.com/serde-rs/serde](https://github.com/serde-rs/serde) |
| `serde_core` | `1.0.229` | `MIT OR Apache-2.0` | [github.com/serde-rs/serde](https://github.com/serde-rs/serde) |
| `serde_derive` | `1.0.229` | `MIT OR Apache-2.0` | [github.com/serde-rs/serde](https://github.com/serde-rs/serde) |
| `serde_json` | `1.0.154` | `MIT OR Apache-2.0` | [github.com/serde-rs/json](https://github.com/serde-rs/json) |
| `serde_path_to_error` | `0.1.20` | `MIT OR Apache-2.0` | [github.com/dtolnay/path-to-error](https://github.com/dtolnay/path-to-error) |
| `serde_repr` | `0.1.21` | `MIT OR Apache-2.0` | [github.com/dtolnay/serde-repr](https://github.com/dtolnay/serde-repr) |
| `serde_urlencoded` | `0.7.1` | `MIT/Apache-2.0` | [github.com/nox/serde_urlencoded](https://github.com/nox/serde_urlencoded) |
| `sha2` | `0.11.1` | `MIT OR Apache-2.0` | [github.com/RustCrypto/hashes](https://github.com/RustCrypto/hashes) |
| `shlex` | `2.0.1` | `MIT OR Apache-2.0` | [github.com/comex/rust-shlex](https://github.com/comex/rust-shlex) |
| `signal-hook-registry` | `1.4.8` | `MIT OR Apache-2.0` | [github.com/vorner/signal-hook](https://github.com/vorner/signal-hook) |
| `simd-adler32` | `0.3.10` | `MIT` | [github.com/mcountryman/simd-adler32](https://github.com/mcountryman/simd-adler32) |
| `simd_cesu8` | `1.2.0` | `Apache-2.0 OR MIT` | [github.com/seancroach/simd_cesu8](https://github.com/seancroach/simd_cesu8) |
| `simdutf8` | `0.1.5` | `MIT OR Apache-2.0` | [github.com/rusticstuff/simdutf8](https://github.com/rusticstuff/simdutf8) |
| `simplecss` | `0.2.2` | `Apache-2.0 OR MIT` | [github.com/linebender/simplecss](https://github.com/linebender/simplecss) |
| `siphasher` | `1.0.4` | `MIT OR Apache-2.0` | [github.com/jedisct1/rust-siphash](https://github.com/jedisct1/rust-siphash) |
| `skrifa` | `0.44.0` | `MIT OR Apache-2.0` | [github.com/googlefonts/fontations](https://github.com/googlefonts/fontations) |
| `skrifa` | `0.49.0` | `MIT OR Apache-2.0` | [github.com/googlefonts/fontations](https://github.com/googlefonts/fontations) |
| `slab` | `0.4.12` | `MIT` | [github.com/tokio-rs/slab](https://github.com/tokio-rs/slab) |
| `slotmap` | `1.1.1` | `Zlib` | [github.com/orlp/slotmap](https://github.com/orlp/slotmap) |
| `smallstr` | `0.3.1` | `MIT OR Apache-2.0` | [github.com/murarth/smallstr](https://github.com/murarth/smallstr) |
| `smallvec` | `1.16.5` | `MIT OR Apache-2.0` | [github.com/servo/rust-smallvec](https://github.com/servo/rust-smallvec) |
| `smithay-client-toolkit` | `0.19.2` | `MIT` | [github.com/smithay/client-toolkit](https://github.com/smithay/client-toolkit) |
| `smol_str` | `0.2.2` | `MIT OR Apache-2.0` | [github.com/rust-analyzer/smol_str](https://github.com/rust-analyzer/smol_str) |
| `socket2` | `0.6.5` | `MIT OR Apache-2.0` | [github.com/rust-lang/socket2](https://github.com/rust-lang/socket2) |
| `spirv` | `0.4.0+sdk-1.4.341.0` | `Apache-2.0` | [github.com/gfx-rs/rspirv](https://github.com/gfx-rs/rspirv) |
| `stable_deref_trait` | `1.2.1` | `MIT OR Apache-2.0` | [github.com/storyyeller/stable_deref_trait](https://github.com/storyyeller/stable_deref_trait) |
| `static_assertions` | `1.1.0` | `MIT OR Apache-2.0` | [github.com/nvzqz/static-assertions-rs](https://github.com/nvzqz/static-assertions-rs) |
| `strict-num` | `0.1.1` | `MIT` | [github.com/RazrFalcon/strict-num](https://github.com/RazrFalcon/strict-num) |
| `strsim` | `0.11.1` | `MIT` | [github.com/rapidfuzz/strsim-rs](https://github.com/rapidfuzz/strsim-rs) |
| `subtle` | `2.6.1` | `BSD-3-Clause` | [github.com/dalek-cryptography/subtle](https://github.com/dalek-cryptography/subtle) |
| `svgtypes` | `0.15.3` | `Apache-2.0 OR MIT` | [github.com/linebender/svgtypes](https://github.com/linebender/svgtypes) |
| `syn` | `2.0.119` | `MIT OR Apache-2.0` | [github.com/dtolnay/syn](https://github.com/dtolnay/syn) |
| `syn` | `3.0.10` | `MIT OR Apache-2.0` | [github.com/dtolnay/syn](https://github.com/dtolnay/syn) |
| `sync_wrapper` | `1.0.2` | `Apache-2.0` | [github.com/Actyx/sync_wrapper](https://github.com/Actyx/sync_wrapper) |
| `synstructure` | `0.14.0` | `MIT` | [github.com/mystor/synstructure](https://github.com/mystor/synstructure) |
| `sys-locale` | `0.3.2` | `MIT OR Apache-2.0` | [github.com/1Password/sys-locale](https://github.com/1Password/sys-locale) |
| `system-fonts` | `0.1.2` | `MIT OR Apache-2.0` | [github.com/yijehyung/system-fonts](https://github.com/yijehyung/system-fonts) |
| `task-local` | `0.1.1` | `MIT OR Apache-2.0` | [github.com/BugenZhao/task-local](https://github.com/BugenZhao/task-local) |
| `tempfile` | `3.27.0` | `MIT OR Apache-2.0` | [github.com/Stebalien/tempfile](https://github.com/Stebalien/tempfile) |
| `termcolor` | `1.4.1` | `Unlicense OR MIT` | [github.com/BurntSushi/termcolor](https://github.com/BurntSushi/termcolor) |
| `thiserror` | `1.0.69` | `MIT OR Apache-2.0` | [github.com/dtolnay/thiserror](https://github.com/dtolnay/thiserror) |
| `thiserror` | `2.0.21` | `MIT OR Apache-2.0` | [github.com/dtolnay/thiserror](https://github.com/dtolnay/thiserror) |
| `thiserror-impl` | `1.0.69` | `MIT OR Apache-2.0` | [github.com/dtolnay/thiserror](https://github.com/dtolnay/thiserror) |
| `thiserror-impl` | `2.0.21` | `MIT OR Apache-2.0` | [github.com/dtolnay/thiserror](https://github.com/dtolnay/thiserror) |
| `tiff` | `0.11.3` | `MIT` | [github.com/image-rs/image-tiff](https://github.com/image-rs/image-tiff) |
| `time` | `0.3.55` | `MIT OR Apache-2.0` | [github.com/time-rs/time](https://github.com/time-rs/time) |
| `time-core` | `0.1.9` | `MIT OR Apache-2.0` | [github.com/time-rs/time](https://github.com/time-rs/time) |
| `time-macros` | `0.2.32` | `MIT OR Apache-2.0` | [github.com/time-rs/time](https://github.com/time-rs/time) |
| `tiny-skia` | `0.11.4` | `BSD-3-Clause` | [github.com/RazrFalcon/tiny-skia](https://github.com/RazrFalcon/tiny-skia) |
| `tiny-skia-path` | `0.11.4` | `BSD-3-Clause` | [github.com/RazrFalcon/tiny-skia/tree/master/path](https://github.com/RazrFalcon/tiny-skia/tree/master/path) |
| `tinystr` | `0.8.5` | `Unicode-3.0` | [github.com/unicode-org/icu4x](https://github.com/unicode-org/icu4x) |
| `tinyvec` | `1.13.3` | `Zlib OR Apache-2.0 OR MIT` | [github.com/Lokathor/tinyvec](https://github.com/Lokathor/tinyvec) |
| `tokio` | `1.54.1` | `MIT` | [github.com/tokio-rs/tokio](https://github.com/tokio-rs/tokio) |
| `tokio-macros` | `2.7.2` | `MIT` | [github.com/tokio-rs/tokio](https://github.com/tokio-rs/tokio) |
| `toml` | `0.5.11` | `MIT/Apache-2.0` | [github.com/toml-rs/toml](https://github.com/toml-rs/toml) |
| `toml_datetime` | `1.1.3+spec-1.1.0` | `MIT OR Apache-2.0` | [github.com/toml-rs/toml](https://github.com/toml-rs/toml) |
| `toml_edit` | `0.25.19+spec-1.1.0` | `MIT OR Apache-2.0` | [github.com/toml-rs/toml](https://github.com/toml-rs/toml) |
| `toml_parser` | `1.1.5+spec-1.1.0` | `MIT OR Apache-2.0` | [github.com/toml-rs/toml](https://github.com/toml-rs/toml) |
| `tower` | `0.5.3` | `MIT` | [github.com/tower-rs/tower](https://github.com/tower-rs/tower) |
| `tower-layer` | `0.3.3` | `MIT` | [github.com/tower-rs/tower](https://github.com/tower-rs/tower) |
| `tower-service` | `0.3.3` | `MIT` | [github.com/tower-rs/tower](https://github.com/tower-rs/tower) |
| `tracing` | `0.1.44` | `MIT` | [github.com/tokio-rs/tracing](https://github.com/tokio-rs/tracing) |
| `tracing-attributes` | `0.1.31` | `MIT` | [github.com/tokio-rs/tracing](https://github.com/tokio-rs/tracing) |
| `tracing-core` | `0.1.36` | `MIT` | [github.com/tokio-rs/tracing](https://github.com/tokio-rs/tracing) |
| `tray-icon` | `0.26.1` | `MIT OR Apache-2.0` | [github.com/tauri-apps/tray-icon](https://github.com/tauri-apps/tray-icon) |
| `tree_magic_mini` | `3.2.2` | `MIT` | [github.com/mbrubeck/tree_magic/](https://github.com/mbrubeck/tree_magic/) |
| `ttf-parser` | `0.25.1` | `MIT OR Apache-2.0` | [github.com/harfbuzz/ttf-parser](https://github.com/harfbuzz/ttf-parser) |
| `type-map` | `0.5.1` | `MIT/Apache-2.0` | [github.com/kardeiz/type-map](https://github.com/kardeiz/type-map) |
| `typed-path` | `0.13.0` | `MIT OR Apache-2.0` | [github.com/chipsenkbeil/typed-path](https://github.com/chipsenkbeil/typed-path) |
| `typenum` | `1.20.1` | `MIT OR Apache-2.0` | [github.com/paholg/typenum](https://github.com/paholg/typenum) |
| `uds_windows` | `1.2.1` | `MIT` | [github.com/haraldh/rust_uds_windows](https://github.com/haraldh/rust_uds_windows) |
| `unicode-bidi` | `0.3.18` | `MIT OR Apache-2.0` | [github.com/servo/unicode-bidi](https://github.com/servo/unicode-bidi) |
| `unicode-bidi-mirroring` | `0.4.0` | `MIT/Apache-2.0` | [github.com/RazrFalcon/unicode-bidi-mirroring](https://github.com/RazrFalcon/unicode-bidi-mirroring) |
| `unicode-ccc` | `0.4.0` | `MIT/Apache-2.0` | [github.com/RazrFalcon/unicode-ccc](https://github.com/RazrFalcon/unicode-ccc) |
| `unicode-general-category` | `1.1.0` | `Apache-2.0` | [github.com/yeslogic/unicode-general-category](https://github.com/yeslogic/unicode-general-category) |
| `unicode-ident` | `1.0.27` | `(MIT OR Apache-2.0) AND Unicode-3.0` | [github.com/dtolnay/unicode-ident](https://github.com/dtolnay/unicode-ident) |
| `unicode-normalization` | `0.1.26` | `(MIT OR Apache-2.0) AND Unicode-3.0` | [github.com/unicode-rs/unicode-normalization](https://github.com/unicode-rs/unicode-normalization) |
| `unicode-properties` | `0.1.5` | `(MIT OR Apache-2.0) AND Unicode-3.0` | [github.com/unicode-rs/unicode-properties](https://github.com/unicode-rs/unicode-properties) |
| `unicode-script` | `0.5.9` | `MIT OR Apache-2.0` | [github.com/unicode-rs/unicode-script](https://github.com/unicode-rs/unicode-script) |
| `unicode-segmentation` | `1.13.3` | `MIT OR Apache-2.0` | [github.com/unicode-rs/unicode-segmentation](https://github.com/unicode-rs/unicode-segmentation) |
| `unicode-vo` | `0.1.0` | `MIT/Apache-2.0` | [github.com/RazrFalcon/unicode-vo](https://github.com/RazrFalcon/unicode-vo) |
| `unicode-width` | `0.2.3` | `MIT OR Apache-2.0` | [github.com/unicode-rs/unicode-width](https://github.com/unicode-rs/unicode-width) |
| `untrusted` | `0.9.0` | `ISC` | [github.com/briansmith/untrusted](https://github.com/briansmith/untrusted) |
| `ureq` | `3.5.2` | `MIT OR Apache-2.0` | [github.com/algesten/ureq](https://github.com/algesten/ureq) |
| `ureq-proto` | `0.7.1` | `MIT OR Apache-2.0` | [github.com/algesten/ureq-proto](https://github.com/algesten/ureq-proto) |
| `url` | `2.5.8` | `MIT OR Apache-2.0` | [github.com/servo/rust-url](https://github.com/servo/rust-url) |
| `usvg` | `0.45.1` | `Apache-2.0 OR MIT` | [github.com/linebender/resvg](https://github.com/linebender/resvg) |
| `utf8-zero` | `0.8.1` | `MIT OR Apache-2.0` | [github.com/algesten/utf8-zero](https://github.com/algesten/utf8-zero) |
| `utf8_iter` | `1.1.0` | `Apache-2.0 OR MIT` | [github.com/hsivonen/utf8_iter](https://github.com/hsivonen/utf8_iter) |
| `utf8parse` | `0.2.2` | `Apache-2.0 OR MIT` | [github.com/alacritty/vte](https://github.com/alacritty/vte) |
| `utf_types` | `1.0.0` | `Apache-2.0 OR MIT` | [github.com/hsivonen/utf_types](https://github.com/hsivonen/utf_types) |
| `uuid` | `1.29.2` | `Apache-2.0 OR MIT` | [github.com/uuid-rs/uuid](https://github.com/uuid-rs/uuid) |
| `vello_common` | `0.2.0` | `Apache-2.0 OR MIT` | [github.com/linebender/vello](https://github.com/linebender/vello) |
| `vello_common` | `0.3.0` | `Apache-2.0 OR MIT` | [github.com/linebender/vello](https://github.com/linebender/vello) |
| `vello_cpu` | `0.2.0` | `Apache-2.0 OR MIT` | [github.com/linebender/vello](https://github.com/linebender/vello) |
| `vello_cpu` | `0.3.0` | `Apache-2.0 OR MIT` | [github.com/linebender/vello](https://github.com/linebender/vello) |
| `version_check` | `0.9.5` | `MIT/Apache-2.0` | [github.com/SergioBenitez/version_check](https://github.com/SergioBenitez/version_check) |
| `walkdir` | `2.5.0` | `Unlicense/MIT` | [github.com/BurntSushi/walkdir](https://github.com/BurntSushi/walkdir) |
| `wasi` | `0.11.1+wasi-snapshot-preview1` | `Apache-2.0 WITH LLVM-exception OR Apache-2.0 OR MIT` | [github.com/bytecodealliance/wasi](https://github.com/bytecodealliance/wasi) |
| `wasip2` | `1.0.4+wasi-0.2.12` | `Apache-2.0 WITH LLVM-exception OR Apache-2.0 OR MIT` | [github.com/bytecodealliance/wasi-rs](https://github.com/bytecodealliance/wasi-rs) |
| `wasm-bindgen` | `0.2.130` | `MIT OR Apache-2.0` | [github.com/wasm-bindgen/wasm-bindgen](https://github.com/wasm-bindgen/wasm-bindgen) |
| `wasm-bindgen-futures` | `0.4.80` | `MIT OR Apache-2.0` | [github.com/wasm-bindgen/wasm-bindgen/tree/master/crates/futures](https://github.com/wasm-bindgen/wasm-bindgen/tree/master/crates/futures) |
| `wasm-bindgen-macro` | `0.2.130` | `MIT OR Apache-2.0` | [github.com/wasm-bindgen/wasm-bindgen/tree/master/crates/macro](https://github.com/wasm-bindgen/wasm-bindgen/tree/master/crates/macro) |
| `wasm-bindgen-macro-support` | `0.2.130` | `MIT OR Apache-2.0` | [github.com/wasm-bindgen/wasm-bindgen/tree/main/crates/macro-support](https://github.com/wasm-bindgen/wasm-bindgen/tree/main/crates/macro-support) |
| `wasm-bindgen-shared` | `0.2.130` | `MIT OR Apache-2.0` | [github.com/wasm-bindgen/wasm-bindgen/tree/master/crates/shared](https://github.com/wasm-bindgen/wasm-bindgen/tree/master/crates/shared) |
| `wayland-backend` | `0.3.17` | `MIT` | [github.com/smithay/wayland-rs](https://github.com/smithay/wayland-rs) |
| `wayland-client` | `0.31.15` | `MIT` | [github.com/smithay/wayland-rs](https://github.com/smithay/wayland-rs) |
| `wayland-csd-frame` | `0.3.0` | `MIT` | [github.com/rust-windowing/wayland-csd-frame](https://github.com/rust-windowing/wayland-csd-frame) |
| `wayland-cursor` | `0.31.14` | `MIT` | [github.com/smithay/wayland-rs](https://github.com/smithay/wayland-rs) |
| `wayland-protocols` | `0.32.13` | `MIT` | [github.com/smithay/wayland-rs](https://github.com/smithay/wayland-rs) |
| `wayland-protocols-plasma` | `0.3.12` | `MIT` | [github.com/smithay/wayland-rs](https://github.com/smithay/wayland-rs) |
| `wayland-protocols-wlr` | `0.3.12` | `MIT` | [github.com/smithay/wayland-rs](https://github.com/smithay/wayland-rs) |
| `wayland-scanner` | `0.31.11` | `MIT` | [github.com/smithay/wayland-rs](https://github.com/smithay/wayland-rs) |
| `wayland-sys` | `0.31.11` | `MIT` | [github.com/smithay/wayland-rs](https://github.com/smithay/wayland-rs) |
| `web-sys` | `0.3.107` | `MIT OR Apache-2.0` | [github.com/wasm-bindgen/wasm-bindgen/tree/master/crates/web-sys](https://github.com/wasm-bindgen/wasm-bindgen/tree/master/crates/web-sys) |
| `web-time` | `1.1.0` | `MIT OR Apache-2.0` | [github.com/daxpedda/web-time](https://github.com/daxpedda/web-time) |
| `webpki-root-certs` | `1.0.12` | `CDLA-Permissive-2.0` | [github.com/rustls/webpki-roots](https://github.com/rustls/webpki-roots) |
| `webpki-roots` | `1.0.12` | `CDLA-Permissive-2.0` | [github.com/rustls/webpki-roots](https://github.com/rustls/webpki-roots) |
| `weezl` | `0.1.12` | `MIT OR Apache-2.0` | [github.com/image-rs/weezl](https://github.com/image-rs/weezl) |
| `wgpu` | `30.0.2` | `MIT OR Apache-2.0` | [github.com/gfx-rs/wgpu](https://github.com/gfx-rs/wgpu) |
| `wgpu-core` | `30.0.2` | `MIT OR Apache-2.0` | [github.com/gfx-rs/wgpu](https://github.com/gfx-rs/wgpu) |
| `wgpu-core-deps-apple` | `30.0.2` | `MIT OR Apache-2.0` | [github.com/gfx-rs/wgpu](https://github.com/gfx-rs/wgpu) |
| `wgpu-core-deps-emscripten` | `30.0.2` | `MIT OR Apache-2.0` | [github.com/gfx-rs/wgpu](https://github.com/gfx-rs/wgpu) |
| `wgpu-core-deps-wasm` | `30.0.2` | `MIT OR Apache-2.0` | [github.com/gfx-rs/wgpu](https://github.com/gfx-rs/wgpu) |
| `wgpu-core-deps-windows-linux-android` | `30.0.2` | `MIT OR Apache-2.0` | [github.com/gfx-rs/wgpu](https://github.com/gfx-rs/wgpu) |
| `wgpu-hal` | `30.0.2` | `MIT OR Apache-2.0` | [github.com/gfx-rs/wgpu](https://github.com/gfx-rs/wgpu) |
| `wgpu-naga-bridge` | `30.0.2` | `MIT OR Apache-2.0` | [github.com/gfx-rs/wgpu](https://github.com/gfx-rs/wgpu) |
| `wgpu-types` | `30.0.2` | `MIT OR Apache-2.0` | [github.com/gfx-rs/wgpu](https://github.com/gfx-rs/wgpu) |
| `winapi-util` | `0.1.11` | `Unlicense OR MIT` | [github.com/BurntSushi/winapi-util](https://github.com/BurntSushi/winapi-util) |
| `windows` | `0.62.2` | `MIT OR Apache-2.0` | [github.com/microsoft/windows-rs](https://github.com/microsoft/windows-rs) |
| `windows-collections` | `0.3.2` | `MIT OR Apache-2.0` | [github.com/microsoft/windows-rs](https://github.com/microsoft/windows-rs) |
| `windows-core` | `0.62.2` | `MIT OR Apache-2.0` | [github.com/microsoft/windows-rs](https://github.com/microsoft/windows-rs) |
| `windows-future` | `0.3.2` | `MIT OR Apache-2.0` | [github.com/microsoft/windows-rs](https://github.com/microsoft/windows-rs) |
| `windows-implement` | `0.60.2` | `MIT OR Apache-2.0` | [github.com/microsoft/windows-rs](https://github.com/microsoft/windows-rs) |
| `windows-interface` | `0.59.3` | `MIT OR Apache-2.0` | [github.com/microsoft/windows-rs](https://github.com/microsoft/windows-rs) |
| `windows-link` | `0.2.1` | `MIT OR Apache-2.0` | [github.com/microsoft/windows-rs](https://github.com/microsoft/windows-rs) |
| `windows-numerics` | `0.3.1` | `MIT OR Apache-2.0` | [github.com/microsoft/windows-rs](https://github.com/microsoft/windows-rs) |
| `windows-result` | `0.4.1` | `MIT OR Apache-2.0` | [github.com/microsoft/windows-rs](https://github.com/microsoft/windows-rs) |
| `windows-strings` | `0.5.1` | `MIT OR Apache-2.0` | [github.com/microsoft/windows-rs](https://github.com/microsoft/windows-rs) |
| `windows-sys` | `0.52.0` | `MIT OR Apache-2.0` | [github.com/microsoft/windows-rs](https://github.com/microsoft/windows-rs) |
| `windows-sys` | `0.59.0` | `MIT OR Apache-2.0` | [github.com/microsoft/windows-rs](https://github.com/microsoft/windows-rs) |
| `windows-sys` | `0.61.2` | `MIT OR Apache-2.0` | [github.com/microsoft/windows-rs](https://github.com/microsoft/windows-rs) |
| `windows-targets` | `0.52.6` | `MIT OR Apache-2.0` | [github.com/microsoft/windows-rs](https://github.com/microsoft/windows-rs) |
| `windows-threading` | `0.2.1` | `MIT OR Apache-2.0` | [github.com/microsoft/windows-rs](https://github.com/microsoft/windows-rs) |
| `windows_aarch64_gnullvm` | `0.52.6` | `MIT OR Apache-2.0` | [github.com/microsoft/windows-rs](https://github.com/microsoft/windows-rs) |
| `windows_aarch64_msvc` | `0.52.6` | `MIT OR Apache-2.0` | [github.com/microsoft/windows-rs](https://github.com/microsoft/windows-rs) |
| `windows_i686_gnu` | `0.52.6` | `MIT OR Apache-2.0` | [github.com/microsoft/windows-rs](https://github.com/microsoft/windows-rs) |
| `windows_i686_gnullvm` | `0.52.6` | `MIT OR Apache-2.0` | [github.com/microsoft/windows-rs](https://github.com/microsoft/windows-rs) |
| `windows_i686_msvc` | `0.52.6` | `MIT OR Apache-2.0` | [github.com/microsoft/windows-rs](https://github.com/microsoft/windows-rs) |
| `windows_x86_64_gnu` | `0.52.6` | `MIT OR Apache-2.0` | [github.com/microsoft/windows-rs](https://github.com/microsoft/windows-rs) |
| `windows_x86_64_gnullvm` | `0.52.6` | `MIT OR Apache-2.0` | [github.com/microsoft/windows-rs](https://github.com/microsoft/windows-rs) |
| `windows_x86_64_msvc` | `0.52.6` | `MIT OR Apache-2.0` | [github.com/microsoft/windows-rs](https://github.com/microsoft/windows-rs) |
| `winit` | `0.30.13` | `Apache-2.0` | [github.com/rust-windowing/winit](https://github.com/rust-windowing/winit) |
| `winnow` | `1.0.5` | `MIT` | [github.com/winnow-rs/winnow](https://github.com/winnow-rs/winnow) |
| `winres` | `0.1.12` | `MIT` | [github.com/mxre/winres](https://github.com/mxre/winres) |
| `wit-bindgen` | `0.57.1` | `Apache-2.0 WITH LLVM-exception OR Apache-2.0 OR MIT` | [github.com/bytecodealliance/wit-bindgen](https://github.com/bytecodealliance/wit-bindgen) |
| `wl-clipboard-rs` | `0.9.5` | `MIT OR Apache-2.0` | [github.com/YaLTeR/wl-clipboard-rs](https://github.com/YaLTeR/wl-clipboard-rs) |
| `writeable` | `0.6.4` | `Unicode-3.0` | [github.com/unicode-org/icu4x](https://github.com/unicode-org/icu4x) |
| `x11-dl` | `2.21.0` | `MIT` | [github.com/AltF02/x11-rs.git](https://github.com/AltF02/x11-rs.git) |
| `x11rb` | `0.13.2` | `MIT OR Apache-2.0` | [github.com/psychon/x11rb](https://github.com/psychon/x11rb) |
| `x11rb-protocol` | `0.13.2` | `MIT OR Apache-2.0` | [github.com/psychon/x11rb](https://github.com/psychon/x11rb) |
| `xcursor` | `0.3.11` | `MIT` | [github.com/esposm03/xcursor-rs](https://github.com/esposm03/xcursor-rs) |
| `xkbcommon-dl` | `0.4.2` | `MIT` | [github.com/rust-windowing/xkbcommon-dl](https://github.com/rust-windowing/xkbcommon-dl) |
| `xkeysym` | `0.2.1` | `MIT OR Apache-2.0 OR Zlib` | [github.com/notgull/xkeysym](https://github.com/notgull/xkeysym) |
| `xml-rs` | `0.8.29` | `MIT` | [github.com/kornelski/xml-rs](https://github.com/kornelski/xml-rs) |
| `xmlwriter` | `0.1.0` | `MIT` | [github.com/RazrFalcon/xmlwriter](https://github.com/RazrFalcon/xmlwriter) |
| `yoke` | `0.8.4` | `Unicode-3.0` | [github.com/unicode-org/icu4x](https://github.com/unicode-org/icu4x) |
| `yoke-derive` | `0.8.4` | `Unicode-3.0` | [github.com/unicode-org/icu4x](https://github.com/unicode-org/icu4x) |
| `yrs` | `0.28.2` | `MIT` | [github.com/y-crdt/y-crdt/](https://github.com/y-crdt/y-crdt/) |
| `zbus` | `5.19.0` | `MIT` | [github.com/z-galaxy/zbus/](https://github.com/z-galaxy/zbus/) |
| `zbus_macros` | `5.19.0` | `MIT` | [github.com/z-galaxy/zbus/](https://github.com/z-galaxy/zbus/) |
| `zbus_names` | `4.3.5` | `MIT` | [github.com/z-galaxy/zbus/](https://github.com/z-galaxy/zbus/) |
| `zcheapstr` | `1.2.0` | `MIT` | [github.com/z-galaxy/zcheapstr/](https://github.com/z-galaxy/zcheapstr/) |
| `zerocopy` | `0.8.63` | `BSD-2-Clause OR Apache-2.0 OR MIT` | [github.com/google/zerocopy](https://github.com/google/zerocopy) |
| `zerocopy-derive` | `0.8.63` | `BSD-2-Clause OR Apache-2.0 OR MIT` | [github.com/google/zerocopy](https://github.com/google/zerocopy) |
| `zerofrom` | `0.1.8` | `Unicode-3.0` | [github.com/unicode-org/icu4x](https://github.com/unicode-org/icu4x) |
| `zerofrom-derive` | `0.1.8` | `Unicode-3.0` | [github.com/unicode-org/icu4x](https://github.com/unicode-org/icu4x) |
| `zeroize` | `1.9.1` | `Apache-2.0 OR MIT` | [github.com/RustCrypto/utils](https://github.com/RustCrypto/utils) |
| `zeroize_derive` | `1.5.0` | `Apache-2.0 OR MIT` | [github.com/RustCrypto/utils](https://github.com/RustCrypto/utils) |
| `zerotrie` | `0.2.5` | `Unicode-3.0` | [github.com/unicode-org/icu4x](https://github.com/unicode-org/icu4x) |
| `zerovec` | `0.11.9` | `Unicode-3.0` | [github.com/unicode-org/icu4x](https://github.com/unicode-org/icu4x) |
| `zerovec-derive` | `0.11.7` | `Unicode-3.0` | [github.com/unicode-org/icu4x](https://github.com/unicode-org/icu4x) |
| `zip` | `9.9.0` | `MIT` | [github.com/zip-rs/zip2](https://github.com/zip-rs/zip2) |
| `zlib-rs` | `0.6.8` | `Zlib` | [github.com/trifectatechfoundation/zlib-rs](https://github.com/trifectatechfoundation/zlib-rs) |
| `zmij` | `1.0.23` | `MIT` | [github.com/dtolnay/zmij](https://github.com/dtolnay/zmij) |
| `zune-core` | `0.4.12` | `MIT OR Apache-2.0 OR Zlib` | [github.com/etemesi254/zune-image/tree/dev/zune-core](https://github.com/etemesi254/zune-image/tree/dev/zune-core) |
| `zune-core` | `0.5.3` | `MIT OR Apache-2.0 OR Zlib` | [github.com/etemesi254/zune-image](https://github.com/etemesi254/zune-image) |
| `zune-jpeg` | `0.4.21` | `MIT OR Apache-2.0 OR Zlib` | [github.com/etemesi254/zune-image/tree/dev/crates/zune-jpeg](https://github.com/etemesi254/zune-image/tree/dev/crates/zune-jpeg) |
| `zune-jpeg` | `0.5.15` | `MIT OR Apache-2.0 OR Zlib` | [github.com/etemesi254/zune-image/tree/dev/crates/zune-jpeg](https://github.com/etemesi254/zune-image/tree/dev/crates/zune-jpeg) |
| `zvariant` | `5.15.1` | `MIT` | [github.com/z-galaxy/zbus/](https://github.com/z-galaxy/zbus/) |
| `zvariant_derive` | `5.15.1` | `MIT` | [github.com/z-galaxy/zbus/](https://github.com/z-galaxy/zbus/) |
| `zvariant_utils` | `4.2.0` | `MIT` | [github.com/z-galaxy/zbus/](https://github.com/z-galaxy/zbus/) |

---

## 7. Key Non-MIT / Non-Apache Bundled License References

- **SIL Open Font License Version 1.1 (`OFL-1.1`)** *(KaTeX Fonts via `ratex-katex-fonts` & Bricolage Grotesque)*: Full text preserved in [`crates/ui-egui/assets/fonts/OFL.txt`](crates/ui-egui/assets/fonts/OFL.txt).
- **Ubuntu Font Licence Version 1.0 (`Ubuntu-font-1.0`)** *(Ubuntu-Light via `epaint_default_fonts`)*: Summarized in [`NOTICE`](NOTICE).
- **Bitstream Vera License** *(Hack-Regular basis via `epaint_default_fonts`)*: Copyright (c) 2003 Bitstream, Inc.; summarized in [`NOTICE`](NOTICE).
- **ISC License (`ISC`)** *(Lucide Icons, `ring`, `rustls-webpki`, `untrusted`, `libloading`)*: Full Lucide & Feather notice preserved in [`crates/ui-egui/assets/icons/lucide/LICENSE`](crates/ui-egui/assets/icons/lucide/LICENSE).
