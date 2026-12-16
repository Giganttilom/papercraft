//! About, Open-Source Credits, and Third-Party Licenses modal dialog.

use egui::{CornerRadius, Frame, Margin, RichText, Stroke};

use crate::PaperCraftApp;
use crate::icons::{Icon, compact_icon_button, section_card_header};
use crate::inspector::card_frame;
use crate::modal::secondary_action_button;
use crate::theme::Tokens;

const REPO_NOTICE: &str = include_str!("../../../NOTICE");
const OFL_1_1_TEXT: &str = include_str!("../assets/fonts/OFL.txt");
const LUCIDE_LICENSE_TEXT: &str = include_str!("../assets/icons/lucide/LICENSE");

struct CreditRow {
    name: &'static str,
    license: &'static str,
    summary: &'static str,
}

const MATH_CREDITS: &[CreditRow] = &[
    CreditRow {
        name: "RaTeX (ratex-* v0.1.16)",
        license: "MIT",
        summary: "Pure-Rust LaTeX parser, TeX layout engine, and standalone SVG renderer (erweixin/RaTeX).",
    },
    CreditRow {
        name: "KaTeX (Metrics & Symbol Tables)",
        license: "MIT",
        summary: "TeX math font metrics and symbol mappings ported by RaTeX (KaTeX Contributors).",
    },
    CreditRow {
        name: "KaTeX Fonts (KaTeX_*.ttf)",
        license: "OFL-1.1",
        summary: "20 embedded math typography fonts via ratex-katex-fonts (KaTeX Contributors).",
    },
    CreditRow {
        name: "mhchem (3.3.0 port)",
        license: "MIT",
        summary: "Chemical equation and unit notation (\\ce, \\pu, \\tripledash) in ratex-parser (Martin Hensel & KaTeX Contributors).",
    },
];

const GRAPHICS_FONT_CREDITS: &[CreditRow] = &[
    CreditRow {
        name: "Roboto (Regular, Bold, Italic, BoldItalic)",
        license: "Apache-2.0",
        summary: "Bundled document and UI sans-serif family (Google / Roboto Authors).",
    },
    CreditRow {
        name: "Bricolage Grotesque (Bold)",
        license: "OFL-1.1",
        summary: "Bundled display typeface (The Bricolage Grotesque Project Authors).",
    },
    CreditRow {
        name: "Lucide Icons (v1.72.0) & Feather",
        license: "ISC & MIT",
        summary: "Outline UI icons (Lucide Contributors) with Feather-derived icons (Cole Bemis).",
    },
    CreditRow {
        name: "epaint_default_fonts (v0.37.0)",
        license: "UFL-1.0 / MIT / Bitstream Vera",
        summary: "Ubuntu-Light (Canonical), Hack-Regular (Source Foundry / Bitstream Vera), and egui-icons (John Slegers).",
    },
    CreditRow {
        name: "hayro (PDF Engine)",
        license: "Apache-2.0 OR MIT",
        summary: "Pure-Rust PDF rendering; bundles PDFium/Foxit fonts (BSD-3-Clause), Adobe CMap (BSD-3-Clause), and ICC profiles (CC0-1.0).",
    },
    CreditRow {
        name: "resvg, tiny-skia, fontdue & image",
        license: "MIT / Apache-2.0 / BSD-3-Clause / Zlib",
        summary: "SVG rasterization, 2D path rendering, font glyph shaping, and image codecs.",
    },
];

const RUNTIME_CREDITS: &[CreditRow] = &[
    CreditRow {
        name: "egui, eframe, egui_extras & winit",
        license: "MIT OR Apache-2.0 / Apache-2.0",
        summary: "Cross-platform immediate-mode UI, windowing, and GPU rendering shell.",
    },
    CreditRow {
        name: "redb, axum, tokio, argon2 & sha2",
        license: "MIT / Apache-2.0",
        summary: "Embedded ACID sync storage, HTTP server, async runtime, and password hashing.",
    },
    CreditRow {
        name: "ureq, rustls, ring & webpki-roots",
        license: "MIT / Apache-2.0 / ISC / CDLA-Permissive-2.0",
        summary: "HTTPS updater/sync transport, TLS cryptography (Brian Smith / BoringSSL), and root certificates.",
    },
    CreditRow {
        name: "Platform & WASM Bridges",
        license: "MIT / Apache-2.0 / BSL-1.0 / Unlicense",
        summary: "serde, zip, lz4_flex, yrs, flate2, zlib-rs, zbus, ksni, clipboard-win, tray-icon, jni, and wasm-bindgen/web-sys.",
    },
];

fn draw_credit_group(
    ui: &mut egui::Ui,
    icon: Icon,
    title: &str,
    subtitle: &str,
    rows: &[CreditRow],
    t: &Tokens,
) {
    card_frame(t).show(ui, |ui| {
        ui.set_width(ui.available_width());
        section_card_header(ui, icon, title, subtitle, t);
        ui.spacing_mut().item_spacing.y = 6.0;
        for row in rows {
            Frame::new()
                .fill(t.panel_bg)
                .corner_radius(CornerRadius::same(6))
                .inner_margin(Margin::symmetric(9, 7))
                .stroke(Stroke::new(1.0, t.border))
                .show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.horizontal_wrapped(|ui| {
                        ui.spacing_mut().item_spacing = egui::vec2(6.0, 2.0);
                        ui.label(RichText::new(row.name).size(11.8).strong().color(t.text));
                        Frame::new()
                            .fill(t.accent_soft)
                            .corner_radius(CornerRadius::same(4))
                            .inner_margin(Margin::symmetric(5, 1))
                            .show(ui, |ui| {
                                ui.label(RichText::new(row.license).size(10.0).color(t.accent));
                            });
                    });
                    ui.add_space(2.0);
                    ui.add(
                        egui::Label::new(RichText::new(row.summary).size(10.8).color(t.text_muted))
                            .wrap(),
                    );
                });
        }
    });
}

fn draw_notice_block(ui: &mut egui::Ui, heading: &str, body: &str, t: &Tokens) {
    ui.label(RichText::new(heading).size(11.5).strong().color(t.text));
    ui.add_space(4.0);
    Frame::new()
        .fill(t.panel_bg)
        .corner_radius(CornerRadius::same(6))
        .inner_margin(Margin::same(8))
        .stroke(Stroke::new(1.0, t.border))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.add(
                egui::Label::new(
                    RichText::new(body.trim())
                        .size(10.2)
                        .monospace()
                        .color(t.text_muted),
                )
                .wrap(),
            );
        });
}

/// Renders the About & Third-Party Licenses modal body. Returns `true` if the dialog should close.
pub(crate) fn render_body(_app: &mut PaperCraftApp, ui: &mut egui::Ui, t: &Tokens) -> bool {
    let version = crate::display_version_label();
    ui.spacing_mut().item_spacing.y = 10.0;

    card_frame(t).show(ui, |ui| {
        ui.set_width(ui.available_width());
        section_card_header(
            ui,
            Icon::Notebook,
            "PaperCraft",
            "Copyright (c) 2026 Alyx Labs and the PaperCraft contributors.",
            t,
        );
        ui.add(
            egui::Label::new(
                RichText::new(format!(
                    "{version} · Original source code is dual-licensed under the MIT License or Apache License, Version 2.0. Brand names, domains, and official artwork remain proprietary trademarks of Alyx Labs (LICENSE-brand.txt)."
                ))
                .size(11.2)
                .color(t.text_muted),
            )
            .wrap(),
        );
    });

    draw_credit_group(
        ui,
        Icon::Equation,
        "Math, LaTeX & Chemistry Rendering",
        "Pure-Rust formula parsing, layout, chemistry notation, and embedded math typography.",
        MATH_CREDITS,
        t,
    );

    draw_credit_group(
        ui,
        Icon::Palette,
        "Typography, Icons & Document Rendering",
        "Bundled typefaces, vector icons, PDF parser, SVG engine, and image codecs.",
        GRAPHICS_FONT_CREDITS,
        t,
    );

    draw_credit_group(
        ui,
        Icon::Package,
        "UI Shell, Storage, Sync & Cryptography",
        "Core Rust crates compiled into Desktop, WebAssembly, Android, and Server targets.",
        RUNTIME_CREDITS,
        t,
    );

    let full_id = ui.make_persistent_id("papercraft_licenses_modal_full_notices");
    let mut show_full = ui
        .ctx()
        .data(|d| d.get_temp::<bool>(full_id))
        .unwrap_or(false);
    card_frame(t).show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = egui::vec2(8.0, 4.0);
            ui.label(
                RichText::new("Full Redistribution & Font License Texts")
                    .size(12.2)
                    .strong()
                    .color(t.text),
            );
            let lbl = if show_full {
                "Hide full notices"
            } else {
                "Show full notices"
            };
            if compact_icon_button(ui, Icon::Paper, Some(lbl), show_full, true, t).clicked() {
                show_full = !show_full;
                ui.ctx().data_mut(|d| d.insert_temp(full_id, show_full));
            }
        });
        ui.add_space(4.0);
        ui.add(
            egui::Label::new(
                RichText::new(
                    "Includes the bundled NOTICE file, SIL Open Font License 1.1 (KaTeX & Bricolage Grotesque), and Lucide/Feather notices. Complete Cargo.lock inventory lives in THIRD-PARTY-LICENSES.md.",
                )
                .size(10.8)
                .color(t.text_muted),
            )
            .wrap(),
        );
        if show_full {
            ui.add_space(8.0);
            draw_notice_block(ui, "NOTICE (Bundled Third-Party Notices)", REPO_NOTICE, t);
            ui.add_space(8.0);
            draw_notice_block(
                ui,
                "SIL Open Font License 1.1 (KaTeX Fonts & Bricolage Grotesque)",
                OFL_1_1_TEXT,
                t,
            );
            ui.add_space(8.0);
            draw_notice_block(ui, "Lucide & Feather Icon Licenses", LUCIDE_LICENSE_TEXT, t);
        }
    });

    false
}

/// Renders the About & Third-Party Licenses modal footer (`Close`). Returns `true` when closed.
pub(crate) fn render_footer(_app: &mut PaperCraftApp, ui: &mut egui::Ui, t: &Tokens) -> bool {
    let mut should_close = false;
    let avail_w = ui.available_width();
    ui.horizontal(|ui| {
        if avail_w >= 300.0 {
            ui.label(
                RichText::new("See THIRD-PARTY-LICENSES.md for full Cargo.lock details")
                    .size(11.0)
                    .color(t.text_muted),
            );
        }
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if secondary_action_button(ui, "Close", true, t).clicked() {
                should_close = true;
            }
        });
    });
    should_close
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::*;
    use crate::modal::{self, ActiveModal};
    use crate::{AppScreen, SettingsTab, motion};
    use egui::{RawInput, Shape, Vec2};

    fn collect_texts(shapes: &[egui::epaint::ClippedShape]) -> Vec<String> {
        fn visit(shape: &Shape, texts: &mut Vec<String>) {
            match shape {
                Shape::Text(text) => texts.push(text.galley.text().to_string()),
                Shape::Vec(items) => {
                    for item in items {
                        visit(item, texts);
                    }
                }
                _ => {}
            }
        }
        let mut texts = Vec::new();
        for clipped in shapes {
            visit(&clipped.shape, &mut texts);
        }
        texts
    }

    #[test]
    fn system_settings_opens_about_licenses_modal_with_math_and_font_credits() {
        let ctx = egui::Context::default();
        let mut app = PaperCraftApp::default();
        app.view.active_modal = None;
        app.view.screen = AppScreen::Editor;
        app.view.motion.screen = motion::ScreenTransition::new(AppScreen::Editor);
        app.view.inspector_open = true;
        app.view.settings_tab = SettingsTab::System;

        let mut time = 0.1_f64;
        let run = |ctx: &egui::Context, app: &mut PaperCraftApp, t: f64| {
            let mut out = ctx.run_ui(
                RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        Vec2::new(1280.0, 1200.0),
                    )),
                    time: Some(t),
                    ..Default::default()
                },
                |ui| app.show_ui(ui),
            );
            let shapes = std::mem::take(&mut out.shapes);
            out.drop_without_applying_deltas();
            shapes
        };

        let mut texts = Vec::new();
        for _ in 0..6 {
            let shapes = run(&ctx, &mut app, time);
            texts = collect_texts(&shapes);
            time += 0.1;
        }
        assert!(
            texts.iter().any(|s| s.contains("About & Open Source")),
            "expected About & Open Source card in System settings: {texts:?}"
        );
        assert!(texts.iter().any(|s| s == "Credits & Licenses"));

        modal::open(&mut app, ActiveModal::AboutLicenses);
        let mut modal_texts = Vec::new();
        for _ in 0..6 {
            let modal_shapes = run(&ctx, &mut app, time);
            modal_texts = collect_texts(&modal_shapes);
            time += 0.1;
        }
        assert!(modal_texts.iter().any(|s| s == "About & Licenses"));
        assert!(modal_texts.iter().any(|s| s.contains("RaTeX")));
        assert!(modal_texts.iter().any(|s| s.contains("KaTeX Fonts")));
        assert!(modal_texts.iter().any(|s| s.contains("mhchem")));
        assert!(modal_texts.iter().any(|s| s.contains("hayro")));
        assert!(REPO_NOTICE.contains("KaTeX Fonts"));
        assert!(REPO_NOTICE.contains("mhchem"));
    }
}
