#[cfg(not(target_arch = "wasm32"))]
use super::ai_models::{ai_model_details, ai_model_label, ai_model_management};
use super::{LightcraftApp, PhotoId, Tokens, divider, header, json, padded, register, slider, text_button};

/// The aspect presets of the Crop panel: (menu label, `crop.aspect` value).
const ASPECT_PRESETS: [(&str, &str); 10] = [
    ("Free", "free"),
    ("Original", "original"),
    ("1 × 1", "1x1"),
    ("4 × 5 / 8 × 10", "4x5"),
    ("8.5 × 11", "8.5x11"),
    ("5 × 7", "5x7"),
    ("2 × 3 / 4 × 6", "2x3"),
    ("4 × 3", "4x3"),
    ("16 × 9", "16x9"),
    ("16 × 10", "16x10"),
];

/// What the aspect button says for the stored lock (`aspect` = width × 100, height × 100):
/// a preset's name when the ratio matches one in either orientation, "Original" for the photo's own
/// shape, otherwise the ratio as `1.37 : 1`.
pub(super) fn aspect_label(aspect: Option<(u32, u32)>, original: Option<f64>) -> String {
    let Some((w, h)) = aspect else { return "Free".into() };
    if w == 0 || h == 0 {
        return "Free".into();
    }
    let r = w as f64 / h as f64;
    let is = |q: f64| q.is_finite() && q > 0.0 && ((r - q).abs() / q < 0.004 || (1.0 / r - q).abs() / q < 0.004);
    if original.is_some_and(is) {
        return "Original".into();
    }
    for (label, key) in ASPECT_PRESETS {
        if let Some((x, y)) = key.split_once('x')
            && let (Ok(x), Ok(y)) = (x.parse::<f64>(), y.parse::<f64>())
            && is(x / y)
        {
            return label.to_string();
        }
    }
    format!("{:.2} : 1", r.max(1.0 / r))
}

/// "Custom" row of the aspect menu: two number fields and an Apply button (`crop.aspect` `[w, h]`).
fn custom_aspect(app: &mut LightcraftApp, ui: &mut egui::Ui) {
    let key = egui::Id::unique("crop-custom-aspect");
    let (mut w, mut h): (String, String) = ui.data_mut(|d| d.get_temp(key)).unwrap_or_else(|| ("3".into(), "2".into()));
    let mut apply = false;
    ui.horizontal(|ui| {
        ui.label(crate::i18n::tr("Custom"));
        let a = ui.add(egui::TextEdit::singleline(&mut w).desired_width(34.0));
        crate::widgets::screen_reader_name(ui.ctx(), a.id, crate::i18n::tr("Width"));
        register(ui, "field:cropCustomW", a.rect);
        ui.label("×");
        let b = ui.add(egui::TextEdit::singleline(&mut h).desired_width(34.0));
        crate::widgets::screen_reader_name(ui.ctx(), b.id, crate::i18n::tr("Height"));
        register(ui, "field:cropCustomH", b.rect);
        let go = text_button(ui, "cropCustomApply", "Apply", false);
        apply = go.clicked() || ((a.lost_focus() || b.lost_focus()) && ui.input(|i| i.key_pressed(egui::Key::Enter)));
    });
    if apply {
        // Accept `3`, `2.5` and `3,5`; anything else (zero, negative, text, huge) is ignored.
        let num = |t: &str| t.trim().replace(',', ".").parse::<f64>().ok().filter(|v| v.is_finite() && *v > 0.0 && *v <= 1000.0);
        if let (Some(x), Some(y)) = (num(&w), num(&h))
            && (1.0 / lightcraft_geom::MAX_RATIO..=lightcraft_geom::MAX_RATIO).contains(&(x / y))
        {
            let _ = app.run("crop.aspect", json!({"aspect": [x, y]}));
            ui.close();
        }
    }
    ui.data_mut(|d| d.insert_temp(key, (w, h)));
}

/// The Crop and Geometry panels for photo `id`: the aspect ratio and its lock, the angle, the
/// Overlay dropdown (with Flip Overlay for Triangle and Spiral) and the Upright dropdown, where
/// Guided starts drawing guides on the photo and any other mode stops it.
pub(super) fn crop(app: &mut LightcraftApp, ui: &mut egui::Ui, id: PhotoId) {
    let d = app.session.develop_of(id).unwrap_or_default();
    header(ui, "Crop");
    padded(ui, |ui| {
        let original = app.session.catalog.photo(id).map(|p| {
            let (w, h) = (p.width.max(1) as f64, p.height.max(1) as f64);
            if d.orientation.swaps_axes() { h / w } else { w / h }
        });
        ui.horizontal(|ui| {
            ui.label(crate::i18n::tr("Aspect Ratio"));
            let cur = aspect_label(app.crop_tool_aspect(), original);
            let t = Tokens::get(ui.ctx());
            let r = crate::widgets::dropdown(ui, "cropAspect", crate::i18n::tr(&cur), t.font(12.5), t.text);

            egui::Popup::menu(&r).show(|ui| {
                for (label, a) in ASPECT_PRESETS {
                    if ui.button(crate::i18n::tr(label)).clicked() {
                        let _ = app.run("crop.aspect", json!({"aspect": a}));
                    }
                }
                ui.separator();
                custom_aspect(app, ui);
            });
            let locked = app.crop_tool_aspect().is_some();
            if text_button(ui, "cropLock", if locked { "Locked" } else { "Lock" }, locked).clicked() {
                let _ = app.run("crop.aspect", json!({"aspect": "toggle"}));
            }
        });
        // the size the crop gives at full resolution, kept up to date while it is dragged (issue #4106)
        if let Some(size) = crate::panels::detail::crop_size_text(app, id) {
            ui.horizontal(|ui| {
                ui.label(crate::i18n::tr("Size"));
                let r = ui.label(egui::RichText::new(size).color(Tokens::get(ui.ctx()).text_dim));
                register(ui, "cropSize", r.rect);
            });
        }
        ui.add_space(6.0);
        ui.horizontal_wrapped(|ui| {
            if text_button(ui, "cropRotateLeft", crate::i18n::tr("Rotate Left"), false).clicked() {
                let _ = app.run("photo.rotateLeft", json!({}));
            }
            if text_button(ui, "cropRotateRight", crate::i18n::tr("Rotate Right"), false).clicked() {
                let _ = app.run("photo.rotateRight", json!({}));
            }
        });
        ui.add_space(6.0);
        ui.horizontal_wrapped(|ui| {
            if text_button(ui, "cropFlipH", crate::i18n::tr("Flip H"), d.crop.flip_h).clicked() {
                let _ = app.run("photo.flipHorizontal", json!({}));
            }
            if text_button(ui, "cropFlipV", crate::i18n::tr("Flip V"), d.crop.flip_v).clicked() {
                let _ = app.run("photo.flipVertical", json!({}));
            }
            if text_button(ui, "cropSwapAspect", crate::i18n::tr("Swap Aspect (X)"), false).clicked() {
                let _ = app.run("crop.rotateAspect", json!({}));
            }
            if text_button(ui, "cropReset", crate::i18n::tr("Reset"), false).clicked() {
                let _ = app.run("crop.reset", json!({}));
            }
        });
    });
    let ang = lightcraft_develop::controls::find("crop.angle").copied();
    if let Some(spec) = ang {
        let out = slider(ui, &spec, d.crop.geometry.angle, true, Some("Straighten"));
        crate::panels::edit::apply_slider_out(app, &spec, out, |app, v| app.run("crop.straighten", json!({"angle": v})));
        // an exact angle, typed (issue #534): a field of its own, besides the slider's value
        padded(ui, |ui| {
            ui.horizontal(|ui| {
                ui.label(crate::i18n::tr("Angle"));
                let mut angle = d.crop.geometry.angle;
                let escape = ui.input(|i| i.key_pressed(egui::Key::Escape));
                let r = ui.add(
                    egui::DragValue::new(&mut angle)
                        .range(spec.min..=spec.max)
                        .clamp_existing_to_range(false)
                        .speed(0.05)
                        .fixed_decimals(2)
                        // as the readout writes it: "+2.50", and every zero "0.00"
                        .custom_formatter(|v, _| crate::panels::detail::crop_angle_label(v).trim_end_matches('°').to_string())
                        .suffix("°")
                        // read as the Straighten value reads a typed one: "-3,25" too
                        .custom_parser(|text| crate::widgets::typed_value(&spec, text.trim().trim_end_matches('°')))
                        // a typed angle applies on Return (or leaving the field), not keystroke by
                        // keystroke: no half-typed angles, one undo step
                        .update_while_editing(false),
                );
                crate::widgets::register(ui, "cropAngleField", r.rect);
                // a drag on the field is one undo step, like the slider's
                if r.drag_started() {
                    let _ = app.run("develop.beginInteraction", json!({"label": "Straighten"}));
                }
                // egui reports a change while text is typed even when the value isn't updated yet:
                // apply only a new angle
                // Esc keeps the old angle, but egui applies the typed text on the frame after the
                // one where Esc took the focus away: remember the Esc for that frame
                let cancel = egui::Id::unique("cropAngleFieldEscaped");
                let escaped = ui.data_mut(|m| m.remove_temp::<bool>(cancel)).unwrap_or(false);
                if escape && r.lost_focus() {
                    ui.data_mut(|m| m.insert_temp(cancel, true));
                }
                if r.changed() && !escaped && angle.is_finite() && angle != d.crop.geometry.angle {
                    let _ = app.run("crop.straighten", json!({"angle": (angle.clamp(spec.min, spec.max) * 100.0).round() / 100.0}));
                }
                if r.drag_stopped() {
                    let _ = app.run("develop.endInteraction", json!({}));
                }
            });
        });
    }
    padded(ui, |ui| {
        ui.horizontal(|ui| {
            let on = app.ui.tool == "straighten";
            if text_button(ui, "straightenTool", crate::i18n::tr("Straighten Tool"), on)
                .on_hover_text(crate::i18n::tr("Drag along the horizon; double-click for Auto"))
                .clicked()
            {
                app.ui.tool = if on { String::new() } else { "straighten".into() };
            }
            if text_button(ui, "straightenAuto", crate::i18n::tr("Auto"), false).clicked() {
                app.auto_straighten(ui.ctx());
            }
        });
    });
    padded(ui, |ui| {
        use crate::state::CropOverlay as O;
        let overlays = [
            (O::Thirds, "Thirds", "thirds"),
            (O::Grid, "Grid", "grid"),
            (O::Golden, "Golden Ratio", "golden"),
            (O::Diagonal, "Diagonal", "diagonal"),
            (O::Triangle, "Triangle", "triangle"),
            (O::Spiral, "Spiral", "spiral"),
            (O::None, "None", "none"),
        ];
        if let Some(o) = crate::widgets::labeled_dropdown(ui, "cropOverlay", "Overlay", "", &overlays, app.ui.crop_overlay) {
            app.ui.crop_overlay = o;
        }
        if matches!(app.ui.crop_overlay, O::Triangle | O::Spiral)
            && text_button(ui, "cropOverlayOrient", crate::i18n::tr("Flip Overlay (⇧O)"), false).clicked()
        {
            let _ = app.run("view.cropOverlayOrientation", json!({}));
        }
    });
    divider(ui);
    header(ui, "Geometry");
    padded(ui, |ui| {
        use lightcraft_develop::Upright;
        let modes = [
            (Upright::Off, "Off", "off"),
            (Upright::Auto, "Auto", "auto"),
            (Upright::Guided, "Guided", "guided"),
            (Upright::Level, "Level", "level"),
            (Upright::Vertical, "Vertical", "vertical"),
            (Upright::Full, "Full", "full"),
        ];
        if let Some(mode) = crate::widgets::labeled_dropdown(ui, "upright", "Perspective Correction", "", &modes, d.geometry.upright) {
            let r = app.run("geometry.upright", json!({"mode": mode}));
            upright_note(app, ui.ctx(), r.as_ref().ok());
            // Guided starts drawing guides on the photo; any other mode stops it
            app.ui.tool = if mode == Upright::Guided { "guidedUpright".into() } else { String::new() };
        }
        let guided = d.geometry.upright == lightcraft_develop::Upright::Guided;
        ui.horizontal_wrapped(|ui| {
            if !guided
                && d.geometry.upright != lightcraft_develop::Upright::Off
                && text_button(ui, "uprightUpdate", crate::i18n::tr("Update"), false).clicked()
            {
                let mode = serde_json::to_value(d.geometry.upright).unwrap_or_default();
                let r = app.run("geometry.upright", json!({"mode": mode}));
                upright_note(app, ui.ctx(), r.as_ref().ok());
            }
            if guided {
                let drawing = app.ui.tool == "guidedUpright";
                if text_button(ui, "uprightDraw", crate::i18n::tr("Draw Guides"), drawing).clicked() {
                    app.ui.tool = if drawing { String::new() } else { "guidedUpright".into() };
                }
                if !d.geometry.guides.is_empty() && text_button(ui, "uprightClear", crate::i18n::tr("Clear Guides"), false).clicked() {
                    let _ = app.run("geometry.guides", json!({"guides": []}));
                }
            }
        });
        if guided {
            ui.label(
                egui::RichText::new(crate::i18n::tr_format!(
                    "{} of 4 guides — drag along lines that should be vertical or horizontal.",
                    d.geometry.guides.len()
                ))
                .size(11.0)
                .color(Tokens::get(ui.ctx()).text_dim),
            );
        }
        ui.add_space(4.0);
        let mut c = d.geometry.constrain_crop;
        if ui.checkbox(&mut c, crate::i18n::tr("Constrain Crop")).changed() {
            let _ = app.run("develop.merge", json!({"settings": {"geometry": {"constrain_crop": c}}, "label": "Constrain Crop"}));
        }
    });
    for spec in lightcraft_develop::controls::in_section(lightcraft_develop::Section::Geometry).filter(|c| c.id != "crop.angle") {
        let v = lightcraft_develop::controls::get(&d, spec.id).unwrap_or(spec.default);
        let out = slider(ui, spec, v, true, None);
        crate::panels::edit::apply_slider_out(app, spec, out, |app, v| app.run("develop.set", json!({"control": spec.id, "value": v})));
    }
}

/// The Remove panel for photo `id`: the Mode dropdown, where None (shown while no brush is chosen)
/// lets spots be selected and moved without painting new ones, Find Dust Spots, the brush settings
/// (which edit the selected spot too) and the Tool Overlay choice.
pub(super) fn remove(app: &mut LightcraftApp, ui: &mut egui::Ui, id: PhotoId) {
    let d = app.session.develop_of(id).unwrap_or_default();
    header(ui, "Remove");
    let key = egui::Id::unique("ai-remove-brush-mode");
    let mut ai_mode = ui.data(|data| data.get_temp::<bool>(key)).unwrap_or(true);
    padded(ui, |ui| {
        let response = ui.checkbox(&mut ai_mode, crate::i18n::tr("AI removal"));
        crate::widgets::register(ui, "aiRemoveBrushMode", response.rect);
        if response.changed() {
            ui.data_mut(|data| data.insert_temp(key, ai_mode));
            app.gesture = None;
            if ai_mode {
                app.ui.visualize_spots = false;
            }
            let _ = app.run("aiRemove.clearSelection", json!({}));
        }
        if ai_mode {
            ui.add_space(6.0);
            let mode_key = egui::Id::unique("ai-remove-selection-mode");
            let mut mode = ui.data(|data| data.get_temp::<u8>(mode_key)).unwrap_or(0);
            ui.horizontal_wrapped(|ui| {
                for (value, widget, label) in
                    [(0, "aiRemoveObjectMode", "Object"), (1, "aiRemovePaintMode", "Brush"), (2, "aiRemoveSubtractMode", "Subtract")]
                {
                    if text_button(ui, widget, crate::i18n::tr(label), mode == value).clicked() {
                        mode = value;
                        app.gesture = None;
                        ui.data_mut(|data| data.insert_temp(mode_key, mode));
                    }
                }
            });
            ui.label(
                egui::RichText::new(crate::i18n::tr(match mode {
                    0 => "Click to select or refine. Shift-click adds an object. Option-click excludes.",
                    2 => "Paint over parts of the selection to erase them.",
                    _ => "Paint to select. Drag with Shift to add a stroke or with Option to erase.",
                }))
                .size(12.0)
                .color(Tokens::get(ui.ctx()).text_dim),
            );
        }
        ui.add_space(4.0);
    });
    if !ai_mode {
        padded(ui, |ui| {
            // None, the first item, is what shows while no brush is chosen: the photo then takes no new
            // spots (`retouch.rs`), and existing ones can still be selected and moved
            let modes = [
                ("", "None", "none"),
                ("remove", "Remove", "remove"),
                ("fill", "Content-Aware", "fill"),
                ("heal", "Heal", "heal"),
                ("clone", "Clone", "clone"),
            ];
            let current = modes.iter().find(|(tool, _, _)| app.ui.tool == *tool).map_or("", |m| m.0);
            if let Some(tool) = crate::widgets::labeled_dropdown(ui, "removeMode", "Mode", "", &modes, current) {
                app.ui.tool = tool.into();
            }
            ui.add_space(8.0);
            ui.label(crate::i18n::tr_format!("{} spot(s) on this photo", d.spots.len()));
            ui.add_space(4.0);
            if text_button(ui, "findDust", crate::i18n::tr("Find Dust Spots"), false)
                .on_hover_text(crate::i18n::tr("Heal the small, soft dark spots sensor dust leaves on smooth areas"))
                .clicked()
            {
                match app.run("spot.findDust", json!({})) {
                    Ok(r) => {
                        let n = r["added"].as_u64().unwrap_or(0);
                        app.toast(
                            ui.ctx(),
                            if n == 0 {
                                crate::i18n::tr("No dust spots found").to_string()
                            } else {
                                crate::i18n::tr_format!("Healed {n} dust spot{}", if n == 1 { "" } else { "s" }, n = n)
                            },
                        );
                    }
                    Err(e) => app.toast(ui.ctx(), e),
                }
            }
            ui.add_space(4.0);
            ui.label(
                egui::RichText::new(crate::i18n::tr("Paint over a distraction on the photo to remove it.")).color(Tokens::get(ui.ctx()).text_dim),
            );
        });
    }
    // brush settings; with a spot selected they edit that spot too
    let sel = if ai_mode { None } else { app.session.active_spot.and_then(|i| d.spots.get(i).map(|sp| (i, sp.clone()))) };
    if let Some((i, sp)) = &sel {
        (app.ui.remove_size, app.ui.remove_feather, app.ui.remove_opacity) = (sp.size as f32, sp.feather as f32, sp.opacity as f32);
        divider(ui);
        let mode = match sp.mode {
            lightcraft_develop::SpotMode::Heal => "Heal",
            lightcraft_develop::SpotMode::Clone => "Clone",
            lightcraft_develop::SpotMode::Remove => "Remove",
            lightcraft_develop::SpotMode::Fill => "Content-Aware",
        };
        crate::panels::edit::sub_title(ui, &crate::i18n::tr_format!("{mode} spot {} of {}", i + 1, d.spots.len(), mode = crate::i18n::tr(mode)));
    }
    let plain = |id: &'static str, label: &'static str, min: f64, max: f64, default: f64| lightcraft_develop::ControlSpec {
        id,
        label,
        section: lightcraft_develop::Section::Detail,
        min,
        max,
        default,
        step: 1.0,
        decimals: 0,
        track: lightcraft_develop::Track::Plain,
    };
    if ai_mode && let Some(margin) = app.session.ai_remove.object_selection.as_ref().filter(|s| s.has_object_mask()).map(|s| s.margin) {
        let editable = !app.session.ai_remove.selecting && !app.session.ai_remove.busy();
        ui.add_enabled_ui(editable, |ui| {
            let out = slider(ui, &plain("ui.objectMargin", "Selection margin", 0.0, 20.0, 3.0), margin * 1000.0, true, None);
            if let Some(value) = out.value
                && let Err(e) = app.run("aiRemove.objectMargin", json!({"size": value / 1000.0}))
            {
                app.toast(ui.ctx(), e);
            }
        });
        padded(ui, |ui| {
            ui.label(
                egui::RichText::new(crate::i18n::tr("Extend the mask slightly to avoid leaving object edges behind."))
                    .size(12.0)
                    .color(Tokens::get(ui.ctx()).text_dim),
            );
        });
    }
    let object_mode = ai_mode && ui.data(|data| data.get_temp::<u8>(egui::Id::unique("ai-remove-selection-mode"))).unwrap_or(0) == 0;
    let sliders = [
        (plain("ui.removeSize", "Size", 1.0, 250.0, 20.0), "size", (app.ui.remove_size * 1000.0) as f64),
        (plain("ui.removeFeather", "Feather", 0.0, 100.0, 50.0), "feather", app.ui.remove_feather as f64),
        (plain("ui.removeOpacity", "Opacity", 0.0, 100.0, 100.0), "opacity", app.ui.remove_opacity as f64),
    ];
    for (spec, key, v) in sliders {
        if ai_mode && (key != "size" || object_mode) {
            continue;
        }
        let out = slider(ui, &spec, v, true, None);
        let scale = if key == "size" { 1000.0 } else { 1.0 };
        if let Some(v) = out.value {
            match key {
                "size" => app.ui.remove_size = (v / scale) as f32,
                "feather" => app.ui.remove_feather = v as f32,
                _ => app.ui.remove_opacity = v as f32,
            }
        }
        if ai_mode
            && out.value.is_some()
            && let Some(mut selection) = app.session.ai_remove.selection.clone()
        {
            selection.size = f64::from(app.ui.remove_size);
            selection.feather = f64::from(app.ui.remove_feather);
            selection.opacity = f64::from(app.ui.remove_opacity);
            let points: Vec<[f64; 2]> = selection.points.iter().map(|p| [p.x, p.y]).collect();
            let _ =
                app.run("aiRemove.select", json!({"points":points,"size":selection.size,"feather":selection.feather,"opacity":selection.opacity}));
        }
        if sel.is_some() {
            crate::panels::edit::apply_slider_out(app, &spec, out, |app, v| app.run("spot.update", json!({key: v / scale})));
        }
    }
    padded(ui, |ui| {
        ui.label(egui::RichText::new(crate::i18n::tr("Hold Space: drag to pan, scroll to zoom.")).size(12.0).color(Tokens::get(ui.ctx()).text_dim));
    });
    if sel.is_some() {
        padded(ui, |ui| {
            ui.horizontal(|ui| {
                if text_button(ui, "spotRefresh", crate::i18n::tr("Refresh Source (/)"), false).clicked() {
                    let _ = app.run("spot.refreshSource", json!({}));
                }
                if text_button(ui, "spotDelete", crate::i18n::tr("Delete (⌫)"), false).clicked() {
                    let _ = app.run("spot.delete", json!({}));
                }
            });
        });
    }
    // Model selection and AI job controls belong to the AI brush, not classic spot tools.
    if ai_mode {
        divider(ui);
        padded(ui, |ui| {
            let t = Tokens::get(ui.ctx());
            ui.spacing_mut().item_spacing.y = 6.0;
            ui.add_space(6.0);
            let busy = app.session.ai_remove.busy();
            let selecting = app.session.ai_remove.selecting;
            let selected =
                app.session.ai_remove.selection.is_some() || app.session.ai_remove.object_selection.as_ref().is_some_and(|s| s.seg.is_some());
            let use_cloud = !cfg!(target_arch = "wasm32") && app.session.ai_remove.use_cloud;
            ui.label(egui::RichText::new(crate::i18n::tr("Processing")).font(t.semibold(13.0)).color(t.text_label));
            let provider = ui
                .add_enabled_ui(!busy && !selecting, |ui| {
                    crate::widgets::combo_box("ai-remove-provider")
                        .width(ui.available_width())
                        .selected_text(crate::i18n::tr(if use_cloud { "ChatGPT via Codex" } else { "Local on this Mac" }))
                        .show_ui(ui, |ui| {
                            for (cloud, label) in [(false, "Local on this Mac"), (true, "ChatGPT via Codex")] {
                                if ui
                                    .add_enabled(
                                        !cloud || !cfg!(target_arch = "wasm32"),
                                        egui::Button::selectable(use_cloud == cloud, crate::i18n::tr(label)),
                                    )
                                    .clicked()
                                    && let Err(e) = app.run("aiRemove.provider", json!({"provider":if cloud { "chatgpt" } else { "local" }}))
                                {
                                    app.toast(ui.ctx(), e);
                                }
                            }
                        })
                })
                .inner;
            crate::widgets::name_combo(&provider.response, crate::i18n::tr("Processing"));
            crate::widgets::register(ui, "aiRemoveProvider", provider.response.rect);
            let use_cloud = !cfg!(target_arch = "wasm32") && app.session.ai_remove.use_cloud;
            if use_cloud {
                ui.label(
                    egui::RichText::new(crate::i18n::tr(
                        "Sends the image region and mask to OpenAI. Uses your ChatGPT plan through Codex; ChatGPT login required, no API key.",
                    ))
                    .size(12.0)
                    .color(t.text_dim),
                );
            }
            if !cfg!(target_arch = "wasm32") {
                let mut match_lighting = app.session.ai_remove.match_lighting.unwrap_or(true);
                let response = ui
                    .add_enabled(!busy && !selecting, egui::Checkbox::new(&mut match_lighting, crate::i18n::tr("Match brightness to surroundings")));
                crate::widgets::register(ui, "aiRemoveMatchLighting", response.rect);
                if response.changed()
                    && let Err(e) = app.run("aiRemove.matchLighting", json!({"enabled":match_lighting}))
                {
                    app.toast(ui.ctx(), e);
                }
                ui.label(
                    egui::RichText::new(crate::i18n::tr("May look unsuitable at lighting or material boundaries. Turn off if needed."))
                        .size(12.0)
                        .color(t.text_dim),
                );
            }
            #[cfg(target_arch = "wasm32")]
            let (model_id, supports_effects, supports_reconstruction) = (String::new(), false, false);
            #[cfg(not(target_arch = "wasm32"))]
            let (model_id, supports_effects, supports_reconstruction) = {
                let status = app.session.execute("aiModels.status", &json!({})).unwrap_or_default();
                let store = &status["store"];
                let models = store["models"].as_array().cloned().unwrap_or_default();
                let selected = store["defaults"]["selected_model_id"].as_str().unwrap_or_default();
                let model_id = selected.to_owned();
                let label = models
                    .iter()
                    .find(|m| m["id"] == selected)
                    .map(ai_model_label)
                    .unwrap_or_else(|| crate::i18n::tr("No installed AI model").to_owned());
                if !use_cloud {
                    ui.label(egui::RichText::new(crate::i18n::tr("AI model")).font(t.semibold(13.0)).color(t.text_label));
                    let response = crate::widgets::combo_box("ai-remove-model").width(ui.available_width()).selected_text(label).show_ui(ui, |ui| {
                        for model in &models {
                            if let Some(id) = model["id"].as_str() {
                                let label = ai_model_label(model);
                                if ui
                                    .add_enabled(!busy && status["running"] != true, egui::Button::selectable(id == selected, label))
                                    .on_hover_text(ai_model_details(model))
                                    .clicked()
                                {
                                    let _ = app.run("aiModels.setDefault", json!({"id":id}));
                                }
                            }
                        }
                    });
                    if let Some(model) = models.iter().find(|m| m["id"] == selected) {
                        response.response.clone().on_hover_text(ai_model_details(model));
                    }
                    crate::widgets::name_combo(&response.response, crate::i18n::tr("AI model"));
                    crate::widgets::register(ui, "aiRemoveModel", response.response.rect);
                    // Store diagnostics can include long paths and arrive between pointer frames.
                    // Keep them in the management window so controls below this row stay in place.
                    ai_model_management(app, ui, &status);
                }
                if status["running"] == true {
                    ui.ctx().request_repaint_after(std::time::Duration::from_millis(100));
                }
                let supports_effects = if use_cloud {
                    models.iter().any(|m| m["id"] == lightcraft_engine::ai_models::EFFECTS_MODEL_ID && m["supports_effects"] == true)
                } else {
                    models.iter().find(|m| m["id"] == selected).is_some_and(|m| m["supports_effects"] == true)
                };
                let supports_reconstruction = models.iter().find(|m| m["id"] == selected).is_some_and(|m| m["supports_reconstruction"] == true);
                (model_id, supports_effects, supports_reconstruction)
            };
            let mut include_effects = app.session.ai_remove.include_effects.unwrap_or(true) && supports_effects;
            let response = ui.add_enabled(
                !busy && !selecting && supports_effects,
                egui::Checkbox::new(&mut include_effects, crate::i18n::tr("Include shadows and reflections")),
            );
            crate::widgets::register(ui, "aiRemoveEffects", response.rect);
            if response.changed() {
                let _ = app.run("aiRemove.effects", json!({"enabled":include_effects}));
            }
            if !supports_effects {
                ui.label(
                    egui::RichText::new(crate::i18n::tr("Shadows and reflections require a supported native ObjectClear runtime."))
                        .size(12.0)
                        .color(t.text_dim),
                );
            }
            if use_cloud && supports_effects {
                ui.label(
                    egui::RichText::new(crate::i18n::tr(
                        "Detects shadows and reflections locally with ObjectClear; ChatGPT reconstructs the selected region.",
                    ))
                    .size(12.0)
                    .color(t.text_dim),
                );
            }
            if use_cloud && !supports_effects {
                ui.label(egui::RichText::new(crate::i18n::tr("Object removal is available without a local model.")).size(12.0).color(t.text_dim));
            }
            if !use_cloud {
                let mut reconstruct = app.session.ai_remove.reconstruction_enabled(None) && supports_reconstruction && include_effects;
                let response = ui.add_enabled(
                    !busy && !selecting && supports_reconstruction && include_effects,
                    egui::Checkbox::new(&mut reconstruct, crate::i18n::tr("Detailed background reconstruction")),
                );
                let response = response.on_hover_text(crate::i18n::tr("Two local stages with ObjectClear and RORem; takes longer."));
                crate::widgets::register(ui, "aiRemoveReconstruction", response.rect);
                if response.changed() {
                    let _ = app.run("aiRemove.reconstruction", json!({"mode":if reconstruct { "objectclear-rorem" } else { "selected" }}));
                }
                ui.label(
                    egui::RichText::new(crate::i18n::tr(if supports_reconstruction && include_effects {
                        "Reconstructs background texture and transitions; takes longer."
                    } else {
                        "Detailed reconstruction needs both local models and enabled shadow and reflection removal."
                    }))
                    .size(12.0)
                    .color(t.text_dim),
                );
            }
            ui.add_space(8.0);
            if ui
                .add_enabled_ui((selected || sel.is_some()) && !busy && !selecting && (use_cloud || !model_id.is_empty()), |ui| {
                    let response = ui.add_sized(
                        [ui.available_width(), 34.0],
                        egui::Button::new(crate::i18n::tr(if use_cloud { "Remove with ChatGPT" } else { "Remove selected area" })),
                    );
                    crate::widgets::register(ui, "aiRemoveStart", response.rect);
                    response
                })
                .inner
                .clicked()
                && let Err(e) = app.run(
                    "aiRemove.start",
                    if use_cloud {
                        json!({"provider":"chatgpt","includeEffects":include_effects,"matchLighting":app.session.ai_remove.match_lighting.unwrap_or(true)})
                    } else {
                        json!({"provider":"local","modelId":model_id,"matchLighting":app.session.ai_remove.match_lighting.unwrap_or(true)})
                    },
                )
            {
                app.toast(ui.ctx(), e);
            }
            if (selected || selecting || app.session.ai_remove.object_selection.is_some())
                && ui.add_sized([ui.available_width(), 28.0], egui::Button::new(crate::i18n::tr("Clear AI selection"))).clicked()
            {
                let _ = app.run("aiRemove.clearSelection", json!({}));
            }
            let message = app.session.ai_remove.message.clone();
            if !message.is_empty() {
                ui.add_space(6.0);
                ui.label(egui::RichText::new(crate::i18n::tr(&message)).size(12.0).color(t.text_dim));
            }
            if selecting {
                ui.spinner();
                ui.label(crate::i18n::tr("Selecting object…"));
                ui.ctx().request_repaint_after(std::time::Duration::from_millis(50));
            }
            if busy {
                ui.spinner();
                if ui.add_sized([ui.available_width(), 28.0], egui::Button::new(crate::i18n::tr("Cancel AI Remove"))).clicked() {
                    let _ = app.run("aiRemove.cancel", json!({}));
                }
            }
            if app.session.ai_remove.draft.is_some() {
                ui.add_space(10.0);
                divider(ui);
                ui.add_space(6.0);
                ui.label(egui::RichText::new(crate::i18n::tr("Preview shown on the photo. Accept to keep the result.")).size(12.0).color(t.text_dim));
                let mut original = app.session.ai_remove.preview_original;
                let response = ui.checkbox(&mut original, crate::i18n::tr("Show photo without AI draft"));
                crate::widgets::register(ui, "aiRemovePreviewOriginal", response.rect);
                if response.changed() {
                    let _ = app.run("aiRemove.previewOriginal", json!({"enabled":original}));
                }
                ui.add_space(4.0);
                if ui.add_sized([ui.available_width(), 34.0], egui::Button::new(crate::i18n::tr("Accept AI Remove"))).clicked()
                    && let Err(e) = app.run("aiRemove.accept", json!({}))
                {
                    app.toast(ui.ctx(), e);
                }
                if ui.add_sized([ui.available_width(), 28.0], egui::Button::new(crate::i18n::tr("Discard"))).clicked() {
                    let _ = app.run("aiRemove.cancel", json!({}));
                }
            }
            ui.add_space(6.0);
        });
    }
    if !d.ai_edits.is_empty() {
        divider(ui);
        padded(ui, |ui| {
            let t = Tokens::get(ui.ctx());
            ui.add_space(6.0);
            ui.label(egui::RichText::new(crate::i18n::tr("Saved retouches")).font(t.semibold(13.0)).color(t.text_label));
            ui.add_space(8.0);
            ui.spacing_mut().item_spacing.y = 8.0;
            for (i, edit) in d.ai_edits.iter().enumerate() {
                if d.ai_edits[..i].iter().any(|earlier| earlier.removal_id() == edit.removal_id()) {
                    continue;
                }
                ui.horizontal(|ui| {
                    ui.set_min_height(32.0);
                    let mut enabled = edit.enabled;
                    if ui.checkbox(&mut enabled, crate::i18n::tr_format!("AI patch {}", edit.id)).changed() {
                        let _ = app.run("aiRemove.update", json!({"id":edit.id,"enabled":enabled}));
                    }
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui.add_sized([60.0, 28.0], egui::Button::new(crate::i18n::tr("Delete"))).clicked() {
                            let _ = app.run("aiRemove.update", json!({"id":edit.id,"delete":true}));
                        }
                    });
                });
            }
            ui.add_space(4.0);
        });
    }
    if !ai_mode {
        // Visualize Spots (A): a black/white high-pass view that makes dust and specks stand out
        padded(ui, |ui| {
            let mut v = app.ui.visualize_spots;
            if ui.checkbox(&mut v, crate::i18n::tr("Visualize Spots (A)")).changed() {
                app.ui.visualize_spots = v;
            }
        });
        let spec = lightcraft_develop::ControlSpec {
            id: "ui.spotsThreshold",
            label: "Threshold",
            section: lightcraft_develop::Section::Detail,
            min: 0.0,
            max: 100.0,
            default: 50.0,
            step: 1.0,
            decimals: 0,
            track: lightcraft_develop::Track::Plain,
        };
        let out = slider(ui, &spec, app.ui.spots_threshold as f64, app.ui.visualize_spots, None);
        if let Some(v) = out.value {
            app.ui.spots_threshold = v as f32;
        }
        padded(ui, |ui| {
            tool_overlay_options(app, ui);
            ui.add_space(4.0);
            if !d.spots.is_empty() && text_button(ui, "removeClear", crate::i18n::tr("Delete all spots"), false).clicked() {
                for i in (0..d.spots.len()).rev() {
                    let _ = app.run("spot.delete", json!({"index": i}));
                }
            }
        });
    }
}

/// Tool Overlay: when the spot and mask pins show on the photo (Auto / Always / Selected / Never;
/// Shift+H steps through them). Remove and Masking panels.
pub(crate) fn tool_overlay_options(app: &mut LightcraftApp, ui: &mut egui::Ui) {
    use crate::state::ToolOverlay;
    let modes = ToolOverlay::ALL.map(|m| (m, m.label(), m.name()));
    let hint = "When pins show on the photo (Shift+H cycles)";
    if let Some(m) = crate::widgets::labeled_dropdown(ui, "toolOverlay", "Tool Overlay", hint, &modes, app.ui.tool_overlay) {
        let _ = app.run("view.toolOverlay", json!({"mode": m.name()}));
    }
}

pub(super) fn red_eye(app: &mut LightcraftApp, ui: &mut egui::Ui, id: PhotoId) {
    let d = app.session.develop_of(id).unwrap_or_default();
    header(ui, "Red Eye");
    padded(ui, |ui| {
        ui.horizontal_wrapped(|ui| {
            for (label, pet) in [("Red Eye", false), ("Pet Eye", true)] {
                if text_button(ui, &format!("eyeMode-{}", if pet { "pet" } else { "red" }), label, app.ui.eye_pet == pet).clicked() {
                    app.ui.eye_pet = pet;
                }
            }
        });
        ui.add_space(8.0);
        ui.label(
            egui::RichText::new(crate::i18n::tr("Drag over an eye on the photo; the pupil inside is found automatically."))
                .color(Tokens::get(ui.ctx()).text_dim),
        );
    });
    let n = d.red_eye.len();
    if n == 0 {
        return;
    }
    if app.ui.eye >= n {
        app.ui.eye = n - 1;
    }
    let i = app.ui.eye;
    let eye = d.red_eye[i];
    divider(ui);
    crate::panels::edit::sub_title(
        ui,
        &crate::i18n::tr_format!(
            "{label} {index} of {n}",
            label = crate::i18n::tr(if eye.pet { "Pet Eye" } else { "Red Eye" }),
            index = i + 1,
            n = n
        ),
    );
    for k in ["pupilSize", "darken"] {
        let cid = format!("redEye.{i}.{k}");
        let Some(spec) = lightcraft_develop::controls::find(&cid) else { continue };
        let v = lightcraft_develop::controls::get(&d, &cid).unwrap_or(spec.default);
        let out = slider(ui, spec, v, true, None);
        crate::panels::edit::apply_slider_out(app, spec, out, |app, v| app.run("develop.set", json!({"control": cid, "value": v})));
    }
    padded(ui, |ui| {
        if eye.pet {
            let mut on = eye.catchlight.is_some();
            if ui.checkbox(&mut on, crate::i18n::tr("Add Catchlight")).changed() {
                let _ = app.run("redeye.catchlight", json!({"index": i, "on": on}));
            }
            ui.add_space(4.0);
        }
        ui.horizontal(|ui| {
            if text_button(ui, "eyeDelete", crate::i18n::tr("Delete"), false).clicked() {
                let _ = app.run("redeye.delete", json!({"index": i}));
            }
            if n > 1 && text_button(ui, "eyeDeleteAll", crate::i18n::tr("Delete all"), false).clicked() {
                for k in (0..n).rev() {
                    let _ = app.run("redeye.delete", json!({"index": k}));
                }
            }
        });
    });
}

/// Upright that found nothing to correct says why, as a note over the photo.
fn upright_note(app: &mut LightcraftApp, ctx: &egui::Context, result: Option<&serde_json::Value>) {
    if let Some(note) = result.and_then(|r| r.get("note")).and_then(serde_json::Value::as_str) {
        app.toast_for(ctx, note.to_string(), 8.0);
    }
}
