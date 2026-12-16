//! Notebooks Home & Library screen displaying all notebooks with visual covers
//! and live first-page previews. Selecting any notebook opens it in the editor.

use egui::{Color32, CornerRadius, Margin, Rect, RichText, Sense, Stroke, StrokeKind, Vec2, pos2};
use papercraft_doc::{
    Document, LibrarySortBy, LibraryViewMode, MAX_FOLDER_DEPTH, MAX_LIBRARY_FOLDERS,
};
use papercraft_sync::EntitySyncStatus;
use serde_json::json;
use std::sync::Arc;

use crate::PaperCraftApp;
use crate::customization_modals::{paint_hardcover_book_cover, paint_paper_preview_colors};
use crate::icons::{
    Icon, SidebarEdge, SidebarEdgeButtonSpec, SidebarEdgeSize, SwitchLayout, SwitchOption,
    TOOLBAR_CONTROL_HEIGHT, compact_icon_button, icon_button, paint_icon, segmented_switch,
    sidebar_edge_button_sized, toolbar_icon_button,
};
use crate::library_folders::{
    FolderGridSpec, FolderListSpec, FolderNode, LibraryAction, LibraryScope, NotebookDragPayload,
    SIDEBAR_MIN_VIEWPORT, apply_library_action, current_scope, display_folder_path,
    draw_browse_button, draw_scope_breadcrumb, draw_subfolder_list, draw_subfolder_tiles,
    folder_depth, folder_leaf, folder_tree, folder_visual_colors, menu_item,
    move_to_folder_menu_contents, path_within, plural, show_sidebar_panel_in, subfolders_of,
};
use crate::modal::{self, ActiveModal};
use crate::pages_sidebar::paint_thumbnail_strokes_cached;
use crate::theme::Tokens;

const HEADER_ROW_HEIGHT: f32 = TOOLBAR_CONTROL_HEIGHT;
const UTILITY_BAR_ROW_HEIGHT: f32 = 28.0;
const UNIFIED_HEADER_MIN_W: f32 = 820.0;
const UNIFIED_RIGHT_CONTROLS_W: f32 = 504.0;
const BRAND_BADGE_SIZE: f32 = HEADER_ROW_HEIGHT;
const VERTICAL_HOME_HEADER_WIDTH: f32 = 52.0;
const MIN_CARD_WIDTH: f32 = 232.0;
const CARD_HEIGHT: f32 = 272.0;
const CARD_MARGIN: i8 = 12;
const CARD_GAP: f32 = 16.0;
const ROW_GAP: f32 = 16.0;
const MIN_SIDE_PAD: f32 = 24.0;
const SCROLLBAR_RESERVE: f32 = 16.0;
const SEARCH_INPUT_WIDTH: f32 = 220.0;

#[cfg_attr(not(test), allow(dead_code))]
#[derive(Clone, Debug)]
pub(crate) struct HomeMetrics {
    pub(crate) header_rect: Rect,
    pub(crate) sidebar_rect: Option<Rect>,
    pub(crate) drawer_rect: Option<Rect>,
    pub(crate) content_rect: Rect,
    pub(crate) folder_tile_rects: Vec<Rect>,
    pub(crate) card_rects: Vec<Rect>,
    pub(crate) create_card_rect: Option<Rect>,
    pub(crate) first_card_actions_rect: Rect,
}

#[derive(Clone, Copy, Debug)]
struct HomeGridLayout {
    cols: usize,
    card_w: f32,
    content_w: f32,
    side_pad: f32,
}

#[derive(Clone, Copy, Debug)]
enum GridSlot {
    Notebook(usize),
    Trash(usize),
    CreateNew,
}

/// Renders the Notebooks Library home screen.
pub fn show(app: &mut PaperCraftApp, ui: &mut egui::Ui) {
    let _ = show_inner(app, ui);
}

pub(crate) fn show_inner(app: &mut PaperCraftApp, ui: &mut egui::Ui) -> HomeMetrics {
    app.install_rich_fonts_if_needed(ui.ctx());
    crate::touch_drag::handle_frame_start(ui.ctx());
    let t = Tokens::for_prefs(&app.session.prefs);
    let toolbar_pos = app.session.prefs.toolbar_position;
    let inspector_edge = if toolbar_pos == papercraft_doc::ToolbarPosition::Left {
        SidebarEdge::Left
    } else {
        SidebarEdge::Right
    };
    let header_rect = draw_home_header(app, ui, &t);
    let avail_rect = ui.available_rect_before_wrap();
    let home_outer_w = avail_rect.width();
    let home_outer_h = avail_rect.height();
    let show_sidebar = home_outer_w >= SIDEBAR_MIN_VIEWPORT && home_outer_h >= 460.0;
    let sidebar_rect = show_sidebar.then(|| show_sidebar_panel_in(app, ui, &t, home_outer_w));

    let mut folder_tile_rects = Vec::new();
    let mut grid_metrics = (Vec::new(), None, Rect::NOTHING);
    let mut content_rect = Rect::NOTHING;

    egui::CentralPanel::default()
        .frame(egui::Frame::NONE.fill(t.panel_bg))
        .show(ui, |ui| {
            let outer_rect = ui.available_rect_before_wrap();
            app.view.last_home_rect = Some(outer_rect);
            let compact_vertical = outer_rect.height() < 520.0;
            let v_pad = if compact_vertical { 8.0 } else { 20.0 };
            let layout = compute_grid_layout(outer_rect.width());
            let content_left = outer_rect.left() + layout.side_pad;
            let content_right =
                (outer_rect.right() - layout.side_pad).max(content_left + layout.content_w);
            let content_top = outer_rect.top() + v_pad;
            let content_bottom = (outer_rect.bottom() - v_pad).max(content_top + 40.0);
            content_rect = Rect::from_min_max(
                pos2(content_left, content_top),
                pos2(content_right, content_bottom),
            );
            let scope = current_scope(app);
            let scope_key = scope.motion_key();
            let tree = folder_tree(app);
            let searching = !app.view.library_search.trim().is_empty();
            let show_trash = scope == LibraryScope::Trash;
            let (subfolders, folder_parent_path) = if searching {
                (Vec::new(), "")
            } else {
                match scope {
                    LibraryScope::All => (subfolders_of(&tree, ""), ""),
                    LibraryScope::Folder(ref path) => (subfolders_of(&tree, path), path.as_str()),
                    _ => (Vec::new(), ""),
                }
            };
            let can_add_folder_here = tree.len() < MAX_LIBRARY_FOLDERS
                && folder_depth(folder_parent_path) < MAX_FOLDER_DEPTH;
            let show_folders_section = !searching
                && (!subfolders.is_empty()
                    || (matches!(scope, LibraryScope::All | LibraryScope::Folder(_))
                        && can_add_folder_here));
            let matching = if show_trash {
                matching_trash_indices(app)
            } else {
                matching_notebook_indices(app)
            };
            let show_create_card = !searching
                && app.session.notebooks.len() < papercraft_engine::MAX_NOTEBOOKS
                && matches!(
                    scope,
                    LibraryScope::All | LibraryScope::Folder(_) | LibraryScope::Unfiled
                );
            let show_empty = matching.is_empty() && !show_folders_section && !show_create_card;
            let view_key = (
                app.session.prefs.library_view_mode,
                app.session.prefs.library_sort_by,
                app.session.prefs.library_sort_ascending,
                show_empty,
            );
            let dt = ui.ctx().input(|i| i.stable_dt);
            let scope_changed = app
                .view
                .motion
                .home_scope
                .last_key
                .as_deref()
                .is_some_and(|prev| prev != scope_key);
            if app.view.motion.home_scope.advance(scope_key, dt) {
                ui.ctx().request_repaint();
            }
            if scope_changed {
                app.view.motion.home_view.sync(view_key);
            } else if app.view.motion.home_view.advance(view_key, dt) {
                ui.ctx().request_repaint();
            }
            let scope_opacity = app.view.motion.home_scope.opacity();
            let view_opacity = app.view.motion.home_view.opacity();

            let header_info = SectionHeaderInfo {
                scope: &scope,
                tree: &tree,
                subfolder_count: subfolders.len(),
                shown_count: matching.len(),
                searching,
            };

            ui.scope_builder(egui::UiBuilder::new().max_rect(content_rect), |ui| {
                ui.multiply_opacity(scope_opacity);
                let unified_header =
                    show_sidebar && !searching && layout.content_w >= UNIFIED_HEADER_MIN_W;
                let draw_top_chrome = |app: &mut PaperCraftApp, ui: &mut egui::Ui| {
                    ui.allocate_ui_with_layout(
                        Vec2::new(layout.content_w, 0.0),
                        egui::Layout::top_down(egui::Align::Min),
                        |ui| {
                            if let Some(err_msg) = app.view.pdf_import_error.clone() {
                                draw_home_pdf_error_alert(app, ui, &err_msg, &t);
                                ui.add_space(10.0);
                            }
                            draw_library_section_header(
                                app,
                                ui,
                                &header_info,
                                unified_header,
                                !compact_vertical,
                                &t,
                            );
                            if !unified_header && (!show_trash || !show_sidebar || searching) {
                                ui.add_space(if compact_vertical { 6.0 } else { 8.0 });
                                draw_library_utility_bar(
                                    app,
                                    ui,
                                    show_sidebar,
                                    show_trash,
                                    searching,
                                    &t,
                                );
                            }
                        },
                    );
                };

                if !compact_vertical {
                    draw_top_chrome(app, ui);
                    ui.add_space(14.0);
                }

                ui.style_mut().spacing.scroll.floating = true;
                egui::ScrollArea::vertical()
                    .id_salt("papercraft_home_library_scroll")
                    .scroll_source(crate::touch_drag::scroll_source(ui, app))
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        if compact_vertical {
                            draw_top_chrome(app, ui);
                            ui.add_space(10.0);
                        }
                        ui.multiply_opacity(view_opacity);
                        if show_empty {
                            ui.set_width(layout.content_w);
                            if show_trash {
                                draw_empty_trash_state(ui, searching, &t);
                            } else if searching {
                                draw_empty_search_state(app, ui, &scope, &t);
                            } else {
                                draw_empty_scope_state(ui, &scope, &t);
                            }
                            return;
                        }

                        if show_folders_section {
                            draw_folders_section_heading(ui, &t);
                            ui.add_space(10.0);
                            folder_tile_rects =
                                if app.session.prefs.library_view_mode == LibraryViewMode::List {
                                    draw_subfolder_list(
                                        app,
                                        ui,
                                        &FolderListSpec {
                                            nodes: &subfolders,
                                            parent_path: folder_parent_path,
                                            show_new_folder_row: can_add_folder_here,
                                            list_w: layout.content_w,
                                        },
                                        &t,
                                    )
                                } else {
                                    draw_subfolder_tiles(
                                        app,
                                        ui,
                                        &FolderGridSpec {
                                            nodes: &subfolders,
                                            parent_path: folder_parent_path,
                                            show_new_folder_card: can_add_folder_here,
                                            cols: layout.cols,
                                            tile_w: layout.card_w,
                                            gap: CARD_GAP,
                                        },
                                        &t,
                                    )
                                };
                            if !matching.is_empty() || show_create_card {
                                ui.add_space(22.0);
                                draw_notebooks_section_heading(ui, layout.content_w, &t);
                                ui.add_space(14.0);
                            }
                        }

                        let mut slots: Vec<GridSlot> = if show_trash {
                            matching.into_iter().map(GridSlot::Trash).collect()
                        } else {
                            matching.into_iter().map(GridSlot::Notebook).collect()
                        };
                        if show_create_card {
                            slots.push(GridSlot::CreateNew);
                        }

                        grid_metrics = if !show_trash
                            && app.session.prefs.library_view_mode == LibraryViewMode::List
                        {
                            draw_notebook_list(app, ui, &slots, &tree, layout.content_w, &t)
                        } else {
                            draw_notebook_grid(
                                app,
                                ui,
                                &slots,
                                &tree,
                                layout.cols,
                                layout.card_w,
                                &t,
                            )
                        };
                        ui.add_space(12.0);
                    });
            });
        });

    let drawer_rect =
        crate::inspector::show_home_overlay_on_edge(app, ui, inspector_edge, avail_rect);
    shrink_home_rect_for_overlay_drawer(&mut app.view.last_home_rect, drawer_rect, inspector_edge);

    if let Some(payload) = egui::DragAndDrop::payload::<NotebookDragPayload>(ui.ctx())
        && let Some(doc) = app.session.notebooks.get(payload.index)
    {
        crate::library_folders::paint_drag_ghost(ui.ctx(), &doc.title, &t);
    }
    crate::touch_drag::cleanup_if_idle(ui.ctx(), app.view.active_modal.is_some());

    HomeMetrics {
        header_rect,
        sidebar_rect,
        drawer_rect,
        content_rect,
        folder_tile_rects,
        card_rects: grid_metrics.0,
        create_card_rect: grid_metrics.1,
        first_card_actions_rect: grid_metrics.2,
    }
}

fn shrink_home_rect_for_overlay_drawer(
    last_home_rect: &mut Option<Rect>,
    drawer_rect: Option<Rect>,
    inspector_edge: SidebarEdge,
) {
    if let Some(dr) = drawer_rect
        && let Some(home_rect) = last_home_rect.as_mut()
    {
        match inspector_edge {
            SidebarEdge::Right => {
                home_rect.max.x = home_rect.max.x.min(dr.left()).max(home_rect.min.x);
            }
            SidebarEdge::Left => {
                home_rect.min.x = home_rect.min.x.max(dr.right()).min(home_rect.max.x);
            }
        }
    }
}

fn compute_grid_layout(avail_w: f32) -> HomeGridLayout {
    let avail_w = if avail_w.is_finite() {
        avail_w.max(0.0)
    } else {
        0.0
    };
    let min_pad = if avail_w < 460.0 { 12.0 } else { MIN_SIDE_PAD };
    let max_inner = (avail_w - min_pad * 2.0).max(1.0);
    let budget = if avail_w < 260.0 {
        max_inner
    } else {
        (avail_w - min_pad * 2.0 - SCROLLBAR_RESERVE).clamp(180.0, max_inner)
    };
    let cols = ((budget + CARD_GAP) / (MIN_CARD_WIDTH + CARD_GAP))
        .floor()
        .max(1.0) as usize;
    let total_gaps = cols.saturating_sub(1) as f32 * CARD_GAP;
    let card_w = ((budget - total_gaps) / cols as f32).max(1.0);
    let grid_w = cols as f32 * card_w + total_gaps;
    let content_w = budget.max(grid_w).min(avail_w.max(1.0));
    let raw_pad = ((avail_w - (content_w + SCROLLBAR_RESERVE)) * 0.5).max(min_pad);
    let max_pad = ((avail_w - content_w) * 0.5).max(0.0);
    let side_pad = raw_pad.min(max_pad);
    HomeGridLayout {
        cols,
        card_w,
        content_w,
        side_pad,
    }
}

fn draw_notebook_grid(
    app: &mut PaperCraftApp,
    ui: &mut egui::Ui,
    slots: &[GridSlot],
    folder_tree: &[FolderNode],
    cols: usize,
    card_w: f32,
    t: &Tokens,
) -> (Vec<Rect>, Option<Rect>, Rect) {
    let mut card_rects = Vec::new();
    let mut create_card_rect = None;
    let mut first_actions_rect = Rect::NOTHING;
    let cols = cols.max(1);
    let grid_w = cols as f32 * card_w + cols.saturating_sub(1) as f32 * CARD_GAP;

    ui.spacing_mut().item_spacing = Vec2::new(CARD_GAP, ROW_GAP);
    for row in slots.chunks(cols) {
        let (row_rect, _) = ui.allocate_exact_size(Vec2::new(grid_w, CARD_HEIGHT), Sense::hover());
        for (col_idx, &slot) in row.iter().enumerate() {
            let cell_min = pos2(
                row_rect.left() + col_idx as f32 * (card_w + CARD_GAP),
                row_rect.top(),
            );
            let cell_rect = Rect::from_min_size(cell_min, Vec2::new(card_w, CARD_HEIGHT));
            let mut cell_ui = ui.new_child(
                egui::UiBuilder::new()
                    .max_rect(cell_rect)
                    .layout(egui::Layout::top_down(egui::Align::Min)),
            );
            match slot {
                GridSlot::Notebook(idx) => {
                    let (card_rect, actions_rect) =
                        draw_notebook_card(app, &mut cell_ui, idx, card_w, folder_tree, t);
                    if first_actions_rect == Rect::NOTHING {
                        first_actions_rect = actions_rect;
                    }
                    card_rects.push(card_rect);
                }
                GridSlot::Trash(idx) => {
                    card_rects.push(draw_trash_card(app, &mut cell_ui, idx, card_w, t));
                }
                GridSlot::CreateNew => {
                    create_card_rect =
                        Some(draw_create_notebook_card(app, &mut cell_ui, card_w, t));
                }
            }
        }
    }
    (card_rects, create_card_rect, first_actions_rect)
}

#[derive(Clone)]
enum CachedBrandLogo {
    Ready(egui::TextureHandle),
    Failed,
}

#[derive(Clone, Default)]
struct BrandLogoCache {
    target_px: [u32; 2],
    state: Option<CachedBrandLogo>,
}

fn resize_rgba_lanczos3_premultiplied(
    mut decoded: image::RgbaImage,
    target_w: u32,
    target_h: u32,
) -> egui::ColorImage {
    let src_w = decoded.width();
    let src_h = decoded.height();
    if src_w == 0 || src_h == 0 || (target_w == src_w && target_h == src_h) {
        return egui::ColorImage::from_rgba_unmultiplied(
            [src_w as usize, src_h as usize],
            decoded.as_raw(),
        );
    }
    for px in decoded.pixels_mut() {
        let a = u16::from(px[3]);
        px[0] = ((u16::from(px[0]) * a + 127) / 255) as u8;
        px[1] = ((u16::from(px[1]) * a + 127) / 255) as u8;
        px[2] = ((u16::from(px[2]) * a + 127) / 255) as u8;
    }
    let mut resized = image::imageops::resize(
        &decoded,
        target_w,
        target_h,
        image::imageops::FilterType::Lanczos3,
    );
    for px in resized.pixels_mut() {
        let a = px[3];
        px[0] = px[0].min(a);
        px[1] = px[1].min(a);
        px[2] = px[2].min(a);
    }
    egui::ColorImage::from_rgba_premultiplied(
        [target_w as usize, target_h as usize],
        resized.as_raw(),
    )
}

fn brand_logo_texture_for_px(
    ctx: &egui::Context,
    target_px: [u32; 2],
) -> Option<egui::TextureHandle> {
    let clamped_px = [target_px[0].clamp(1, 128), target_px[1].clamp(1, 128)];
    let cache_id = egui::Id::unique("papercraft-brand-logo-cache");
    if let Some(cached) = ctx.data_mut(|d| {
        let cache = d.get_temp_mut_or_default::<BrandLogoCache>(cache_id);
        (cache.target_px == clamped_px)
            .then(|| cache.state.clone())
            .flatten()
    }) {
        return match cached {
            CachedBrandLogo::Ready(tex) => Some(tex),
            CachedBrandLogo::Failed => None,
        };
    }

    const LOGO_PNG: &[u8] =
        include_bytes!("../../../apps/papercraft/assets/branding/papercraft-128.png");
    let (state, out) = match image::load_from_memory(LOGO_PNG) {
        Ok(img) => {
            let decoded = img.into_rgba8();
            let color_image =
                resize_rgba_lanczos3_premultiplied(decoded, clamped_px[0], clamped_px[1]);
            let tex = ctx.load_texture(
                format!("papercraft-brand-logo-{}x{}", clamped_px[0], clamped_px[1]),
                color_image,
                egui::TextureOptions::LINEAR,
            );
            (CachedBrandLogo::Ready(tex.clone()), Some(tex))
        }
        Err(err) => {
            log::warn!("Could not decode embedded PaperCraft logo PNG: {err}");
            (CachedBrandLogo::Failed, None)
        }
    };

    ctx.data_mut(|d| {
        let cache = d.get_temp_mut_or_default::<BrandLogoCache>(cache_id);
        *cache = BrandLogoCache {
            target_px: clamped_px,
            state: Some(state),
        };
    });
    out
}

#[cfg(test)]
fn brand_logo_texture(ctx: &egui::Context) -> Option<egui::TextureHandle> {
    let placement = crate::icons::snap_icon_rect_to_pixels(
        Rect::from_min_size(egui::Pos2::ZERO, Vec2::splat(BRAND_BADGE_SIZE)),
        ctx.pixels_per_point(),
    )?;
    brand_logo_texture_for_px(ctx, placement.raster_px)
}

fn draw_home_brand_badge(ui: &mut egui::Ui, t: &Tokens) -> egui::Response {
    let (badge_rect, resp) = ui.allocate_exact_size(Vec2::splat(BRAND_BADGE_SIZE), Sense::hover());
    let ppp = ui.painter().pixels_per_point();
    if let Some(placement) = crate::icons::snap_icon_rect_to_pixels(badge_rect, ppp)
        && let Some(logo_tex) = brand_logo_texture_for_px(ui.ctx(), placement.raster_px)
    {
        ui.painter().image(
            logo_tex.id(),
            placement.paint_rect,
            Rect::from_min_max(egui::Pos2::ZERO, pos2(1.0, 1.0)),
            Color32::WHITE,
        );
    } else {
        ui.painter()
            .rect_filled(badge_rect, CornerRadius::same(9), t.header_active_bg);
        paint_icon(
            ui.painter(),
            badge_rect.shrink(8.0),
            Icon::Library,
            t.header_active_fg,
        );
    }
    resp
}

fn draw_home_brand(
    ui: &mut egui::Ui,
    show_subtitle: bool,
    show_stage: bool,
    compact_stage: bool,
    t: &Tokens,
) {
    let _ = draw_home_brand_badge(ui, t);

    ui.add_space(2.0);
    ui.add(egui::Label::new(crate::theme::brand_wordmark_job(16.5, t)).selectable(false));
    let raw_ver = env!("CARGO_PKG_VERSION");
    if show_stage
        && let Some(stage_label) = papercraft_doc::header_stage_badge_label(raw_ver, compact_stage)
    {
        ui.add(egui::Label::new(crate::theme::brand_stage_job(stage_label, t)).selectable(false))
            .on_hover_text(papercraft_doc::header_stage_badge_tooltip(raw_ver));
    }
    if show_subtitle {
        let (sep_rect, _) =
            ui.allocate_exact_size(Vec2::new(7.0, HEADER_ROW_HEIGHT), Sense::hover());
        if ui.is_rect_visible(sep_rect) {
            let x = sep_rect.center().x;
            ui.painter().line_segment(
                [
                    pos2(x, sep_rect.top() + 8.0),
                    pos2(x, sep_rect.bottom() - 8.0),
                ],
                Stroke::new(1.0, crate::theme::header_hairline(t)),
            );
        }
        ui.label(
            RichText::new("Notebooks Library")
                .size(12.5)
                .color(t.header_fg_muted),
        );
    }
}

fn draw_home_profile_button(app: &mut PaperCraftApp, ui: &mut egui::Ui, t: &Tokens) {
    draw_home_profile_button_for_edge(app, ui, SidebarEdge::Right, SidebarEdgeSize::Toolbar, t);
}

fn draw_home_profile_button_for_edge(
    app: &mut PaperCraftApp,
    ui: &mut egui::Ui,
    edge: SidebarEdge,
    size: SidebarEdgeSize,
    t: &Tokens,
) {
    let summary = app.session.sync_status_summary();
    let cloud_pending = app.session.cloud_pending_changes_count();
    let (state_label, _) = crate::account_modal::status_badge_style(summary.connection, t);
    let dot_color = if summary.viewing_cloud {
        crate::account_modal::header_status_dot_color(summary.connection, t)
    } else if !t.is_dark {
        if app.view.inspector_open {
            t.header_active_fg
        } else {
            t.header_fg
        }
    } else {
        t.accent
    };
    let tip = if summary.viewing_cloud {
        let handle = summary
            .username
            .as_deref()
            .map_or_else(String::new, |u| format!(" · @{u}"));
        format!(
            "Profile & Settings: {}{handle}\nStatus: {} ({cloud_pending} pending)\nClick to open Profile, sync, studio appearance, and system settings.",
            summary.workspace_badge_text(),
            state_label,
        )
    } else {
        let prof = summary
            .active_local_profile_name
            .as_deref()
            .unwrap_or("Local");
        format!(
            "Profile & Settings: Local ({prof})\nClick to open Profile, sync, studio appearance, and system settings."
        )
    };
    let resp = sidebar_edge_button_sized(
        ui,
        SidebarEdgeButtonSpec {
            edge,
            icon: Icon::Account,
            label: "",
            max_width: None,
            open: app.view.inspector_open,
            enabled: true,
        },
        size,
        t,
    );
    if ui.is_rect_visible(resp.rect) {
        let ring_bg = if app.view.inspector_open {
            t.header_active_bg
        } else if resp.hovered() {
            t.header_control_hover
        } else {
            t.header_bg
        };
        let dot_x = match edge {
            SidebarEdge::Right => resp.rect.right() - 8.5,
            SidebarEdge::Left => resp.rect.left() + 23.5,
        };
        let dot_c = pos2(dot_x, resp.rect.bottom() - 7.5);
        ui.painter().circle_filled(dot_c, 4.2, ring_bg);
        ui.painter().circle_filled(dot_c, 3.0, dot_color);
    }
    if resp.on_hover_text(tip).clicked() {
        if app.view.inspector_open {
            app.view.inspector_open = false;
        } else {
            crate::open_profile_drawer(app);
        }
    }
}

fn draw_home_package_button(app: &mut PaperCraftApp, ui: &mut egui::Ui, t: &Tokens) {
    draw_home_package_button_with_align(app, ui, None, t);
}

pub(crate) fn clamped_home_popup_width(
    app: &PaperCraftApp,
    ctx: &egui::Context,
    desired_w: f32,
    subtract_vertical_rail: bool,
) -> f32 {
    let mut max_w = (crate::safe_viewport_rect(app, ctx).width() - 16.0).max(140.0);
    if subtract_vertical_rail {
        max_w =
            (max_w - crate::tab_strip::TAB_STRIP_VERTICAL_WIDTH - VERTICAL_HOME_HEADER_WIDTH - 8.0)
                .max(140.0);
    }
    desired_w.min(max_w)
}

fn draw_home_package_button_with_align(
    app: &mut PaperCraftApp,
    ui: &mut egui::Ui,
    align: Option<egui::RectAlign>,
    t: &Tokens,
) {
    let pkg_resp = toolbar_icon_button(ui, Icon::Library, None, false, true, t).on_hover_text(
        "Package Backup — export or import a complete backup (.pcraftpkg) with all saves and notebooks",
    );
    let mut export_pkg = false;
    let mut import_pkg = false;
    let menu_w = clamped_home_popup_width(app, ui.ctx(), 270.0, align.is_some());
    let mut popup = egui::Popup::menu(&pkg_resp).width(menu_w);
    if let Some(align) = align {
        popup = popup.align(align).gap(6.0);
    }
    popup.show(|ui| {
        if menu_item(
            ui,
            Icon::Export,
            "Export Complete Package (.pcraftpkg)...",
            true,
            false,
            t,
        )
        .clicked()
        {
            export_pkg = true;
        }
        if menu_item(
            ui,
            Icon::FolderOpen,
            "Import Complete Package (.pcraftpkg)...",
            true,
            false,
            t,
        )
        .clicked()
        {
            import_pkg = true;
        }
    });
    if export_pkg {
        let _ = app.trigger_export_package_dialog();
    } else if import_pkg {
        let _ = app.trigger_import_package_dialog();
    }
}

fn draw_home_open_pcraft_button(app: &mut PaperCraftApp, ui: &mut egui::Ui, t: &Tokens) {
    if toolbar_icon_button(ui, Icon::FolderOpen, None, false, true, t)
        .on_hover_text("Open a notebook or a zipped notebook folder (Ctrl+O)")
        .clicked()
    {
        app.trigger_open_notebook_dialog();
    }
}

fn home_rail_hairline_divider(ui: &mut egui::Ui, t: &Tokens) {
    let (rect, _) = ui.allocate_exact_size(Vec2::new(24.0, 8.0), Sense::hover());
    if ui.is_rect_visible(rect) {
        let y = rect.center().y;
        ui.painter().line_segment(
            [pos2(rect.left(), y), pos2(rect.right(), y)],
            Stroke::new(1.0, crate::theme::header_hairline(t)),
        );
    }
}

fn draw_home_vertical_search_button(
    app: &mut PaperCraftApp,
    ui: &mut egui::Ui,
    edge: SidebarEdge,
    t: &Tokens,
) {
    let popup_id = ui.make_persistent_id("papercraft_home_search_popup");
    let was_open = egui::Popup::is_id_open(ui.ctx(), popup_id);
    let searching = !app.view.library_search.trim().is_empty();
    let tip = if searching {
        format!(
            "Search notebooks — filtering by \"{}\"\nClick to edit or clear.",
            app.view.library_search.trim()
        )
    } else if app.view.library_show_trash {
        "Search Trash...".to_string()
    } else {
        "Search notebooks...".to_string()
    };
    let search_resp = toolbar_icon_button(ui, Icon::Search, None, was_open || searching, true, t)
        .on_hover_text(tip);
    let just_opened = !was_open && search_resp.clicked();
    let align = if edge == SidebarEdge::Left {
        egui::RectAlign::RIGHT_START
    } else {
        egui::RectAlign::LEFT_START
    };
    let popup_frame = egui::Frame::popup(ui.style())
        .fill(t.header_bg)
        .stroke(Stroke::new(1.0, t.header_border))
        .corner_radius(CornerRadius::same(12))
        .inner_margin(Margin::same(8));
    let popup_w = clamped_home_popup_width(app, ui.ctx(), SEARCH_INPUT_WIDTH, true);
    egui::Popup::from_toggle_button_response(&search_resp)
        .id(popup_id)
        .align(align)
        .gap(8.0)
        .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside)
        .frame(popup_frame)
        .width(popup_w)
        .show(|ui| {
            draw_search_input_inner(app, ui, t, just_opened, true);
            if ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                egui::Popup::close_id(ui.ctx(), popup_id);
            }
        });
}

fn draw_home_header_horizontal(app: &mut PaperCraftApp, ui: &mut egui::Ui, t: &Tokens) {
    crate::toolbar::attach_toolbar_position_menu(app, ui, t);
    let avail_w = ui.available_width();
    if avail_w >= 760.0 {
        ui.horizontal(|ui| {
            ui.set_height(HEADER_ROW_HEIGHT);
            ui.spacing_mut().item_spacing = Vec2::new(6.0, 6.0);
            draw_home_brand(ui, avail_w >= 920.0, avail_w >= 320.0, false, t);

            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.set_height(HEADER_ROW_HEIGHT);
                ui.spacing_mut().item_spacing.x = 6.0;

                draw_home_profile_button(app, ui, t);
                crate::profile_drawer::draw_header_sync_button(app, ui, t);
                draw_home_package_button(app, ui, t);
                draw_home_open_pcraft_button(app, ui, t);
                draw_search_input(app, ui, t);
            });
        });
    } else {
        ui.horizontal(|ui| {
            ui.set_height(HEADER_ROW_HEIGHT);
            ui.spacing_mut().item_spacing = Vec2::new(6.0, 6.0);
            draw_home_brand(ui, false, avail_w >= 320.0, avail_w < 430.0, t);
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.set_height(HEADER_ROW_HEIGHT);
                ui.spacing_mut().item_spacing.x = 6.0;
                draw_home_profile_button(app, ui, t);
                crate::profile_drawer::draw_header_sync_button(app, ui, t);
            });
        });
        ui.add_space(6.0);
        egui::Frame::NONE
            .inner_margin(Margin {
                left: 0,
                right: 12,
                top: 0,
                bottom: 0,
            })
            .show(ui, |ui| {
                let row2_w = ui.available_width();
                if row2_w >= 120.0 + HEADER_ROW_HEIGHT * 2.0 + 12.0 {
                    ui.horizontal(|ui| {
                        ui.set_height(HEADER_ROW_HEIGHT);
                        ui.spacing_mut().item_spacing.x = 6.0;
                        let search_w = (row2_w - HEADER_ROW_HEIGHT * 2.0 - 12.0).max(120.0);
                        ui.allocate_ui_with_layout(
                            Vec2::new(search_w, HEADER_ROW_HEIGHT),
                            egui::Layout::left_to_right(egui::Align::Center),
                            |ui| {
                                draw_search_input_inner(app, ui, t, false, true);
                            },
                        );
                        draw_home_open_pcraft_button(app, ui, t);
                        draw_home_package_button(app, ui, t);
                    });
                } else {
                    crate::theme::studio_wrapped_row(
                        ui,
                        Vec2::new(6.0, 6.0),
                        HEADER_ROW_HEIGHT,
                        |ui| {
                            draw_search_input_inner(app, ui, t, false, true);
                            draw_home_open_pcraft_button(app, ui, t);
                            draw_home_package_button(app, ui, t);
                        },
                    );
                }
            });
    }
}

fn draw_home_header_vertical(
    app: &mut PaperCraftApp,
    ui: &mut egui::Ui,
    edge: SidebarEdge,
    t: &Tokens,
) {
    crate::toolbar::attach_toolbar_position_menu(app, ui, t);
    let rail_rect = ui.available_rect_before_wrap();
    let content_w = rail_rect.width().max(VERTICAL_HOME_HEADER_WIDTH - 2.0);
    ui.spacing_mut().item_spacing = Vec2::ZERO;

    let draw_contents = |app: &mut PaperCraftApp, ui: &mut egui::Ui, compact_v: bool| {
        ui.vertical_centered(|ui| {
            ui.set_width(content_w);
            ui.spacing_mut().item_spacing = Vec2::splat(2.0);
            let raw_ver = env!("CARGO_PKG_VERSION");
            let badge_tip = match (
                papercraft_doc::is_dev_prerelease(raw_ver),
                papercraft_doc::release_stage(raw_ver),
            ) {
                (true, _) => "PaperCraft (Dev Preview) — Notebooks Library",
                (false, papercraft_doc::ReleaseStage::Alpha) => {
                    "PaperCraft (Alpha) — Notebooks Library"
                }
                (false, papercraft_doc::ReleaseStage::Beta) => {
                    "PaperCraft (Beta) — Notebooks Library"
                }
                (false, papercraft_doc::ReleaseStage::Stable) => "PaperCraft — Notebooks Library",
            };
            draw_home_brand_badge(ui, t).on_hover_text(badge_tip);
            if !compact_v
                && let Some(stage_label) = papercraft_doc::header_stage_badge_label(raw_ver, true)
            {
                ui.add(
                    egui::Label::new(
                        RichText::new(stage_label)
                            .size(8.5)
                            .strong()
                            .color(t.header_fg_muted),
                    )
                    .selectable(false),
                )
                .on_hover_text(papercraft_doc::header_stage_badge_tooltip(raw_ver));
            }
            ui.add_space(4.0);
            home_rail_hairline_divider(ui, t);
        });
        ui.add_space(4.0);

        ui.vertical_centered(|ui| {
            ui.set_width(content_w);
            ui.spacing_mut().item_spacing = Vec2::splat(4.0);
            draw_home_vertical_search_button(app, ui, edge, t);
            draw_home_open_pcraft_button(app, ui, t);
            let menu_align = if edge == SidebarEdge::Left {
                egui::RectAlign::RIGHT_START
            } else {
                egui::RectAlign::LEFT_START
            };
            draw_home_package_button_with_align(app, ui, Some(menu_align), t);
        });

        let bottom_h = 8.0 + 4.0 + HEADER_ROW_HEIGHT + 6.0 + HEADER_ROW_HEIGHT;
        let rem_h = if compact_v {
            6.0
        } else {
            (rail_rect.bottom() - bottom_h - ui.cursor().top()).max(6.0)
        };
        ui.add_space(rem_h);

        ui.vertical_centered(|ui| {
            ui.set_width(content_w);
            ui.spacing_mut().item_spacing = Vec2::splat(4.0);
            home_rail_hairline_divider(ui, t);
            crate::profile_drawer::draw_header_sync_button(app, ui, t);
        });
        ui.add_space(6.0);
        ui.horizontal(|ui| {
            ui.set_width(content_w);
            ui.set_height(HEADER_ROW_HEIGHT);
            ui.spacing_mut().item_spacing.x = 0.0;
            if edge == SidebarEdge::Right {
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    draw_home_profile_button_for_edge(
                        app,
                        ui,
                        edge,
                        SidebarEdgeSize::ToolbarCompact,
                        t,
                    );
                });
            } else {
                draw_home_profile_button_for_edge(
                    app,
                    ui,
                    edge,
                    SidebarEdgeSize::ToolbarCompact,
                    t,
                );
            }
        });
    };

    if rail_rect.height() < 300.0 {
        ui.style_mut().spacing.scroll.floating = true;
        egui::ScrollArea::vertical()
            .id_salt("papercraft_home_vheader_scroll")
            .max_height(rail_rect.height().max(48.0))
            .auto_shrink([false, false])
            .show(ui, |ui| draw_contents(app, ui, true));
    } else {
        draw_contents(app, ui, false);
    }
}

fn draw_home_header(app: &mut PaperCraftApp, ui: &mut egui::Ui, t: &Tokens) -> Rect {
    let pos = app.session.prefs.toolbar_position;
    let horiz_frame = egui::Frame::new().fill(t.header_bg).inner_margin(Margin {
        left: 12,
        right: 0,
        top: 5,
        bottom: 5,
    });
    let vert_frame = egui::Frame::new().fill(t.header_bg).inner_margin(Margin {
        left: 0,
        right: 0,
        top: 8,
        bottom: 8,
    });

    let rect = match pos {
        papercraft_doc::ToolbarPosition::Top => {
            egui::Panel::top("papercraft_home_header")
                .show_separator_line(false)
                .frame(horiz_frame)
                .show(ui, |ui| draw_home_header_horizontal(app, ui, t))
                .response
                .rect
        }
        papercraft_doc::ToolbarPosition::Bottom => {
            egui::Panel::bottom("papercraft_home_header_bottom")
                .show_separator_line(false)
                .frame(horiz_frame)
                .show(ui, |ui| draw_home_header_horizontal(app, ui, t))
                .response
                .rect
        }
        papercraft_doc::ToolbarPosition::Left => {
            egui::Panel::left("papercraft_home_header_left")
                .resizable(false)
                .show_separator_line(false)
                .exact_size(VERTICAL_HOME_HEADER_WIDTH)
                .frame(vert_frame)
                .show(ui, |ui| {
                    draw_home_header_vertical(app, ui, SidebarEdge::Left, t);
                })
                .response
                .rect
        }
        papercraft_doc::ToolbarPosition::Right => {
            egui::Panel::right("papercraft_home_header_right")
                .resizable(false)
                .show_separator_line(false)
                .exact_size(VERTICAL_HOME_HEADER_WIDTH)
                .frame(vert_frame)
                .show(ui, |ui| {
                    draw_home_header_vertical(app, ui, SidebarEdge::Right, t);
                })
                .response
                .rect
        }
    };
    crate::toolbar::paint_header_outer_edge(ui, rect, pos, t);
    rect
}

fn draw_search_input(app: &mut PaperCraftApp, ui: &mut egui::Ui, t: &Tokens) {
    draw_search_input_inner(app, ui, t, false, false);
}

fn draw_search_input_inner(
    app: &mut PaperCraftApp,
    ui: &mut egui::Ui,
    t: &Tokens,
    focus_now: bool,
    flex_fill: bool,
) {
    let avail_w = ui.available_width();
    let search_w = if avail_w.is_finite() {
        if flex_fill {
            avail_w.max(120.0)
        } else {
            avail_w.clamp(120.0, SEARCH_INPUT_WIDTH)
        }
    } else {
        SEARCH_INPUT_WIDTH
    };
    let (box_rect, box_resp) =
        ui.allocate_exact_size(Vec2::new(search_w, HEADER_ROW_HEIGHT), Sense::hover());

    let edit_id = egui::Id::unique("papercraft_home_search_input");
    if focus_now {
        ui.ctx().memory_mut(|m| m.request_focus(edit_id));
    }
    let has_focus = ui.ctx().memory(|m| m.has_focus(edit_id));
    let focus_t = crate::motion::hover_factor(ui.ctx(), edit_id.with("focus_t"), has_focus);
    let hover_t = crate::motion::hover_factor(
        ui.ctx(),
        edit_id.with("hov_t"),
        box_resp.hovered() && !has_focus,
    );
    let rest_stroke = crate::motion::lerp_color(
        crate::theme::header_hairline(t),
        t.header_fg_muted.gamma_multiply(0.55),
        hover_t,
    );
    let focus_stroke = t.accent;
    let stroke = Stroke::new(
        crate::motion::lerp_f32(1.0, 1.5, focus_t),
        crate::motion::lerp_color(rest_stroke, focus_stroke, focus_t),
    );

    let p = ui.painter();
    p.rect_filled(box_rect, CornerRadius::same(9), t.field_bg);
    p.rect_stroke(box_rect, CornerRadius::same(9), stroke, StrokeKind::Inside);

    let inner_rect = box_rect.shrink2(Vec2::new(10.0, 2.0));
    let mut child = ui.new_child(
        egui::UiBuilder::new()
            .max_rect(inner_rect)
            .layout(egui::Layout::left_to_right(egui::Align::Center)),
    );
    child.spacing_mut().item_spacing.x = 7.0;

    let search_icon_dim = 17.0_f32;
    let (icon_rect, _) = child.allocate_exact_size(Vec2::splat(search_icon_dim), Sense::hover());
    paint_icon(child.painter(), icon_rect, Icon::Search, t.text_muted);

    let clear_slot_w = 18.0_f32;
    let text_w = (inner_rect.width() - search_icon_dim - clear_slot_w - 14.0).max(60.0);
    let search_resp = child.add(
        egui::TextEdit::singleline(&mut app.view.library_search)
            .id(edit_id)
            .desired_width(text_w)
            .frame(egui::Frame::NONE)
            .margin(egui::Margin::ZERO)
            .align(egui::Align2::LEFT_CENTER)
            .hint_text(if app.view.library_show_trash {
                "Search Trash..."
            } else {
                "Search notebooks..."
            }),
    );
    crate::record_text_edit_snapshot(
        child.ctx(),
        &search_resp,
        &app.view.library_search,
        false,
        false,
    );

    if !app.view.library_search.is_empty() {
        let (clear_rect, clear_resp) =
            child.allocate_exact_size(Vec2::splat(clear_slot_w), Sense::click());
        let clear_hover_t = crate::motion::hover_factor(
            child.ctx(),
            clear_resp.id.with("hov"),
            clear_resp.hovered(),
        );
        let clear_color = crate::motion::lerp_color(t.text_muted, t.text, clear_hover_t);
        paint_icon(child.painter(), clear_rect, Icon::Close, clear_color);
        if clear_resp
            .on_hover_cursor(egui::CursorIcon::PointingHand)
            .on_hover_text("Clear search filter")
            .clicked()
        {
            app.view.library_search.clear();
            crate::mark_text_edit_programmatically_mutated(child.ctx());
        }
    }
}

struct SectionHeaderInfo<'a> {
    scope: &'a LibraryScope,
    tree: &'a [FolderNode],
    subfolder_count: usize,
    shown_count: usize,
    searching: bool,
}

fn scope_matches_notebook(doc: &Document, scope: &LibraryScope, searching: bool) -> bool {
    match scope {
        LibraryScope::All => searching || doc.folder_path.is_empty(),
        LibraryScope::Favorites => doc.favorite,
        LibraryScope::Unfiled => doc.folder_path.is_empty(),
        LibraryScope::Trash => false,
        LibraryScope::Folder(path) => {
            if searching {
                path_within(&doc.folder_path, path)
            } else {
                doc.folder_path.eq_ignore_ascii_case(path)
            }
        }
        LibraryScope::Tag(tag) => doc.tags.iter().any(|t| t.eq_ignore_ascii_case(tag)),
    }
}

fn matching_notebook_indices(app: &PaperCraftApp) -> Vec<usize> {
    let query = app.view.library_search.trim().to_ascii_lowercase();
    let searching = !query.is_empty();
    let scope = current_scope(app);

    let mut matched: Vec<usize> = app
        .session
        .notebooks
        .iter()
        .enumerate()
        .filter(|(_, doc)| {
            if !scope_matches_notebook(doc, &scope, searching) {
                return false;
            }
            if !searching {
                return true;
            }
            doc.title.to_ascii_lowercase().contains(&query)
                || doc
                    .cover
                    .display_label()
                    .to_ascii_lowercase()
                    .contains(&query)
                || doc
                    .paper_template
                    .label()
                    .to_ascii_lowercase()
                    .contains(&query)
                || doc
                    .paper_color
                    .label()
                    .to_ascii_lowercase()
                    .contains(&query)
                || doc.folder_path.to_ascii_lowercase().contains(&query)
                || display_folder_path(&doc.folder_path)
                    .to_ascii_lowercase()
                    .contains(&query)
                || doc
                    .tags
                    .iter()
                    .any(|t| t.to_ascii_lowercase().contains(&query))
        })
        .map(|(idx, _)| idx)
        .collect();

    let sort_by = app.session.prefs.library_sort_by;
    let asc = app.session.prefs.library_sort_ascending;
    let notebooks = &app.session.notebooks;
    matched.sort_by(|&a, &b| {
        compare_notebook_sort_order(&notebooks[a], &notebooks[b], a, b, sort_by, asc)
    });
    matched
}

/// Compare two notebooks deterministically for library sorting so instances with
/// different slot orders (e.g. disk mtime vs. server pull order) render the same sequence.
fn compare_notebook_sort_order(
    da: &papercraft_doc::Document,
    db: &papercraft_doc::Document,
    a_idx: usize,
    b_idx: usize,
    sort_by: LibrarySortBy,
    asc: bool,
) -> std::cmp::Ordering {
    let apply_dir = |ord: std::cmp::Ordering| if asc { ord } else { ord.reverse() };
    db.favorite
        .cmp(&da.favorite)
        .then_with(|| {
            let primary = match sort_by {
                LibrarySortBy::ModifiedDate => da.updated_at_ms.cmp(&db.updated_at_ms),
                LibrarySortBy::CreatedDate => da.created_at_ms.cmp(&db.created_at_ms),
                LibrarySortBy::Name => da
                    .title
                    .to_ascii_lowercase()
                    .cmp(&db.title.to_ascii_lowercase()),
            };
            apply_dir(primary)
        })
        .then_with(|| match sort_by {
            LibrarySortBy::ModifiedDate => apply_dir(da.created_at_ms.cmp(&db.created_at_ms)),
            LibrarySortBy::CreatedDate => apply_dir(da.updated_at_ms.cmp(&db.updated_at_ms)),
            LibrarySortBy::Name => da
                .title
                .cmp(&db.title)
                .then_with(|| db.updated_at_ms.cmp(&da.updated_at_ms))
                .then_with(|| db.created_at_ms.cmp(&da.created_at_ms)),
        })
        .then_with(|| {
            da.title
                .to_ascii_lowercase()
                .cmp(&db.title.to_ascii_lowercase())
        })
        .then_with(|| da.title.cmp(&db.title))
        .then_with(|| da.id.cmp(&db.id))
        .then_with(|| a_idx.cmp(&b_idx))
}

fn matching_trash_indices(app: &PaperCraftApp) -> Vec<usize> {
    let query = app.view.library_search.trim().to_ascii_lowercase();
    app.session
        .trashed_notebooks
        .iter()
        .enumerate()
        .filter(|(_, entry)| {
            query.is_empty() || entry.doc.title.to_ascii_lowercase().contains(&query)
        })
        .map(|(idx, _)| idx)
        .collect()
}

fn scope_badge_text(app: &PaperCraftApp, info: &SectionHeaderInfo<'_>) -> String {
    if info.searching {
        return format!("{} matching", info.shown_count);
    }
    match info.scope {
        LibraryScope::All => plural(app.session.notebooks.len(), "notebook", "notebooks"),
        LibraryScope::Favorites => plural(info.shown_count, "favorite", "favorites"),
        LibraryScope::Unfiled => plural(info.shown_count, "unfiled", "unfiled"),
        LibraryScope::Trash => plural(app.session.trashed_notebooks.len(), "in trash", "in trash"),
        LibraryScope::Tag(_) => plural(info.shown_count, "notebook", "notebooks"),
        LibraryScope::Folder(path) => {
            if info.subfolder_count == 0 {
                plural(info.shown_count, "notebook", "notebooks")
            } else if let Some(node) = info
                .tree
                .iter()
                .find(|node| node.path.eq_ignore_ascii_case(path))
            {
                node.summary()
            } else {
                plural(info.shown_count, "notebook", "notebooks")
            }
        }
    }
}

#[derive(Default)]
struct SectionHeaderClicks {
    actions: Vec<LibraryAction>,
    import_pdf: bool,
}

fn draw_import_pdf_header_button(
    ui: &mut egui::Ui,
    can_create: bool,
    t: &Tokens,
    clicks: &mut SectionHeaderClicks,
) {
    let tip = if can_create {
        "Import a PDF file as a new annotated notebook"
    } else {
        "Maximum number of notebooks reached"
    };
    let btn_id = ui.make_persistent_id("home_header_import_pdf_btn");
    if crate::icons::compact_icon_button_rejectable(
        ui,
        Icon::AddPage,
        Some("Import PDF"),
        false,
        can_create,
        crate::icons::RejectClickOptions {
            allow_reject_click: true,
            explicit_id: Some(btn_id),
        },
        t,
    )
    .on_hover_text(tip)
    .clicked()
    {
        if can_create {
            crate::motion::clear_reject_shake(ui.ctx(), btn_id);
            clicks.import_pdf = true;
        } else {
            crate::motion::trigger_reject_shake(ui.ctx(), btn_id);
        }
    }
}

fn draw_header_controls_divider(ui: &mut egui::Ui, t: &Tokens) {
    let (slot, _) = ui.allocate_exact_size(Vec2::new(5.0, UTILITY_BAR_ROW_HEIGHT), Sense::hover());
    if ui.is_rect_visible(slot) {
        let x = slot.center().x.round();
        let half_h = 8.0;
        ui.painter().vline(
            x,
            (slot.center().y - half_h)..=(slot.center().y + half_h),
            Stroke::new(1.0, t.border),
        );
    }
}

#[derive(Clone, Copy)]
struct SectionTitleLayout {
    max_group_w: f32,
    allow_badge_wrap: bool,
}

fn draw_section_header_title(
    ui: &mut egui::Ui,
    scope: &LibraryScope,
    badge_text: &str,
    folder_color: Option<papercraft_color::Color>,
    title_layout: SectionTitleLayout,
    t: &Tokens,
) {
    let vis = folder_visual_colors(folder_color, t);
    let row_h = UTILITY_BAR_ROW_HEIGHT;
    let (icon_box, _) = ui.allocate_exact_size(Vec2::splat(row_h), Sense::hover());
    ui.painter()
        .rect_filled(icon_box, CornerRadius::same(8), vis.soft_fill);
    paint_icon(ui.painter(), icon_box.shrink(6.0), scope.icon(), vis.icon);

    let badge_galley = egui::WidgetText::from(
        RichText::new(badge_text)
            .size(11.0)
            .strong()
            .color(vis.selected_text),
    )
    .into_galley(
        ui,
        Some(egui::TextWrapMode::Extend),
        f32::INFINITY,
        egui::TextStyle::Body,
    );
    let badge_w = (badge_galley.size().x + 18.0).ceil();

    let spacing_x = ui.spacing().item_spacing.x;
    let safe_group_w = if title_layout.max_group_w.is_finite() {
        title_layout.max_group_w
    } else {
        0.0
    };
    let single_line_title_w = (safe_group_w - row_h - badge_w - spacing_x * 2.0).max(56.0);
    let title_max_w = if title_layout.allow_badge_wrap {
        let natural_w = egui::WidgetText::from(
            RichText::new(scope.title())
                .size(20.0)
                .strong()
                .color(t.text),
        )
        .into_galley(
            ui,
            Some(egui::TextWrapMode::Extend),
            f32::INFINITY,
            egui::TextStyle::Body,
        )
        .size()
        .x
        .ceil();
        if row_h + spacing_x + natural_w + spacing_x + badge_w <= safe_group_w {
            single_line_title_w
        } else {
            (safe_group_w - row_h - spacing_x).max(56.0)
        }
    } else {
        single_line_title_w
    };
    let title_galley = egui::WidgetText::from(
        RichText::new(scope.title())
            .size(20.0)
            .strong()
            .color(t.text),
    )
    .into_galley(
        ui,
        Some(egui::TextWrapMode::Truncate),
        title_max_w,
        egui::TextStyle::Body,
    );
    let title_w = title_galley.size().x.min(title_max_w).ceil();
    let (title_rect, _) = ui.allocate_exact_size(Vec2::new(title_w, row_h), Sense::hover());
    if ui.is_rect_visible(title_rect) {
        let title_pos = pos2(
            title_rect.min.x,
            (title_rect.center().y - title_galley.size().y * 0.5).round(),
        );
        ui.painter().galley(title_pos, title_galley, t.text);
    }

    let (badge_slot, _) = ui.allocate_exact_size(Vec2::new(badge_w, row_h), Sense::hover());
    if ui.is_rect_visible(badge_slot) {
        let pill_rect = Rect::from_center_size(badge_slot.center(), Vec2::new(badge_w, 22.0));
        ui.painter()
            .rect_filled(pill_rect, CornerRadius::same(11), vis.soft_fill);
        let text_pos = pos2(
            (pill_rect.center().x - badge_galley.size().x * 0.5).round(),
            (pill_rect.center().y - badge_galley.size().y * 0.5).round(),
        );
        ui.painter()
            .galley(text_pos, badge_galley, vis.selected_text);
    }
}

fn draw_library_section_header(
    app: &mut PaperCraftApp,
    ui: &mut egui::Ui,
    info: &SectionHeaderInfo<'_>,
    unified_controls: bool,
    show_notice: bool,
    t: &Tokens,
) {
    let mut clicks = SectionHeaderClicks::default();
    draw_scope_breadcrumb(ui, info.scope, t, &mut clicks.actions);
    ui.add_space(6.0);
    let scope_color = match info.scope {
        LibraryScope::Folder(path) => app.session.prefs.folder_color(path),
        LibraryScope::Tag(tag) => app.session.prefs.tag_color(tag),
        _ => None,
    };

    let badge_text = scope_badge_text(app, info);
    let show_import_pdf = !matches!(info.scope, LibraryScope::Trash);
    let can_create = app.session.notebooks.len() < papercraft_engine::MAX_NOTEBOOKS;
    let avail_w = ui.available_width();
    let wide_row = avail_w >= 480.0;

    if unified_controls {
        let max_group_w = if show_import_pdf {
            (avail_w - UNIFIED_RIGHT_CONTROLS_W - 16.0).max(160.0)
        } else {
            avail_w
        };
        ui.horizontal(|ui| {
            ui.set_height(UTILITY_BAR_ROW_HEIGHT);
            ui.spacing_mut().item_spacing = Vec2::new(8.0, 4.0);
            draw_section_header_title(
                ui,
                info.scope,
                &badge_text,
                scope_color,
                SectionTitleLayout {
                    max_group_w,
                    allow_badge_wrap: false,
                },
                t,
            );
            if show_import_pdf {
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.spacing_mut().item_spacing.x = 6.0;
                    draw_import_pdf_header_button(ui, can_create, t, &mut clicks);
                    draw_header_controls_divider(ui, t);
                    draw_library_view_controls_rtl(app, ui, false, t);
                });
            }
        });
    } else if wide_row || !show_import_pdf {
        let max_group_w = if show_import_pdf {
            (avail_w - 132.0).max(160.0)
        } else {
            avail_w
        };
        ui.horizontal(|ui| {
            ui.set_height(UTILITY_BAR_ROW_HEIGHT);
            ui.spacing_mut().item_spacing = Vec2::new(8.0, 4.0);
            draw_section_header_title(
                ui,
                info.scope,
                &badge_text,
                scope_color,
                SectionTitleLayout {
                    max_group_w,
                    allow_badge_wrap: false,
                },
                t,
            );
            if show_import_pdf {
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    draw_import_pdf_header_button(ui, can_create, t, &mut clicks);
                });
            }
        });
    } else {
        crate::theme::studio_wrapped_row(ui, Vec2::new(8.0, 4.0), UTILITY_BAR_ROW_HEIGHT, |ui| {
            draw_section_header_title(
                ui,
                info.scope,
                &badge_text,
                scope_color,
                SectionTitleLayout {
                    max_group_w: avail_w,
                    allow_badge_wrap: true,
                },
                t,
            );
        });
        ui.add_space(6.0);
        crate::theme::studio_wrapped_row(ui, Vec2::new(6.0, 4.0), UTILITY_BAR_ROW_HEIGHT, |ui| {
            draw_import_pdf_header_button(ui, can_create, t, &mut clicks);
        });
    }

    if show_notice && let Some(description) = info.scope.description() {
        ui.add_space(6.0);
        ui.add(egui::Label::new(RichText::new(description).size(12.0).color(t.text_muted)).wrap());
    }

    if clicks.import_pdf {
        app.trigger_import_pdf_dialog(crate::PdfImportTarget::NewNotebook);
    }
    for action in clicks.actions {
        apply_library_action(app, action);
    }
}

fn draw_library_utility_bar(
    app: &mut PaperCraftApp,
    ui: &mut egui::Ui,
    show_sidebar: bool,
    show_trash: bool,
    searching: bool,
    t: &Tokens,
) {
    let avail_w = ui.available_width();
    let has_left = !show_sidebar || searching;
    let compact_controls = avail_w < 380.0;
    let draw_left = |app: &mut PaperCraftApp, ui: &mut egui::Ui| {
        ui.spacing_mut().item_spacing.x = 6.0;
        if !show_sidebar {
            draw_browse_button(app, ui, t);
        }
        if searching {
            let query = app.view.library_search.trim();
            let short_query = if avail_w < 440.0 && query.chars().count() > 12 {
                format!("{}…", query.chars().take(12).collect::<String>())
            } else {
                query.to_string()
            };
            if compact_icon_button(
                ui,
                Icon::Close,
                Some(&format!("Clear \"{short_query}\"")),
                false,
                true,
                t,
            )
            .on_hover_text("Clear search text")
            .clicked()
            {
                app.view.library_search.clear();
                crate::mark_text_edit_programmatically_mutated(ui.ctx());
            }
        }
    };

    let est_left_w = if !show_sidebar { 112.0 } else { 0.0 } + if searching { 132.0 } else { 0.0 };
    let est_right_w = if show_trash {
        0.0
    } else if compact_controls {
        296.0
    } else {
        386.0
    };
    let single_row_fits = if has_left {
        avail_w >= est_left_w + est_right_w + 16.0
    } else {
        avail_w >= est_right_w
    };
    if single_row_fits {
        ui.horizontal(|ui| {
            ui.set_height(UTILITY_BAR_ROW_HEIGHT);
            if has_left {
                draw_left(app, ui);
            }
            if !show_trash {
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    draw_library_view_controls_rtl(app, ui, compact_controls, t);
                });
            }
        });
    } else {
        if has_left {
            crate::theme::studio_wrapped_row(
                ui,
                Vec2::new(6.0, 4.0),
                UTILITY_BAR_ROW_HEIGHT,
                |ui| {
                    draw_left(app, ui);
                },
            );
        }
        if !show_trash {
            if has_left {
                ui.add_space(6.0);
            }
            crate::theme::studio_wrapped_row(
                ui,
                Vec2::new(6.0, 4.0),
                UTILITY_BAR_ROW_HEIGHT,
                |ui| {
                    draw_library_view_controls_ltr(app, ui, compact_controls, t);
                },
            );
        }
    }
}

fn draw_library_view_switch(
    app: &mut PaperCraftApp,
    ui: &mut egui::Ui,
    compact_icons: bool,
    t: &Tokens,
) {
    let view_mode = app.session.prefs.library_view_mode;
    let active = match view_mode {
        LibraryViewMode::Grid => 0,
        LibraryViewMode::List => 1,
    };
    let options = [
        SwitchOption::new(
            Some(Icon::GridView),
            (!compact_icons).then_some("Grid"),
            "Switch to visual book grid layout",
            true,
        ),
        SwitchOption::new(
            Some(Icon::ListView),
            (!compact_icons).then_some("List"),
            "Switch to detailed list layout",
            true,
        ),
    ];
    let (clicked, _) = segmented_switch(
        ui,
        "home_library_view_switch",
        &options,
        Some(active),
        SwitchLayout::Compact,
        t,
    );
    if let Some(idx) = clicked {
        let next = if idx == 0 { "grid" } else { "list" };
        let _ = app
            .session
            .execute("library.setViewPrefs", &json!({ "view_mode": next }));
    }
}

fn draw_library_sort_dir_switch(app: &mut PaperCraftApp, ui: &mut egui::Ui, t: &Tokens) {
    let sort_by = app.session.prefs.library_sort_by;
    let asc = app.session.prefs.library_sort_ascending;
    let (labels, active, asc_for_idx) = if sort_by == LibrarySortBy::Name {
        (["A-Z", "Z-A"], usize::from(!asc), [true, false])
    } else {
        (["Newest", "Oldest"], usize::from(asc), [false, true])
    };
    let options = [
        SwitchOption::new(None, Some(labels[0]), "Sort ascending / newest first", true),
        SwitchOption::new(
            None,
            Some(labels[1]),
            "Sort descending / oldest first",
            true,
        ),
    ];
    let (clicked, _) = segmented_switch(
        ui,
        "home_library_sort_dir_switch",
        &options,
        Some(active),
        SwitchLayout::Compact,
        t,
    );
    if let Some(idx) = clicked {
        let next_asc = asc_for_idx[idx];
        if next_asc != asc {
            let _ = app.session.execute(
                "library.setViewPrefs",
                &json!({ "sort_ascending": next_asc }),
            );
        }
    }
}

fn draw_library_sort_combo(
    app: &mut PaperCraftApp,
    ui: &mut egui::Ui,
    compact_width: bool,
    t: &Tokens,
) {
    let sort_by = app.session.prefs.library_sort_by;
    let mut selected_sort = sort_by;
    let combo_w = if compact_width {
        (ui.available_width() * 0.34).clamp(92.0, 114.0)
    } else {
        128.0
    };
    crate::theme::studio_combo_box(
        ui,
        "home_sort_by_combo",
        RichText::new(sort_by.label()).size(11.8).color(t.text),
        combo_w,
        |ui| {
            for &opt in LibrarySortBy::ALL {
                ui.selectable_value(&mut selected_sort, opt, opt.label());
            }
        },
    )
    .response
    .on_hover_text("Choose how notebooks are sorted (favorites always appear first)");
    if selected_sort != sort_by {
        let default_asc = selected_sort == LibrarySortBy::Name;
        let _ = app.session.execute(
            "library.setViewPrefs",
            &json!({ "sort_by": selected_sort, "sort_ascending": default_asc }),
        );
    }
}

fn draw_library_view_controls_rtl(
    app: &mut PaperCraftApp,
    ui: &mut egui::Ui,
    compact_controls: bool,
    t: &Tokens,
) {
    ui.spacing_mut().item_spacing.x = 6.0;
    draw_library_view_switch(app, ui, compact_controls, t);
    draw_library_sort_dir_switch(app, ui, t);
    draw_library_sort_combo(app, ui, compact_controls, t);
}

fn draw_library_view_controls_ltr(
    app: &mut PaperCraftApp,
    ui: &mut egui::Ui,
    compact_controls: bool,
    t: &Tokens,
) {
    ui.spacing_mut().item_spacing = Vec2::new(6.0, 4.0);
    draw_library_sort_combo(app, ui, compact_controls, t);
    draw_library_sort_dir_switch(app, ui, t);
    draw_library_view_switch(app, ui, compact_controls, t);
}

fn draw_notebook_list(
    app: &mut PaperCraftApp,
    ui: &mut egui::Ui,
    slots: &[GridSlot],
    folder_tree: &[FolderNode],
    list_w: f32,
    t: &Tokens,
) -> (Vec<Rect>, Option<Rect>, Rect) {
    let mut rects = Vec::new();
    let mut create_rect = None;
    for &slot in slots {
        match slot {
            GridSlot::Notebook(idx) => {
                rects.push(draw_notebook_list_row(app, ui, idx, list_w, folder_tree, t));
            }
            GridSlot::CreateNew => {
                create_rect = Some(draw_create_notebook_list_row(app, ui, list_w, t));
            }
            GridSlot::Trash(_) => {}
        }
        ui.add_space(8.0);
    }
    (rects, create_rect, Rect::NOTHING)
}

#[derive(Default)]
struct CardInteraction {
    open: bool,
    rename: bool,
    settings: bool,
    export: bool,
    favorite: bool,
    deferred: Vec<LibraryAction>,
}

struct NotebookMenuCtx<'a> {
    idx: usize,
    read_only: bool,
    doc: &'a Document,
    folder_tree: &'a [FolderNode],
}

fn draw_notebook_context_menu(
    ui: &mut egui::Ui,
    menu_ctx: NotebookMenuCtx<'_>,
    t: &Tokens,
    out: &mut CardInteraction,
) {
    if menu_item(ui, Icon::Notebook, "Open Notebook", true, false, t).clicked() {
        out.open = true;
        ui.close();
    }
    if menu_item(ui, Icon::Edit, "Rename...", !menu_ctx.read_only, false, t).clicked() {
        out.rename = true;
        ui.close();
    }
    if menu_item(ui, Icon::Settings, "Notebook Settings...", true, false, t).clicked() {
        out.settings = true;
        ui.close();
    }
    if menu_item(ui, Icon::Export, "Export Notebook...", true, false, t).clicked() {
        out.export = true;
        ui.close();
    }
    let fav_label = if menu_ctx.doc.favorite {
        "Remove Favorite"
    } else {
        "Mark Favorite"
    };
    if menu_item(ui, Icon::Star, fav_label, true, false, t).clicked() {
        out.favorite = true;
        ui.close();
    }
    ui.add_space(4.0);
    move_to_folder_menu_contents(
        ui,
        menu_ctx.idx,
        &menu_ctx.doc.folder_path,
        menu_ctx.folder_tree,
        t,
        &mut out.deferred,
    );
    ui.add_space(4.0);
    if menu_item(ui, Icon::Trash, "Move to Trash...", true, true, t).clicked() {
        out.deferred
            .push(LibraryAction::TrashNotebook(menu_ctx.idx));
        ui.close();
    }
}

fn apply_notebook_card_interaction(
    app: &mut PaperCraftApp,
    idx: usize,
    doc: &Document,
    action: CardInteraction,
) {
    if action.favorite {
        let _ = app.session.execute(
            "notebook.setMetadata",
            &json!({ "index": idx, "favorite": !doc.favorite }),
        );
    } else if action.rename {
        crate::folder_modals::open_rename_notebook(app, idx);
    } else if action.settings {
        if app
            .session
            .execute("notebook.select", &json!({ "index": idx }))
            .is_ok()
        {
            crate::sync_view_to_active_notebook(app);
            modal::open(app, ActiveModal::NotebookSettings);
        }
    } else if action.export {
        if app
            .session
            .execute("notebook.select", &json!({ "index": idx }))
            .is_ok()
        {
            crate::sync_view_to_active_notebook(app);
            app.view.export_target_pages = None;
            app.view.export_print_mode = false;
            app.view.export_format = crate::FileDialogKind::Pcraft;
            modal::open(app, ActiveModal::Export);
        }
    } else if action.open {
        crate::open_notebook_in_editor(app, idx);
    }
    for deferred in action.deferred {
        apply_library_action(app, deferred);
    }
}

const NOTEBOOK_SYNC_BADGE_SIZE: f32 = 22.0;
pub(crate) const INLINE_NOTEBOOK_SYNC_BADGE_SIZE: f32 = 20.0;

pub(crate) fn inline_title_optical_center_y(galley: &egui::Galley, title_top: f32) -> f32 {
    if let Some(first_row) = galley.rows.first()
        && let Some(first_glyph) =
            first_row.row.glyphs.iter().find(|g| {
                !g.chr.is_whitespace() && g.pos.y.is_finite() && g.font_ascent.is_finite()
            })
    {
        let baseline_y = title_top + first_row.pos.y + first_glyph.pos.y;
        // Center on cap-height/x-height band above baseline rather than including blank descender room.
        baseline_y - first_glyph.font_ascent * 0.38
    } else {
        title_top + galley.size().y * 0.5
    }
}

pub(crate) fn paint_notebook_sync_icon_badge(
    painter: &egui::Painter,
    badge_rect: Rect,
    status: EntitySyncStatus,
    t: &Tokens,
) {
    let side_pts = badge_rect.width().min(badge_rect.height());
    let center = badge_rect.center();
    if !side_pts.is_finite() || side_pts <= 0.0 || !center.x.is_finite() || !center.y.is_finite() {
        return;
    }

    let ppp = crate::icons::sanitize_pixels_per_point(painter.pixels_per_point());
    let badge_side_px = (side_pts * ppp).round().max(4.0);
    let min_x_px = (center.x * ppp - badge_side_px * 0.5).round();
    let min_y_px = (center.y * ppp - badge_side_px * 0.5).round();
    let snapped_badge = Rect::from_min_size(
        pos2(min_x_px / ppp, min_y_px / ppp),
        Vec2::splat(badge_side_px / ppp),
    );

    let (_, fg, fill, border) = crate::account_modal::notebook_status_badge_style(status, t);
    let icon = crate::account_modal::notebook_status_sync_icon(status);
    let radius = ((badge_side_px / ppp) * 0.5).ceil().clamp(1.0, 255.0) as u8;
    painter.rect(
        snapped_badge,
        CornerRadius::same(radius),
        fill,
        Stroke::new(1.0, border),
        StrokeKind::Inside,
    );

    // Match physical pixel parity between badge diameter and inner icon size so padding
    // on top/bottom/left/right is exact across 100%, 125%, 150%, and 200% scaling.
    let badge_px_i = badge_side_px as i32;
    let ring_pad_px = (4.0 * ppp).round().max(2.0) as i32;
    let max_icon_px = (badge_px_i - ring_pad_px).max(4);
    let min_icon_px = (12.0 * ppp).round() as i32;
    let target_icon_px = (badge_side_px * 0.78).round() as i32;
    let mut icon_px_i = target_icon_px.clamp(min_icon_px.min(max_icon_px), max_icon_px);
    if (badge_px_i - icon_px_i).rem_euclid(2) != 0 {
        if icon_px_i < max_icon_px {
            icon_px_i += 1;
        } else if icon_px_i > 1 {
            icon_px_i -= 1;
        }
    }
    let icon_size = icon_px_i.max(1) as f32 / ppp;
    let icon_rect = Rect::from_center_size(snapped_badge.center(), Vec2::splat(icon_size));
    paint_icon(painter, icon_rect, icon, fg);
}

#[cfg(test)]
fn paint_notebook_sync_corner_badge(
    ui: &egui::Ui,
    well_rect: Rect,
    status: EntitySyncStatus,
    t: &Tokens,
) {
    if !ui.is_rect_visible(well_rect)
        || well_rect.width() < NOTEBOOK_SYNC_BADGE_SIZE
        || well_rect.height() < NOTEBOOK_SYNC_BADGE_SIZE
    {
        return;
    }
    let badge_rect = Rect::from_min_size(
        pos2(
            well_rect.right() - NOTEBOOK_SYNC_BADGE_SIZE - 7.0,
            well_rect.top() + 7.0,
        ),
        Vec2::splat(NOTEBOOK_SYNC_BADGE_SIZE),
    );
    paint_notebook_sync_icon_badge(ui.painter(), badge_rect, status, t);
}

fn draw_folders_section_heading(ui: &mut egui::Ui, t: &Tokens) {
    ui.label(RichText::new("Folders").size(15.0).strong().color(t.text));
}

fn draw_notebooks_section_heading(ui: &mut egui::Ui, content_w: f32, t: &Tokens) {
    ui.label(RichText::new("Notebooks").size(15.0).strong().color(t.text));
    ui.add_space(8.0);
    let (line_rect, _) = ui.allocate_exact_size(Vec2::new(content_w, 1.0), Sense::hover());
    if ui.is_rect_visible(line_rect) {
        ui.painter().hline(
            line_rect.x_range(),
            line_rect.center().y,
            Stroke::new(1.0, t.border),
        );
    }
}

fn draw_notebook_sync_pill(ui: &mut egui::Ui, status: EntitySyncStatus, t: &Tokens) {
    let (label, _, _, _) = crate::account_modal::notebook_status_badge_style(status, t);
    let (badge_rect, resp) =
        ui.allocate_exact_size(Vec2::splat(NOTEBOOK_SYNC_BADGE_SIZE), Sense::hover());
    if ui.is_rect_visible(badge_rect) {
        paint_notebook_sync_icon_badge(ui.painter(), badge_rect, status, t);
    }
    resp.on_hover_text(format!("Sync status: {label}"));
}

fn rect_hover_factor(ctx: &egui::Context, id: egui::Id) -> (bool, f32) {
    let was_hovered = ctx.data(|d| d.get_temp::<bool>(id).unwrap_or(false));
    let hover_t = crate::motion::hover_factor(ctx, id.with("t"), was_hovered);
    (was_hovered, hover_t)
}

fn update_rect_hover(ui: &egui::Ui, id: egui::Id, rect: Rect, was_hovered: bool) {
    let hovered_now = ui.rect_contains_pointer(rect);
    if hovered_now != was_hovered {
        ui.ctx().data_mut(|d| d.insert_temp(id, hovered_now));
    }
}

struct NotebookDragVisual {
    fill: Color32,
    border: Stroke,
    is_drag_source: bool,
}

fn notebook_drag_visual(
    ctx: &egui::Context,
    drag_id: egui::Id,
    idx: usize,
    hover_t: f32,
    hover_stroke_w: f32,
    t: &Tokens,
) -> NotebookDragVisual {
    let hold_t = match crate::touch_drag::visual_state(ctx, drag_id) {
        crate::touch_drag::TouchHoldVisual::Idle => 0.0,
        crate::touch_drag::TouchHoldVisual::Holding { progress } => progress,
        crate::touch_drag::TouchHoldVisual::Dragging => 1.0,
    };
    let is_drag_source = egui::DragAndDrop::payload::<NotebookDragPayload>(ctx)
        .is_some_and(|payload| payload.index == idx);
    let active_t = hover_t.max(hold_t);
    let target_stroke_w = if hold_t > 0.0 { 2.0 } else { hover_stroke_w };
    NotebookDragVisual {
        fill: crate::motion::lerp_color(t.field_bg, t.accent_soft, hold_t * 0.35),
        border: Stroke::new(
            crate::motion::lerp_f32(1.0, target_stroke_w, active_t),
            crate::motion::lerp_color(t.border, t.accent, active_t),
        ),
        is_drag_source,
    }
}

struct NotebookDragMenuSpec<'a> {
    menu_ctx: NotebookMenuCtx<'a>,
    tooltip: String,
    require_hold: bool,
    t: &'a Tokens,
}

fn handle_notebook_drag_and_menu(
    app: &PaperCraftApp,
    ui: &egui::Ui,
    mut resp: egui::Response,
    spec: NotebookDragMenuSpec<'_>,
    interaction: &mut CardInteraction,
) {
    resp = resp.on_hover_cursor(egui::CursorIcon::PointingHand);
    if !egui::DragAndDrop::has_any_payload(ui.ctx()) {
        resp = resp.on_hover_text(spec.tooltip);
    }
    let dnd_active = egui::DragAndDrop::has_payload_of_type::<NotebookDragPayload>(ui.ctx());
    let drag_eval =
        crate::touch_drag::evaluate_drag(ui, &resp, spec.require_hold, true, dnd_active);
    if drag_eval.drag_started {
        egui::DragAndDrop::set_payload(
            ui.ctx(),
            NotebookDragPayload {
                index: spec.menu_ctx.idx,
            },
        );
    }
    if resp.clicked() && !drag_eval.suppress_click {
        interaction.open = true;
    }
    let menu_w = clamped_home_popup_width(app, ui.ctx(), 230.0, false);
    crate::touch_drag::context_menu(
        &resp,
        drag_eval.suppress_long_touch_menu || egui::DragAndDrop::has_any_payload(ui.ctx()),
    )
    .width(menu_w)
    .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside)
    .show(|ui| {
        draw_notebook_context_menu(ui, spec.menu_ctx, spec.t, interaction);
    });
}

fn draw_notebook_list_row(
    app: &mut PaperCraftApp,
    ui: &mut egui::Ui,
    idx: usize,
    list_w: f32,
    folder_tree: &[FolderNode],
    t: &Tokens,
) -> Rect {
    let Some(doc) = app.session.notebooks.get(idx).cloned() else {
        return Rect::NOTHING;
    };
    let status = app.session.notebook_sync_status(idx);
    let hover_id = ui.make_persistent_id(("papercraft_home_list_hover", idx));
    let info_id = ui.make_persistent_id(("papercraft_home_list_open", idx));
    let (was_hovered, hover_t) = rect_hover_factor(ui.ctx(), hover_id);
    let drag_vis = notebook_drag_visual(ui.ctx(), info_id, idx, hover_t, 1.4, t);
    let row_h = 64.0_f32;
    let (rect, _) = ui.allocate_exact_size(Vec2::new(list_w, row_h), Sense::hover());
    if ui.is_rect_visible(rect) {
        let p = ui.painter();
        p.rect_filled(rect, CornerRadius::same(10), drag_vis.fill);
        p.rect_stroke(
            rect,
            CornerRadius::same(10),
            drag_vis.border,
            StrokeKind::Inside,
        );
    }

    let inner = rect.shrink2(Vec2::new(12.0, 8.0));
    let mut interaction = CardInteraction::default();

    let mut child = ui.new_child(
        egui::UiBuilder::new()
            .max_rect(inner)
            .layout(egui::Layout::left_to_right(egui::Align::Center)),
    );
    if drag_vis.is_drag_source {
        child.multiply_opacity(0.45);
    }
    child.spacing_mut().item_spacing.x = 10.0;

    let (cover_rect, _) = child.allocate_exact_size(Vec2::new(30.0, 42.0), Sense::hover());
    paint_hardcover_book_cover(child.painter(), cover_rect, doc.cover, None, t.border);

    let compact_list = list_w < 460.0;
    let reserved_right = if compact_list { 104.0 } else { 226.0 };
    let info_w = (inner.width() - 30.0 - 20.0 - reserved_right).max(60.0);
    let show_chips = !compact_list && info_w >= 140.0;
    let info_box = child.allocate_ui_with_layout(
        Vec2::new(info_w, 46.0),
        egui::Layout::top_down(egui::Align::Min),
        |ui| {
            ui.set_width(info_w);
            ui.horizontal(|ui| {
                ui.set_min_height(20.0);
                let has_chips = show_chips && !doc.tags.is_empty();
                let title_max_w = if has_chips {
                    (info_w * 0.6).max(60.0)
                } else {
                    info_w
                };
                ui.scope(|ui| {
                    ui.set_max_width(title_max_w);
                    ui.add(
                        egui::Label::new(
                            RichText::new(&doc.title)
                                .size(13.5)
                                .strong()
                                .color(crate::motion::lerp_color(t.text, t.accent, hover_t)),
                        )
                        .truncate(),
                    );
                });
                if show_chips {
                    for tag in doc.tags.iter().take(3) {
                        let vis = folder_visual_colors(app.session.prefs.tag_color(tag), t);
                        egui::Frame::NONE
                            .fill(vis.soft_fill)
                            .corner_radius(CornerRadius::same(5))
                            .inner_margin(Margin::symmetric(5, 2))
                            .show(ui, |ui| {
                                ui.add(
                                    egui::Label::new(
                                        RichText::new(format!("#{tag}"))
                                            .size(10.0)
                                            .color(vis.selected_text),
                                    )
                                    .truncate(),
                                );
                            });
                    }
                }
            });
            let page_count = doc.page_count();
            let total_strokes = doc.total_stroke_count();
            let paper_kind = notebook_paper_kind_label(&doc);
            ui.add(
                egui::Label::new(
                    RichText::new(format!(
                        "{}  •  {}  •  {}",
                        plural(page_count, "page", "pages"),
                        paper_kind,
                        plural(total_strokes, "stroke", "strokes"),
                    ))
                    .size(11.0)
                    .color(t.text_muted),
                )
                .truncate(),
            );
        },
    );
    let read_only = app.session.is_notebook_read_only(idx);
    let require_hold = crate::touch_drag::use_touch_hold_to_drag(ui, app);
    let info_resp = ui.interact(
        info_box.response.rect,
        info_id,
        crate::touch_drag::item_sense(require_hold, true),
    );
    let tip = if require_hold {
        format!(
            "Tap to open \"{}\" — press and hold, then drag onto a folder to move",
            doc.title
        )
    } else {
        format!("Open \"{}\" — or drag onto a folder to move", doc.title)
    };
    handle_notebook_drag_and_menu(
        app,
        ui,
        info_resp,
        NotebookDragMenuSpec {
            menu_ctx: NotebookMenuCtx {
                idx,
                read_only,
                doc: &doc,
                folder_tree,
            },
            tooltip: tip,
            require_hold,
            t,
        },
        &mut interaction,
    );
    let menu_w = clamped_home_popup_width(app, ui.ctx(), 230.0, false);

    child.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
        ui.spacing_mut().item_spacing.x = 6.0;
        if compact_list {
            let more_resp = icon_button(ui, Icon::More, None, false, true, t)
                .on_hover_text("Notebook actions: settings, export, favorite, move, or delete");
            egui::Popup::menu(&more_resp)
                .width(menu_w)
                .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside)
                .show(|ui| {
                    draw_notebook_context_menu(
                        ui,
                        NotebookMenuCtx {
                            idx,
                            read_only,
                            doc: &doc,
                            folder_tree,
                        },
                        t,
                        &mut interaction,
                    );
                });
            if icon_button(ui, Icon::Star, None, doc.favorite, true, t)
                .on_hover_text(if doc.favorite {
                    "Remove from Favorites"
                } else {
                    "Mark as Favorite"
                })
                .clicked()
            {
                interaction.favorite = true;
            }
            draw_notebook_sync_pill(ui, status, t);
        } else {
            if icon_button(ui, Icon::Settings, None, false, true, t)
                .on_hover_text("Notebook settings: rename, folder, tags, cover, or delete")
                .clicked()
            {
                interaction.settings = true;
            }
            if icon_button(ui, Icon::Star, None, doc.favorite, true, t)
                .on_hover_text(if doc.favorite {
                    "Remove from Favorites"
                } else {
                    "Mark as Favorite"
                })
                .clicked()
            {
                interaction.favorite = true;
            }
            let move_resp = icon_button(ui, Icon::MoveToFolder, None, false, true, t)
                .on_hover_text("Move notebook to a folder");
            egui::Popup::menu(&move_resp)
                .width(menu_w)
                .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside)
                .show(|ui| {
                    move_to_folder_menu_contents(
                        ui,
                        idx,
                        &doc.folder_path,
                        folder_tree,
                        t,
                        &mut interaction.deferred,
                    );
                });
            if draw_card_open_pill(ui, hover_t, t).clicked() {
                interaction.open = true;
            }
            draw_notebook_sync_pill(ui, status, t);
        }
    });

    update_rect_hover(ui, hover_id, rect, was_hovered);
    apply_notebook_card_interaction(app, idx, &doc, interaction);
    rect
}

fn draw_create_notebook_list_row(
    app: &mut PaperCraftApp,
    ui: &mut egui::Ui,
    list_w: f32,
    t: &Tokens,
) -> Rect {
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(list_w, 46.0), Sense::click());
    if ui.is_rect_visible(rect) {
        let hover_t = crate::motion::hover_factor(ui.ctx(), resp.id.with("hov"), resp.hovered());
        let p = ui.painter();
        p.rect_filled(
            rect,
            CornerRadius::same(10),
            crate::motion::lerp_color(t.panel_bg, t.accent_soft, hover_t),
        );
        p.rect_stroke(
            rect,
            CornerRadius::same(10),
            Stroke::new(
                crate::motion::lerp_f32(1.0, 1.4, hover_t),
                crate::motion::lerp_color(t.border, t.accent, hover_t),
            ),
            StrokeKind::Inside,
        );
        let ir =
            Rect::from_center_size(pos2(rect.left() + 24.0, rect.center().y), Vec2::splat(16.0));
        paint_icon(p, ir, Icon::Plus, t.accent);
        let g = p.layout_no_wrap(
            "Create New Notebook...".to_string(),
            egui::FontId::proportional(13.0),
            t.accent,
        );
        p.galley(
            pos2(ir.right() + 10.0, rect.center().y - g.size().y * 0.5),
            g,
            t.accent,
        );
    }
    if resp
        .on_hover_cursor(egui::CursorIcon::PointingHand)
        .clicked()
    {
        modal::open(app, ActiveModal::NewNotebook);
    }
    rect
}

fn draw_empty_state_card(
    ui: &mut egui::Ui,
    icon: Icon,
    title: &str,
    description: &str,
    t: &Tokens,
) {
    egui::Frame::NONE
        .fill(t.field_bg)
        .stroke(Stroke::new(1.0, t.border))
        .corner_radius(CornerRadius::same(12))
        .inner_margin(Margin::same(24))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.vertical_centered(|ui| {
                let (icon_rect, _) = ui.allocate_exact_size(Vec2::splat(36.0), Sense::hover());
                ui.painter().rect_filled(icon_rect, 10.0, t.accent_soft);
                paint_icon(ui.painter(), icon_rect.shrink(8.0), icon, t.accent);
                ui.add_space(10.0);
                ui.label(RichText::new(title).size(15.0).strong().color(t.text));
                ui.add_space(4.0);
                ui.add(
                    egui::Label::new(RichText::new(description).size(12.0).color(t.text_muted))
                        .wrap(),
                );
            });
        });
}

fn draw_empty_search_state(
    app: &PaperCraftApp,
    ui: &mut egui::Ui,
    scope: &LibraryScope,
    t: &Tokens,
) {
    let query = app.view.library_search.trim();
    let title = format!("No notebooks match \"{query}\"");
    let description = if *scope != LibraryScope::All {
        "Try another search term, clear the search, or check Library."
    } else {
        "Try another search term, clear the search, or start a fresh notebook."
    };
    draw_empty_state_card(ui, Icon::Search, &title, description, t);
}

fn draw_empty_scope_state(ui: &mut egui::Ui, scope: &LibraryScope, t: &Tokens) {
    let (title, description) = match scope {
        LibraryScope::Favorites => (
            "No favorite notebooks yet".to_string(),
            "Open a notebook's menu and choose Mark Favorite, or drag a notebook onto Favorites in the sidebar."
                .to_string(),
        ),
        LibraryScope::Unfiled => (
            "Every notebook is filed in a folder".to_string(),
            "All your notebooks are organized into folders. Create a new unfiled notebook or browse Library."
                .to_string(),
        ),
        LibraryScope::Tag(tag) => (
            format!("No notebooks tagged #{tag}"),
            "Open a notebook's Settings to attach this tag and group related notes.".to_string(),
        ),
        LibraryScope::Folder(path) => (
            format!("\"{}\" is empty", folder_leaf(path)),
            "Create a notebook here, add a subfolder, or drag an existing notebook onto this folder in the sidebar."
                .to_string(),
        ),
        LibraryScope::All | LibraryScope::Trash => return,
    };
    draw_empty_state_card(ui, scope.icon(), &title, &description, t);
}

fn draw_empty_trash_state(ui: &mut egui::Ui, filtering: bool, t: &Tokens) {
    let title = if filtering {
        "No deleted notebooks match this search"
    } else {
        "Trash is empty"
    };
    let description = if filtering {
        "Try another title or clear the search to see every item in Trash."
    } else {
        "Notebooks you delete will stay here for 30 days, so you can restore them."
    };
    draw_empty_state_card(ui, Icon::Trash, title, description, t);
}

fn split_card_body_and_footer(ui: &egui::Ui, card_rect: Rect, t: &Tokens) -> (Rect, Rect) {
    let inner_rect = card_rect.shrink(f32::from(CARD_MARGIN));
    let actions_h = 28.0_f32;
    let footer_gap = 8.0_f32;
    let actions_rect = Rect::from_min_max(
        pos2(inner_rect.left(), inner_rect.bottom() - actions_h),
        inner_rect.right_bottom(),
    );
    let sep_y = actions_rect.top() - footer_gap - 0.5;
    if ui.is_rect_visible(card_rect) {
        ui.painter()
            .hline(inner_rect.x_range(), sep_y, Stroke::new(1.0, t.border));
    }
    let top_rect = Rect::from_min_max(
        inner_rect.left_top(),
        pos2(
            inner_rect.right(),
            (sep_y - footer_gap).max(inner_rect.top()),
        ),
    );
    (top_rect, actions_rect)
}

fn draw_trash_card(
    app: &mut PaperCraftApp,
    ui: &mut egui::Ui,
    idx: usize,
    card_w: f32,
    t: &Tokens,
) -> Rect {
    let Some(entry) = app.session.trashed_notebooks.get(idx).cloned() else {
        return Rect::NOTHING;
    };
    let doc = Arc::clone(&entry.doc);
    let hover_id = ui.make_persistent_id(("papercraft_home_trash_hover", idx));
    let (was_hovered, hover_t) = rect_hover_factor(ui.ctx(), hover_id);
    let inner_w = (card_w - f32::from(CARD_MARGIN) * 2.0).max(1.0);
    let (rect, _) = ui.allocate_exact_size(Vec2::new(card_w, CARD_HEIGHT), Sense::hover());
    if ui.is_rect_visible(rect) {
        let painter = ui.painter();
        painter.rect_filled(rect, CornerRadius::same(12), t.field_bg);
        painter.rect_stroke(
            rect,
            CornerRadius::same(12),
            Stroke::new(
                crate::motion::lerp_f32(1.0, 1.4, hover_t),
                crate::motion::lerp_color(t.border, t.text_muted.gamma_multiply(0.6), hover_t),
            ),
            StrokeKind::Inside,
        );
    }

    let (top_rect, actions_rect) = split_card_body_and_footer(ui, rect, t);
    {
        let mut body_ui = ui.new_child(
            egui::UiBuilder::new()
                .max_rect(top_rect)
                .layout(egui::Layout::top_down(egui::Align::Min)),
        );
        body_ui.set_width(inner_w);
        body_ui.spacing_mut().item_spacing.y = 0.0;
        let (well_rect, _) = body_ui.allocate_exact_size(Vec2::new(inner_w, 116.0), Sense::hover());
        paint_notebook_card_showcase(
            &body_ui,
            well_rect,
            &doc,
            0.0,
            ShowcaseLayout::CompactWell,
            ShowcasePalette {
                theme: app.session.prefs.theme,
                auto_contrast: app.session.prefs.auto_contrast_with_theme,
                t,
            },
        );
        body_ui.add_space(8.0);
        draw_card_title_and_meta(&mut body_ui, inner_w, &doc, 0.0, t.text_muted, t);
        body_ui.add_space(4.0);
        body_ui.add(
            egui::Label::new(
                RichText::new(trash_expiration_label(entry.deleted_at_ms))
                    .size(10.5)
                    .color(t.text_muted),
            )
            .truncate(),
        );
    }

    let mut restore_clicked = false;
    {
        let mut footer_ui = ui.new_child(
            egui::UiBuilder::new()
                .max_rect(actions_rect)
                .layout(egui::Layout::left_to_right(egui::Align::Center)),
        );
        if icon_button(&mut footer_ui, Icon::Undo, Some("Restore"), true, true, t)
            .on_hover_text("Restore this notebook to your library")
            .clicked()
        {
            restore_clicked = true;
        }
    }

    if restore_clicked
        && app
            .session
            .execute("notebook.restore", &json!({ "index": idx }))
            .is_ok()
    {
        app.view.library_show_trash = false;
        crate::sync_view_to_active_notebook(app);
    }
    update_rect_hover(ui, hover_id, rect, was_hovered);
    rect
}

fn trash_expiration_label(deleted_at_ms: i64) -> String {
    const DAY_MS: i64 = 24 * 60 * 60 * 1000;
    const RETENTION_MS: i64 = 30 * DAY_MS;
    let now_ms = papercraft_sync_protocol::now_unix_ms();
    let elapsed_ms = now_ms.saturating_sub(deleted_at_ms).max(0);
    let days_left = RETENTION_MS
        .saturating_sub(elapsed_ms)
        .saturating_add(DAY_MS - 1)
        / DAY_MS;
    if days_left <= 0 {
        "Expires today".to_string()
    } else if days_left == 1 {
        "1 day left to restore".to_string()
    } else {
        format!("{days_left} days left to restore")
    }
}

const NOTEBOOK_INFO_BAR_HEIGHT: f32 = 68.0;

fn notebook_paper_kind_label(doc: &Document) -> &'static str {
    doc.with_resolved_page(0, |first_page| {
        if first_page.pdf_backdrop.is_some() {
            "PDF"
        } else {
            first_page.paper_template.label()
        }
    })
    .unwrap_or_else(|| doc.paper_template.label())
}

fn draw_notebook_card_more_button(
    ui: &mut egui::Ui,
    more_rect: Rect,
    more_id: egui::Id,
    t: &Tokens,
) -> egui::Response {
    let menu_open = egui::Popup::is_id_open(ui.ctx(), more_id.with("popup"));
    let resp = ui
        .interact(more_rect, more_id, Sense::click())
        .on_hover_cursor(egui::CursorIcon::PointingHand)
        .on_hover_text("Notebook actions: settings, export, favorite, move, or delete");
    if ui.is_rect_visible(more_rect) {
        let hover_t =
            crate::motion::hover_factor(ui.ctx(), more_id.with("hov"), resp.hovered() || menu_open);
        let rest_fill = if t.is_dark {
            crate::motion::lerp_color(t.border, t.text_muted, 0.12)
        } else {
            t.toolbar_bg
        };
        let fill = crate::motion::lerp_color(rest_fill, t.accent_soft, hover_t);
        let rest_icon = if t.is_dark {
            crate::motion::lerp_color(t.text_muted, t.text, 0.35)
        } else {
            t.text_muted
        };
        let icon_color = crate::motion::lerp_color(rest_icon, t.accent, hover_t);
        ui.painter()
            .circle_filled(more_rect.center(), more_rect.width() * 0.5, fill);
        paint_icon(ui.painter(), more_rect.shrink(8.0), Icon::More, icon_color);
    }
    resp
}

fn draw_notebook_card(
    app: &mut PaperCraftApp,
    ui: &mut egui::Ui,
    idx: usize,
    card_w: f32,
    folder_tree: &[FolderNode],
    t: &Tokens,
) -> (Rect, Rect) {
    let Some(doc) = app.session.notebooks.get(idx).cloned() else {
        return (Rect::NOTHING, Rect::NOTHING);
    };
    let status = app.session.notebook_sync_status(idx);
    let (status_label, _, _, _) = crate::account_modal::notebook_status_badge_style(status, t);
    let hover_id = ui.make_persistent_id(("papercraft_home_card_hover", idx));
    let open_id = ui.make_persistent_id(("papercraft_home_card_open", idx));
    let more_id = ui.make_persistent_id(("papercraft_home_card_more", idx));
    let (was_hovered, hover_t) = rect_hover_factor(ui.ctx(), hover_id);
    let drag_vis = notebook_drag_visual(ui.ctx(), open_id, idx, hover_t, 1.5, t);
    let mut interaction = CardInteraction::default();

    let (rect, _) = ui.allocate_exact_size(Vec2::new(card_w, CARD_HEIGHT), Sense::hover());
    let info_bar_rect = Rect::from_min_max(
        pos2(rect.left(), rect.bottom() - NOTEBOOK_INFO_BAR_HEIGHT),
        rect.max,
    );
    let showcase_rect = Rect::from_min_max(rect.min, pos2(rect.right(), info_bar_rect.top()));
    let actions_rect = info_bar_rect.shrink2(Vec2::new(14.0, f32::from(CARD_MARGIN)));
    let more_d = 32.0_f32;
    let more_rect = Rect::from_center_size(
        pos2(actions_rect.right() - more_d * 0.5, actions_rect.center().y),
        Vec2::splat(more_d),
    );

    // Paint floating notebook showcase above the bottom info bar (no outer card frame).
    {
        let mut showcase_ui = ui.new_child(
            egui::UiBuilder::new()
                .max_rect(showcase_rect)
                .layout(egui::Layout::top_down(egui::Align::Min)),
        );
        if drag_vis.is_drag_source {
            showcase_ui.multiply_opacity(0.45);
        }
        paint_notebook_card_showcase(
            &showcase_ui,
            showcase_rect,
            &doc,
            hover_t,
            ShowcaseLayout::FloatingOnBar,
            ShowcasePalette {
                theme: app.session.prefs.theme,
                auto_contrast: app.session.prefs.auto_contrast_with_theme,
                t,
            },
        );
        if doc.favorite && showcase_ui.is_rect_visible(showcase_rect) {
            let star_rect = Rect::from_center_size(
                pos2(showcase_rect.left() + 12.0, showcase_rect.top() + 11.0),
                Vec2::splat(13.0),
            );
            paint_icon(showcase_ui.painter(), star_rect, Icon::Star, t.accent);
        }
    }

    // Paint elevated bottom info bar with inline sync dot, title, summary, and circular `...` menu.
    if ui.is_rect_visible(info_bar_rect) {
        let p = ui.painter();
        let bar_fill = if drag_vis.is_drag_source {
            drag_vis.fill.gamma_multiply(0.55)
        } else {
            drag_vis.fill
        };
        let bar_radius = CornerRadius::same(14);
        p.rect_filled(info_bar_rect, bar_radius, bar_fill);
        p.rect_stroke(
            info_bar_rect,
            bar_radius,
            drag_vis.border,
            StrokeKind::Inside,
        );
    }

    let text_left = actions_rect.left();
    let text_w = (more_rect.left() - 10.0 - text_left).max(32.0);
    let text_rect = Rect::from_min_max(
        actions_rect.left_top(),
        pos2(text_left + text_w, actions_rect.bottom()),
    );
    {
        let mut info_ui = ui.new_child(
            egui::UiBuilder::new()
                .max_rect(text_rect)
                .layout(egui::Layout::top_down(egui::Align::Min)),
        );
        if drag_vis.is_drag_source {
            info_ui.multiply_opacity(0.45);
        }

        let badge_size = INLINE_NOTEBOOK_SYNC_BADGE_SIZE;
        let badge_slot = badge_size + 6.0;
        let title_w = (text_w - badge_slot).max(20.0);
        let title_color = crate::motion::lerp_color(t.text, t.accent, hover_t);
        let page_count = doc.page_count();
        let page_noun = if page_count == 1 { "page" } else { "pages" };
        let paper_kind = notebook_paper_kind_label(&doc);

        let title_galley = egui::WidgetText::from(
            RichText::new(&doc.title)
                .size(14.0)
                .strong()
                .color(title_color),
        )
        .into_galley(
            &info_ui,
            Some(egui::TextWrapMode::Truncate),
            title_w,
            egui::TextStyle::Body,
        );
        let sub_galley = egui::WidgetText::from(
            RichText::new(format!("{page_count} {page_noun} · {paper_kind}"))
                .size(11.5)
                .color(t.text_muted),
        )
        .into_galley(
            &info_ui,
            Some(egui::TextWrapMode::Truncate),
            text_w,
            egui::TextStyle::Body,
        );

        let stack_h = title_galley.size().y + 3.0 + sub_galley.size().y;
        let text_top = actions_rect.top() + ((actions_rect.height() - stack_h) * 0.5).max(0.0);
        let badge_rect = Rect::from_center_size(
            pos2(
                text_left + badge_size * 0.5,
                inline_title_optical_center_y(&title_galley, text_top),
            ),
            Vec2::splat(badge_size),
        );
        if info_ui.is_rect_visible(badge_rect) {
            paint_notebook_sync_icon_badge(info_ui.painter(), badge_rect, status, t);
        }
        let badge_id = info_ui.make_persistent_id(("papercraft_home_card_sync_badge", idx));
        info_ui
            .interact(badge_rect, badge_id, Sense::hover())
            .on_hover_text(format!("Sync status: {status_label}"));

        let p = info_ui.painter();
        p.galley(
            pos2(text_left + badge_slot, text_top),
            title_galley.clone(),
            title_color,
        );
        p.galley(
            pos2(text_left, text_top + title_galley.size().y + 3.0),
            sub_galley,
            t.text_muted,
        );
    }

    let require_hold = crate::touch_drag::use_touch_hold_to_drag(ui, app);
    let open_region = ui.interact(
        rect,
        open_id,
        crate::touch_drag::item_sense(require_hold, true),
    );
    let more_resp = draw_notebook_card_more_button(ui, more_rect, more_id, t);
    let more_clicked = more_resp.clicked();
    let read_only = app.session.is_notebook_read_only(idx);
    let card_menu_w = clamped_home_popup_width(app, ui.ctx(), 230.0, false);
    egui::Popup::menu(&more_resp)
        .width(card_menu_w)
        .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside)
        .show(|ui| {
            draw_notebook_context_menu(
                ui,
                NotebookMenuCtx {
                    idx,
                    read_only,
                    doc: &doc,
                    folder_tree,
                },
                t,
                &mut interaction,
            );
        });

    let tip = if require_hold {
        format!(
            "Tap to open \"{}\" — press and hold, then drag onto a folder to move\nSync status: {status_label}",
            doc.title
        )
    } else {
        format!(
            "Open \"{}\" — or drag onto a folder to move\nSync status: {status_label}",
            doc.title
        )
    };
    handle_notebook_drag_and_menu(
        app,
        ui,
        open_region,
        NotebookDragMenuSpec {
            menu_ctx: NotebookMenuCtx {
                idx,
                read_only,
                doc: &doc,
                folder_tree,
            },
            tooltip: tip,
            require_hold,
            t,
        },
        &mut interaction,
    );
    if more_clicked {
        interaction.open = false;
    }

    update_rect_hover(ui, hover_id, rect, was_hovered);
    apply_notebook_card_interaction(app, idx, &doc, interaction);

    (rect, actions_rect)
}

fn draw_card_title_and_meta(
    ui: &mut egui::Ui,
    inner_w: f32,
    doc: &Document,
    hover_t: f32,
    folder_icon_color: Color32,
    t: &Tokens,
) {
    let title_color = crate::motion::lerp_color(t.text, t.accent, hover_t);
    let page_count = doc.page_count();
    let total_strokes = doc.total_stroke_count();
    let paper_kind_label = doc
        .with_resolved_page(0, |first_page| {
            if first_page.pdf_backdrop.is_some() {
                "PDF"
            } else {
                first_page.paper_template.label()
            }
        })
        .unwrap_or_else(|| doc.paper_template.label());
    let page_noun = if page_count == 1 { "page" } else { "pages" };
    let stroke_info = match total_strokes {
        0 => "Empty".to_string(),
        1 => "1 stroke".to_string(),
        n => format!("{n} strokes"),
    };

    ui.allocate_ui_with_layout(
        Vec2::new(inner_w, 57.0),
        egui::Layout::top_down(egui::Align::Min),
        |ui| {
            ui.set_width(inner_w);
            ui.set_max_width(inner_w);
            ui.spacing_mut().item_spacing.y = 2.0;
            ui.allocate_ui_with_layout(
                Vec2::new(inner_w, 20.0),
                egui::Layout::left_to_right(egui::Align::Center),
                |row| {
                    row.set_max_width(inner_w);
                    row.add(
                        egui::Label::new(
                            RichText::new(&doc.title)
                                .size(14.0)
                                .strong()
                                .color(title_color),
                        )
                        .truncate(),
                    );
                },
            );
            ui.allocate_ui_with_layout(
                Vec2::new(inner_w, 17.0),
                egui::Layout::left_to_right(egui::Align::Center),
                |row| {
                    row.set_max_width(inner_w);
                    row.spacing_mut().item_spacing.x = 4.0;
                    if doc.folder_path.is_empty() {
                        row.add(
                            egui::Label::new(
                                RichText::new(format!("{} cover", doc.cover.display_label()))
                                    .size(10.5)
                                    .color(t.text_muted),
                            )
                            .truncate(),
                        );
                    } else {
                        let (icon_rect, _) =
                            row.allocate_exact_size(Vec2::splat(11.0), Sense::hover());
                        paint_icon(row.painter(), icon_rect, Icon::Folder, folder_icon_color);
                        row.add(
                            egui::Label::new(
                                RichText::new(display_folder_path(&doc.folder_path))
                                    .size(10.5)
                                    .color(t.text_muted),
                            )
                            .truncate(),
                        );
                    }
                },
            );
            ui.allocate_ui_with_layout(
                Vec2::new(inner_w, 16.0),
                egui::Layout::left_to_right(egui::Align::Center),
                |row| {
                    row.set_max_width(inner_w);
                    row.add(
                        egui::Label::new(
                            RichText::new(format!(
                                "{page_count} {page_noun} • {paper_kind_label} • {stroke_info}",
                            ))
                            .size(11.0)
                            .color(t.text_muted),
                        )
                        .truncate(),
                    );
                },
            );
        },
    );
}

fn draw_card_open_pill(ui: &mut egui::Ui, hover_t: f32, t: &Tokens) -> egui::Response {
    let fill = crate::motion::lerp_color(t.accent_soft, t.accent, hover_t);
    let text_color = crate::motion::lerp_color(t.accent, t.on_accent, hover_t);
    let btn = egui::Button::new(RichText::new("Open").size(11.5).strong().color(text_color))
        .fill(fill)
        .stroke(Stroke::NONE)
        .corner_radius(CornerRadius::same(7))
        .min_size(Vec2::new(50.0, 28.0));
    ui.add(btn).on_hover_cursor(egui::CursorIcon::PointingHand)
}

fn rounded_rect_asym_outline_points(
    rect: Rect,
    left_radius: f32,
    right_radius: f32,
) -> Vec<egui::Pos2> {
    let max_r = (rect.width() * 0.5).min(rect.height() * 0.5).max(0.0);
    let rl = left_radius.clamp(0.0, max_r);
    let rr = right_radius.clamp(0.0, max_r);
    let segments = 6usize;
    let corners = [
        (
            pos2(rect.right() - rr, rect.top() + rr),
            rr,
            -0.5 * std::f32::consts::PI,
            0.0,
        ),
        (
            pos2(rect.right() - rr, rect.bottom() - rr),
            rr,
            0.0,
            0.5 * std::f32::consts::PI,
        ),
        (
            pos2(rect.left() + rl, rect.bottom() - rl),
            rl,
            0.5 * std::f32::consts::PI,
            std::f32::consts::PI,
        ),
        (
            pos2(rect.left() + rl, rect.top() + rl),
            rl,
            std::f32::consts::PI,
            1.5 * std::f32::consts::PI,
        ),
    ];
    let mut pts = Vec::with_capacity(corners.len() * (segments + 1) + 1);
    for (center, r, start_a, end_a) in corners {
        for i in 0..=segments {
            let frac = i as f32 / segments as f32;
            let angle = start_a + (end_a - start_a) * frac;
            pts.push(pos2(center.x + angle.cos() * r, center.y + angle.sin() * r));
        }
    }
    if let Some(&first) = pts.first() {
        pts.push(first);
    }
    pts
}

fn floating_showcase_rects(well_rect: Rect, hover_t: f32) -> (Rect, Rect) {
    let avail_h = (well_rect.height() - 28.0).clamp(112.0, 166.0);
    let max_book_w = ((well_rect.width() - 24.0) / 1.54).max(52.0);
    let book_w = (avail_h * 0.72).min(max_book_w).round();
    let book_h = (book_w / 0.72).min(avail_h).round();
    let sheet_w = (book_w * 0.94).round();
    let sheet_h = (book_h * 0.96).round();
    let sheet_peek = (book_w * 0.54).round();
    let group_w = sheet_peek + book_w;
    let group_left = well_rect.center().x - group_w * 0.5;
    let lift = hover_t * 3.0;
    let bottom_y = well_rect.bottom() + 4.0 - lift;

    let sheet_rect = Rect::from_min_size(
        pos2(group_left, bottom_y - sheet_h + 2.0),
        Vec2::new(sheet_w, sheet_h),
    );
    let cover_rect = Rect::from_min_size(
        pos2(group_left + sheet_peek, bottom_y - book_h),
        Vec2::new(book_w, book_h),
    );
    (sheet_rect, cover_rect)
}

fn paint_create_notebook_silhouette(
    ui: &egui::Ui,
    showcase_rect: Rect,
    hover_t: f32,
    fill: Color32,
    dash_stroke: Stroke,
    t: &Tokens,
) {
    let p = ui.painter().with_clip_rect(showcase_rect);
    let (sheet_rect, cover_rect) = floating_showcase_rects(showcase_rect, 0.0);
    let tucked_bottom = showcase_rect.bottom() + 6.0;

    // Peeking page silhouette strictly clipped to the left of `cover_rect.left()`
    // so it NEVER shows through the cover at rest or on hover.
    let sheet_clip = Rect::from_min_max(
        showcase_rect.min,
        pos2(
            cover_rect
                .left()
                .clamp(showcase_rect.left(), showcase_rect.right()),
            showcase_rect.bottom(),
        ),
    );
    let sheet_painter = ui.painter().with_clip_rect(sheet_clip);
    let sheet_rest = if t.is_dark {
        crate::motion::lerp_color(t.panel_bg, t.field_bg, 0.42)
    } else {
        crate::motion::lerp_color(t.panel_bg, t.toolbar_bg, 0.52)
    };
    let sheet_hover = crate::motion::lerp_color(sheet_rest, t.accent_soft, 0.35);
    let sheet_fill = crate::motion::lerp_color(sheet_rest, sheet_hover, hover_t);
    let sheet_r = 4.0_f32;
    let sheet_draw_rect =
        Rect::from_min_max(sheet_rect.min, pos2(sheet_rect.right(), tucked_bottom));
    sheet_painter.rect_filled(
        sheet_draw_rect,
        CornerRadius::same(sheet_r as u8),
        sheet_fill,
    );
    let sheet_pts =
        rounded_rect_asym_outline_points(sheet_draw_rect.shrink(0.75), sheet_r, sheet_r);
    sheet_painter.add(egui::Shape::dashed_line(&sheet_pts, dash_stroke, 5.5, 4.0));

    // Hardcover book silhouette in front, matching real notebook proportions and tucked
    // cleanly into the bottom bar so no bottom dashed seam doubles up on hover.
    let cover_draw_rect =
        Rect::from_min_max(cover_rect.min, pos2(cover_rect.right(), tucked_bottom));
    let r_spine = (cover_draw_rect.width() * 0.045).clamp(2.0, 4.0).round();
    let r_outer = (cover_draw_rect.width() * 0.085).clamp(3.0, 6.0).round();
    let cover_radius = CornerRadius {
        nw: r_spine as u8,
        sw: r_spine as u8,
        ne: r_outer as u8,
        se: r_outer as u8,
    };
    p.rect_filled(cover_draw_rect, cover_radius, fill);

    let spine_w = (cover_draw_rect.width() * 0.21).clamp(5.0, 16.0);
    let spine_rect = Rect::from_min_size(
        cover_draw_rect.min,
        Vec2::new(spine_w, cover_draw_rect.height()),
    );
    let spine_fill = crate::motion::lerp_color(
        fill,
        if t.is_dark { t.field_bg } else { t.border },
        if t.is_dark { 0.35 } else { 0.22 },
    );
    p.rect_filled(
        spine_rect,
        CornerRadius {
            nw: r_spine as u8,
            sw: r_spine as u8,
            ne: 0,
            se: 0,
        },
        spine_fill,
    );
    let seam_stroke = Stroke::new(
        1.0,
        crate::motion::lerp_color(
            t.border.gamma_multiply(0.65),
            t.accent.gamma_multiply(0.65),
            hover_t,
        ),
    );
    p.add(egui::Shape::dashed_line(
        &[
            pos2(spine_rect.right(), cover_draw_rect.top() + 3.0),
            pos2(spine_rect.right(), showcase_rect.bottom() - 1.0),
        ],
        seam_stroke,
        4.0,
        3.5,
    ));

    let cover_pts =
        rounded_rect_asym_outline_points(cover_draw_rect.shrink(0.75), r_spine, r_outer);
    p.add(egui::Shape::dashed_line(&cover_pts, dash_stroke, 5.5, 4.0));

    // Centered circular '+' badge on the front cover face (matching New Folder's badge).
    let face_w = (cover_draw_rect.right() - spine_rect.right()).max(24.0);
    let badge_d = (face_w * 0.52).clamp(26.0, 38.0).round();
    let badge_center = pos2(
        ((spine_rect.right() + cover_draw_rect.right()) * 0.5).round(),
        ((cover_draw_rect.top() + showcase_rect.bottom()) * 0.5).round(),
    );
    let badge_fill = crate::motion::lerp_color(
        if t.is_dark { t.field_bg } else { t.toolbar_bg },
        t.accent_soft,
        hover_t,
    );
    p.circle_filled(badge_center, badge_d * 0.5, badge_fill);
    let icon_dim = (badge_d * 0.48).round();
    paint_icon(
        &p,
        Rect::from_center_size(badge_center, Vec2::splat(icon_dim)),
        Icon::Plus,
        t.accent,
    );
}

fn draw_create_notebook_card(
    app: &mut PaperCraftApp,
    ui: &mut egui::Ui,
    card_w: f32,
    t: &Tokens,
) -> Rect {
    let hover_id = ui.make_persistent_id("papercraft_home_create_card_hover");
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(card_w, CARD_HEIGHT), Sense::click());
    let hover_t = crate::motion::hover_factor(ui.ctx(), hover_id, resp.hovered());

    let base_fill = if t.is_dark {
        crate::motion::lerp_color(t.panel_bg, t.field_bg, 0.25)
    } else {
        crate::motion::lerp_color(t.panel_bg, t.toolbar_bg, 0.35)
    };
    let hover_fill = crate::motion::lerp_color(base_fill, t.accent_soft, 0.45);
    let fill = crate::motion::lerp_color(base_fill, hover_fill, hover_t);
    let dash_stroke = Stroke::new(1.25, crate::motion::lerp_color(t.border, t.accent, hover_t));

    let info_bar_rect = Rect::from_min_max(
        pos2(rect.left(), rect.bottom() - NOTEBOOK_INFO_BAR_HEIGHT),
        rect.max,
    );
    let showcase_rect = Rect::from_min_max(rect.min, pos2(rect.right(), info_bar_rect.top()));

    if ui.is_rect_visible(rect) {
        paint_create_notebook_silhouette(ui, showcase_rect, hover_t, fill, dash_stroke, t);

        let p = ui.painter();
        let bar_r = 14.0_f32;
        p.rect_filled(info_bar_rect, CornerRadius::same(bar_r as u8), fill);
        let bar_pts = rounded_rect_asym_outline_points(info_bar_rect.shrink(0.75), bar_r, bar_r);
        p.add(egui::Shape::dashed_line(&bar_pts, dash_stroke, 5.5, 4.0));

        let inner_bar = info_bar_rect.shrink2(Vec2::new(14.0, f32::from(CARD_MARGIN)));
        let title_color = crate::motion::lerp_color(t.text, t.accent, hover_t);
        let title_galley = egui::WidgetText::from(
            RichText::new("New Notebook")
                .size(14.0)
                .strong()
                .color(title_color),
        )
        .into_galley(
            ui,
            Some(egui::TextWrapMode::Truncate),
            inner_bar.width(),
            egui::TextStyle::Body,
        );
        let sub_galley = egui::WidgetText::from(
            RichText::new("Pick a cover, paper ruling, and sheet tint")
                .size(11.5)
                .color(t.text_muted),
        )
        .into_galley(
            ui,
            Some(egui::TextWrapMode::Truncate),
            inner_bar.width(),
            egui::TextStyle::Body,
        );
        let stack_h = title_galley.size().y + 3.0 + sub_galley.size().y;
        let top_y = (inner_bar.top() + ((inner_bar.height() - stack_h) * 0.5).max(0.0)).round();
        let title_x = (inner_bar.center().x - title_galley.size().x * 0.5).round();
        let sub_x = (inner_bar.center().x - sub_galley.size().x * 0.5).round();
        let sub_y = (top_y + title_galley.size().y + 3.0).round();
        p.galley(pos2(title_x, top_y), title_galley, title_color);
        p.galley(pos2(sub_x, sub_y), sub_galley, t.text_muted);
    }

    if resp
        .on_hover_cursor(egui::CursorIcon::PointingHand)
        .on_hover_text("Create a new multi-page notebook")
        .clicked()
    {
        modal::open(app, ActiveModal::NewNotebook);
    }
    rect
}

fn draw_home_pdf_error_alert(
    app: &mut PaperCraftApp,
    ui: &mut egui::Ui,
    message: &str,
    t: &Tokens,
) {
    let mut dismiss = false;
    egui::Frame::NONE
        .fill(t.danger_bg)
        .stroke(Stroke::new(1.0, t.danger_border))
        .corner_radius(CornerRadius::same(8))
        .inner_margin(Margin::symmetric(12, 8))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 8.0;
                let (icon_rect, _) = ui.allocate_exact_size(Vec2::splat(16.0), Sense::hover());
                paint_icon(ui.painter(), icon_rect, Icon::AlertCircle, t.danger_fg);
                let msg_max_w = (ui.available_width() - 56.0).max(80.0);
                ui.scope(|ui| {
                    ui.set_max_width(msg_max_w);
                    ui.add(
                        egui::Label::new(RichText::new(message).size(12.0).color(t.danger_fg))
                            .wrap(),
                    );
                });
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if icon_button(ui, Icon::Close, None, false, true, t)
                        .on_hover_text("Dismiss PDF import error")
                        .clicked()
                    {
                        dismiss = true;
                    }
                });
            });
        });
    if dismiss {
        app.view.pdf_import_error = None;
    }
}

#[derive(Clone, Copy)]
enum ShowcaseLayout {
    FloatingOnBar,
    CompactWell,
}

struct ShowcasePalette<'a> {
    theme: papercraft_doc::UiTheme,
    auto_contrast: bool,
    t: &'a Tokens,
}

fn paint_showcase_page_sheet(
    ui: &egui::Ui,
    p: &egui::Painter,
    sheet_rect: Rect,
    doc: &Document,
    hover_t: f32,
    palette: &ShowcasePalette<'_>,
) {
    let t = palette.t;
    if doc.page_count() > 1 {
        let stack_rect = sheet_rect.translate(Vec2::new(3.0, 3.0));
        p.rect_filled(stack_rect, 4.0, t.field_bg);
        p.rect_stroke(
            stack_rect,
            4.0,
            Stroke::new(1.0, t.border),
            StrokeKind::Inside,
        );
    }
    p.rect_filled(
        sheet_rect.translate(Vec2::new(0.0, 2.0)),
        4.0,
        Color32::from_black_alpha(18),
    );
    doc.with_resolved_page(0, |first_page| {
        let has_backdrop =
            first_page.pdf_backdrop.is_some() || first_page.custom_image_backdrop.is_some();
        let is_pdf = first_page.pdf_backdrop.is_some();
        let eff_contrast = palette.auto_contrast && !is_pdf;
        let eff_paper_color = if is_pdf {
            papercraft_doc::PaperColor::PureWhite
        } else {
            first_page.paper_color
        };
        let eff_tpl = if has_backdrop {
            papercraft_doc::PaperTemplate::Blank
        } else {
            first_page.paper_template
        };
        let paper_colors = eff_paper_color.resolved_colors(palette.theme, eff_contrast);
        let border_color = crate::motion::lerp_color(t.border, t.accent, hover_t);
        paint_paper_preview_colors(p, sheet_rect, eff_tpl, paper_colors, border_color);
        if has_backdrop {
            crate::pdf_view::paint_page_pdf_backdrop_if_present(
                ui.ctx(),
                p,
                sheet_rect,
                doc,
                first_page,
                240,
            );
        }
        paint_thumbnail_strokes_cached(
            ui,
            sheet_rect,
            first_page,
            (doc.created_at_ms, doc.title.as_str()),
            palette.theme,
            eff_contrast,
        );
    });
}

fn paint_notebook_card_showcase(
    ui: &egui::Ui,
    well_rect: Rect,
    doc: &Document,
    hover_t: f32,
    layout: ShowcaseLayout,
    palette: ShowcasePalette<'_>,
) {
    let t = palette.t;
    match layout {
        ShowcaseLayout::FloatingOnBar => {
            let p = ui.painter().with_clip_rect(well_rect);
            let (sheet_rect, cover_rect) = floating_showcase_rects(well_rect, hover_t);
            paint_showcase_page_sheet(ui, &p, sheet_rect, doc, hover_t, &palette);
            p.rect_filled(
                cover_rect.translate(Vec2::new(-3.0, 2.0)),
                CornerRadius::same(7),
                Color32::from_black_alpha(if t.is_dark { 60 } else { 26 }),
            );
            paint_hardcover_book_cover(&p, cover_rect, doc.cover, Some(&doc.title), t.border);
        }
        ShowcaseLayout::CompactWell => {
            let p = ui.painter();
            let well_fill = crate::motion::lerp_color(
                t.toolbar_bg,
                t.accent_soft.gamma_multiply(0.45),
                hover_t,
            );
            p.rect_filled(well_rect, CornerRadius::same(8), well_fill);

            let ideal_book_h = (well_rect.height() - 22.0).clamp(78.0, 108.0);
            let pair_gap = (well_rect.width() * 0.065).clamp(8.0, 22.0).round();
            let max_pair_w = (well_rect.width() - NOTEBOOK_SYNC_BADGE_SIZE * 2.0 - 20.0).max(72.0);
            let max_book_w = ((max_pair_w - pair_gap) * 0.5).max(32.0);
            let book_w = (ideal_book_h * 0.72).min(max_book_w).round();
            let book_h = (book_w / 0.72).min(ideal_book_h).round();
            let sheet_h = (book_h * 0.96).round();
            let sheet_w = book_w;
            let total_w = book_w + pair_gap + sheet_w;
            let start_x = well_rect.center().x - total_w * 0.5;
            let book_y = well_rect.center().y - book_h * 0.5;
            let sheet_y = well_rect.center().y - sheet_h * 0.5;

            let sheet_rect =
                Rect::from_min_size(pos2(start_x, sheet_y), Vec2::new(sheet_w, sheet_h));
            paint_showcase_page_sheet(ui, p, sheet_rect, doc, hover_t, &palette);

            let cover_rect = Rect::from_min_size(
                pos2(start_x + sheet_w + pair_gap, book_y),
                Vec2::new(book_w, book_h),
            );
            paint_hardcover_book_cover(p, cover_rect, doc.cover, Some(&doc.title), t.border);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::Pos2;
    use papercraft_doc::{NotebookPreset, PenSettings, StrokeSample};

    fn run_home_frames(app: &mut PaperCraftApp, size: Vec2, frames: usize) -> HomeMetrics {
        let ctx = egui::Context::default();
        let mut metrics = HomeMetrics {
            header_rect: Rect::NOTHING,
            sidebar_rect: None,
            drawer_rect: None,
            content_rect: Rect::NOTHING,
            folder_tile_rects: Vec::new(),
            card_rects: Vec::new(),
            create_card_rect: None,
            first_card_actions_rect: Rect::NOTHING,
        };
        for _ in 0..frames {
            let raw = egui::RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, size)),
                ..Default::default()
            };
            let out = ctx.run_ui(raw, |ui| {
                crate::theme::apply_light_visuals(ui.ctx());
                metrics = show_inner(app, ui);
            });
            out.drop_without_applying_deltas();
        }
        metrics
    }

    #[test]
    fn home_screen_renders_all_notebooks_without_overlap_at_min_and_wide_sizes() {
        let mut app = PaperCraftApp::default();
        for preset in [
            NotebookPreset::LectureCornell,
            NotebookPreset::EngineeringGrid,
            NotebookPreset::SketchBlank,
            NotebookPreset::MidnightSlate,
        ] {
            let _ = app
                .session
                .execute("notebook.create", &json!({ "preset": preset }));
        }
        app.session.commit_raw_stroke(
            PenSettings::fountain_pen(),
            vec![
                StrokeSample::from_xy_pressure(50.0, 50.0, 0.5),
                StrokeSample::from_xy_pressure(240.0, 120.0, 0.8),
            ],
        );

        for size in [Vec2::new(1280.0, 800.0), Vec2::new(840.0, 560.0)] {
            let m = run_home_frames(&mut app, size, 2);
            assert_eq!(m.card_rects.len(), 5);
            assert!(m.create_card_rect.is_some());
            for (i, a) in m.card_rects.iter().enumerate() {
                assert!(a.top() >= m.header_rect.bottom() - 0.5);
                assert!(a.width() >= 170.0 && a.height() >= 230.0);
                for b in m.card_rects.iter().skip(i + 1) {
                    assert!(
                        !a.intersects(*b),
                        "cards {a:?} and {b:?} overlapped at viewport {size:?}"
                    );
                }
            }
        }
    }

    #[test]
    fn search_filter_matches_title_cover_and_paper_template() {
        let mut app = PaperCraftApp::default();
        let _ = app.session.execute(
            "notebook.create",
            &json!({ "preset": "EngineeringGrid", "title": "Physics Lab" }),
        );
        let _ = app.session.execute(
            "notebook.create",
            &json!({ "preset": "LectureCornell", "title": "World History" }),
        );

        assert_eq!(matching_notebook_indices(&app).len(), 3);

        app.view.library_search = "physics".to_string();
        assert_eq!(matching_notebook_indices(&app), vec![1]);

        app.view.library_search = "cornell".to_string();
        assert_eq!(matching_notebook_indices(&app), vec![2]);

        app.view.library_search = "nonexistent-book".to_string();
        assert!(matching_notebook_indices(&app).is_empty());

        let m = run_home_frames(&mut app, Vec2::new(1024.0, 720.0), 2);
        assert!(m.card_rects.is_empty());
        assert!(m.create_card_rect.is_none());
    }

    #[test]
    fn clicking_notebook_card_selects_and_opens_that_notebook_in_editor() {
        let mut app = PaperCraftApp::default();
        let _ = app.session.execute(
            "notebook.create",
            &json!({ "preset": "EngineeringGrid", "title": "Circuit Design" }),
        );
        let _ = app
            .session
            .execute("notebook.select", &json!({ "index": 0 }));
        assert_eq!(app.view.screen, crate::AppScreen::Home);
        assert_eq!(app.session.active_notebook, 0);

        let ctx = egui::Context::default();
        let target_slot = matching_notebook_indices(&app)
            .iter()
            .position(|&idx| idx == 1)
            .expect("second notebook should appear in home list");
        let mut target_card = Rect::NOTHING;
        for _ in 0..2 {
            let raw = egui::RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(1280.0, 800.0))),
                ..Default::default()
            };
            let out = ctx.run_ui(raw, |ui| {
                crate::theme::apply_light_visuals(ui.ctx());
                let m = show_inner(&mut app, ui);
                target_card = m.card_rects[target_slot];
            });
            out.drop_without_applying_deltas();
        }

        // Click the upper showcase/title area of the "Circuit Design" notebook card.
        let click_pos = pos2(target_card.center().x, target_card.top() + 56.0);
        for (pressed, time) in [(true, 0.1), (false, 0.2)] {
            let raw = egui::RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(1280.0, 800.0))),
                time: Some(time),
                events: vec![
                    egui::Event::PointerMoved(click_pos),
                    egui::Event::PointerButton {
                        pos: click_pos,
                        button: egui::PointerButton::Primary,
                        pressed,
                        modifiers: egui::Modifiers::NONE,
                    },
                ],
                ..Default::default()
            };
            let out = ctx.run_ui(raw, |ui| {
                crate::theme::apply_light_visuals(ui.ctx());
                let _ = show_inner(&mut app, ui);
            });
            out.drop_without_applying_deltas();
        }

        assert_eq!(app.view.screen, crate::AppScreen::Editor);
        assert_eq!(app.session.active_notebook, 1);
        assert_eq!(app.session.doc.title, "Circuit Design");
    }

    #[test]
    fn toolbar_read_only_button_replaces_library_return_and_toggles_lock() {
        let mut app = PaperCraftApp::default();
        crate::open_notebook_in_editor(&mut app, 0);
        assert_eq!(app.view.screen, crate::AppScreen::Editor);
        assert!(!app.session.is_read_only());

        let ctx = egui::Context::default();
        let mut lock_btn_pos = None;
        let row_h = crate::icons::TOOLBAR_CONTROL_HEIGHT;
        for _ in 0..2 {
            let raw = egui::RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(1280.0, 800.0))),
                ..Default::default()
            };
            let out = ctx.run_ui(raw, |ui| {
                crate::theme::apply_light_visuals(ui.ctx());
                crate::toolbar::show(&mut app, ui);
            });
            // Locate the square 36x36 Read-Only lock button right of the left edge tab.
            let mut square_btns = Vec::new();
            fn find_left_squares(shape: &egui::Shape, row_h: f32, out: &mut Vec<Rect>) {
                match shape {
                    egui::Shape::Rect(rs)
                        if rs.rect.left() > 40.0
                            && rs.rect.left() < 120.0
                            && (rs.rect.width() - row_h).abs() <= 1.0
                            && (rs.rect.height() - row_h).abs() <= 1.0 =>
                    {
                        out.push(rs.rect);
                    }
                    egui::Shape::Vec(items) => {
                        for item in items {
                            find_left_squares(item, row_h, out);
                        }
                    }
                    _ => {}
                }
            }
            for clipped in &out.shapes {
                find_left_squares(&clipped.shape, row_h, &mut square_btns);
            }
            lock_btn_pos = square_btns
                .into_iter()
                .min_by(|a, b| a.left().total_cmp(&b.left()))
                .map(|r| r.center());
            out.drop_without_applying_deltas();
        }

        let lock_btn_pos =
            lock_btn_pos.expect("expected icon-only Read-Only button in editor toolbar");
        let click_lock = |t_base: f64, app: &mut PaperCraftApp| {
            for (pressed, time) in [(true, t_base), (false, t_base + 0.1)] {
                let raw = egui::RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(1280.0, 800.0))),
                    time: Some(time),
                    events: vec![
                        egui::Event::PointerMoved(lock_btn_pos),
                        egui::Event::PointerButton {
                            pos: lock_btn_pos,
                            button: egui::PointerButton::Primary,
                            pressed,
                            modifiers: egui::Modifiers::NONE,
                        },
                    ],
                    ..Default::default()
                };
                let out = ctx.run_ui(raw, |ui| {
                    crate::theme::apply_light_visuals(ui.ctx());
                    crate::toolbar::show(app, ui);
                });
                out.drop_without_applying_deltas();
            }
        };

        click_lock(0.1, &mut app);
        assert!(app.session.is_read_only());
        assert_eq!(app.view.screen, crate::AppScreen::Editor);

        click_lock(0.3, &mut app);
        assert!(!app.session.is_read_only());
        assert_eq!(app.view.screen, crate::AppScreen::Editor);
    }

    #[test]
    fn header_height_matches_editor_toolbar_and_stays_stable() {
        let mut app = PaperCraftApp::default();
        let _ = app.session.execute(
            "notebook.create",
            &json!({ "preset": "EngineeringGrid", "title": "A" }),
        );
        let _ = app.session.execute(
            "notebook.create",
            &json!({
                "preset": "LectureCornell",
                "title": "Very Long Multi-Semester Differential Geometry Notebook Title"
            }),
        );

        let wide = Vec2::new(1920.0, 1080.0);
        let home_metrics = run_home_frames(&mut app, wide, 2);

        let run_toolbar = |app: &mut PaperCraftApp| -> Rect {
            let ctx = egui::Context::default();
            let mut tb_rect = Rect::NOTHING;
            for _ in 0..2 {
                let raw = egui::RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, wide)),
                    ..Default::default()
                };
                let out = ctx.run_ui(raw, |ui| {
                    crate::theme::apply_light_visuals(ui.ctx());
                    tb_rect = crate::toolbar::show_inner(app, ui);
                });
                out.drop_without_applying_deltas();
            }
            tb_rect
        };

        crate::open_notebook_in_editor(&mut app, 1);
        let short_tb = run_toolbar(&mut app);
        assert!(
            home_metrics.header_rect.height() >= 44.0 && home_metrics.header_rect.height() <= 56.0,
            "home header should match enlarged toolbar height, got {:.1}",
            home_metrics.header_rect.height()
        );
        assert!(
            (home_metrics.header_rect.height() - short_tb.height()).abs() <= 1.0,
            "home header ({:.1}) and editor toolbar ({:.1}) heights must match",
            home_metrics.header_rect.height(),
            short_tb.height()
        );

        crate::open_notebook_in_editor(&mut app, 2);
        app.view.zoom = 1.55;
        let long_tb = run_toolbar(&mut app);
        assert!((short_tb.height() - long_tb.height()).abs() <= 0.5);
    }

    #[test]
    fn home_grid_cards_keep_constant_size_across_filters_and_viewports() {
        let mut app = PaperCraftApp::default();
        let titles = [
            "Short",
            "Calculus and Linear Algebra Lecture Notes",
            "Lab Journal",
            "Quarterly Architecture Plan",
        ];
        for (i, title) in titles.iter().enumerate() {
            let preset = if i % 2 == 0 {
                NotebookPreset::EngineeringGrid
            } else {
                NotebookPreset::LectureCornell
            };
            let _ = app.session.execute(
                "notebook.create",
                &json!({ "preset": preset, "title": title }),
            );
        }

        for size in [Vec2::new(1280.0, 800.0), Vec2::new(840.0, 560.0)] {
            let m = run_home_frames(&mut app, size, 2);
            let create = m.create_card_rect.expect("create card visible");
            let expected_w = create.width();
            assert!(
                expected_w >= MIN_CARD_WIDTH - 0.5,
                "expected create card width >= {MIN_CARD_WIDTH}, got {expected_w} (rect={create:?}) at {size:?}"
            );
            assert!(
                (create.height() - CARD_HEIGHT).abs() <= 1.0,
                "expected create card height {CARD_HEIGHT}, got {} (rect={create:?}) at {size:?}",
                create.height()
            );
            for card in &m.card_rects {
                assert!(
                    (card.width() - expected_w).abs() <= 1.0,
                    "expected uniform card width {expected_w}, got {} at {size:?}",
                    card.width()
                );
                assert!(
                    (card.height() - CARD_HEIGHT).abs() <= 1.0,
                    "expected uniform card height {CARD_HEIGHT}, got {} at {size:?}",
                    card.height()
                );
            }
            let grid_budget = (m.content_rect.width() - SCROLLBAR_RESERVE).max(0.0);
            let cols = ((grid_budget + CARD_GAP) / (expected_w + CARD_GAP))
                .round()
                .max(1.0);
            let filled_w = cols * expected_w + (cols - 1.0) * CARD_GAP;
            assert!(
                (filled_w - grid_budget).abs() <= 2.0,
                "expected cards to fill grid budget edge-to-edge at {size:?}: filled={filled_w}, grid_budget={grid_budget}"
            );
        }

        let wide = Vec2::new(1280.0, 800.0);
        let full = run_home_frames(&mut app, wide, 2);
        app.view.library_search = "Short".to_string();
        let filtered = run_home_frames(&mut app, wide, 2);
        assert_eq!(filtered.card_rects.len(), 1);
        assert!((filtered.card_rects[0].width() - full.card_rects[0].width()).abs() <= 0.5);
        assert!((filtered.card_rects[0].height() - full.card_rects[0].height()).abs() <= 0.5);
        assert!((filtered.card_rects[0].left() - full.card_rects[0].left()).abs() <= 0.5);
    }

    #[test]
    fn trash_view_only_offers_restore_and_has_no_delete_button() {
        let mut app = PaperCraftApp::default();
        app.session
            .execute(
                "notebook.create",
                &json!({ "preset": "SketchBlank", "title": "Sketchbook" }),
            )
            .unwrap();
        app.session
            .execute("notebook.delete", &json!({ "index": 1 }))
            .unwrap();
        assert_eq!(app.session.trashed_notebooks.len(), 1);

        app.view.library_show_trash = true;
        let ctx = egui::Context::default();
        let mut rendered = String::new();
        let mut card_rect = Rect::NOTHING;
        for _ in 0..2 {
            let raw = egui::RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(1280.0, 800.0))),
                ..Default::default()
            };
            let out = ctx.run_ui(raw, |ui| {
                crate::theme::apply_light_visuals(ui.ctx());
                let m = show_inner(&mut app, ui);
                card_rect = m.card_rects[0];
            });
            rendered.clear();
            fn collect_text(shape: &egui::Shape, buf: &mut String) {
                match shape {
                    egui::Shape::Text(text) => {
                        buf.push_str(text.galley.text());
                        buf.push('\n');
                    }
                    egui::Shape::Vec(items) => {
                        for s in items {
                            collect_text(s, buf);
                        }
                    }
                    _ => {}
                }
            }
            for clipped in &out.shapes {
                collect_text(&clipped.shape, &mut rendered);
            }
            out.drop_without_applying_deltas();
        }

        assert!(
            rendered.contains("Restore"),
            "expected Restore button in Trash card, got:\n{rendered}"
        );
        assert!(
            !rendered.contains("Delete forever"),
            "Trash view must not expose permanent delete button, got:\n{rendered}"
        );
        assert!(
            !rendered.contains("remove it permanently"),
            "Trash subtitle must not mention manual permanent removal, got:\n{rendered}"
        );

        // Clicking Restore returns the notebook to the active library.
        let restore_pos = pos2(card_rect.left() + 48.0, card_rect.bottom() - 28.0);
        for (pressed, time) in [(true, 0.1), (false, 0.2)] {
            let raw = egui::RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(1280.0, 800.0))),
                time: Some(time),
                events: vec![
                    egui::Event::PointerMoved(restore_pos),
                    egui::Event::PointerButton {
                        pos: restore_pos,
                        button: egui::PointerButton::Primary,
                        pressed,
                        modifiers: egui::Modifiers::NONE,
                    },
                ],
                ..Default::default()
            };
            let out = ctx.run_ui(raw, |ui| {
                crate::theme::apply_light_visuals(ui.ctx());
                let _ = show_inner(&mut app, ui);
            });
            out.drop_without_applying_deltas();
        }
        assert!(app.session.trashed_notebooks.is_empty());
        assert!(!app.view.library_show_trash);
        assert!(
            app.session
                .notebooks
                .iter()
                .any(|nb| nb.title == "Sketchbook")
        );
    }

    #[test]
    fn folders_favorites_tags_sorting_and_list_view_work_in_home_library() {
        let mut app = PaperCraftApp::default();
        let _ = app.session.execute(
            "notebook.create",
            &json!({
                "title": "Zeta Notes",
                "folder_path": "School/Math",
                "favorite": true,
                "tags": ["calculus"],
            }),
        );
        let _ = app.session.execute(
            "notebook.create",
            &json!({
                "title": "Alpha Notes",
                "folder_path": "Work",
                "tags": ["planning"],
            }),
        );

        // Opening "School" renders its "Math" subfolder tile and direct notebooks; searching
        // inside "School" searches all nested subfolders too.
        crate::library_folders::set_scope(&mut app, LibraryScope::Folder("School".to_string()));
        assert!(matching_notebook_indices(&app).is_empty());
        let school_metrics = run_home_frames(&mut app, Vec2::new(1280.0, 800.0), 2);
        assert_eq!(school_metrics.folder_tile_rects.len(), 1);
        app.view.library_search = "zeta".to_string();
        assert_eq!(matching_notebook_indices(&app), vec![1]);
        app.view.library_search.clear();

        crate::library_folders::set_scope(
            &mut app,
            LibraryScope::Folder("School/Math".to_string()),
        );
        assert_eq!(matching_notebook_indices(&app), vec![1]);

        crate::library_folders::set_scope(&mut app, LibraryScope::Unfiled);
        assert_eq!(matching_notebook_indices(&app), vec![0]);

        crate::library_folders::set_scope(&mut app, LibraryScope::Favorites);
        assert_eq!(matching_notebook_indices(&app), vec![1]);

        crate::library_folders::set_scope(&mut app, LibraryScope::Tag("planning".to_string()));
        assert_eq!(matching_notebook_indices(&app), vec![2]);

        crate::library_folders::set_scope(&mut app, LibraryScope::All);
        let _ = app.session.execute(
            "library.setViewPrefs",
            &json!({
                "view_mode": "list",
                "sort_by": "name",
                "sort_ascending": true,
            }),
        );
        // Root Library only shows unfiled notebooks below Folders so filed notebooks are not duplicated.
        assert_eq!(matching_notebook_indices(&app), vec![0]);
        let root_m = run_home_frames(&mut app, Vec2::new(1100.0, 720.0), 2);
        assert_eq!(root_m.folder_tile_rects.len(), 2);
        assert_eq!(root_m.card_rects.len(), 1);
        assert!(root_m.create_card_rect.is_some());

        // Searching from Library searches across all folders and preserves sorting.
        app.view.library_search = "notes".to_string();
        let sorted = matching_notebook_indices(&app);
        let sorted_titles: Vec<&str> = sorted
            .iter()
            .map(|&idx| app.session.notebooks[idx].title.as_str())
            .collect();
        assert_eq!(
            sorted_titles,
            vec!["Zeta Notes", "Alpha Notes", "Quick Notes"]
        );

        let m = run_home_frames(&mut app, Vec2::new(1100.0, 720.0), 2);
        assert_eq!(m.card_rects.len(), 3);
        app.view.library_search.clear();
    }

    #[test]
    fn favorites_always_sort_first_in_sequence_across_sort_modes_and_toggles() {
        let mut app = PaperCraftApp::default();
        let _ = app
            .session
            .execute("notebook.create", &json!({ "title": "Alpha Book" }));
        let _ = app
            .session
            .execute("notebook.create", &json!({ "title": "Beta Book" }));
        let _ = app
            .session
            .execute("notebook.create", &json!({ "title": "Charlie Book" }));

        {
            let nb0 = std::sync::Arc::make_mut(&mut app.session.notebooks[0]);
            nb0.title = "Delta Book".to_string();
            nb0.favorite = false;
            nb0.created_at_ms = 4_000;
            nb0.updated_at_ms = 4_000;

            let nb1 = std::sync::Arc::make_mut(&mut app.session.notebooks[1]);
            nb1.favorite = true;
            nb1.created_at_ms = 2_000;
            nb1.updated_at_ms = 2_000;

            let nb2 = std::sync::Arc::make_mut(&mut app.session.notebooks[2]);
            nb2.favorite = false;
            nb2.created_at_ms = 1_000;
            nb2.updated_at_ms = 1_000;

            let nb3 = std::sync::Arc::make_mut(&mut app.session.notebooks[3]);
            nb3.favorite = false;
            nb3.created_at_ms = 3_000;
            nb3.updated_at_ms = 3_000;

            app.session.doc =
                std::sync::Arc::clone(&app.session.notebooks[app.session.active_notebook]);
        }

        let ordered_titles = |app: &PaperCraftApp| -> Vec<String> {
            matching_notebook_indices(app)
                .into_iter()
                .map(|idx| app.session.notebooks[idx].title.clone())
                .collect()
        };

        // Default ModifiedDate (Newest): existing favorite ranks ahead of newer non-favorite.
        assert_eq!(
            ordered_titles(&app),
            vec!["Alpha Book", "Delta Book", "Charlie Book", "Beta Book"]
        );

        // Favoriting "Beta Book" places both favorites first in sequence.
        app.session
            .execute(
                "notebook.setMetadata",
                &json!({ "index": 2, "favorite": true }),
            )
            .expect("favoriting Beta Book should succeed");
        assert_eq!(
            ordered_titles(&app),
            vec!["Beta Book", "Alpha Book", "Delta Book", "Charlie Book"]
        );

        // Modifying a non-favorite newer than all favorites never pushes favorites down.
        let newer_ts = app.session.notebooks[2]
            .updated_at_ms
            .saturating_add(10_000);
        std::sync::Arc::make_mut(&mut app.session.notebooks[0]).updated_at_ms = newer_ts;
        assert_eq!(
            ordered_titles(&app),
            vec!["Beta Book", "Alpha Book", "Delta Book", "Charlie Book"]
        );

        // Unfavoriting "Beta Book" moves it behind the remaining favorite (and Delta Book keeps its newer timestamp).
        app.session
            .execute(
                "notebook.setMetadata",
                &json!({ "index": 2, "favorite": false }),
            )
            .expect("unfavoriting Beta Book should succeed");
        assert_eq!(
            ordered_titles(&app),
            vec!["Alpha Book", "Delta Book", "Beta Book", "Charlie Book"]
        );

        // Set distinct timestamps to verify every sort mode and direction keeps favorites first.
        {
            let nb0 = std::sync::Arc::make_mut(&mut app.session.notebooks[0]);
            nb0.updated_at_ms = 6_000;
            let nb2 = std::sync::Arc::make_mut(&mut app.session.notebooks[2]);
            nb2.favorite = true;
            nb2.updated_at_ms = 5_000;
            app.session.doc =
                std::sync::Arc::clone(&app.session.notebooks[app.session.active_notebook]);
        }

        let expected_orders = [
            (
                "modified_date",
                false,
                vec!["Beta Book", "Alpha Book", "Delta Book", "Charlie Book"],
            ),
            (
                "modified_date",
                true,
                vec!["Alpha Book", "Beta Book", "Charlie Book", "Delta Book"],
            ),
            (
                "created_date",
                false,
                vec!["Alpha Book", "Beta Book", "Delta Book", "Charlie Book"],
            ),
            (
                "created_date",
                true,
                vec!["Beta Book", "Alpha Book", "Charlie Book", "Delta Book"],
            ),
            (
                "name",
                true,
                vec!["Alpha Book", "Beta Book", "Charlie Book", "Delta Book"],
            ),
            (
                "name",
                false,
                vec!["Beta Book", "Alpha Book", "Delta Book", "Charlie Book"],
            ),
        ];

        for (sort_by, sort_ascending, expected) in expected_orders {
            app.session
                .execute(
                    "library.setViewPrefs",
                    &json!({ "sort_by": sort_by, "sort_ascending": sort_ascending }),
                )
                .expect("setting sort prefs should succeed");
            assert_eq!(
                ordered_titles(&app),
                expected,
                "mismatch for sort_by={sort_by}, sort_ascending={sort_ascending}"
            );
        }
    }

    #[test]
    fn home_grid_auto_layout_expands_columns_and_centers_symmetrically_on_wide_screens() {
        let mut app = PaperCraftApp::default();
        for i in 0..6 {
            let _ = app.session.execute(
                "notebook.create",
                &json!({ "preset": "EverydayLined", "title": format!("Book {i}") }),
            );
        }

        // At 1920px wide with the 280px Library sidebar: 6 columns fit in the 1640px content area.
        let full_hd = Vec2::new(1920.0, 1080.0);
        let m_hd = run_home_frames(&mut app, full_hd, 2);
        let sidebar_hd = m_hd
            .sidebar_rect
            .expect("sidebar must be visible on wide screen");
        assert!((sidebar_hd.width() - crate::STANDARD_SIDEBAR_WIDTH).abs() <= 0.5);
        assert_eq!(m_hd.card_rects.len(), 7);
        let row1_y = m_hd.card_rects[0].top();
        let row1_count = m_hd
            .card_rects
            .iter()
            .filter(|r| (r.top() - row1_y).abs() <= 1.0)
            .count();
        assert_eq!(
            row1_count, 6,
            "expected 6 cards in row 1 at 1920px beside sidebar, got {row1_count}"
        );
        let left_margin = m_hd.content_rect.left() - sidebar_hd.right();
        let right_margin = full_hd.x - m_hd.content_rect.right();
        assert!(
            (left_margin - right_margin).abs() <= 1.5,
            "expected symmetric centering beside sidebar at 1920px: left={left_margin}, right={right_margin}"
        );

        // At 1600px wide: 5 fluid columns fill the content budget cleanly without wasted side voids.
        let wide_1600 = Vec2::new(1600.0, 900.0);
        let m_1600 = run_home_frames(&mut app, wide_1600, 2);
        let sidebar_1600 = m_1600
            .sidebar_rect
            .expect("sidebar must be visible at 1600px");
        let left_1600 = m_1600.content_rect.left() - sidebar_1600.right();
        let right_1600 = wide_1600.x - m_1600.content_rect.right();
        assert!(
            left_1600 >= MIN_SIDE_PAD - 0.5,
            "expected left side_pad >= {MIN_SIDE_PAD}, got {left_1600}"
        );
        assert!(
            (left_1600 - right_1600).abs() <= 1.5,
            "expected symmetric margins at 1600px: left={left_1600}, right={right_1600}"
        );
        let row1_y_1600 = m_1600.card_rects[0].top();
        let row1_count_1600 = m_1600
            .card_rects
            .iter()
            .filter(|r| (r.top() - row1_y_1600).abs() <= 1.0)
            .count();
        assert_eq!(
            row1_count_1600, 5,
            "expected 5 columns in row 1 at 1600x900, got {row1_count_1600}"
        );
        let card_w_1600 = m_1600.card_rects[0].width();
        assert!(
            card_w_1600 >= MIN_CARD_WIDTH - 0.5,
            "expected expanded card width >= {MIN_CARD_WIDTH} at 1600x900, got {card_w_1600}"
        );
        let grid_budget_1600 = (m_1600.content_rect.width() - SCROLLBAR_RESERVE).max(0.0);
        let row1_span_1600 =
            row1_count_1600 as f32 * card_w_1600 + (row1_count_1600 - 1) as f32 * CARD_GAP;
        assert!(
            (row1_span_1600 - grid_budget_1600).abs() <= 2.0,
            "expected 5 cards + gaps to fill grid budget edge-to-edge: span={row1_span_1600}, grid_budget={grid_budget_1600}"
        );

        // Narrow viewport (480px) collapses sidebar into Browse menu and wraps cleanly.
        let narrow = Vec2::new(480.0, 640.0);
        let m_narrow = run_home_frames(&mut app, narrow, 2);
        assert!(m_narrow.sidebar_rect.is_none());
        assert!(m_narrow.content_rect.left() >= 0.0);
        assert!(m_narrow.content_rect.right() <= narrow.x + 0.5);
        assert!(m_narrow.content_rect.width() >= 400.0);

        assert_home_overlay_settings_responsive(&mut app);
    }

    fn assert_home_overlay_settings_responsive(app: &mut PaperCraftApp) {
        // Responsive check when Settings drawer overlays Home:
        // Opening Settings slides over the right edge without squeezing or reflowing the library grid.
        let m_880_closed = run_home_frames(app, Vec2::new(880.0, 640.0), 4);
        app.view.inspector_open = true;
        let m_940 = run_home_frames(app, Vec2::new(940.0, 640.0), 4);
        assert!(m_940.sidebar_rect.is_some());
        assert!((m_940.sidebar_rect.unwrap().width() - crate::STANDARD_SIDEBAR_WIDTH).abs() <= 0.5);
        assert!(m_940.drawer_rect.is_some());
        assert!(m_940.content_rect.width() >= 220.0);

        let m_880 = run_home_frames(app, Vec2::new(880.0, 640.0), 4);
        assert!(m_880.drawer_rect.is_some());
        assert!(
            (m_880.content_rect.width() - m_880_closed.content_rect.width()).abs() <= 0.5,
            "overlay Settings drawer at 880px should not squeeze or reflow the library grid"
        );
        assert!(m_880.content_rect.width() >= 420.0);

        let m_480_settings = run_home_frames(app, Vec2::new(480.0, 640.0), 4);
        assert!(m_480_settings.sidebar_rect.is_none());
        assert!(m_480_settings.drawer_rect.is_some());
        assert!(m_480_settings.header_rect.right() <= 480.5);
        assert!(m_480_settings.content_rect.right() <= 480.5);
        assert!(m_480_settings.drawer_rect.unwrap().right() <= 480.5);
    }

    #[test]
    fn home_tabs_and_sort_combo_share_uniform_28px_height_and_baseline() {
        let mut app = PaperCraftApp::default();
        let ctx = egui::Context::default();
        let mut bar_row_rect = Rect::NOTHING;
        let mut combo_rect = Rect::NOTHING;

        for _ in 0..2 {
            let raw = egui::RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(1280.0, 800.0))),
                ..Default::default()
            };
            let out = ctx.run_ui(raw, |ui| {
                crate::theme::apply_visuals(ui.ctx(), papercraft_doc::UiTheme::Light);
                let t = Tokens::light();
                bar_row_rect = ui
                    .horizontal(|ui| {
                        draw_browse_button(&mut app, ui, &t);
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            ui.spacing_mut().item_spacing.x = 6.0;
                            draw_library_view_switch(&mut app, ui, false, &t);
                            draw_library_sort_dir_switch(&mut app, ui, &t);
                            let resp = crate::theme::studio_combo_box(
                                ui,
                                "test_uniform_combo",
                                "Modified Date",
                                128.0,
                                |_| {},
                            )
                            .response;
                            combo_rect = resp.rect;
                        });
                    })
                    .response
                    .rect;
            });
            out.drop_without_applying_deltas();
        }

        assert!(
            (bar_row_rect.height() - 28.0).abs() <= 1.0,
            "expected 28px uniform bar height, got {}",
            bar_row_rect.height()
        );
        assert!(
            (combo_rect.height() - 28.0).abs() <= 1.0,
            "expected 28px uniform combo height, got {}",
            combo_rect.height()
        );
        assert!(
            (combo_rect.center().y - bar_row_rect.center().y).abs() <= 0.5,
            "expected combo ({:?}) vertically centered in bar row ({:?})",
            combo_rect,
            bar_row_rect
        );

        let m = run_home_frames(&mut app, Vec2::new(1280.0, 800.0), 2);
        let card = m.card_rects[0];
        let bottom_pad = card.bottom() - m.first_card_actions_rect.bottom();
        assert!(
            (bottom_pad - f32::from(CARD_MARGIN)).abs() <= 0.5,
            "expected card bottom action row anchored at {CARD_MARGIN}px margin, got {bottom_pad}"
        );
    }

    #[test]
    fn dragging_notebook_card_onto_sidebar_folder_moves_notebook() {
        let mut app = PaperCraftApp::default();
        app.session
            .execute("library.folder.create", &json!({ "path": "Projects" }))
            .unwrap();
        assert_eq!(app.session.notebooks[0].folder_path, "");

        let ctx = egui::Context::default();
        let viewport = Vec2::new(1280.0, 800.0);
        let mut m = HomeMetrics {
            header_rect: Rect::NOTHING,
            sidebar_rect: None,
            drawer_rect: None,
            content_rect: Rect::NOTHING,
            folder_tile_rects: Vec::new(),
            card_rects: Vec::new(),
            create_card_rect: None,
            first_card_actions_rect: Rect::NOTHING,
        };
        let mut target_folder_pos = None;
        for _ in 0..3 {
            let raw = egui::RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, viewport)),
                ..Default::default()
            };
            let out = ctx.run_ui(raw, |ui| {
                crate::theme::apply_light_visuals(ui.ctx());
                m = show_inner(&mut app, ui);
            });
            if let Some(sidebar) = m.sidebar_rect {
                for clipped in &out.shapes {
                    if let egui::Shape::Text(text) = &clipped.shape
                        && text.galley.text() == "Projects"
                        && sidebar.contains(text.pos)
                    {
                        target_folder_pos = Some(pos2(sidebar.center().x, text.pos.y + 6.0));
                    }
                }
            }
            out.drop_without_applying_deltas();
        }
        let drop_pos = target_folder_pos.expect("Projects folder row should render in sidebar");
        let start_pos = pos2(m.card_rects[0].center().x, m.card_rects[0].top() + 56.0);

        let steps = [
            (0.05, start_pos, Some(true)),
            (0.10, pos2(start_pos.x - 40.0, start_pos.y), None),
            (0.15, drop_pos, None),
            (0.20, drop_pos, Some(false)),
        ];
        for (time, pos, button) in steps {
            let mut events = vec![egui::Event::PointerMoved(pos)];
            if let Some(pressed) = button {
                events.push(egui::Event::PointerButton {
                    pos,
                    button: egui::PointerButton::Primary,
                    pressed,
                    modifiers: egui::Modifiers::NONE,
                });
            }
            let raw = egui::RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, viewport)),
                time: Some(time),
                events,
                ..Default::default()
            };
            let out = ctx.run_ui(raw, |ui| {
                crate::theme::apply_light_visuals(ui.ctx());
                let _ = show_inner(&mut app, ui);
            });
            out.drop_without_applying_deltas();
        }

        assert_eq!(app.session.notebooks[0].folder_path, "Projects");
        assert_eq!(app.view.screen, crate::AppScreen::Home);
    }

    #[test]
    fn empty_states_stay_button_free_while_actions_sit_in_section_header() {
        fn collect_content_text_rects(
            shapes: &[egui::epaint::ClippedShape],
            m: &HomeMetrics,
        ) -> Vec<(String, Rect)> {
            fn visit(shape: &egui::Shape, m: &HomeMetrics, out: &mut Vec<(String, Rect)>) {
                match shape {
                    egui::Shape::Text(text) => {
                        let r = text.visual_bounding_rect();
                        if r.left() >= m.content_rect.left() - 4.0
                            && r.top() >= m.header_rect.bottom() - 1.0
                        {
                            out.push((text.galley.text().to_string(), r));
                        }
                    }
                    egui::Shape::Vec(items) => {
                        for item in items {
                            visit(item, m, out);
                        }
                    }
                    _ => {}
                }
            }
            let mut out = Vec::new();
            for clipped in shapes {
                visit(&clipped.shape, m, &mut out);
            }
            out
        }

        fn click_at(ctx: &egui::Context, app: &mut PaperCraftApp, viewport: Vec2, pos: Pos2) {
            let t0 = ctx.input(|i| i.time);
            for (pressed, time) in [(true, t0 + 0.05), (false, t0 + 0.10)] {
                let raw = egui::RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, viewport)),
                    time: Some(time),
                    events: vec![
                        egui::Event::PointerMoved(pos),
                        egui::Event::PointerButton {
                            pos,
                            button: egui::PointerButton::Primary,
                            pressed,
                            modifiers: egui::Modifiers::NONE,
                        },
                    ],
                    ..Default::default()
                };
                let out = ctx.run_ui(raw, |ui| {
                    crate::theme::apply_light_visuals(ui.ctx());
                    let _ = show_inner(app, ui);
                });
                out.drop_without_applying_deltas();
            }
        }

        let mut app = PaperCraftApp::default();
        app.session
            .execute("library.folder.create", &json!({ "path": "test/mk" }))
            .unwrap();
        crate::library_folders::set_scope(&mut app, LibraryScope::Folder("test/mk".to_string()));

        let ctx = egui::Context::default();
        let viewport = Vec2::new(1280.0, 800.0);
        let mut metrics = HomeMetrics {
            header_rect: Rect::NOTHING,
            sidebar_rect: None,
            drawer_rect: None,
            content_rect: Rect::NOTHING,
            folder_tile_rects: Vec::new(),
            card_rects: Vec::new(),
            create_card_rect: None,
            first_card_actions_rect: Rect::NOTHING,
        };
        let mut content_texts = Vec::new();
        for _ in 0..2 {
            let raw = egui::RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, viewport)),
                ..Default::default()
            };
            let out = ctx.run_ui(raw, |ui| {
                crate::theme::apply_light_visuals(ui.ctx());
                metrics = show_inner(&mut app, ui);
            });
            content_texts = collect_content_text_rects(&out.shapes, &metrics);
            out.drop_without_applying_deltas();
        }

        // Empty folder without subfolders renders only the '+' New Notebook card instead of an empty block.
        assert!(
            !content_texts
                .iter()
                .any(|(txt, _)| txt == "\"mk\" is empty"),
            "empty folder should not render the large empty-state block"
        );
        let create_rect = metrics
            .create_card_rect
            .expect("expected '+' New Notebook card in empty folder");
        assert!(
            content_texts.iter().any(|(txt, r)| txt
                == "Pick a cover, paper ruling, and sheet tint"
                && create_rect.contains(r.center())),
            "expected '+' create card subtitle inside create_card_rect"
        );

        let import_pdf_matches: Vec<Rect> = content_texts
            .iter()
            .filter(|(txt, r)| txt == "Import PDF" && !create_rect.contains(r.center()))
            .map(|(_, r)| *r)
            .collect();
        assert_eq!(
            import_pdf_matches.len(),
            1,
            "expected single 'Import PDF' button in folder header, got {import_pdf_matches:?}"
        );
        assert!(
            import_pdf_matches[0].bottom() < create_rect.top(),
            "'Import PDF' header button ({:?}) must be above '+' card ({create_rect:?})",
            import_pdf_matches[0]
        );
        for forbidden in [
            "All Notebooks",
            "New Notebook Here",
            "New Subfolder",
            "Subfolder",
            "Rename",
            "Color",
            "Show All Notebooks",
            "Clear Search",
        ] {
            assert!(
                !content_texts.iter().any(|(txt, _)| txt == forbidden),
                "unexpected button '{forbidden}' rendered in content area"
            );
        }
        assert!(
            !content_texts
                .iter()
                .any(|(txt, r)| txt == "New Notebook" && !create_rect.contains(r.center())),
            "redundant 'New Notebook' button should not appear in folder header"
        );

        // Narrow viewport wraps Import PDF cleanly without overflowing content_rect.
        let narrow = Vec2::new(420.0, 640.0);
        for _ in 0..2 {
            let raw = egui::RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, narrow)),
                ..Default::default()
            };
            let out = ctx.run_ui(raw, |ui| {
                crate::theme::apply_light_visuals(ui.ctx());
                metrics = show_inner(&mut app, ui);
            });
            let narrow_texts = collect_content_text_rects(&out.shapes, &metrics);
            let mk_title_r = narrow_texts
                .iter()
                .find(|(txt, _)| txt == "mk")
                .expect("mk folder title")
                .1;
            let import_r = narrow_texts
                .iter()
                .find(|(txt, _)| txt == "Import PDF")
                .expect("Import PDF button")
                .1;
            assert!(
                import_r.top() > mk_title_r.bottom(),
                "expected narrow Import PDF button ({import_r:?}) to wrap below title ({mk_title_r:?})"
            );
            assert!(import_r.right() <= metrics.content_rect.right() + 2.0);
            out.drop_without_applying_deltas();
        }

        // Empty Search, Favorites, Unfiled, and Trash states also remain free of buttons.
        app.view.library_search = "nonexistent-query".to_string();
        let raw = egui::RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, viewport)),
            ..Default::default()
        };
        let out = ctx.run_ui(raw, |ui| {
            crate::theme::apply_light_visuals(ui.ctx());
            metrics = show_inner(&mut app, ui);
        });
        let search_texts = collect_content_text_rects(&out.shapes, &metrics);
        let no_match_y = search_texts
            .iter()
            .find(|(txt, _)| txt.contains("No notebooks match"))
            .expect("empty search title")
            .1
            .top();
        assert!(
            !search_texts
                .iter()
                .any(|(_, r)| r.top() >= no_match_y + 24.0
                    && [
                        "Clear Search",
                        "Show All Notebooks",
                        "New Notebook",
                        "Import PDF"
                    ]
                    .iter()
                    .any(|b| search_texts.iter().any(|(t, tr)| t == b && *tr == *r))),
            "empty search state should contain no buttons"
        );
        out.drop_without_applying_deltas();
        app.view.library_search.clear();

        // Settle one frame after clearing search so '+' card enters layout before clicking it.
        for _ in 0..2 {
            let out = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, viewport)),
                    ..Default::default()
                },
                |ui| {
                    crate::theme::apply_light_visuals(ui.ctx());
                    metrics = show_inner(&mut app, ui);
                },
            );
            out.drop_without_applying_deltas();
        }
        let create_rect = metrics
            .create_card_rect
            .expect("expected '+' card after clearing search");

        // Clicking '+' card in the empty folder opens NewNotebook targeted at that folder,
        // and clicking "Library" in the breadcrumb returns to All Notebooks.
        click_at(&ctx, &mut app, viewport, create_rect.center());
        assert_eq!(app.view.active_modal, Some(ActiveModal::NewNotebook));
        assert_eq!(app.view.new_notebook_folder, "test/mk");
        modal::close(&mut app);

        let library_crumb_pos = content_texts
            .iter()
            .find(|(txt, _)| txt == "Library")
            .expect("Library breadcrumb link")
            .1
            .center();
        click_at(&ctx, &mut app, viewport, library_crumb_pos);
        assert_eq!(current_scope(&app), LibraryScope::All);
    }

    #[test]
    fn import_pdf_is_the_only_section_header_button_and_hidden_in_trash() {
        fn header_button_rect(
            shapes: &[egui::epaint::ClippedShape],
            m: &HomeMetrics,
            label: &str,
        ) -> Option<Rect> {
            fn visit(shape: &egui::Shape, m: &HomeMetrics, label: &str) -> Option<Rect> {
                match shape {
                    egui::Shape::Text(text) if text.galley.text() == label => {
                        let r = text.visual_bounding_rect();
                        let in_card = m.create_card_rect.is_some_and(|c| c.contains(r.center()));
                        (!in_card && r.top() >= m.header_rect.bottom() - 1.0).then_some(r)
                    }
                    egui::Shape::Vec(items) => items.iter().find_map(|item| visit(item, m, label)),
                    _ => None,
                }
            }
            shapes.iter().find_map(|c| visit(&c.shape, m, label))
        }

        let pdf_pick_count = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let pdf_pick_count_hook = std::sync::Arc::clone(&pdf_pick_count);
        let hooks = crate::PlatformHooks {
            pick_open_file: Some(Box::new(move |kind| {
                assert_eq!(kind, crate::FileDialogKind::Pdf);
                pdf_pick_count_hook.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                None
            })),
            ..crate::PlatformHooks::default()
        };
        let mut app = PaperCraftApp::new(papercraft_engine::Session::default(), hooks);
        app.session
            .execute("library.folder.create", &json!({ "path": "Math" }))
            .unwrap();
        let ctx = egui::Context::default();
        let viewport = Vec2::new(1280.0, 800.0);
        let scopes = [
            LibraryScope::All,
            LibraryScope::Folder("Math".to_string()),
            LibraryScope::Favorites,
            LibraryScope::Unfiled,
            LibraryScope::Tag("work".to_string()),
            LibraryScope::Trash,
        ];
        for scope in scopes {
            crate::library_folders::set_scope(&mut app, scope.clone());
            let mut new_rect = None;
            let mut import_rect = None;
            let mut subfolder_rect = None;
            let mut rename_rect = None;
            let mut color_rect = None;
            let mut time = ctx.input(|i| i.time);
            for _ in 0..3 {
                time += 0.05;
                let raw = egui::RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, viewport)),
                    time: Some(time),
                    ..Default::default()
                };
                let mut metrics = None;
                let out = ctx.run_ui(raw, |ui| {
                    crate::theme::apply_light_visuals(ui.ctx());
                    metrics = Some(show_inner(&mut app, ui));
                });
                new_rect = metrics
                    .as_ref()
                    .and_then(|m| header_button_rect(&out.shapes, m, "New Notebook"));
                import_rect = metrics
                    .as_ref()
                    .and_then(|m| header_button_rect(&out.shapes, m, "Import PDF"));
                subfolder_rect = metrics
                    .as_ref()
                    .and_then(|m| header_button_rect(&out.shapes, m, "Subfolder"));
                rename_rect = metrics
                    .as_ref()
                    .and_then(|m| header_button_rect(&out.shapes, m, "Rename"));
                color_rect = metrics
                    .as_ref()
                    .and_then(|m| header_button_rect(&out.shapes, m, "Color"));
                out.drop_without_applying_deltas();
            }

            assert!(
                new_rect.is_none(),
                "redundant New Notebook header button must not render in {scope:?}"
            );
            assert!(
                subfolder_rect.is_none(),
                "redundant Subfolder header button must not render in {scope:?}"
            );
            assert!(
                rename_rect.is_none(),
                "redundant Rename header button must not render in {scope:?}"
            );
            assert!(
                color_rect.is_none(),
                "redundant Color header button must not render in {scope:?}"
            );

            if scope == LibraryScope::Trash {
                assert!(import_rect.is_none(), "Trash must not offer Import PDF");
                continue;
            }
            let import_r =
                import_rect.unwrap_or_else(|| panic!("missing Import PDF button in {scope:?}"));

            let before_picks = pdf_pick_count.load(std::sync::atomic::Ordering::Relaxed);
            let import_pos = import_r.center();
            for (pressed, dt) in [(true, 0.05), (false, 0.10)] {
                let raw = egui::RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, viewport)),
                    time: Some(time + dt),
                    events: vec![
                        egui::Event::PointerMoved(import_pos),
                        egui::Event::PointerButton {
                            pos: import_pos,
                            button: egui::PointerButton::Primary,
                            pressed,
                            modifiers: egui::Modifiers::NONE,
                        },
                    ],
                    ..Default::default()
                };
                let out = ctx.run_ui(raw, |ui| {
                    crate::theme::apply_light_visuals(ui.ctx());
                    let _ = show_inner(&mut app, ui);
                });
                out.drop_without_applying_deltas();
            }
            assert_eq!(
                pdf_pick_count.load(std::sync::atomic::Ordering::Relaxed),
                before_picks + 1,
                "clicking Import PDF in {scope:?} should open the PDF file picker"
            );
            assert_eq!(
                app.view.pdf_import_target,
                crate::PdfImportTarget::NewNotebook
            );
        }
    }

    #[test]
    fn home_scope_and_view_transitions_fade_calmly_without_shifting_layout() {
        let mut app = PaperCraftApp::default();
        app.session
            .execute(
                "notebook.create",
                &json!({ "title": "Studio Notes", "folder_path": "Projects/Active" }),
            )
            .unwrap();
        let ctx = egui::Context::default();
        let viewport = Vec2::new(1280.0, 800.0);

        let run_step = |ctx: &egui::Context,
                        app: &mut PaperCraftApp,
                        t: f64,
                        hover: Option<Pos2>|
         -> HomeMetrics {
            let events = hover
                .map(|p| vec![egui::Event::PointerMoved(p)])
                .unwrap_or_default();
            let raw = egui::RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, viewport)),
                time: Some(t),
                predicted_dt: 0.04,
                events,
                ..Default::default()
            };
            let mut m = HomeMetrics {
                header_rect: Rect::NOTHING,
                sidebar_rect: None,
                drawer_rect: None,
                content_rect: Rect::NOTHING,
                folder_tile_rects: Vec::new(),
                card_rects: Vec::new(),
                create_card_rect: None,
                first_card_actions_rect: Rect::NOTHING,
            };
            let out = ctx.run_ui(raw, |ui| {
                crate::theme::apply_light_visuals(ui.ctx());
                m = show_inner(app, ui);
            });
            out.drop_without_applying_deltas();
            m
        };

        // Initial render starts completely settled.
        let mut t = 0.0;
        let m0 = run_step(&ctx, &mut app, t, None);
        assert_eq!(app.view.motion.home_scope.opacity(), 1.0);
        assert_eq!(app.view.motion.home_view.opacity(), 1.0);

        // Switching scope starts a calm reveal fade on home_scope without double-fading home_view.
        crate::library_folders::set_scope(&mut app, LibraryScope::Folder("Projects".to_string()));
        t += 0.04;
        let m_mid = run_step(&ctx, &mut app, t, None);
        assert!(app.view.motion.home_scope.opacity() < 1.0);
        assert_eq!(app.view.motion.home_view.opacity(), 1.0);
        assert_eq!(m_mid.content_rect, m0.content_rect);
        assert_eq!(m_mid.folder_tile_rects.len(), 1);

        // Hovering the subfolder tile settles cleanly alongside the scope reveal.
        let tile_center = m_mid.folder_tile_rects[0].center();
        for _ in 0..5 {
            t += 0.04;
            let _ = run_step(&ctx, &mut app, t, Some(tile_center));
        }
        assert_eq!(app.view.motion.home_scope.opacity(), 1.0);

        // Switching Grid -> List triggers home_view fade while keeping home_scope steady at 1.0.
        app.session
            .execute("library.setViewPrefs", &json!({ "view_mode": "list" }))
            .unwrap();
        t += 0.04;
        let _ = run_step(&ctx, &mut app, t, None);
        assert_eq!(app.view.motion.home_scope.opacity(), 1.0);
        assert!(app.view.motion.home_view.opacity() < 1.0);

        for _ in 0..5 {
            t += 0.04;
            let _ = run_step(&ctx, &mut app, t, None);
        }
        assert_eq!(app.view.motion.home_view.opacity(), 1.0);
    }

    fn click_home_at(
        ctx: &egui::Context,
        app: &mut PaperCraftApp,
        viewport: Vec2,
        pos: Pos2,
        t0: f64,
    ) {
        for (pressed, time) in [(true, t0), (false, t0 + 0.04)] {
            let raw = egui::RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, viewport)),
                time: Some(time),
                predicted_dt: 0.04,
                events: vec![
                    egui::Event::PointerMoved(pos),
                    egui::Event::PointerButton {
                        pos,
                        button: egui::PointerButton::Primary,
                        pressed,
                        modifiers: egui::Modifiers::NONE,
                    },
                ],
                ..Default::default()
            };
            let out = ctx.run_ui(raw, |ui| {
                crate::theme::apply_light_visuals(ui.ctx());
                let _ = show_inner(app, ui);
            });
            out.drop_without_applying_deltas();
        }
    }

    fn collect_text_rects_from_shape(shape: &egui::Shape, out: &mut Vec<(String, Rect)>) {
        match shape {
            egui::Shape::Text(text) => {
                out.push((text.galley.text().to_string(), text.visual_bounding_rect()));
            }
            egui::Shape::Vec(items) => {
                for item in items {
                    collect_text_rects_from_shape(item, out);
                }
            }
            _ => {}
        }
    }

    fn settle_home_text_rects(
        ctx: &egui::Context,
        app: &mut PaperCraftApp,
        viewport: Vec2,
        t0: f64,
        frames: u32,
    ) -> Vec<(String, Rect)> {
        let mut out_rects = Vec::new();
        for f in 1..=frames {
            let raw = egui::RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, viewport)),
                time: Some(t0 + f as f64 * 0.03),
                predicted_dt: 0.03,
                ..Default::default()
            };
            let out = ctx.run_ui(raw, |ui| {
                crate::theme::apply_light_visuals(ui.ctx());
                let _ = show_inner(app, ui);
            });
            out_rects.clear();
            for clipped in &out.shapes {
                collect_text_rects_from_shape(&clipped.shape, &mut out_rects);
            }
            out.drop_without_applying_deltas();
        }
        out_rects
    }

    fn assert_home_profile_drawer_tabs_and_toggle(
        ctx: &egui::Context,
        app: &mut PaperCraftApp,
        viewport: Vec2,
        profile_tab_rect: Rect,
    ) {
        let inspector_texts = settle_home_text_rects(ctx, app, viewport, 0.10, 10);
        assert!(
            inspector_texts
                .iter()
                .any(|(label, _)| label == "Profile & Settings"),
            "expected Profile & Settings drawer when clicking Home Profile tab, got {inspector_texts:?}"
        );
        for expected_tab in ["Profile", "Sync", "Appearance", "System"] {
            assert!(
                inspector_texts
                    .iter()
                    .any(|(label, _)| label == expected_tab),
                "expected {expected_tab:?} tab in Home drawer, got {inspector_texts:?}"
            );
        }
        assert!(
            !inspector_texts.iter().any(|(label, _)| label == "Settings"),
            "Home drawer must not show separate Settings switch, got {inspector_texts:?}"
        );
        assert!(
            !inspector_texts.iter().any(|(label, _)| label == "Pen"),
            "Home drawer must not show Editor-only Pen tab, got {inspector_texts:?}"
        );
        assert!(
            inspector_texts
                .iter()
                .any(|(label, _)| label == "Add Account"),
            "expected Add Account button in Profile & Settings header, got {inspector_texts:?}"
        );

        let appearance_tab_pos = inspector_texts
            .iter()
            .find(|(label, _)| label == "Appearance")
            .map(|(_, r)| r.center())
            .expect("Appearance tab in Home drawer");
        click_home_at(ctx, app, viewport, appearance_tab_pos, 0.25);
        assert_eq!(
            app.view.account.profile_section,
            crate::account_modal::ProfileSection::Appearance
        );
        let appearance_texts = settle_home_text_rects(ctx, app, viewport, 0.30, 10);
        assert!(
            appearance_texts
                .iter()
                .any(|(label, _)| label == "App Scale"),
            "expected App Scale card on Home Appearance tab, got {appearance_texts:?}"
        );

        let system_tab_pos = appearance_texts
            .iter()
            .find(|(label, _)| label == "System")
            .map(|(_, r)| r.center())
            .expect("System tab in Home drawer");
        click_home_at(ctx, app, viewport, system_tab_pos, 0.50);
        assert_eq!(
            app.view.account.profile_section,
            crate::account_modal::ProfileSection::System
        );
        let system_texts = settle_home_text_rects(ctx, app, viewport, 0.55, 10);
        assert!(
            system_texts.iter().any(|(label, _)| label == "System Info"),
            "expected System Info card on Home System tab, got {system_texts:?}"
        );

        click_home_at(ctx, app, viewport, profile_tab_rect.center(), 0.75);
        assert!(!app.view.inspector_open);
    }

    #[test]
    fn home_header_renders_brand_logo_omits_new_notebook_and_toggles_profile_drawer() {
        let mut app = PaperCraftApp::default();
        app.session
            .execute(
                "library.folder.create",
                &json!({ "path": "School/Math", "color_hex": "#0D9488" }),
            )
            .unwrap();
        let ctx = egui::Context::default();
        let viewport = Vec2::new(1280.0, 800.0);

        let mut header_rect = Rect::NOTHING;
        let mut header_texts: Vec<(String, Rect)> = Vec::new();
        let mut right_edge_tab = None;
        let mut logo_tex_id = None;
        let mut logo_rect = None;
        for _ in 0..2 {
            let raw = egui::RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, viewport)),
                ..Default::default()
            };
            let out = ctx.run_ui(raw, |ui| {
                crate::theme::apply_light_visuals(ui.ctx());
                header_rect = show_inner(&mut app, ui).header_rect;
            });
            header_texts.clear();
            right_edge_tab = None;
            logo_tex_id = brand_logo_texture(&ctx).map(|t| t.id());
            logo_rect = None;
            fn visit(
                shape: &egui::Shape,
                header: Rect,
                logo_tex_id: Option<egui::TextureId>,
                out: &mut Vec<(String, Rect)>,
                edge_tab: &mut Option<Rect>,
                logo_rect: &mut Option<Rect>,
            ) {
                match shape {
                    egui::Shape::Text(text) => {
                        let r = text.visual_bounding_rect();
                        if header.contains(r.center()) {
                            out.push((text.galley.text().to_string(), r));
                        }
                    }
                    egui::Shape::Rect(rs)
                        if logo_tex_id.is_some_and(|id| rs.fill_texture_id() == id)
                            && header.contains(rs.rect.center()) =>
                    {
                        *logo_rect = Some(rs.rect);
                    }
                    egui::Shape::Rect(rs)
                        if header.contains(rs.rect.center())
                            && (rs.rect.height() - HEADER_ROW_HEIGHT).abs() <= 0.5
                            && rs.corner_radius.nw >= 14 =>
                    {
                        *edge_tab = Some(rs.rect);
                    }
                    egui::Shape::Mesh(mesh)
                        if logo_tex_id.is_some_and(|id| mesh.texture_id == id)
                            && header.contains(mesh.calc_bounds().center()) =>
                    {
                        *logo_rect = Some(mesh.calc_bounds());
                    }
                    egui::Shape::Vec(items) => {
                        for item in items {
                            visit(item, header, logo_tex_id, out, edge_tab, logo_rect);
                        }
                    }
                    _ => {}
                }
            }
            for clipped in &out.shapes {
                visit(
                    &clipped.shape,
                    header_rect,
                    logo_tex_id,
                    &mut header_texts,
                    &mut right_edge_tab,
                    &mut logo_rect,
                );
            }
            out.drop_without_applying_deltas();
        }

        assert_eq!(BRAND_BADGE_SIZE, HEADER_ROW_HEIGHT);
        assert!(
            logo_tex_id.is_some(),
            "expected embedded PaperCraft brand logo texture to load"
        );
        let logo_bounds = logo_rect.expect("expected brand logo mesh inside home header");
        assert!((logo_bounds.width() - HEADER_ROW_HEIGHT).abs() <= 0.5);
        assert!((logo_bounds.height() - HEADER_ROW_HEIGHT).abs() <= 0.5);
        if let Some(edge_r) = right_edge_tab {
            assert!((logo_bounds.top() - edge_r.top()).abs() <= 0.5);
            assert!((logo_bounds.bottom() - edge_r.bottom()).abs() <= 0.5);
        }
        assert!(
            header_texts.iter().any(|(label, _)| label == "Paper Craft"),
            "home header must display 'Paper Craft' brand wordmark, got {header_texts:?}"
        );
        assert!(
            header_texts
                .iter()
                .any(|(label, _)| label == "Notebooks Library"),
            "home header must keep 'Notebooks Library' subtitle next to logo, got {header_texts:?}"
        );
        assert!(
            !header_texts.iter().any(|(label, _)| matches!(
                label.as_str(),
                "New Notebook"
                    | "Import PDF"
                    | "Theme"
                    | "Package"
                    | "Open .pcraft"
                    | "Settings"
                    | "Profile"
                    | "Sign In"
            )),
            "home header buttons must be icon-only without text labels, got {header_texts:?}"
        );
        let profile_tab_rect = right_edge_tab.expect("expected Profile edge tab in home header");
        assert!(
            (header_rect.right() - profile_tab_rect.right()).abs() <= 2.5,
            "expected Profile edge tab flush to header right ({:.1}), got {:.1}",
            header_rect.right(),
            profile_tab_rect.right()
        );
        click_home_at(&ctx, &mut app, viewport, profile_tab_rect.center(), 0.05);
        assert!(app.view.inspector_open);
        assert_eq!(
            app.view.account.profile_section,
            crate::account_modal::ProfileSection::Accounts
        );
        assert_eq!(app.view.active_modal, None);

        assert_home_profile_drawer_tabs_and_toggle(&ctx, &mut app, viewport, profile_tab_rect);
    }

    #[test]
    fn tag_scope_header_stays_minimal_and_list_view_renders_colored_tags() {
        let mut app = PaperCraftApp::default();
        app.session
            .execute(
                "notebook.create",
                &json!({ "title": "Lecture Notes", "tags": ["example"] }),
            )
            .unwrap();
        app.session
            .execute(
                "library.tag.setColor",
                &json!({ "tag": "example", "color_hex": "#DC2626" }),
            )
            .unwrap();
        app.session
            .execute("library.setViewPrefs", &json!({ "view_mode": "list" }))
            .unwrap();
        crate::library_folders::set_scope(&mut app, LibraryScope::Tag("example".to_string()));

        let ctx = egui::Context::default();
        let viewport = Vec2::new(1280.0, 800.0);
        let mut color_btn_pos = None;
        let mut import_btn_pos = None;
        let mut saw_lecture_notes = false;
        for _ in 0..2 {
            let raw = egui::RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, viewport)),
                ..Default::default()
            };
            let out = ctx.run_ui(raw, |ui| {
                crate::theme::apply_light_visuals(ui.ctx());
                let _ = show_inner(&mut app, ui);
            });
            fn find_label(shape: &egui::Shape, target: &str, out: &mut Option<Pos2>) {
                match shape {
                    egui::Shape::Text(text) if text.galley.text() == target => {
                        *out = Some(text.visual_bounding_rect().center());
                    }
                    egui::Shape::Vec(items) => {
                        for item in items {
                            find_label(item, target, out);
                        }
                    }
                    _ => {}
                }
            }
            let mut lecture_pos = None;
            for clipped in &out.shapes {
                find_label(&clipped.shape, "Color", &mut color_btn_pos);
                find_label(&clipped.shape, "Import PDF", &mut import_btn_pos);
                find_label(&clipped.shape, "Lecture Notes", &mut lecture_pos);
            }
            saw_lecture_notes = lecture_pos.is_some();
            out.drop_without_applying_deltas();
        }

        assert!(
            color_btn_pos.is_none(),
            "redundant Color button should not clutter tag section header"
        );
        assert!(
            import_btn_pos.is_some(),
            "expected Import PDF button in tag section header"
        );
        assert!(saw_lecture_notes);
        assert_eq!(
            app.session.prefs.tag_color("example"),
            papercraft_color::Color::from_hex("#DC2626")
        );
    }

    #[test]
    fn home_header_shows_active_workspace_indicator_and_notebook_sync_badges() {
        fn collect_all(
            shape: &egui::Shape,
            out: &mut String,
            dot_colors: &mut Vec<Color32>,
            header: Rect,
        ) {
            match shape {
                egui::Shape::Text(text) => {
                    out.push_str(text.galley.text());
                    out.push('\n');
                }
                egui::Shape::Circle(circle)
                    if header.contains(circle.center) && (circle.radius - 3.0).abs() <= 0.4 =>
                {
                    dot_colors.push(circle.fill);
                }
                egui::Shape::Vec(items) => {
                    for item in items {
                        collect_all(item, out, dot_colors, header);
                    }
                }
                _ => {}
            }
        }

        fn render_home_snapshot(
            ctx: &egui::Context,
            app: &mut PaperCraftApp,
        ) -> (String, Vec<Color32>) {
            let viewport = Vec2::new(1280.0, 800.0);
            let mut text = String::new();
            let mut dots = Vec::new();
            for step in 0..3 {
                let raw = egui::RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, viewport)),
                    time: Some(f64::from(step) * 0.05),
                    predicted_dt: 0.05,
                    ..Default::default()
                };
                let out = ctx.run_ui(raw, |ui| {
                    crate::theme::apply_light_visuals(ui.ctx());
                    let m = show_inner(app, ui);
                    text.clear();
                    dots.clear();
                    let _ = m.header_rect;
                });
                let header_bounds = Rect::from_min_size(Pos2::ZERO, Vec2::new(viewport.x, 56.0));
                text.clear();
                dots.clear();
                for clipped in &out.shapes {
                    collect_all(&clipped.shape, &mut text, &mut dots, header_bounds);
                }
                out.drop_without_applying_deltas();
            }
            (text, dots)
        }

        let ctx = egui::Context::default();
        let mut app = PaperCraftApp::default();
        let t = Tokens::for_theme(app.session.prefs.theme);

        let (local_text, local_dots) = render_home_snapshot(&ctx, &mut app);
        assert!(
            !local_text.contains("Local · Personal"),
            "home sync button should be icon-only without pill text:\n{local_text}"
        );
        assert!(
            local_dots.contains(&egui::Color32::from_rgb(0x82, 0xCA, 0xF2)),
            "expected blue local status dot on header profile button, got {local_dots:?}"
        );
        for forbidden in [
            "On device",
            "Pending sync",
            "Cloud",
            "Synced to server",
            "Sync issue",
        ] {
            assert!(
                !local_text.contains(forbidden),
                "notebook card sync badge must be icon-only without {forbidden:?} text:\n{local_text}"
            );
        }

        let acct = papercraft_sync::ActiveAccountSession {
            server_url: papercraft_sync_protocol::DEFAULT_SERVER_URL.to_string(),
            user: papercraft_sync_protocol::UserProfile {
                user_id: "u-home".to_string(),
                email: Some("alex@example.com".to_string()),
                username: "alex".to_string(),
                display_name: "Alex".to_string(),
                created_at_ms: 1000,
                must_change_password: false,
            },
            access_token: "a".to_string(),
            refresh_token: "r".to_string(),
            access_expires_at_ms: 99_999,
            refresh_expires_at_ms: 99_999,
            device_name: "WinPC".to_string(),
            last_auth_ms: 1000,
            server_id: None,
        };
        let empty_pull = papercraft_sync_protocol::SyncPullResponse {
            server_cursor: 0,
            user: acct.user.clone(),
            notebooks: Vec::new(),
            folders: Vec::new(),
            studio_prefs: None,
        };
        app.session.enter_online_server_session(acct, empty_pull);
        app.session
            .execute("notebook.create", &json!({ "title": "Server Notes" }))
            .unwrap();

        let (server_text, server_dots) = render_home_snapshot(&ctx, &mut app);
        let expected_server_dot = crate::account_modal::header_status_dot_color(
            app.session.sync_status_summary().connection,
            &t,
        );
        assert!(
            !server_text.contains("alex@example.com"),
            "home sync button should be icon-only without email text:\n{server_text}"
        );
        assert!(
            server_dots.contains(&expected_server_dot),
            "expected server status dot ({expected_server_dot:?}) on header sync button, got {server_dots:?}"
        );
        for forbidden in [
            "On device",
            "Pending sync",
            "Cloud",
            "Synced to server",
            "Sync issue",
        ] {
            assert!(
                !server_text.contains(forbidden),
                "notebook card sync badge must be icon-only without {forbidden:?} text:\n{server_text}"
            );
        }
    }

    #[test]
    fn notebook_sync_badges_render_icon_only_with_slashed_gray_disabled_state() {
        let statuses = [
            EntitySyncStatus::LocalOnly,
            EntitySyncStatus::PendingPush,
            EntitySyncStatus::Synced,
            EntitySyncStatus::SyncError,
        ];
        for theme in [
            papercraft_doc::UiTheme::Light,
            papercraft_doc::UiTheme::Dark,
        ] {
            let t = Tokens::for_theme(theme);
            assert_eq!(
                crate::account_modal::notebook_status_sync_icon(EntitySyncStatus::LocalOnly),
                Icon::SyncOff
            );
            assert_eq!(
                crate::account_modal::notebook_status_badge_style(EntitySyncStatus::LocalOnly, &t)
                    .1,
                t.text_muted
            );
            assert_eq!(
                crate::account_modal::notebook_status_badge_style(EntitySyncStatus::Synced, &t).0,
                "Synced to server"
            );

            for status in statuses {
                let ctx = egui::Context::default();
                let mut text = String::new();
                let raw = egui::RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(320.0, 220.0))),
                    ..Default::default()
                };
                let out = ctx.run_ui(raw, |ui| {
                    crate::theme::apply_visuals(ui.ctx(), theme);
                    let well = Rect::from_min_size(pos2(16.0, 16.0), Vec2::new(220.0, 120.0));
                    paint_notebook_sync_corner_badge(ui, well, status, &t);
                    ui.horizontal(|ui| {
                        draw_notebook_sync_pill(ui, status, &t);
                    });
                });
                fn collect_text(shape: &egui::Shape, buf: &mut String) {
                    match shape {
                        egui::Shape::Text(txt) => buf.push_str(txt.galley.text()),
                        egui::Shape::Vec(items) => {
                            for item in items {
                                collect_text(item, buf);
                            }
                        }
                        _ => {}
                    }
                }
                for clipped in &out.shapes {
                    collect_text(&clipped.shape, &mut text);
                }
                let primitives = ctx.tessellate(out.shapes.clone(), 1.0);
                out.drop_without_applying_deltas();

                assert!(
                    text.is_empty(),
                    "expected zero written text for icon-only sync badge ({status:?}), got {text:?}"
                );
                let expected_fg = crate::account_modal::notebook_status_badge_style(status, &t).1;
                let has_fg_mesh = primitives.iter().any(|clipped| {
                    matches!(
                        &clipped.primitive,
                        egui::epaint::Primitive::Mesh(mesh)
                            if mesh.vertices.iter().any(|v| v.color == expected_fg)
                    )
                });
                assert!(
                    has_fg_mesh,
                    "expected icon mesh tinted with {expected_fg:?} for {status:?} in {theme:?}"
                );
            }
        }
    }

    #[test]
    fn notebook_cards_render_bordered_sync_icon_badge_with_theme_invariant_colors() {
        use papercraft_color::Color;
        use papercraft_doc::{InfiniteThemeConfig, UiTheme};

        let ctx = egui::Context::default();
        let mut app = PaperCraftApp::default();
        let folder_tree = Vec::new();
        let pink = Color::from_hex("#E11D48").unwrap();
        for base_theme in [UiTheme::Light, UiTheme::Dark] {
            let base_t = Tokens::for_theme(base_theme);
            let inf_t = Tokens::for_theme_with_infinite(
                base_theme,
                InfiniteThemeConfig {
                    enabled: true,
                    custom_color: Some(pink),
                    tint_intensity: 100.0,
                    ..InfiniteThemeConfig::default()
                },
            );
            let status = app.session.notebook_sync_status(0);
            let (_, expected_fg, expected_fill, expected_border) =
                crate::account_modal::notebook_status_badge_style(status, &base_t);
            assert_eq!(
                crate::account_modal::notebook_status_badge_style(status, &inf_t),
                (
                    crate::account_modal::notebook_status_badge_style(status, &base_t).0,
                    expected_fg,
                    expected_fill,
                    expected_border
                )
            );

            let raw = egui::RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(360.0, 280.0))),
                ..Default::default()
            };
            let out = ctx.run_ui(raw, |ui| {
                crate::theme::apply_visuals_with_infinite(
                    ui.ctx(),
                    base_theme,
                    InfiniteThemeConfig {
                        enabled: true,
                        custom_color: Some(pink),
                        tint_intensity: 100.0,
                        ..InfiniteThemeConfig::default()
                    },
                );
                draw_notebook_card(&mut app, ui, 0, 260.0, &folder_tree, &inf_t);
            });

            fn has_bordered_badge(shape: &egui::Shape, fill: Color32, border: Color32) -> bool {
                match shape {
                    egui::Shape::Rect(r) => {
                        r.fill == fill
                            && r.stroke.color == border
                            && r.stroke.width >= 0.9
                            && (r.rect.width() - INLINE_NOTEBOOK_SYNC_BADGE_SIZE).abs() <= 0.5
                    }
                    egui::Shape::Vec(items) => items
                        .iter()
                        .any(|item| has_bordered_badge(item, fill, border)),
                    _ => false,
                }
            }
            fn has_sync_dot(shape: &egui::Shape, fg: Color32) -> bool {
                match shape {
                    egui::Shape::Circle(c) => c.fill == fg && (c.radius - 3.5).abs() <= 0.5,
                    egui::Shape::Vec(items) => items.iter().any(|item| has_sync_dot(item, fg)),
                    _ => false,
                }
            }

            assert!(
                out.shapes.iter().any(|c| has_bordered_badge(
                    &c.shape,
                    expected_fill,
                    expected_border
                )),
                "expected 20px bordered sync icon badge on notebook card in {base_theme:?}"
            );
            assert!(
                !out.shapes
                    .iter()
                    .any(|c| has_sync_dot(&c.shape, expected_fg)),
                "notebook card must render bordered sync icon badge instead of sync circle dot"
            );
            let primitives = ctx.tessellate(out.shapes.clone(), 1.0);
            out.drop_without_applying_deltas();
            let has_icon_mesh = primitives.iter().any(|clipped| {
                matches!(
                    &clipped.primitive,
                    egui::epaint::Primitive::Mesh(mesh)
                        if mesh.vertices.iter().any(|v| v.color == expected_fg)
                )
            });
            assert!(
                has_icon_mesh,
                "expected sync icon mesh tinted with fixed {expected_fg:?} on notebook card"
            );
        }
    }

    #[test]
    fn sync_badge_centers_icon_symmetrically_across_scales_and_aligns_with_card_title() {
        let t = Tokens::dark();
        let (_, expected_fg, expected_fill, expected_border) =
            crate::account_modal::notebook_status_badge_style(EntitySyncStatus::PendingPush, &t);

        for ppp in [1.0_f32, 1.25, 1.5, 2.0] {
            for size in [INLINE_NOTEBOOK_SYNC_BADGE_SIZE, NOTEBOOK_SYNC_BADGE_SIZE] {
                let ctx = egui::Context::default();
                ctx.set_pixels_per_point(ppp);
                let out = ctx.run_ui(
                    egui::RawInput {
                        screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(120.0, 120.0))),
                        ..Default::default()
                    },
                    |ui| {
                        let rect = Rect::from_center_size(pos2(33.3, 41.7), Vec2::splat(size));
                        paint_notebook_sync_icon_badge(
                            ui.painter(),
                            rect,
                            EntitySyncStatus::PendingPush,
                            &t,
                        );
                    },
                );
                let effective_ppp = out.pixels_per_point;
                let badge_rect = out
                    .shapes
                    .iter()
                    .find_map(|c| match &c.shape {
                        egui::Shape::Rect(r)
                            if r.fill == expected_fill && r.stroke.color == expected_border =>
                        {
                            Some(r.rect)
                        }
                        _ => None,
                    })
                    .expect("expected snapped sync badge rect");

                let expected_px = (size * effective_ppp).round();
                assert!(
                    (badge_rect.width() * effective_ppp - expected_px).abs() <= 1e-3
                        && (badge_rect.height() * effective_ppp - expected_px).abs() <= 1e-3,
                    "badge rect {badge_rect:?} not snapped to {expected_px}px at ppp={effective_ppp}"
                );

                let primitives = ctx.tessellate(out.shapes.clone(), effective_ppp);
                out.drop_without_applying_deltas();
                let icon_rect = primitives
                    .iter()
                    .find_map(|clipped| {
                        let egui::epaint::Primitive::Mesh(mesh) = &clipped.primitive else {
                            return None;
                        };
                        if mesh.texture_id == egui::TextureId::default()
                            || !mesh.vertices.iter().any(|v| v.color == expected_fg)
                        {
                            return None;
                        }
                        let mut b = Rect::NOTHING;
                        for v in &mesh.vertices {
                            b.extend_with(v.pos);
                        }
                        Some(b)
                    })
                    .expect("expected tinted sync icon mesh");

                let left_pad = icon_rect.left() - badge_rect.left();
                let right_pad = badge_rect.right() - icon_rect.right();
                let top_pad = icon_rect.top() - badge_rect.top();
                let bottom_pad = badge_rect.bottom() - icon_rect.bottom();
                assert!(
                    (left_pad - right_pad).abs() * effective_ppp <= 0.05
                        && (top_pad - bottom_pad).abs() * effective_ppp <= 0.05,
                    "sync icon asymmetric inside badge at ppp={effective_ppp}, size={size}: L={left_pad}, R={right_pad}, T={top_pad}, B={bottom_pad}"
                );
                assert!(
                    icon_rect.width() >= size * 0.72,
                    "expected larger inner sync icon (>=72% of badge={size}), got {}",
                    icon_rect.width()
                );
            }
        }

        // Verify card title and 20px sync badge sit vertically aligned with optical title bounds.
        let ctx = egui::Context::default();
        let mut app = PaperCraftApp::default();
        let _ = app
            .session
            .execute("notebook.rename", &json!({ "title": "Daily Notebook" }));
        let expected_title = app.session.doc.title.clone();
        let card_status = app.session.notebook_sync_status(0);
        let (_, _, card_fill, card_border) =
            crate::account_modal::notebook_status_badge_style(card_status, &t);
        let folder_tree = Vec::new();
        let out = ctx.run_ui(
            egui::RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(360.0, 280.0))),
                ..Default::default()
            },
            |ui| {
                crate::theme::apply_visuals(ui.ctx(), papercraft_doc::UiTheme::Dark);
                draw_notebook_card(&mut app, ui, 0, 260.0, &folder_tree, &t);
            },
        );
        fn find_card_rects(
            shape: &egui::Shape,
            expected_title: &str,
            card_fill: Color32,
            card_border: Color32,
            badge_r: &mut Rect,
            title_r: &mut Rect,
        ) {
            match shape {
                egui::Shape::Rect(r)
                    if r.fill == card_fill
                        && r.stroke.color == card_border
                        && (r.rect.width() - INLINE_NOTEBOOK_SYNC_BADGE_SIZE).abs() <= 0.5 =>
                {
                    *badge_r = r.rect;
                }
                egui::Shape::Text(txt) if txt.galley.text() == expected_title => {
                    *title_r = Rect::from_min_size(txt.pos, txt.galley.size());
                }
                egui::Shape::Vec(items) => {
                    for item in items {
                        find_card_rects(
                            item,
                            expected_title,
                            card_fill,
                            card_border,
                            badge_r,
                            title_r,
                        );
                    }
                }
                _ => {}
            }
        }
        let mut badge_r = Rect::NOTHING;
        let mut title_r = Rect::NOTHING;
        for c in &out.shapes {
            find_card_rects(
                &c.shape,
                &expected_title,
                card_fill,
                card_border,
                &mut badge_r,
                &mut title_r,
            );
        }
        out.drop_without_applying_deltas();
        assert!(badge_r.is_positive() && title_r.is_positive());
        assert!(
            (badge_r.center().y - title_r.center().y).abs() <= 2.5
                && badge_r.right() < title_r.left(),
            "sync badge {badge_r:?} must align cleanly inline before title {title_r:?}"
        );
    }

    #[test]
    fn brand_wordmark_uses_display_font_and_theme_appropriate_craft_color() {
        let brand_cyan = Color32::from_rgb(0x82, 0xCA, 0xF2);
        for (theme, expected_craft_color) in [
            (papercraft_doc::UiTheme::Dark, brand_cyan),
            (papercraft_doc::UiTheme::Light, Color32::WHITE),
        ] {
            let mut app = PaperCraftApp::default();
            app.session
                .execute("theme.set", &json!({ "theme": theme }))
                .unwrap();
            let ctx = egui::Context::default();
            let viewport = Vec2::new(1280.0, 800.0);
            let mut header_rect = Rect::NOTHING;
            let mut wordmark_sections: Vec<(String, egui::FontFamily, Color32)> = Vec::new();
            for _ in 0..2 {
                let raw = egui::RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, viewport)),
                    ..Default::default()
                };
                let out = ctx.run_ui(raw, |ui| {
                    crate::theme::apply_visuals(ui.ctx(), theme);
                    header_rect = show_inner(&mut app, ui).header_rect;
                });
                wordmark_sections.clear();
                fn find_wordmark(
                    shape: &egui::Shape,
                    header: Rect,
                    out: &mut Vec<(String, egui::FontFamily, Color32)>,
                ) {
                    match shape {
                        egui::Shape::Text(text)
                            if header.contains(text.visual_bounding_rect().center())
                                && text.galley.text() == "Paper Craft" =>
                        {
                            let raw_text = text.galley.job.text.as_str();
                            for sec in &text.galley.job.sections {
                                if let Some(slice) =
                                    raw_text.get(sec.byte_range.start.0..sec.byte_range.end.0)
                                {
                                    out.push((
                                        slice.to_string(),
                                        sec.format.font_id.family.clone(),
                                        sec.format.color,
                                    ));
                                }
                            }
                        }
                        egui::Shape::Vec(items) => {
                            for item in items {
                                find_wordmark(item, header, out);
                            }
                        }
                        _ => {}
                    }
                }
                for clipped in &out.shapes {
                    find_wordmark(&clipped.shape, header_rect, &mut wordmark_sections);
                }
                out.drop_without_applying_deltas();
            }

            let expected_family = egui::FontFamily::Name(crate::BRAND_DISPLAY_FAMILY.into());
            let tokens = Tokens::for_theme(theme);
            let expected_sections = if tokens.header_fg == expected_craft_color {
                vec![(
                    "Paper Craft".to_string(),
                    expected_family,
                    expected_craft_color,
                )]
            } else {
                vec![
                    (
                        "Paper ".to_string(),
                        expected_family.clone(),
                        tokens.header_fg,
                    ),
                    ("Craft".to_string(), expected_family, expected_craft_color),
                ]
            };
            assert_eq!(
                wordmark_sections, expected_sections,
                "unexpected header wordmark styling for {theme:?}"
            );
        }
    }

    fn render_home_theme_view_modes(
        app: &mut PaperCraftApp,
        mut verify: impl FnMut(papercraft_doc::UiTheme, LibraryViewMode, &HomeMetrics, &str),
    ) {
        fn collect_all(shape: &egui::Shape, out: &mut String) {
            match shape {
                egui::Shape::Text(text) => {
                    out.push_str(text.galley.text());
                    out.push('\n');
                }
                egui::Shape::Vec(items) => {
                    for item in items {
                        collect_all(item, out);
                    }
                }
                _ => {}
            }
        }

        for theme in [
            papercraft_doc::UiTheme::Light,
            papercraft_doc::UiTheme::Dark,
        ] {
            app.session
                .execute("theme.set", &json!({ "theme": theme }))
                .unwrap();
            for view_mode in [LibraryViewMode::Grid, LibraryViewMode::List] {
                app.session
                    .execute("library.setViewPrefs", &json!({ "view_mode": view_mode }))
                    .unwrap();
                let ctx = egui::Context::default();
                let viewport = Vec2::new(1280.0, 800.0);
                let mut metrics = HomeMetrics {
                    header_rect: Rect::NOTHING,
                    sidebar_rect: None,
                    drawer_rect: None,
                    content_rect: Rect::NOTHING,
                    folder_tile_rects: Vec::new(),
                    card_rects: Vec::new(),
                    create_card_rect: None,
                    first_card_actions_rect: Rect::NOTHING,
                };
                let mut rendered_text = String::new();
                for step in 0..3 {
                    let raw = egui::RawInput {
                        screen_rect: Some(Rect::from_min_size(Pos2::ZERO, viewport)),
                        time: Some(f64::from(step) * 0.05),
                        predicted_dt: 0.05,
                        ..Default::default()
                    };
                    let out = ctx.run_ui(raw, |ui| {
                        crate::theme::apply_visuals(ui.ctx(), theme);
                        metrics = show_inner(app, ui);
                    });
                    rendered_text.clear();
                    for clipped in &out.shapes {
                        collect_all(&clipped.shape, &mut rendered_text);
                    }
                    out.drop_without_applying_deltas();
                }
                verify(theme, view_mode, &metrics, &rendered_text);
            }
        }
    }

    #[test]
    fn empty_clean_desktop_library_renders_without_demo_clutter_in_light_and_dark_themes() {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_nanos());
        let dir = std::env::temp_dir().join(format!(
            "papercraft_ui_empty_desktop_{}_{}",
            std::process::id(),
            nanos
        ));
        let _ = std::fs::remove_dir_all(&dir);
        struct TempDirGuard(std::path::PathBuf);
        impl Drop for TempDirGuard {
            fn drop(&mut self) {
                let _ = std::fs::remove_dir_all(&self.0);
            }
        }
        let _guard = TempDirGuard(dir.clone());

        let mut app = PaperCraftApp::new(
            papercraft_engine::Session::open_desktop_library(dir),
            crate::PlatformHooks::default(),
        );
        assert!(app.session.notebooks.is_empty());
        assert!(app.session.prefs.library_folders.is_empty());
        assert!(app.session.prefs.library_tag_colors.is_empty());

        render_home_theme_view_modes(&mut app, |theme, view_mode, metrics, rendered_text| {
            assert!(
                metrics.card_rects.is_empty(),
                "expected zero notebook cards on fresh desktop ({theme:?}, {view_mode:?})"
            );
            assert!(
                metrics.create_card_rect.is_some(),
                "expected New Notebook affordance on fresh desktop ({theme:?}, {view_mode:?})"
            );
            assert!(rendered_text.contains("Library"));
            assert!(rendered_text.contains("0 notebooks"));
            assert!(
                rendered_text.contains("New Notebook")
                    || rendered_text.contains("Create New Notebook...")
            );
            for demo in ["Sample Notebook", "Notes", "#example"] {
                assert!(
                    !rendered_text.contains(demo),
                    "demo item `{demo}` leaked onto clean desktop ({theme:?}, {view_mode:?}):\n{rendered_text}"
                );
            }
        });
    }

    #[test]
    fn web_demo_library_renders_single_notebook_folder_and_tag_in_light_and_dark_themes() {
        let mut app = PaperCraftApp::new(
            papercraft_engine::Session::open_web_storage(None),
            crate::PlatformHooks::default(),
        );
        app.view.active_modal = None;
        assert_eq!(app.session.notebooks.len(), 1);
        assert_eq!(app.session.prefs.library_folders, vec!["Notes".to_string()]);
        assert_eq!(app.session.prefs.library_folder_colors.len(), 1);
        assert_eq!(app.session.prefs.library_tag_colors.len(), 1);
        assert!(app.session.prefs.tag_color("example").is_some());

        render_home_theme_view_modes(&mut app, |theme, view_mode, metrics, rendered_text| {
            // Sample Notebook lives inside the "Notes" folder, so root Library shows the folder card
            // without duplicating the filed notebook below.
            assert_eq!(
                metrics.folder_tile_rects.len(),
                1,
                "expected Notes folder card on fresh web ({theme:?}, {view_mode:?})"
            );
            assert!(
                metrics.card_rects.is_empty(),
                "filed demo notebook should not duplicate in root Library ({theme:?}, {view_mode:?})"
            );
            assert!(
                metrics.create_card_rect.is_some(),
                "expected New Notebook affordance on fresh web ({theme:?}, {view_mode:?})"
            );
            assert!(rendered_text.contains("1 notebook"));
            if view_mode == LibraryViewMode::Grid {
                assert!(rendered_text.contains("Sample Notebook"));
            }
            assert!(rendered_text.contains("Notes"));
            assert!(rendered_text.contains("example"));
            for retired in [
                "Data Structures & Algorithms",
                "Linear Algebra",
                "Computer Science",
                "Mathematics",
            ] {
                assert!(
                    !rendered_text.contains(retired),
                    "retired multi-demo item `{retired}` appeared on web ({theme:?}, {view_mode:?}):\n{rendered_text}"
                );
            }
        });
    }

    #[test]
    fn matching_notebook_indices_is_order_independent_for_inverted_slot_orders() {
        let mut english = papercraft_doc::Document {
            id: "nb-english".to_string(),
            title: "English for Everyone English Grammar".to_string(),
            created_at_ms: 1_000,
            updated_at_ms: 5_000,
            meta_updated_at_ms: 5_000,
            ..Default::default()
        };
        english.sync_active_to_pages();
        let mut daily = papercraft_doc::Document {
            id: "nb-daily".to_string(),
            title: "Daily Notebook".to_string(),
            created_at_ms: 2_000,
            updated_at_ms: 2_000,
            meta_updated_at_ms: 2_000,
            ..Default::default()
        };
        daily.sync_active_to_pages();

        let make_app = |docs: Vec<papercraft_doc::Document>| {
            let mut session = papercraft_engine::Session::open_web_cache(None);
            session.notebooks = docs.into_iter().map(std::sync::Arc::new).collect();
            session.active_notebook = 0;
            session.doc = std::sync::Arc::clone(&session.notebooks[0]);
            PaperCraftApp::new(session, crate::PlatformHooks::default())
        };

        let mut app_a = make_app(vec![english.clone(), daily.clone()]);
        let mut app_b = make_app(vec![daily.clone(), english.clone()]);

        for sort_by in [
            papercraft_doc::LibrarySortBy::ModifiedDate,
            papercraft_doc::LibrarySortBy::CreatedDate,
            papercraft_doc::LibrarySortBy::Name,
        ] {
            for asc in [false, true] {
                app_a.session.prefs.library_sort_by = sort_by;
                app_a.session.prefs.library_sort_ascending = asc;
                app_b.session.prefs.library_sort_by = sort_by;
                app_b.session.prefs.library_sort_ascending = asc;

                let ids_a: Vec<&str> = matching_notebook_indices(&app_a)
                    .into_iter()
                    .map(|idx| app_a.session.notebooks[idx].id.as_str())
                    .collect();
                let ids_b: Vec<&str> = matching_notebook_indices(&app_b)
                    .into_iter()
                    .map(|idx| app_b.session.notebooks[idx].id.as_str())
                    .collect();
                assert_eq!(
                    ids_a, ids_b,
                    "sort order diverged on inverted slots for {sort_by:?} asc={asc}"
                );
            }
        }

        // Equal updated_at_ms (such as post-conversion ties) must still sort identically.
        let mut tied_english = english;
        tied_english.updated_at_ms = 9_000;
        let mut tied_daily = daily;
        tied_daily.updated_at_ms = 9_000;
        let mut tied_a = make_app(vec![tied_english.clone(), tied_daily.clone()]);
        let mut tied_b = make_app(vec![tied_daily, tied_english]);
        tied_a.session.prefs.library_sort_by = papercraft_doc::LibrarySortBy::ModifiedDate;
        tied_a.session.prefs.library_sort_ascending = false;
        tied_b.session.prefs.library_sort_by = papercraft_doc::LibrarySortBy::ModifiedDate;
        tied_b.session.prefs.library_sort_ascending = false;

        let ids_a: Vec<&str> = matching_notebook_indices(&tied_a)
            .into_iter()
            .map(|idx| tied_a.session.notebooks[idx].id.as_str())
            .collect();
        let ids_b: Vec<&str> = matching_notebook_indices(&tied_b)
            .into_iter()
            .map(|idx| tied_b.session.notebooks[idx].id.as_str())
            .collect();
        assert_eq!(ids_a, ids_b);
    }

    #[test]
    fn home_header_sync_icon_button_links_local_and_triggers_manual_sync() {
        use std::sync::{
            Arc,
            atomic::{AtomicUsize, Ordering},
        };

        let sync_dispatches = Arc::new(AtomicUsize::new(0));
        let sync_dispatches_hook = Arc::clone(&sync_dispatches);
        let hooks = crate::PlatformHooks {
            web_sync_dispatch: Some(Box::new(move |cmd, _, _| {
                if matches!(cmd, crate::sync_worker::SyncWorkerCommand::SyncNow { .. }) {
                    sync_dispatches_hook.fetch_add(1, Ordering::Relaxed);
                }
            })),
            ..crate::PlatformHooks::default()
        };

        let ctx = egui::Context::default();
        let mut session = papercraft_engine::Session::open_web_cache(None);
        session
            .execute(
                "profile.completeFirstAccess",
                &serde_json::json!({ "nickname": "alyx" }),
            )
            .unwrap();
        let mut app = PaperCraftApp::new(session, hooks);
        app.view.active_modal = None;
        let viewport = Vec2::new(1280.0, 800.0);

        let mut profile_w = 0.0_f32;
        let mut header_rect = Rect::NOTHING;
        let mut header_text = String::new();
        for step in 0..4 {
            let out = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, viewport)),
                    time: Some(f64::from(step) * 0.05),
                    predicted_dt: 0.05,
                    ..Default::default()
                },
                |ui| {
                    crate::theme::apply_light_visuals(ui.ctx());
                    profile_w = crate::icons::sidebar_edge_button_sized_width(
                        ui,
                        "",
                        None,
                        crate::icons::SidebarEdgeSize::Toolbar,
                    );
                    header_rect = draw_home_header(&mut app, ui, &Tokens::light());
                },
            );
            header_text.clear();
            for c in &out.shapes {
                fn collect(shape: &egui::Shape, buf: &mut String) {
                    match shape {
                        egui::Shape::Text(t) => {
                            buf.push_str(t.galley.text());
                            buf.push('\n');
                        }
                        egui::Shape::Vec(v) => {
                            for item in v {
                                collect(item, buf);
                            }
                        }
                        _ => {}
                    }
                }
                collect(&c.shape, &mut header_text);
            }
            out.drop_without_applying_deltas();
        }
        assert!(
            !header_text.contains("Sync") && !header_text.contains("Offline"),
            "header sync button must be icon-only without label text: {header_text}"
        );

        let sync_btn_pos = pos2(
            header_rect.right() - profile_w - 6.0 - crate::icons::TOOLBAR_CONTROL_HEIGHT * 0.5,
            header_rect.center().y,
        );
        for (idx, pressed) in [true, false].into_iter().enumerate() {
            let out = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, viewport)),
                    time: Some(0.30 + f64::from(idx as u32) * 0.04),
                    predicted_dt: 0.04,
                    events: vec![
                        egui::Event::PointerMoved(sync_btn_pos),
                        egui::Event::PointerButton {
                            pos: sync_btn_pos,
                            button: egui::PointerButton::Primary,
                            pressed,
                            modifiers: egui::Modifiers::NONE,
                        },
                    ],
                    ..Default::default()
                },
                |ui| {
                    crate::theme::apply_light_visuals(ui.ctx());
                    let _ = draw_home_header(&mut app, ui, &Tokens::light());
                },
            );
            out.drop_without_applying_deltas();
        }
        assert_eq!(
            app.view.active_modal,
            Some(crate::modal::ActiveModal::ConvertLocalAccount),
            "clicking unlinked header Sync button must open ConvertLocalAccount modal"
        );
        crate::modal::close(&mut app);

        let acct = papercraft_sync::ActiveAccountSession {
            server_url: papercraft_sync_protocol::DEFAULT_SERVER_URL.to_string(),
            user: papercraft_sync_protocol::UserProfile {
                user_id: "u-home-sync".to_string(),
                email: Some("alex@example.com".to_string()),
                username: "alex".to_string(),
                display_name: "Alex".to_string(),
                created_at_ms: 1000,
                must_change_password: false,
            },
            access_token: "a".to_string(),
            refresh_token: "r".to_string(),
            access_expires_at_ms: 99_999,
            refresh_expires_at_ms: 99_999,
            device_name: "PC".to_string(),
            last_auth_ms: 1000,
            server_id: None,
        };
        let pull = papercraft_sync_protocol::SyncPullResponse {
            server_cursor: 0,
            user: acct.user.clone(),
            notebooks: Vec::new(),
            folders: Vec::new(),
            studio_prefs: None,
        };
        app.session.enter_online_server_session(acct, pull);
        for (idx, pressed) in [true, false].into_iter().enumerate() {
            let out = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, viewport)),
                    time: Some(0.50 + f64::from(idx as u32) * 0.04),
                    predicted_dt: 0.04,
                    events: vec![
                        egui::Event::PointerMoved(sync_btn_pos),
                        egui::Event::PointerButton {
                            pos: sync_btn_pos,
                            button: egui::PointerButton::Primary,
                            pressed,
                            modifiers: egui::Modifiers::NONE,
                        },
                    ],
                    ..Default::default()
                },
                |ui| {
                    crate::theme::apply_light_visuals(ui.ctx());
                    let _ = draw_home_header(&mut app, ui, &Tokens::light());
                },
            );
            out.drop_without_applying_deltas();
        }
        assert_eq!(sync_dispatches.load(Ordering::Relaxed), 1);
    }

    #[test]
    fn home_header_alpha_badge_follows_theme_and_infinite_accents() {
        use papercraft_doc::{InfiniteThemeConfig, UiTheme};

        let expected_stage =
            papercraft_doc::header_stage_badge_label(env!("CARGO_PKG_VERSION"), false);
        let cases = [
            (UiTheme::Dark, InfiniteThemeConfig::default()),
            (UiTheme::Light, InfiniteThemeConfig::default()),
            (
                UiTheme::Dark,
                InfiniteThemeConfig {
                    enabled: true,
                    hue_degrees: 140.0,
                    saturation_percent: 175.0,
                    ..InfiniteThemeConfig::default()
                },
            ),
            (
                UiTheme::Light,
                InfiniteThemeConfig {
                    enabled: true,
                    hue_degrees: 140.0,
                    saturation_percent: 175.0,
                    ..InfiniteThemeConfig::default()
                },
            ),
        ];

        for (theme, infinite) in cases {
            let mut app = PaperCraftApp::default();
            app.session
                .execute(
                    "theme.set",
                    &json!({
                        "theme": theme,
                        "infinite_enabled": infinite.enabled,
                        "infinite_hue": infinite.hue_degrees,
                        "infinite_saturation": infinite.saturation_percent,
                    }),
                )
                .unwrap();

            let expected = Tokens::for_prefs(&app.session.prefs);
            let ctx = egui::Context::default();
            let viewport = Vec2::new(1280.0, 800.0);
            let mut header_rect = Rect::NOTHING;
            let mut wordmark_rect = None;
            let mut alpha_text_rect = None;
            let mut alpha_text_color = None;
            let mut subtitle_rect = None;
            let mut header_rects = Vec::new();

            for _ in 0..2 {
                let raw = egui::RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, viewport)),
                    ..Default::default()
                };
                let out = ctx.run_ui(raw, |ui| {
                    crate::theme::apply_prefs_visuals(ui.ctx(), &app.session.prefs);
                    header_rect = show_inner(&mut app, ui).header_rect;
                });

                wordmark_rect = None;
                alpha_text_rect = None;
                alpha_text_color = None;
                subtitle_rect = None;
                header_rects.clear();

                struct HeaderScan<'a> {
                    header: Rect,
                    expected_stage: Option<&'static str>,
                    wordmark_rect: &'a mut Option<Rect>,
                    alpha_text_rect: &'a mut Option<Rect>,
                    alpha_text_color: &'a mut Option<Color32>,
                    subtitle_rect: &'a mut Option<Rect>,
                    header_rects: &'a mut Vec<Rect>,
                }

                fn scan(shape: &egui::Shape, s: &mut HeaderScan<'_>) {
                    match shape {
                        egui::Shape::Text(text)
                            if s.header.contains(text.visual_bounding_rect().center()) =>
                        {
                            let txt = text.galley.text();
                            if txt == "Paper Craft" {
                                *s.wordmark_rect = Some(text.visual_bounding_rect());
                            } else if s.expected_stage == Some(txt) {
                                *s.alpha_text_rect = Some(text.visual_bounding_rect());
                                *s.alpha_text_color =
                                    text.galley.job.sections.first().map(|sec| sec.format.color);
                            } else if txt == "Notebooks Library" {
                                *s.subtitle_rect = Some(text.visual_bounding_rect());
                            }
                        }
                        egui::Shape::Rect(rs)
                            if s.header.contains(rs.rect.center()) && rs.rect.width() < 120.0 =>
                        {
                            s.header_rects.push(rs.rect);
                        }
                        egui::Shape::Vec(items) => {
                            for item in items {
                                scan(item, s);
                            }
                        }
                        _ => {}
                    }
                }

                let mut scanner = HeaderScan {
                    header: header_rect,
                    expected_stage,
                    wordmark_rect: &mut wordmark_rect,
                    alpha_text_rect: &mut alpha_text_rect,
                    alpha_text_color: &mut alpha_text_color,
                    subtitle_rect: &mut subtitle_rect,
                    header_rects: &mut header_rects,
                };
                for clipped in &out.shapes {
                    scan(&clipped.shape, &mut scanner);
                }
                out.drop_without_applying_deltas();
            }

            let wm_r = wordmark_rect.expect("expected Paper Craft wordmark");
            let sub_r = subtitle_rect.expect("expected Notebooks Library subtitle");

            if let Some(stage) = expected_stage {
                let txt_r = alpha_text_rect.unwrap_or_else(|| {
                    panic!("expected stage label text {stage}");
                });
                assert!(
                    !header_rects.iter().any(|r| r.contains(txt_r.center())),
                    "{stage} label must render as plain borderless text without a pill rect: txt={txt_r:?}, rects={header_rects:?}"
                );
                assert!(
                    txt_r.left() > wm_r.right() && txt_r.right() < sub_r.left(),
                    "expected {stage} text ({txt_r:?}) between wordmark ({wm_r:?}) and subtitle ({sub_r:?})"
                );
                assert!(
                    (txt_r.center().y - header_rect.center().y).abs() <= 2.5,
                    "expected {stage} text vertically centered in header: txt={txt_r:?}, header={header_rect:?}"
                );
                assert_eq!(alpha_text_color, Some(expected.header_fg_muted));
            }
        }

        // Narrow viewport hides the subtitle while keeping the stage badge visible beside Paper Craft.
        let mut narrow_app = PaperCraftApp::default();
        let ctx = egui::Context::default();
        let mut narrow_texts = Vec::new();
        for _ in 0..2 {
            let raw = egui::RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(640.0, 640.0))),
                ..Default::default()
            };
            let out = ctx.run_ui(raw, |ui| {
                crate::theme::apply_prefs_visuals(ui.ctx(), &narrow_app.session.prefs);
                let _ = show_inner(&mut narrow_app, ui);
            });
            narrow_texts.clear();
            fn collect(shape: &egui::Shape, out: &mut Vec<String>) {
                match shape {
                    egui::Shape::Text(t) => out.push(t.galley.text().to_string()),
                    egui::Shape::Vec(items) => {
                        for item in items {
                            collect(item, out);
                        }
                    }
                    _ => {}
                }
            }
            for c in &out.shapes {
                collect(&c.shape, &mut narrow_texts);
            }
            out.drop_without_applying_deltas();
        }
        assert!(narrow_texts.iter().any(|t| t == "Paper Craft"));
        if let Some(stage) = expected_stage {
            assert!(narrow_texts.iter().any(|t| t == stage));
        }
        assert!(!narrow_texts.iter().any(|t| t == "Notebooks Library"));
    }

    #[test]
    fn home_header_moves_to_bottom_and_bridges_home_tab_when_toolbar_is_bottom() {
        let mut app = PaperCraftApp::default();
        app.view.screen = crate::AppScreen::Home;
        app.session.prefs.toolbar_position = papercraft_doc::ToolbarPosition::Bottom;
        let t = crate::theme::Tokens::for_prefs(&app.session.prefs);
        let ctx = egui::Context::default();
        let viewport = Vec2::new(1280.0, 800.0);

        let mut tab_out = None;
        let mut header_rect = Rect::NOTHING;

        for _ in 0..2 {
            let raw = egui::RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, viewport)),
                time: Some(0.1),
                ..Default::default()
            };
            let out = ctx.run_ui(raw, |ui| {
                crate::theme::apply_prefs_visuals(ui.ctx(), &app.session.prefs);
                let strip = crate::tab_strip::show(&mut app, ui);
                header_rect = show_inner(&mut app, ui).header_rect;
                crate::tab_strip::paint_active_tab_bridge(ui, &strip, &t);
                tab_out = Some((strip.bridged, strip.rect));
            });
            out.drop_without_applying_deltas();
        }

        let (bridged, tab_rect) = tab_out.expect("expected tab strip output");
        let home_rect = app.view.last_home_rect.expect("expected last_home_rect");

        assert!(bridged, "Home tab should bridge upward into bottom header");
        assert!(
            tab_rect.bottom() >= 799.0,
            "bottom tab strip should dock at bottom of viewport: {tab_rect:?}"
        );
        assert!(
            (header_rect.bottom() - tab_rect.top()).abs() <= 1.0,
            "bottom Home header ({header_rect:?}) should sit flush directly above bottom tab strip ({tab_rect:?})"
        );
        assert!(
            home_rect.top() <= 1.0 && (home_rect.bottom() - header_rect.top()).abs() <= 1.0,
            "Home central panel ({home_rect:?}) should span from top down to bottom header ({header_rect:?})"
        );
    }

    #[test]
    fn home_header_docks_vertically_bridges_tab_and_aligns_drawer_on_left_and_right() {
        let mut app = PaperCraftApp::default();
        app.view.screen = crate::AppScreen::Home;
        let t = crate::theme::Tokens::for_prefs(&app.session.prefs);
        let viewport = Vec2::new(1280.0, 800.0);

        let run_home = |app: &mut PaperCraftApp, ctx: &egui::Context, time_s: &mut f64| {
            let mut metrics = None;
            let mut tab_out = None;
            for _ in 0..6 {
                *time_s += 0.08;
                let raw = egui::RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, viewport)),
                    time: Some(*time_s),
                    predicted_dt: 0.08,
                    ..Default::default()
                };
                let out = ctx.run_ui(raw, |ui| {
                    crate::theme::apply_prefs_visuals(ui.ctx(), &app.session.prefs);
                    let strip = crate::tab_strip::show(app, ui);
                    let m = show_inner(app, ui);
                    crate::tab_strip::paint_active_tab_bridge(ui, &strip, &t);
                    metrics = Some(m);
                    tab_out = Some((strip.bridged, strip.rect));
                });
                out.drop_without_applying_deltas();
            }
            (
                tab_out.expect("expected tab strip output"),
                metrics.expect("expected home metrics"),
            )
        };

        // Left position: tab strip on Left + 52px vertical Home rail + Library sidebar on Left when drawer closed.
        let ctx_left = egui::Context::default();
        let mut t_left = 0.0;
        app.session.prefs.toolbar_position = papercraft_doc::ToolbarPosition::Left;
        app.view.inspector_open = false;
        let ((left_bridged, left_tab_rect), left_m) = run_home(&mut app, &ctx_left, &mut t_left);
        assert!(left_bridged);
        assert!(left_tab_rect.left() <= 1.0);
        assert!(
            (left_tab_rect.width() - crate::tab_strip::TAB_STRIP_VERTICAL_WIDTH).abs() <= 1.0,
            "unexpected Left tab strip rect: {left_tab_rect:?}"
        );
        assert!(
            (left_m.header_rect.left() - left_tab_rect.right()).abs() <= 1.0
                && (left_m.header_rect.width() - VERTICAL_HOME_HEADER_WIDTH).abs() <= 1.0
                && left_m.header_rect.top() <= 1.0
                && left_m.header_rect.bottom() >= 799.0
                && left_m.header_rect.bottom() <= 800.5,
            "expected 52px vertical Left Home header flush to tab strip, got {:?}",
            left_m.header_rect
        );
        let left_sb = left_m
            .sidebar_rect
            .expect("expected Library sidebar when inspector is closed");
        assert!(
            (left_sb.left() - left_m.header_rect.right()).abs() <= 1.0,
            "Library sidebar ({left_sb:?}) should sit flush after Left Home rail ({:?})",
            left_m.header_rect
        );
        let left_home_rect = app.view.last_home_rect.expect("expected last_home_rect");
        assert!(
            (left_home_rect.left() - left_sb.right()).abs() <= 1.0,
            "Home central area ({left_home_rect:?}) should start right of Library sidebar ({left_sb:?})"
        );

        // Left + Profile & Settings drawer open: overlays cleanly from Left edge beside Left rail without squeezing Home layout.
        app.view.inspector_open = true;
        let ((_, _), left_open_m) = run_home(&mut app, &ctx_left, &mut t_left);
        let left_drawer = left_open_m
            .drawer_rect
            .expect("expected overlay Profile drawer on Left edge");
        assert!(
            (left_drawer.left() - left_open_m.header_rect.right()).abs() <= 1.0
                && left_drawer.width() >= 200.0,
            "expected Profile drawer flush to Left rail ({:?}), got {left_drawer:?}",
            left_open_m.header_rect
        );
        let left_open_home = app.view.last_home_rect.expect("expected last_home_rect");
        assert!(
            (left_open_m.content_rect.width() - left_m.content_rect.width()).abs() <= 1.0,
            "opening Left Profile overlay must not squeeze Home central area: before={:?}, after={:?}",
            left_m.content_rect,
            left_open_m.content_rect
        );
        assert!(
            left_open_home.left() >= left_drawer.right() - 1.0,
            "last_home_rect ({left_open_home:?}) should avoid open Left Profile drawer ({left_drawer:?})"
        );

        // Right position: tab strip on Right + 52px vertical Home rail + Library sidebar on Left edge.
        let ctx_right = egui::Context::default();
        let mut t_right = 0.0;
        app.session.prefs.toolbar_position = papercraft_doc::ToolbarPosition::Right;
        app.view.inspector_open = false;
        let ((right_bridged, right_tab_rect), right_m) =
            run_home(&mut app, &ctx_right, &mut t_right);
        assert!(right_bridged);
        assert!(right_tab_rect.right() >= 1279.0);
        assert!(
            (right_tab_rect.left() - right_m.header_rect.right()).abs() <= 1.0
                && (right_m.header_rect.width() - VERTICAL_HOME_HEADER_WIDTH).abs() <= 1.0
                && right_m.header_rect.top() <= 1.0
                && right_m.header_rect.bottom() >= 799.0
                && right_m.header_rect.bottom() <= 800.5,
            "expected 52px vertical Right Home header flush to tab strip, got {:?}",
            right_m.header_rect
        );
        let right_sb = right_m
            .sidebar_rect
            .expect("expected Library sidebar on Left edge when toolbar is Right");
        assert!(right_sb.left() <= 1.0);
        let right_home_rect = app.view.last_home_rect.expect("expected last_home_rect");
        assert!(
            (right_home_rect.right() - right_m.header_rect.left()).abs() <= 1.0,
            "Home central area ({right_home_rect:?}) should end flush at Right Home rail ({:?})",
            right_m.header_rect
        );

        // Right + Profile & Settings drawer open: overlays cleanly from Right beside Right rail without squeezing Home layout.
        app.view.inspector_open = true;
        let ((_, _), right_open_m) = run_home(&mut app, &ctx_right, &mut t_right);
        assert!(right_open_m.sidebar_rect.is_some());
        let right_drawer = right_open_m
            .drawer_rect
            .expect("expected overlay Profile drawer on Right edge");
        assert!(
            (right_drawer.right() - right_open_m.header_rect.left()).abs() <= 1.0
                && right_drawer.width() >= 200.0,
            "expected Profile drawer flush to Right rail ({:?}), got {right_drawer:?}",
            right_open_m.header_rect
        );
        let right_open_home = app.view.last_home_rect.expect("expected last_home_rect");
        assert!(
            (right_open_m.content_rect.width() - right_m.content_rect.width()).abs() <= 1.0,
            "opening Right Profile overlay must not squeeze Home central area: before={:?}, after={:?}",
            right_m.content_rect,
            right_open_m.content_rect
        );
        assert!(
            right_open_home.right() <= right_drawer.left() + 1.0,
            "last_home_rect ({right_open_home:?}) should avoid open Right Profile drawer ({right_drawer:?})"
        );
    }

    #[test]
    fn touch_swipe_on_notebook_scrolls_without_moving_while_hold_validates_drag() {
        let mut app = PaperCraftApp::new(
            papercraft_engine::Session::default(),
            crate::PlatformHooks {
                prefer_touch_layout: true,
                ..crate::PlatformHooks::default()
            },
        );
        app.session
            .execute("library.folder.create", &json!({ "path": "Projects" }))
            .unwrap();
        for i in 1..=10 {
            app.session
                .execute("notebook.create", &json!({ "title": format!("Note {i}") }))
                .unwrap();
        }
        // Keep newest Note 10 at the top / predictable order by sorting alphabetically.
        app.session.prefs.library_sort_by = LibrarySortBy::Name;
        app.session.prefs.library_sort_ascending = true;

        let ctx = egui::Context::default();
        let viewport = Vec2::new(1120.0, 680.0);

        let run_step = |ctx: &egui::Context,
                        app: &mut PaperCraftApp,
                        time: f64,
                        events: Vec<egui::Event>|
         -> (HomeMetrics, Vec<(String, Rect)>, bool) {
            let mut m = HomeMetrics {
                header_rect: Rect::NOTHING,
                sidebar_rect: None,
                drawer_rect: None,
                content_rect: Rect::NOTHING,
                folder_tile_rects: Vec::new(),
                card_rects: Vec::new(),
                create_card_rect: None,
                first_card_actions_rect: Rect::NOTHING,
            };
            let out = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, viewport)),
                    time: Some(time),
                    events,
                    ..Default::default()
                },
                |ui| {
                    crate::theme::apply_light_visuals(ui.ctx());
                    m = show_inner(app, ui);
                },
            );
            let mut texts = Vec::new();
            fn visit_text(shape: &egui::Shape, out: &mut Vec<(String, Rect)>) {
                match shape {
                    egui::Shape::Text(text) => {
                        out.push((text.galley.text().to_string(), text.visual_bounding_rect()));
                    }
                    egui::Shape::Vec(items) => {
                        for item in items {
                            visit_text(item, out);
                        }
                    }
                    _ => {}
                }
            }
            for clipped in &out.shapes {
                visit_text(&clipped.shape, &mut texts);
            }
            out.drop_without_applying_deltas();
            let has_dnd = egui::DragAndDrop::has_payload_of_type::<NotebookDragPayload>(ctx);
            (m, texts, has_dnd)
        };

        let mut metrics = run_step(&ctx, &mut app, 0.02, vec![]).0;
        let mut texts = Vec::new();
        for f in 1..4 {
            let (m, t, _) = run_step(&ctx, &mut app, f as f64 * 0.02, vec![]);
            metrics = m;
            texts = t;
        }
        let projects_pos = texts
            .iter()
            .find(|(s, _)| s == "Projects")
            .map(|(_, r)| pos2(metrics.sidebar_rect.unwrap().center().x, r.center().y))
            .expect("Projects folder row in sidebar");

        // 1. Grid view: immediate finger swipe on a notebook card scrolls instead of starting drag.
        let card0 = metrics.card_rects[0];
        let start_pos = pos2(card0.center().x, card0.top() + 60.0);
        let swipe_mid = pos2(start_pos.x, start_pos.y - 36.0);
        let swipe_end = pos2(start_pos.x, start_pos.y - 84.0);
        let card0_top_before = card0.top();

        let _ = run_step(
            &ctx,
            &mut app,
            0.10,
            vec![
                egui::Event::Touch {
                    device_id: egui::TouchDeviceId(1),
                    id: egui::TouchId(1),
                    phase: egui::TouchPhase::Start,
                    pos: start_pos,
                    force: None,
                },
                egui::Event::PointerMoved(start_pos),
                egui::Event::PointerButton {
                    pos: start_pos,
                    button: egui::PointerButton::Primary,
                    pressed: true,
                    modifiers: egui::Modifiers::NONE,
                },
            ],
        );
        let (_, _, dnd_mid) = run_step(
            &ctx,
            &mut app,
            0.13,
            vec![
                egui::Event::Touch {
                    device_id: egui::TouchDeviceId(1),
                    id: egui::TouchId(1),
                    phase: egui::TouchPhase::Move,
                    pos: swipe_mid,
                    force: None,
                },
                egui::Event::PointerMoved(swipe_mid),
            ],
        );
        assert!(
            !dnd_mid,
            "immediate touch swipe must not start notebook drag"
        );
        let (m_swiped, _, dnd_end) = run_step(
            &ctx,
            &mut app,
            0.16,
            vec![
                egui::Event::Touch {
                    device_id: egui::TouchDeviceId(1),
                    id: egui::TouchId(1),
                    phase: egui::TouchPhase::Move,
                    pos: swipe_end,
                    force: None,
                },
                egui::Event::PointerMoved(swipe_end),
            ],
        );
        assert!(
            !dnd_end,
            "continued touch swipe must not start notebook drag"
        );
        assert!(
            m_swiped.card_rects[0].top() < card0_top_before - 10.0,
            "expected grid ScrollArea to scroll upward on immediate touch swipe (before={}, after={})",
            card0_top_before,
            m_swiped.card_rects[0].top()
        );
        let _ = run_step(
            &ctx,
            &mut app,
            0.20,
            vec![
                egui::Event::Touch {
                    device_id: egui::TouchDeviceId(1),
                    id: egui::TouchId(1),
                    phase: egui::TouchPhase::End,
                    pos: swipe_end,
                    force: None,
                },
                egui::Event::PointerButton {
                    pos: swipe_end,
                    button: egui::PointerButton::Primary,
                    pressed: false,
                    modifiers: egui::Modifiers::NONE,
                },
                egui::Event::PointerGone,
            ],
        );
        assert!(
            app.session
                .notebooks
                .iter()
                .all(|d| d.folder_path.is_empty()),
            "immediate touch swipe must not move any notebook"
        );
        assert_eq!(app.view.screen, crate::AppScreen::Home);

        // 2. Grid view: let kinetic scroll settle, then hold >= 0.28s on a visible card to move it into Projects.
        let mut m_settled = m_swiped;
        for step in 1..=10 {
            m_settled = run_step(&ctx, &mut app, 0.20 + step as f64 * 0.04, vec![]).0;
        }
        let matching_after_scroll = matching_notebook_indices(&app);
        let visible_idx = matching_after_scroll
            .iter()
            .zip(m_settled.card_rects.iter())
            .find(|(_, r)| r.top() >= 150.0 && r.bottom() <= viewport.y - 40.0)
            .map(|(&idx, r)| (idx, *r))
            .expect("visible scrolled card");
        let hold_pos = pos2(visible_idx.1.center().x, visible_idx.1.top() + 56.0);
        let _ = run_step(
            &ctx,
            &mut app,
            0.70,
            vec![
                egui::Event::Touch {
                    device_id: egui::TouchDeviceId(1),
                    id: egui::TouchId(2),
                    phase: egui::TouchPhase::Start,
                    pos: hold_pos,
                    force: None,
                },
                egui::Event::PointerMoved(hold_pos),
                egui::Event::PointerButton {
                    pos: hold_pos,
                    button: egui::PointerButton::Primary,
                    pressed: true,
                    modifiers: egui::Modifiers::NONE,
                },
            ],
        );
        let (_, _, early_dnd) = run_step(&ctx, &mut app, 0.85, vec![]);
        assert!(!early_dnd, "hold of 0.15s must not arm drag yet");
        let (_, _, armed_dnd) = run_step(&ctx, &mut app, 1.02, vec![]);
        assert!(
            armed_dnd,
            "hold of 0.32s should validate and arm notebook drag"
        );
        let (_, hold_texts, _) = run_step(&ctx, &mut app, 1.04, vec![]);
        assert!(
            hold_texts
                .iter()
                .any(|(s, _)| s == "Drop on a folder to move it"),
            "drag ghost should appear once hold validates drag"
        );

        let _ = run_step(
            &ctx,
            &mut app,
            1.10,
            vec![
                egui::Event::Touch {
                    device_id: egui::TouchDeviceId(1),
                    id: egui::TouchId(2),
                    phase: egui::TouchPhase::Move,
                    pos: projects_pos,
                    force: None,
                },
                egui::Event::PointerMoved(projects_pos),
            ],
        );
        let _ = run_step(
            &ctx,
            &mut app,
            1.14,
            vec![
                egui::Event::Touch {
                    device_id: egui::TouchDeviceId(1),
                    id: egui::TouchId(2),
                    phase: egui::TouchPhase::End,
                    pos: projects_pos,
                    force: None,
                },
                egui::Event::PointerButton {
                    pos: projects_pos,
                    button: egui::PointerButton::Primary,
                    pressed: false,
                    modifiers: egui::Modifiers::NONE,
                },
                egui::Event::PointerGone,
            ],
        );
        assert_eq!(app.session.notebooks[visible_idx.0].folder_path, "Projects");
        assert_eq!(app.view.screen, crate::AppScreen::Home);

        // 3. Holding past 0.8s in place and releasing does NOT open notebook or context menu.
        let (m_idle, _, _) = run_step(&ctx, &mut app, 1.20, vec![]);
        let stay_idx = matching_notebook_indices(&app)
            .into_iter()
            .zip(m_idle.card_rects.iter())
            .find(|(_, r)| r.top() >= 150.0 && r.bottom() <= viewport.y - 40.0)
            .map(|(idx, r)| (idx, pos2(r.center().x, r.top() + 56.0)))
            .expect("visible card for stay-in-place hold");
        let _ = run_step(
            &ctx,
            &mut app,
            1.30,
            vec![
                egui::Event::Touch {
                    device_id: egui::TouchDeviceId(1),
                    id: egui::TouchId(3),
                    phase: egui::TouchPhase::Start,
                    pos: stay_idx.1,
                    force: None,
                },
                egui::Event::PointerMoved(stay_idx.1),
                egui::Event::PointerButton {
                    pos: stay_idx.1,
                    button: egui::PointerButton::Primary,
                    pressed: true,
                    modifiers: egui::Modifiers::NONE,
                },
            ],
        );
        let (_, _, stay_armed) = run_step(&ctx, &mut app, 1.65, vec![]);
        assert!(stay_armed);
        let (_, long_texts, still_armed) = run_step(&ctx, &mut app, 2.20, vec![]);
        assert!(
            still_armed,
            "drag payload must survive past 0.8s long-touch window"
        );
        assert!(
            !long_texts.iter().any(|(s, _)| s == "Open Notebook"),
            "context menu must not pop up over an active hold-drag"
        );
        let _ = run_step(
            &ctx,
            &mut app,
            2.25,
            vec![
                egui::Event::Touch {
                    device_id: egui::TouchDeviceId(1),
                    id: egui::TouchId(3),
                    phase: egui::TouchPhase::End,
                    pos: stay_idx.1,
                    force: None,
                },
                egui::Event::PointerButton {
                    pos: stay_idx.1,
                    button: egui::PointerButton::Primary,
                    pressed: false,
                    modifiers: egui::Modifiers::NONE,
                },
                egui::Event::PointerGone,
            ],
        );
        assert_eq!(app.view.screen, crate::AppScreen::Home);

        // 4. List view: immediate touch swipe scrolls without dragging; hold >= 0.28s moves notebook.
        app.session.prefs.library_view_mode = LibraryViewMode::List;
        let _ = run_step(&ctx, &mut app, 2.34, vec![]);
        let (m_list, _, _) = run_step(&ctx, &mut app, 2.38, vec![]);
        let list_visible = m_list
            .card_rects
            .iter()
            .find(|r| r.top() >= 150.0 && r.bottom() <= viewport.y - 40.0)
            .copied()
            .expect("visible list row");
        let list_start = pos2(list_visible.left() + 120.0, list_visible.center().y);
        let list_swipe = pos2(list_start.x, list_start.y + 64.0);
        let _ = run_step(
            &ctx,
            &mut app,
            2.40,
            vec![
                egui::Event::Touch {
                    device_id: egui::TouchDeviceId(1),
                    id: egui::TouchId(4),
                    phase: egui::TouchPhase::Start,
                    pos: list_start,
                    force: None,
                },
                egui::Event::PointerMoved(list_start),
                egui::Event::PointerButton {
                    pos: list_start,
                    button: egui::PointerButton::Primary,
                    pressed: true,
                    modifiers: egui::Modifiers::NONE,
                },
            ],
        );
        let (_, _, list_early_dnd) = run_step(
            &ctx,
            &mut app,
            2.43,
            vec![
                egui::Event::Touch {
                    device_id: egui::TouchDeviceId(1),
                    id: egui::TouchId(4),
                    phase: egui::TouchPhase::Move,
                    pos: list_swipe,
                    force: None,
                },
                egui::Event::PointerMoved(list_swipe),
            ],
        );
        assert!(!list_early_dnd);
        let (m_list_swiped, _, list_still_no_dnd) = run_step(
            &ctx,
            &mut app,
            2.46,
            vec![
                egui::Event::Touch {
                    device_id: egui::TouchDeviceId(1),
                    id: egui::TouchId(4),
                    phase: egui::TouchPhase::Move,
                    pos: list_swipe,
                    force: None,
                },
                egui::Event::PointerMoved(list_swipe),
            ],
        );
        assert!(!list_still_no_dnd);
        assert!(
            m_list_swiped.card_rects[0].top() > m_list.card_rects[0].top() + 10.0,
            "list view should scroll on immediate touch swipe (before={}, after={})",
            m_list.card_rects[0].top(),
            m_list_swiped.card_rects[0].top()
        );
        let _ = run_step(
            &ctx,
            &mut app,
            2.50,
            vec![
                egui::Event::Touch {
                    device_id: egui::TouchDeviceId(1),
                    id: egui::TouchId(4),
                    phase: egui::TouchPhase::End,
                    pos: list_swipe,
                    force: None,
                },
                egui::Event::PointerButton {
                    pos: list_swipe,
                    button: egui::PointerButton::Primary,
                    pressed: false,
                    modifiers: egui::Modifiers::NONE,
                },
                egui::Event::PointerGone,
            ],
        );

        let mut m_list_settled = m_list_swiped;
        for step in 1..=10 {
            m_list_settled = run_step(&ctx, &mut app, 2.50 + step as f64 * 0.04, vec![]).0;
        }
        let list_target = matching_notebook_indices(&app)
            .into_iter()
            .zip(m_list_settled.card_rects.iter())
            .find(|(idx, r)| {
                app.session.notebooks[*idx].folder_path.is_empty()
                    && r.top() >= 150.0
                    && r.bottom() <= viewport.y - 20.0
            })
            .map(|(idx, r)| (idx, pos2(r.left() + 120.0, r.center().y)))
            .expect("visible unfiled list row");
        let _ = run_step(
            &ctx,
            &mut app,
            3.00,
            vec![
                egui::Event::Touch {
                    device_id: egui::TouchDeviceId(1),
                    id: egui::TouchId(5),
                    phase: egui::TouchPhase::Start,
                    pos: list_target.1,
                    force: None,
                },
                egui::Event::PointerMoved(list_target.1),
                egui::Event::PointerButton {
                    pos: list_target.1,
                    button: egui::PointerButton::Primary,
                    pressed: true,
                    modifiers: egui::Modifiers::NONE,
                },
            ],
        );
        let (_, _, list_armed) = run_step(&ctx, &mut app, 3.32, vec![]);
        assert!(list_armed);
        let _ = run_step(
            &ctx,
            &mut app,
            3.38,
            vec![
                egui::Event::Touch {
                    device_id: egui::TouchDeviceId(1),
                    id: egui::TouchId(5),
                    phase: egui::TouchPhase::Move,
                    pos: projects_pos,
                    force: None,
                },
                egui::Event::PointerMoved(projects_pos),
            ],
        );
        let _ = run_step(
            &ctx,
            &mut app,
            3.42,
            vec![
                egui::Event::Touch {
                    device_id: egui::TouchDeviceId(1),
                    id: egui::TouchId(5),
                    phase: egui::TouchPhase::End,
                    pos: projects_pos,
                    force: None,
                },
                egui::Event::PointerButton {
                    pos: projects_pos,
                    button: egui::PointerButton::Primary,
                    pressed: false,
                    modifiers: egui::Modifiers::NONE,
                },
                egui::Event::PointerGone,
            ],
        );
        assert_eq!(app.session.notebooks[list_target.0].folder_path, "Projects");

        // 5. Brief touch tap (< 0.28s) opens notebook normally.
        let (m_tap, _, _) = run_step(&ctx, &mut app, 3.50, vec![]);
        let tap_row = m_tap
            .card_rects
            .iter()
            .find(|r| r.top() >= 150.0 && r.bottom() <= viewport.y - 20.0)
            .copied()
            .expect("visible row to tap");
        let tap_pos = pos2(tap_row.left() + 120.0, tap_row.center().y);
        let _ = run_step(
            &ctx,
            &mut app,
            3.60,
            vec![
                egui::Event::Touch {
                    device_id: egui::TouchDeviceId(1),
                    id: egui::TouchId(6),
                    phase: egui::TouchPhase::Start,
                    pos: tap_pos,
                    force: None,
                },
                egui::Event::PointerMoved(tap_pos),
                egui::Event::PointerButton {
                    pos: tap_pos,
                    button: egui::PointerButton::Primary,
                    pressed: true,
                    modifiers: egui::Modifiers::NONE,
                },
            ],
        );
        let _ = run_step(
            &ctx,
            &mut app,
            3.66,
            vec![
                egui::Event::Touch {
                    device_id: egui::TouchDeviceId(1),
                    id: egui::TouchId(6),
                    phase: egui::TouchPhase::End,
                    pos: tap_pos,
                    force: None,
                },
                egui::Event::PointerButton {
                    pos: tap_pos,
                    button: egui::PointerButton::Primary,
                    pressed: false,
                    modifiers: egui::Modifiers::NONE,
                },
                egui::Event::PointerGone,
            ],
        );
        assert_eq!(app.view.screen, crate::AppScreen::Editor);
    }

    #[test]
    fn hybrid_first_touch_swipe_never_drags_notebook_and_mouse_drag_stays_immediate() {
        let mut app = PaperCraftApp::default();
        app.session
            .execute("library.folder.create", &json!({ "path": "Projects" }))
            .unwrap();
        let ctx = egui::Context::default();
        let viewport = Vec2::new(1280.0, 800.0);

        let run_step = |ctx: &egui::Context,
                        app: &mut PaperCraftApp,
                        time: f64,
                        events: Vec<egui::Event>|
         -> (HomeMetrics, Option<Pos2>) {
            let mut m = HomeMetrics {
                header_rect: Rect::NOTHING,
                sidebar_rect: None,
                drawer_rect: None,
                content_rect: Rect::NOTHING,
                folder_tile_rects: Vec::new(),
                card_rects: Vec::new(),
                create_card_rect: None,
                first_card_actions_rect: Rect::NOTHING,
            };
            let out = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, viewport)),
                    time: Some(time),
                    events,
                    ..Default::default()
                },
                |ui| {
                    crate::theme::apply_light_visuals(ui.ctx());
                    m = show_inner(app, ui);
                },
            );
            let mut projects_pos = None;
            for clipped in &out.shapes {
                if let egui::Shape::Text(text) = &clipped.shape
                    && text.galley.text() == "Projects"
                    && let Some(sb) = m.sidebar_rect
                    && sb.contains(text.pos)
                {
                    projects_pos =
                        Some(pos2(sb.center().x, text.visual_bounding_rect().center().y));
                }
            }
            out.drop_without_applying_deltas();
            (m, projects_pos)
        };

        let mut m = HomeMetrics {
            header_rect: Rect::NOTHING,
            sidebar_rect: None,
            drawer_rect: None,
            content_rect: Rect::NOTHING,
            folder_tile_rects: Vec::new(),
            card_rects: Vec::new(),
            create_card_rect: None,
            first_card_actions_rect: Rect::NOTHING,
        };
        let mut projects = None;
        for f in 0..3 {
            let (nm, p) = run_step(&ctx, &mut app, f as f64 * 0.02, vec![]);
            m = nm;
            projects = p;
        }
        let drop_pos = projects.expect("Projects folder row");
        let start_pos = pos2(m.card_rects[0].center().x, m.card_rects[0].top() + 56.0);

        // Even on the very first touch in a non-touch desktop session, immediate swipe must NOT drag.
        let _ = run_step(
            &ctx,
            &mut app,
            0.10,
            vec![
                egui::Event::Touch {
                    device_id: egui::TouchDeviceId(1),
                    id: egui::TouchId(1),
                    phase: egui::TouchPhase::Start,
                    pos: start_pos,
                    force: None,
                },
                egui::Event::PointerMoved(start_pos),
                egui::Event::PointerButton {
                    pos: start_pos,
                    button: egui::PointerButton::Primary,
                    pressed: true,
                    modifiers: egui::Modifiers::NONE,
                },
            ],
        );
        let _ = run_step(
            &ctx,
            &mut app,
            0.14,
            vec![
                egui::Event::Touch {
                    device_id: egui::TouchDeviceId(1),
                    id: egui::TouchId(1),
                    phase: egui::TouchPhase::Move,
                    pos: drop_pos,
                    force: None,
                },
                egui::Event::PointerMoved(drop_pos),
            ],
        );
        assert!(!egui::DragAndDrop::has_payload_of_type::<NotebookDragPayload>(&ctx));
        let _ = run_step(
            &ctx,
            &mut app,
            0.18,
            vec![
                egui::Event::Touch {
                    device_id: egui::TouchDeviceId(1),
                    id: egui::TouchId(1),
                    phase: egui::TouchPhase::End,
                    pos: drop_pos,
                    force: None,
                },
                egui::Event::PointerButton {
                    pos: drop_pos,
                    button: egui::PointerButton::Primary,
                    pressed: false,
                    modifiers: egui::Modifiers::NONE,
                },
                egui::Event::PointerGone,
            ],
        );
        assert_eq!(app.session.notebooks[0].folder_path, "");

        // Hovering with a mouse switches back to immediate click-and-drag.
        let _ = run_step(
            &ctx,
            &mut app,
            0.24,
            vec![egui::Event::PointerMoved(start_pos)],
        );
        let _ = run_step(
            &ctx,
            &mut app,
            0.30,
            vec![
                egui::Event::PointerMoved(start_pos),
                egui::Event::PointerButton {
                    pos: start_pos,
                    button: egui::PointerButton::Primary,
                    pressed: true,
                    modifiers: egui::Modifiers::NONE,
                },
            ],
        );
        let _ = run_step(
            &ctx,
            &mut app,
            0.34,
            vec![egui::Event::PointerMoved(pos2(
                start_pos.x - 40.0,
                start_pos.y,
            ))],
        );
        assert!(egui::DragAndDrop::has_payload_of_type::<NotebookDragPayload>(&ctx));
        let _ = run_step(
            &ctx,
            &mut app,
            0.38,
            vec![
                egui::Event::PointerMoved(drop_pos),
                egui::Event::PointerButton {
                    pos: drop_pos,
                    button: egui::PointerButton::Primary,
                    pressed: false,
                    modifiers: egui::Modifiers::NONE,
                },
            ],
        );
        assert_eq!(app.session.notebooks[0].folder_path, "Projects");
    }

    #[test]
    fn all_notebooks_shows_folders_section_new_folder_card_and_notebooks_divider() {
        fn collect_texts(shapes: &[egui::epaint::ClippedShape]) -> Vec<(String, Rect)> {
            fn visit(shape: &egui::Shape, out: &mut Vec<(String, Rect)>) {
                match shape {
                    egui::Shape::Text(text) => {
                        out.push((text.galley.text().to_string(), text.visual_bounding_rect()));
                    }
                    egui::Shape::Vec(items) => {
                        for item in items {
                            visit(item, out);
                        }
                    }
                    _ => {}
                }
            }
            let mut out = Vec::new();
            for clipped in shapes {
                visit(&clipped.shape, &mut out);
            }
            out
        }

        let mut app = PaperCraftApp::default();
        app.session
            .execute("library.folder.create", &json!({ "path": "test" }))
            .unwrap();
        let ctx = egui::Context::default();
        let viewport = Vec2::new(1280.0, 900.0);
        let mut m = HomeMetrics {
            header_rect: Rect::NOTHING,
            sidebar_rect: None,
            drawer_rect: None,
            content_rect: Rect::NOTHING,
            folder_tile_rects: Vec::new(),
            card_rects: Vec::new(),
            create_card_rect: None,
            first_card_actions_rect: Rect::NOTHING,
        };
        let mut texts = Vec::new();
        for _ in 0..3 {
            let out = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, viewport)),
                    ..Default::default()
                },
                |ui| {
                    crate::theme::apply_light_visuals(ui.ctx());
                    m = show_inner(&mut app, ui);
                },
            );
            texts = collect_texts(&out.shapes);
            out.drop_without_applying_deltas();
        }

        let in_content = |r: Rect| r.left() >= m.content_rect.left() - 4.0;
        let folders_hdr = texts
            .iter()
            .find(|(t, r)| t == "Folders" && in_content(*r))
            .expect("Folders heading in Library")
            .1;
        let new_folder_lbl = texts
            .iter()
            .find(|(t, r)| t == "New Folder" && in_content(*r))
            .expect("New Folder card in Folders grid")
            .1;
        let notebooks_hdr = texts
            .iter()
            .find(|(t, r)| t == "Notebooks" && in_content(*r))
            .expect("Notebooks heading below Folders")
            .1;

        assert_eq!(m.folder_tile_rects.len(), 1);
        assert!(folders_hdr.bottom() < m.folder_tile_rects[0].top());
        assert!(m.folder_tile_rects[0].bottom() < notebooks_hdr.top());
        assert!(notebooks_hdr.bottom() < m.card_rects[0].top());
        assert!(new_folder_lbl.left() > m.folder_tile_rects[0].right());

        // Clicking the New Folder dashed card opens the NewFolder modal.
        let click_pos = new_folder_lbl.center();
        for (pressed, time) in [(true, 0.1), (false, 0.15)] {
            let out = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, viewport)),
                    time: Some(time),
                    events: vec![
                        egui::Event::PointerMoved(click_pos),
                        egui::Event::PointerButton {
                            pos: click_pos,
                            button: egui::PointerButton::Primary,
                            pressed,
                            modifiers: egui::Modifiers::NONE,
                        },
                    ],
                    ..Default::default()
                },
                |ui| {
                    crate::theme::apply_light_visuals(ui.ctx());
                    let _ = show_inner(&mut app, ui);
                },
            );
            out.drop_without_applying_deltas();
        }
        assert_eq!(app.view.active_modal, Some(ActiveModal::NewFolder));

        // Clicking the folder card opens that folder scope.
        app.view.active_modal = None;
        let folder_pos = m.folder_tile_rects[0].center();
        for (pressed, time) in [(true, 0.25), (false, 0.30)] {
            let out = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, viewport)),
                    time: Some(time),
                    events: vec![
                        egui::Event::PointerMoved(folder_pos),
                        egui::Event::PointerButton {
                            pos: folder_pos,
                            button: egui::PointerButton::Primary,
                            pressed,
                            modifiers: egui::Modifiers::NONE,
                        },
                    ],
                    ..Default::default()
                },
                |ui| {
                    crate::theme::apply_light_visuals(ui.ctx());
                    let _ = show_inner(&mut app, ui);
                },
            );
            out.drop_without_applying_deltas();
        }
        assert_eq!(
            current_scope(&app),
            LibraryScope::Folder("test".to_string())
        );
    }

    #[test]
    fn home_library_list_view_renders_folders_and_new_folder_as_list_rows() {
        let mut app = PaperCraftApp::new(
            papercraft_engine::Session::default(),
            crate::PlatformHooks::default(),
        );
        app.session
            .execute("library.folder.create", &json!({ "path": "Projects" }))
            .unwrap();
        app.session.prefs.library_view_mode = LibraryViewMode::List;

        let ctx = egui::Context::default();
        let viewport = Vec2::new(1280.0, 900.0);
        fn collect_texts(shapes: &[egui::epaint::ClippedShape]) -> Vec<(String, Rect)> {
            fn visit(shape: &egui::Shape, out: &mut Vec<(String, Rect)>) {
                match shape {
                    egui::Shape::Text(text) => {
                        out.push((text.galley.text().to_string(), text.visual_bounding_rect()));
                    }
                    egui::Shape::Vec(items) => {
                        for item in items {
                            visit(item, out);
                        }
                    }
                    _ => {}
                }
            }
            let mut out = Vec::new();
            for clipped in shapes {
                visit(&clipped.shape, &mut out);
            }
            out
        }

        let mut m = HomeMetrics {
            header_rect: Rect::NOTHING,
            sidebar_rect: None,
            drawer_rect: None,
            content_rect: Rect::NOTHING,
            folder_tile_rects: Vec::new(),
            card_rects: Vec::new(),
            create_card_rect: None,
            first_card_actions_rect: Rect::NOTHING,
        };
        let mut texts = Vec::new();
        for _ in 0..2 {
            let out = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, viewport)),
                    ..Default::default()
                },
                |ui| {
                    crate::theme::apply_light_visuals(ui.ctx());
                    m = show_inner(&mut app, ui);
                },
            );
            texts = collect_texts(&out.shapes);
            out.drop_without_applying_deltas();
        }

        let in_content = |r: Rect| r.left() >= m.content_rect.left() - 4.0;
        let new_folder_lbl = texts
            .iter()
            .find(|(t, r)| t == "New Folder..." && in_content(*r))
            .expect("New Folder... list row in Folders list section")
            .1;
        let notebooks_hdr = texts
            .iter()
            .find(|(t, r)| t == "Notebooks" && in_content(*r))
            .expect("Notebooks heading below Folders")
            .1;

        assert_eq!(m.folder_tile_rects.len(), 1);
        let folder_row = m.folder_tile_rects[0];
        assert!(
            folder_row.height() < 72.0,
            "folder must render as a compact list row"
        );
        assert!(
            folder_row.width() > 600.0,
            "folder list row must span full list width (got {})",
            folder_row.width()
        );
        assert!(new_folder_lbl.top() > folder_row.bottom());
        assert!(new_folder_lbl.bottom() < notebooks_hdr.top());

        // Clicking the New Folder... list row opens NewFolder modal.
        let click_new = new_folder_lbl.center();
        for (pressed, time) in [(true, 0.10), (false, 0.15)] {
            let out = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, viewport)),
                    time: Some(time),
                    events: vec![
                        egui::Event::PointerMoved(click_new),
                        egui::Event::PointerButton {
                            pos: click_new,
                            button: egui::PointerButton::Primary,
                            pressed,
                            modifiers: egui::Modifiers::NONE,
                        },
                    ],
                    ..Default::default()
                },
                |ui| {
                    crate::theme::apply_light_visuals(ui.ctx());
                    let _ = show_inner(&mut app, ui);
                },
            );
            out.drop_without_applying_deltas();
        }
        assert_eq!(app.view.active_modal, Some(ActiveModal::NewFolder));

        // Clicking the folder list row navigates into that folder.
        app.view.active_modal = None;
        let click_folder = pos2(folder_row.left() + 120.0, folder_row.center().y);
        for (pressed, time) in [(true, 0.25), (false, 0.30)] {
            let out = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, viewport)),
                    time: Some(time),
                    events: vec![
                        egui::Event::PointerMoved(click_folder),
                        egui::Event::PointerButton {
                            pos: click_folder,
                            button: egui::PointerButton::Primary,
                            pressed,
                            modifiers: egui::Modifiers::NONE,
                        },
                    ],
                    ..Default::default()
                },
                |ui| {
                    crate::theme::apply_light_visuals(ui.ctx());
                    let _ = show_inner(&mut app, ui);
                },
            );
            out.drop_without_applying_deltas();
        }
        assert_eq!(
            current_scope(&app),
            LibraryScope::Folder("Projects".to_string())
        );
    }

    #[test]
    fn notebook_cards_render_title_below_cover_with_zero_text_on_cover_and_more_menu() {
        fn collect_texts(shapes: &[egui::epaint::ClippedShape]) -> Vec<(String, Rect)> {
            fn visit(shape: &egui::Shape, out: &mut Vec<(String, Rect)>) {
                match shape {
                    egui::Shape::Text(text) => {
                        out.push((text.galley.text().to_string(), text.visual_bounding_rect()));
                    }
                    egui::Shape::Vec(items) => {
                        for item in items {
                            visit(item, out);
                        }
                    }
                    _ => {}
                }
            }
            let mut out = Vec::new();
            for clipped in shapes {
                visit(&clipped.shape, &mut out);
            }
            out
        }

        let mut app = PaperCraftApp::default();
        app.session
            .execute("notebook.rename", &json!({ "title": "Daily Notebook" }))
            .unwrap();
        app.session
            .execute("page.setTemplate", &json!({ "template": "Grid" }))
            .unwrap();
        app.session.execute("page.add", &json!({})).unwrap();

        let ctx = egui::Context::default();
        let viewport = Vec2::new(1280.0, 900.0);
        let mut m = HomeMetrics {
            header_rect: Rect::NOTHING,
            sidebar_rect: None,
            drawer_rect: None,
            content_rect: Rect::NOTHING,
            folder_tile_rects: Vec::new(),
            card_rects: Vec::new(),
            create_card_rect: None,
            first_card_actions_rect: Rect::NOTHING,
        };
        let mut texts = Vec::new();
        for _ in 0..3 {
            let out = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, viewport)),
                    ..Default::default()
                },
                |ui| {
                    crate::theme::apply_light_visuals(ui.ctx());
                    m = show_inner(&mut app, ui);
                },
            );
            texts = collect_texts(&out.shapes);
            out.drop_without_applying_deltas();
        }

        let card = m.card_rects[0];
        let showcase_rect = Rect::from_min_max(
            card.min,
            pos2(card.right(), card.bottom() - NOTEBOOK_INFO_BAR_HEIGHT),
        );
        let info_bar_rect = Rect::from_min_max(
            pos2(card.left(), card.bottom() - NOTEBOOK_INFO_BAR_HEIGHT),
            card.max,
        );

        assert!(
            texts
                .iter()
                .any(|(t, r)| t == "Daily Notebook" && showcase_rect.contains(r.center())),
            "expected notebook title rendered on the cover label plate"
        );
        assert!(
            texts
                .iter()
                .any(|(t, r)| t == "Daily Notebook" && info_bar_rect.contains(r.center())),
            "expected notebook title inside bottom info bar"
        );
        assert!(
            texts
                .iter()
                .any(|(t, r)| t == "2 pages · Grid" && info_bar_rect.contains(r.center())),
            "expected page count and template subtitle inside bottom info bar"
        );

        // Clicking the circular '...' button opens the context menu without opening the notebook.
        let more_pos = pos2(
            m.first_card_actions_rect.right() - 16.0,
            m.first_card_actions_rect.center().y,
        );
        let mut menu_texts = Vec::new();
        for (pressed, time) in [(true, 0.1), (false, 0.15), (false, 0.20)] {
            let mut events = vec![egui::Event::PointerMoved(more_pos)];
            if time < 0.18 {
                events.push(egui::Event::PointerButton {
                    pos: more_pos,
                    button: egui::PointerButton::Primary,
                    pressed,
                    modifiers: egui::Modifiers::NONE,
                });
            }
            let out = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, viewport)),
                    time: Some(time),
                    events,
                    ..Default::default()
                },
                |ui| {
                    crate::theme::apply_light_visuals(ui.ctx());
                    let _ = show_inner(&mut app, ui);
                },
            );
            menu_texts = collect_texts(&out.shapes);
            out.drop_without_applying_deltas();
        }
        assert_eq!(app.view.screen, crate::AppScreen::Home);
        assert!(
            menu_texts.iter().any(|(t, _)| t == "Open Notebook"),
            "expected circular '...' button to open notebook menu"
        );
    }

    #[test]
    fn switching_between_library_root_and_folder_keeps_header_vertically_aligned() {
        fn find_utility_bar_y(shapes: &[egui::epaint::ClippedShape]) -> Option<f32> {
            fn visit(shape: &egui::Shape, out: &mut Option<f32>) {
                match shape {
                    egui::Shape::Text(text) if text.galley.text() == "Grid" => {
                        *out = Some(text.visual_bounding_rect().center().y);
                    }
                    egui::Shape::Vec(items) => {
                        for item in items {
                            visit(item, out);
                        }
                    }
                    _ => {}
                }
            }
            let mut out = None;
            for clipped in shapes {
                visit(&clipped.shape, &mut out);
            }
            out
        }

        let mut app = PaperCraftApp::default();
        app.session
            .execute("library.folder.create", &json!({ "path": "Math" }))
            .unwrap();
        let ctx = egui::Context::default();
        let viewport = Vec2::new(1280.0, 900.0);

        let measure_y = |app: &mut PaperCraftApp| -> f32 {
            let mut y = None;
            for _ in 0..2 {
                let out = ctx.run_ui(
                    egui::RawInput {
                        screen_rect: Some(Rect::from_min_size(Pos2::ZERO, viewport)),
                        ..Default::default()
                    },
                    |ui| {
                        crate::theme::apply_light_visuals(ui.ctx());
                        let _ = show_inner(app, ui);
                    },
                );
                y = find_utility_bar_y(&out.shapes);
                out.drop_without_applying_deltas();
            }
            y.expect("utility bar Grid control should render")
        };

        let root_y = measure_y(&mut app);
        crate::library_folders::set_scope(&mut app, LibraryScope::Folder("Math".to_string()));
        let folder_y = measure_y(&mut app);
        crate::library_folders::set_scope(&mut app, LibraryScope::Favorites);
        let fav_y = measure_y(&mut app);

        assert!(
            (root_y - folder_y).abs() <= 0.5,
            "switching from Library ({root_y}) to folder ({folder_y}) must not shift header vertically"
        );
        assert!(
            (root_y - fav_y).abs() <= 0.5,
            "switching from Library ({root_y}) to Favorites ({fav_y}) must not shift header vertically"
        );
    }

    #[test]
    fn notebook_list_row_omits_folder_badge_pill() {
        let mut app = PaperCraftApp::default();
        app.session
            .execute(
                "notebook.create",
                &json!({
                    "title": "Physics Notes",
                    "folder_path": "Science/Physics",
                    "tags": ["lab"]
                }),
            )
            .unwrap();
        app.session
            .execute("library.setViewPrefs", &json!({ "view_mode": "list" }))
            .unwrap();
        crate::library_folders::set_scope(
            &mut app,
            LibraryScope::Folder("Science/Physics".to_string()),
        );

        let ctx = egui::Context::default();
        let viewport = Vec2::new(1280.0, 800.0);
        let mut list_row_rect = Rect::NOTHING;
        let mut texts = Vec::new();
        for _ in 0..2 {
            let out = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, viewport)),
                    ..Default::default()
                },
                |ui| {
                    crate::theme::apply_light_visuals(ui.ctx());
                    let m = show_inner(&mut app, ui);
                    list_row_rect = *m
                        .card_rects
                        .first()
                        .expect("expected notebook list row rect");
                },
            );
            texts.clear();
            fn visit_text(shape: &egui::Shape, out: &mut Vec<(String, Rect)>) {
                match shape {
                    egui::Shape::Text(text) => {
                        out.push((text.galley.text().to_string(), text.visual_bounding_rect()));
                    }
                    egui::Shape::Vec(items) => {
                        for item in items {
                            visit_text(item, out);
                        }
                    }
                    _ => {}
                }
            }
            for clipped in &out.shapes {
                visit_text(&clipped.shape, &mut texts);
            }
            out.drop_without_applying_deltas();
        }

        let row_texts: Vec<&str> = texts
            .iter()
            .filter(|(_, r)| list_row_rect.contains(r.center()))
            .map(|(s, _)| s.as_str())
            .collect();
        assert!(row_texts.contains(&"Physics Notes"));
        assert!(row_texts.contains(&"#lab"));
        assert!(
            !row_texts.iter().any(|s| s.contains("Science / Physics")),
            "list row must not display the folder badge pill, got {row_texts:?}"
        );
    }

    #[test]
    fn folder_header_aligns_title_and_controls_on_one_row_without_subtitle() {
        fn collect_all_texts(shapes: &[egui::epaint::ClippedShape]) -> Vec<(String, Rect)> {
            fn visit(shape: &egui::Shape, out: &mut Vec<(String, Rect)>) {
                match shape {
                    egui::Shape::Text(text) => {
                        out.push((text.galley.text().to_string(), text.visual_bounding_rect()));
                    }
                    egui::Shape::Vec(items) => {
                        for item in items {
                            visit(item, out);
                        }
                    }
                    _ => {}
                }
            }
            let mut out = Vec::new();
            for clipped in shapes {
                visit(&clipped.shape, &mut out);
            }
            out
        }

        let mut app = PaperCraftApp::default();
        app.session
            .execute(
                "notebook.create",
                &json!({ "title": "Algebra", "folder_path": "Math" }),
            )
            .unwrap();
        app.session
            .execute("library.folder.create", &json!({ "path": "Math/Geometry" }))
            .unwrap();
        crate::library_folders::set_scope(&mut app, LibraryScope::Folder("Math".to_string()));

        let ctx = egui::Context::default();
        let viewport = Vec2::new(1280.0, 900.0);
        let mut metrics = HomeMetrics {
            header_rect: Rect::NOTHING,
            sidebar_rect: None,
            drawer_rect: None,
            content_rect: Rect::NOTHING,
            folder_tile_rects: Vec::new(),
            card_rects: Vec::new(),
            create_card_rect: None,
            first_card_actions_rect: Rect::NOTHING,
        };
        let mut texts = Vec::new();
        for _ in 0..2 {
            let out = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, viewport)),
                    ..Default::default()
                },
                |ui| {
                    crate::theme::apply_light_visuals(ui.ctx());
                    metrics = show_inner(&mut app, ui);
                },
            );
            texts = collect_all_texts(&out.shapes)
                .into_iter()
                .filter(|(_, r)| metrics.content_rect.contains(r.center()))
                .collect();
            out.drop_without_applying_deltas();
        }

        assert!(
            !texts
                .iter()
                .any(|(s, _)| s.contains("Open a subfolder") || s.contains("Drag notebooks")),
            "folder header must not render the cluttered instructional description, got {texts:?}"
        );

        let import_r = texts
            .iter()
            .find(|(s, _)| s == "Import PDF")
            .expect("expected Import PDF button in folder header")
            .1;
        let title_r = texts
            .iter()
            .filter(|(s, _)| s == "Math")
            .min_by(|(_, a), (_, b)| {
                (a.center().y - import_r.center().y)
                    .abs()
                    .total_cmp(&(b.center().y - import_r.center().y).abs())
            })
            .expect("expected Math folder title")
            .1;
        let badge_r = texts
            .iter()
            .find(|(s, _)| s.contains("1 notebook") && s.contains("1 folder"))
            .expect("expected folder count badge")
            .1;
        let sort_r = texts
            .iter()
            .find(|(s, _)| s == "Modified Date")
            .expect("expected Modified Date selector")
            .1;
        let newest_r = texts
            .iter()
            .find(|(s, _)| s == "Newest")
            .expect("expected Newest sort switch")
            .1;
        let grid_r = texts
            .iter()
            .find(|(s, _)| s == "Grid")
            .expect("expected Grid view switch")
            .1;

        for (name, rect) in [
            ("title", title_r),
            ("badge", badge_r),
            ("Modified Date", sort_r),
            ("Newest", newest_r),
            ("Grid", grid_r),
            ("Import PDF", import_r),
        ] {
            assert!(
                (rect.center().y - import_r.center().y).abs() <= 3.0,
                "expected {name} ({rect:?}) to share the same centerline as Import PDF ({import_r:?})"
            );
        }
        assert!(title_r.right() < badge_r.left());
        assert!(badge_r.right() < sort_r.left());
        assert!(sort_r.right() < newest_r.left());
        assert!(newest_r.right() < grid_r.left());
        assert!(grid_r.right() < import_r.left());

        // Trash keeps its 30-day retention notice while non-Trash scopes omit descriptions.
        crate::library_folders::set_scope(&mut app, LibraryScope::Trash);
        let mut trash_texts = Vec::new();
        for _ in 0..2 {
            let out = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, viewport)),
                    ..Default::default()
                },
                |ui| {
                    crate::theme::apply_light_visuals(ui.ctx());
                    metrics = show_inner(&mut app, ui);
                },
            );
            trash_texts = collect_all_texts(&out.shapes)
                .into_iter()
                .filter(|(_, r)| metrics.content_rect.contains(r.center()))
                .collect();
            out.drop_without_applying_deltas();
        }
        assert!(
            trash_texts.iter().any(|(s, _)| s.contains("30 days")),
            "expected Trash scope to keep its 30-day expiry notice, got {trash_texts:?}"
        );
    }

    #[test]
    fn home_brand_badge_resizes_1_to_1_and_replaces_stale_scale_without_leaking() {
        let ctx = egui::Context::default();
        let t = Tokens::light();
        let mut seen_tex_ids = std::collections::HashSet::new();
        for (ppp, expected_px) in [(1.0_f32, 36usize), (1.25, 45), (2.0, 72)] {
            let out = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(240.0, 80.0))),
                    viewports: std::iter::once((
                        egui::ViewportId::ROOT,
                        egui::ViewportInfo {
                            native_pixels_per_point: Some(ppp),
                            ..Default::default()
                        },
                    ))
                    .collect(),
                    ..Default::default()
                },
                |ui| {
                    ui.add_space(3.3);
                    let _ = draw_home_brand_badge(ui, &t);
                },
            );
            let effective_ppp = out.pixels_per_point;
            let primitives = ctx.tessellate(out.shapes.clone(), effective_ppp);
            out.drop_without_applying_deltas();

            let logo_tex = brand_logo_texture(&ctx).expect("brand logo texture should load");
            seen_tex_ids.insert(logo_tex.id());
            assert_eq!(logo_tex.size(), [expected_px, expected_px]);

            let mut badge_quads = 0usize;
            for clipped in &primitives {
                let egui::epaint::Primitive::Mesh(mesh) = &clipped.primitive else {
                    continue;
                };
                if mesh.texture_id != logo_tex.id() {
                    continue;
                }
                for quad in mesh.vertices.as_chunks::<4>().0 {
                    badge_quads += 1;
                    let mut b = Rect::NOTHING;
                    for v in quad {
                        b.extend_with(v.pos);
                        let px_x = v.pos.x * effective_ppp;
                        let px_y = v.pos.y * effective_ppp;
                        assert!(
                            (px_x - px_x.round()).abs() < 1e-2
                                && (px_y - px_y.round()).abs() < 1e-2,
                            "unaligned badge vertex at ppp={effective_ppp}: ({px_x}, {px_y})"
                        );
                    }
                    assert_eq!((b.width() * effective_ppp).round() as usize, expected_px);
                    assert_eq!((b.height() * effective_ppp).round() as usize, expected_px);
                }
            }
            assert_eq!(badge_quads, 1);
            assert!(
                ctx.tex_manager().read().num_allocated() <= 3,
                "brand logo cache leaked old-scale textures at ppp={ppp}"
            );
        }
        assert_eq!(seen_tex_ids.len(), 3);
    }
}
