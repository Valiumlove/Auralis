//! Native source management; draw paths never run scripts or perform disk/network I/O.
use super::*;
use crate::sources::auto_fallback::AutoFallbackSettings;
use crate::sources::{InstalledSource, SourceManager};
use std::sync::mpsc::{self, TryRecvError};

#[derive(Clone, Debug)]
pub enum SourceUiAction {
    ToggleUrl,
    ImportUrl,
    ImportFile,
    Refresh,
    Details(String),
    ToggleEnabled(String, bool),
    SetActive(Option<String>),
    Test(String),
    Update(String),
    Delete(String),
    SaveAutoFallback(AutoFallbackSettings),
}

struct SourceUiResult {
    snapshot: Result<(Vec<InstalledSource>, Option<String>, AutoFallbackSettings), String>,
    message: Result<String, String>,
}

#[derive(Default)]
pub(super) struct SourceUiState {
    installed: Vec<InstalledSource>,
    active: Option<String>,
    auto_fallback: AutoFallbackSettings,
    expanded: Option<String>,
    loaded: bool,
    busy: bool,
    url_open: bool,
    url_focused: bool,
    url: String,
    url_rect: RectF,
    status: String,
    error: bool,
    receiver: Option<mpsc::Receiver<SourceUiResult>>,
    pub(super) revision: u64,
}

impl AppUi {
    /// Display the content source independently from the reused native audio engine.
    /// This reads the UI snapshot only; painting never opens the source repository.
    pub(super) fn plugin_playback_source_label(&self) -> Option<String> {
        if let Some(label) = self.smtc.audio_quality.as_deref().filter(|value| value.starts_with("来源:")) {
            return Some(label.split(" · ").next().unwrap_or(label).to_string());
        }
        let id = self.smtc.adam_id.as_deref()?.strip_prefix("plugin:")?.split(':').next()?;
        let name = self.source_ui.installed.iter().find(|source| source.id == id)
            .map(|source| source.metadata.name.trim()).filter(|name| !name.is_empty());
        Some(match name {
            Some(name) => format!("第三方音源 · {name}"),
            None => "第三方音源".to_string(),
        })
    }

    pub(super) fn source_url_hit(&self, x: f32, y: f32) -> bool {
        self.route == PageRoute::Settings
            && !self.show_lyrics_overlay
            && self.source_ui.url_open
            && self.source_ui.url_rect.contains(x, y)
    }

    pub(super) fn focus_source_url_at(&mut self, x: f32, y: f32) -> bool {
        let focused = self.source_url_hit(x, y);
        let changed = self.source_ui.url_focused != focused;
        self.source_ui.url_focused = focused;
        if changed { self.source_ui.revision = self.source_ui.revision.wrapping_add(1); }
        changed
    }

    fn source_input_focused(&self) -> bool {
        self.route == PageRoute::Settings && !self.show_lyrics_overlay
            && self.source_ui.url_open && self.source_ui.url_focused
    }

    pub(super) fn source_char_input(&mut self, ch: char) -> bool {
        if !self.source_input_focused() { return false; }
        match ch {
            '\u{1b}' | '\t' => self.source_ui.url_focused = false,
            '\r' | '\n' => self.execute_source_action(SourceUiAction::ImportUrl),
            '\u{08}' => { self.source_ui.url.pop(); }
            _ if !ch.is_control() && self.source_ui.url.len() + ch.len_utf8() <= 4096 => self.source_ui.url.push(ch),
            _ => {}
        }
        self.source_ui.revision = self.source_ui.revision.wrapping_add(1);
        true
    }

    pub(super) fn source_paste_input(&mut self, text: &str) -> bool {
        if !self.source_input_focused() { return false; }
        for ch in text.trim().chars().filter(|ch| !ch.is_control()) {
            if self.source_ui.url.len() + ch.len_utf8() > 4096 { break; }
            self.source_ui.url.push(ch);
        }
        self.source_ui.revision = self.source_ui.revision.wrapping_add(1);
        true
    }

    pub(super) fn poll_source_ui(&mut self) -> bool {
        let needs_source_names = self.smtc.adam_id.as_deref().is_some_and(|id| id.starts_with("plugin:"));
        if self.wake_hwnd != 0 && (self.route == PageRoute::Settings || needs_source_names) && !self.source_ui.loaded && !self.source_ui.busy {
            self.execute_source_action(SourceUiAction::Refresh);
            return true;
        }
        let result = self.source_ui.receiver.as_ref().map(|rx| rx.try_recv());
        match result {
            Some(Ok(result)) => {
                self.source_ui.receiver = None;
                self.source_ui.busy = false;
                self.source_ui.loaded = true;
                match result.snapshot {
                    Ok((installed, active, auto_fallback)) => {
                        let changed_source = self.source_ui.active != active
                            || self.source_ui.installed.iter().map(|s| (&s.id, &s.revision, s.enabled))
                                .ne(installed.iter().map(|s| (&s.id, &s.revision, s.enabled)));
                        if changed_source {
                            self.cancel_in_flight_search();
                            self.search_cache.clear();
                        }
                        self.source_ui.installed = installed;
                        self.source_ui.active = active;
                        self.source_ui.auto_fallback = auto_fallback;
                        self.source_ui.error = result.message.is_err();
                        self.source_ui.status = result.message.unwrap_or_else(|e| e);
                    }
                    Err(error) => { self.source_ui.error = true; self.source_ui.status = error; }
                }
                self.source_ui.revision = self.source_ui.revision.wrapping_add(1);
                true
            }
            Some(Err(TryRecvError::Disconnected)) => {
                self.source_ui.receiver = None;
                self.source_ui.busy = false;
                self.source_ui.loaded = true;
                self.source_ui.error = true;
                self.source_ui.status = "音源操作意外结束，请刷新后重试".to_string();
                self.source_ui.revision = self.source_ui.revision.wrapping_add(1);
                true
            }
            _ => false,
        }
    }

    fn start_source_task<F>(&mut self, operation: F)
    where F: FnOnce(std::sync::Arc<SourceManager>) -> Result<String, String> + Send + 'static,
    {
        if self.source_ui.busy { return; }
        let (sender, receiver) = mpsc::channel();
        self.source_ui.receiver = Some(receiver);
        self.source_ui.busy = true;
        self.source_ui.error = false;
        self.source_ui.status = "正在处理音源，请稍候…".to_string();
        self.source_ui.revision = self.source_ui.revision.wrapping_add(1);
        let hwnd = self.wake_hwnd;
        self.rt.spawn_blocking(move || {
            let result = match SourceManager::global() {
                Ok(manager) => {
                    let message = operation(manager.clone());
                    let snapshot = manager.list().and_then(|list| manager.active().map(|active| (list, active)))
                        .and_then(|(list, active)| manager.auto_fallback_settings().map(|settings| (list, active, settings)));
                    SourceUiResult { snapshot, message }
                }
                Err(error) => SourceUiResult { snapshot: Err(error.clone()), message: Err(error) },
            };
            let _ = sender.send(result);
            AppUi::post_ui_wake(hwnd);
        });
    }

    pub(super) fn execute_source_action(&mut self, action: SourceUiAction) {
        self.source_ui.revision = self.source_ui.revision.wrapping_add(1);
        match action {
            SourceUiAction::ToggleUrl => {
                self.source_ui.url_open = !self.source_ui.url_open;
                self.source_ui.url_focused = self.source_ui.url_open;
                self.search_focused = false;
                self.token_box_focused = false;
                self.nas_editor.focused_field = None;
            }
            SourceUiAction::Details(id) => {
                self.source_ui.expanded = if self.source_ui.expanded.as_ref() == Some(&id) { None } else { Some(id) };
            }
            SourceUiAction::Refresh => self.start_source_task(|_| Ok("音源列表已刷新".to_string())),
            SourceUiAction::ImportUrl => {
                let url = self.source_ui.url.trim().to_string();
                if url.is_empty() {
                    self.source_ui.status = "请先输入音源脚本的 HTTPS 地址".to_string();
                    self.source_ui.error = true;
                    return;
                }
                let hwnd = self.wake_hwnd;
                self.start_source_task(move |manager| {
                    if !confirm_source_install(hwnd) { return Ok("已取消安装".to_string()); }
                    let installed = manager.install_url(&url, true)?;
                    Ok(format!("已安装 {} {}", installed.metadata.name, installed.metadata.version))
                });
            }
            SourceUiAction::ImportFile => self.start_source_file_dialog(None),
            SourceUiAction::ToggleEnabled(id, enabled) => self.start_source_task(move |manager| {
                manager.set_enabled(&id, enabled)?;
                Ok(if enabled { "音源已启用" } else { "音源已禁用，收藏和播放列表未删除" }.to_string())
            }),
            SourceUiAction::SetActive(id) => self.start_source_task(move |manager| {
                manager.set_active(id.as_deref())?;
                Ok(if id.is_some() { "已设为第三方搜索音源" } else { "已恢复原平台搜索" }.to_string())
            }),
            SourceUiAction::Test(id) => self.start_source_task(move |manager| manager.test(&id)),
            SourceUiAction::Update(id) => {
                if self.source_ui.installed.iter().find(|source| source.id == id)
                    .is_some_and(|source| source.origin.is_none()) {
                    self.start_source_file_dialog(Some(id));
                    return;
                }
                let hwnd = self.wake_hwnd;
                self.start_source_task(move |manager| {
                    if !confirm_source_install(hwnd) { return Ok("已取消更新".to_string()); }
                    manager.update(&id)?;
                    Ok("音源已更新；更新失败时会保留旧版本".to_string())
                });
            }
            SourceUiAction::Delete(id) => {
                let hwnd = self.wake_hwnd;
                self.start_source_task(move |manager| {
                    if !confirm_source_message(hwnd, "删除此第三方音源？\n只删除音源脚本和配置，不会删除收藏或播放列表。", false) {
                        return Ok("已取消删除".to_string());
                    }
                    manager.remove(&id)?;
                    Ok("音源已删除，收藏和播放列表保持不变".to_string())
                });
            }
            SourceUiAction::SaveAutoFallback(settings) => self.start_source_task(move |manager| {
                manager.set_auto_fallback_settings(settings)?;
                Ok("自动换源设置已保存".to_string())
            }),
        }
    }

    fn start_source_file_dialog(&mut self, replace_id: Option<String>) {
        if self.source_ui.busy || self.wake_hwnd == 0 { return; }
        let (sender, receiver) = mpsc::channel();
        self.source_ui.receiver = Some(receiver);
        self.source_ui.busy = true;
        self.source_ui.status = if replace_id.is_some() {
            "请选择此本地音源的新版本 JavaScript 脚本".to_string()
        } else { "请选择音源 JavaScript 脚本文件".to_string() };
        self.spawn_sta_file_dialog(move |_, hwnd| {
            let result = (|| {
                let manager = SourceManager::global()?;
                let message = match pick_source_file_dialog(hwnd) {
                    Some(path) if confirm_source_install(hwnd) => match replace_id.as_deref() {
                        Some(id) => manager.replace_file(id, &path, true)
                            .map(|_| "本地音源已更新，安装标识、配置和启用状态已保留".to_string()),
                        None => manager.install_file(&path, true)
                            .map(|source| format!("已安装 {} {}", source.metadata.name, source.metadata.version)),
                    },
                    _ => Ok("已取消安装或更新".to_string()),
                };
                let snapshot = manager.list().and_then(|list| manager.active().map(|active| (list, active)))
                    .and_then(|(list, active)| manager.auto_fallback_settings().map(|settings| (list, active, settings)));
                Ok::<_, String>(SourceUiResult { snapshot, message })
            })();
            let event = result.unwrap_or_else(|error| SourceUiResult { snapshot: Err(error.clone()), message: Err(error) });
            let _ = sender.send(event);
        });
    }

    pub(super) fn draw_source_management(&mut self, r: &mut D2DRenderer, x: f32, y: f32, w: f32) -> f32 {
        self.source_ui.url_rect = RectF::default();
        let rows = self.source_ui.installed.clone();
        let (header_positions, header_height) = source_control_positions(w, &[108.0, 88.0, 62.0]);
        let (control_positions, controls_height) = source_control_positions(w, &[58.0,110.0,58.0,58.0,58.0]);
        let header_h = 64.0 + header_height;
        let url_h = if w < 360.0 { 104.0 } else { 70.0 };
        let mut card_h = header_h + if self.source_ui.url_open { url_h } else { 0.0 };
        let fallback_h = auto_fallback_settings_height(&self.source_ui.auto_fallback, &rows);
        card_h += fallback_h;
        for source in &rows {
            let row_h = 68.0 + controls_height + source_quality_layout(source, w).1;
            card_h += row_h + if self.source_ui.expanded.as_ref() == Some(&source.id) { source_detail_layout(source, w).1 } else { 0.0 };
        }
        let total = 27.0 + card_h + 58.0;
        if y + total < -60.0 || y > r.logical_height() + 60.0 { return y + total; }
        let cy = Self::draw_ipad_section_header(r, x, y, w, "音乐服务 · 音源管理");
        Self::draw_ipad_card_box(r, RectF::new(x, cy, w, card_h), false);
        let action = |value| if self.source_ui.busy { None } else { Some(UiAction::SourceManagement(value)) };
        let buttons = [
            ("本地文件导入", 108.0, action(SourceUiAction::ImportFile)),
            ("URL 导入", 88.0, action(SourceUiAction::ToggleUrl)),
            ("刷新", 62.0, action(SourceUiAction::Refresh)),
        ];
        for ((text, _, action), (dx, dy, width)) in buttons.into_iter().zip(header_positions) {
            self.draw_ipad_pill_btn(r, RectF::new(x + 18.0 + dx, cy + 12.0 + dy, width, 28.0), text, None, false, action);
        }
        let status = if self.source_ui.status.is_empty() { "支持 Auralis 原生音源和兼容的 LX Music 脚本" } else { &self.source_ui.status };
        r.draw_text(status, RectF::new(x + 18.0, cy + header_height + 20.0, w - 36.0, 36.0), 11.8, 400,
            if self.source_ui.error { r.theme().accent } else { r.theme().text_muted }, TextAlign::Left, false, false);
        let mut row_y = cy + header_h;
        if self.source_ui.url_open {
            let field_w = if w < 360.0 { w - 36.0 } else { w - 126.0 };
            let rect = RectF::new(x + 18.0, row_y + 4.0, field_w.max(40.0), 34.0);
            self.source_ui.url_rect = rect;
            r.fill_rounded_rect(rect, 8.0, r.theme().mix_color(Color::rgba(255, 255, 255, 0.06), Theme::light().bg_card_hover));
            r.stroke_rounded_rect(rect, 8.0, if self.source_ui.url_focused { r.theme().mix_color(Color::rgb(10,132,255), Theme::light().accent) } else { r.theme().mix_color(Color::rgba(255,255,255,0.12), Theme::light().divider) }, 1.0);
            let text = if self.source_ui.url.is_empty() { "https://… 音源脚本地址" } else { &self.source_ui.url };
            r.draw_text(text, rect.inset(10.0, 0.0), 12.0, 400, r.theme().text_primary, TextAlign::Left, true, false);
            let install = if self.source_ui.busy { None } else { Some(UiAction::SourceManagement(SourceUiAction::ImportUrl)) };
            let install_y = row_y + if w < 360.0 { 46.0 } else { 6.0 };
            self.draw_ipad_pill_btn(r, RectF::new(x+w-98.0, install_y, 80.0, 30.0), "安装", Some(r.theme().mix_color(Color::rgb(10,132,255), Theme::light().accent)), false, install);
            row_y += url_h;
        }
        self.draw_auto_fallback_settings(r, x, row_y, w, &rows);
        row_y += fallback_h;
        for source in &rows {
            Self::draw_ipad_divider(r, x, w, row_y);
            let (quality_summary, quality_h) = source_quality_layout(source, w);
            let row_h = 68.0 + controls_height + quality_h;
            let expanded = self.source_ui.expanded.as_ref() == Some(&source.id);
            let current = self.source_ui.active.as_ref() == Some(&source.id);
            let kind = match source.metadata.kind { crate::sources::SourceKind::Auralis => "Auralis 原生", crate::sources::SourceKind::LxMusic => "LX 兼容" };
            let summary = format!("{} · {} · {}{}", source.metadata.version, kind, if source.enabled { "已启用" } else { "已禁用" }, if current { " · 当前搜索音源" } else { "" });
            self.draw_ipad_action_link_row(r, RectF::new(x,row_y,w,48.0), &source.metadata.name, &summary, r.theme().text_primary, true, Some(UiAction::SourceManagement(SourceUiAction::Details(source.id.clone()))));
            r.draw_text(&quality_summary, RectF::new(x+18.0,row_y+48.0,w-36.0,quality_h), 11.8, 400, r.theme().text_muted, TextAlign::Left, false, true);
            let controls = [
                (if source.enabled { "禁用" } else { "启用" }, SourceUiAction::ToggleEnabled(source.id.clone(), !source.enabled), false, true),
                (if current { "恢复平台搜索" } else { "设为搜索音源" }, SourceUiAction::SetActive(if current { None } else { Some(source.id.clone()) }), false, source.enabled || current),
                ("测试", SourceUiAction::Test(source.id.clone()), false, source.enabled),
                ("更新", SourceUiAction::Update(source.id.clone()), false, true),
                ("删除", SourceUiAction::Delete(source.id.clone()), true, true),
            ];
            for ((label, value, destructive, available), (dx, dy, width)) in controls.into_iter().zip(control_positions.iter().copied()) {
                let action = if self.source_ui.busy || !available { None } else { Some(UiAction::SourceManagement(value)) };
                self.draw_ipad_pill_btn(r, RectF::new(x+18.0+dx,row_y+54.0+quality_h+dy,width,27.0), label, None, destructive, action);
            }
            if expanded {
                let (detail, detail_h) = source_detail_layout(source, w);
                r.draw_text(&detail, RectF::new(x+18.0,row_y+row_h,w-36.0,detail_h-12.0), 11.8, 400, r.theme().text_muted, TextAlign::Left, false, false);
            }
            row_y += row_h + if expanded { source_detail_layout(source, w).1 } else { 0.0 };
        }
        Self::draw_ipad_section_footer(r,x,cy+card_h,w,"第三方音源为不可信脚本。请仅安装可信来源；安装和更新前需要确认。",42.0);
        y + total
    }

    fn draw_auto_fallback_settings(&mut self, r: &mut D2DRenderer, x: f32, y: f32, w: f32, sources: &[InstalledSource]) {
        let settings = self.source_ui.auto_fallback.clone();
        let row_h = 42.0;
        Self::draw_ipad_divider(r, x, w, y);
        r.draw_text("自动换源补全", RectF::new(x + 18.0, y + 4.0, w - 36.0, 28.0), 13.0, 600, r.theme().text_primary, TextAlign::Left, false, false);
        let mut ry = y + 34.0;

        let mut changed = settings.clone();
        changed.enabled = !settings.enabled;
        self.draw_ipad_toggle_row(r, RectF::new(x, ry, w, row_h), 910, "启用自动换源补全", "默认关闭；只在原平台结果受限时尝试", settings.enabled, UiAction::SourceManagement(SourceUiAction::SaveAutoFallback(changed)));
        ry += row_h;
        Self::draw_ipad_divider(r, x, w, ry);

        for (key, title, animation_id) in [("netease", "网易云音乐", 911_u64), ("qqmusic", "QQ 音乐", 912), ("kugou", "酷狗音乐", 913)] {
            let mut changed = settings.clone();
            let on = changed.enabled_backends.iter().any(|backend| backend == key);
            if on { changed.enabled_backends.retain(|backend| backend != key); } else { changed.enabled_backends.push(key.to_string()); }
            self.draw_ipad_toggle_row(r, RectF::new(x, ry, w, row_h), animation_id, title, "允许此平台在受限时使用已启用音源", on, UiAction::SourceManagement(SourceUiAction::SaveAutoFallback(changed)));
            ry += row_h;
            Self::draw_ipad_divider(r, x, w, ry);
        }

        let mut changed = settings.clone();
        changed.include_kugou_uncertain = !settings.include_kugou_uncertain;
        self.draw_ipad_toggle_row(r, RectF::new(x, ry, w, row_h), 914, "包含酷狗不确定的限制结果", "只对酷狗生效；其他不确定结果不换源", settings.include_kugou_uncertain, UiAction::SourceManagement(SourceUiAction::SaveAutoFallback(changed)));
        ry += row_h;
        Self::draw_ipad_divider(r, x, w, ry);

        let quality = fallback_quality_label(&settings.preferred_quality);
        let mut next = settings.clone();
        next.preferred_quality = next_fallback_quality(&settings.preferred_quality).to_string();
        r.draw_text(&format!("首选音质：{quality}"), RectF::new(x + 18.0, ry, (w - 128.0).max(80.0), row_h), 12.5, 400, r.theme().text_primary, TextAlign::Left, true, false);
        let change = if self.source_ui.busy { None } else { Some(UiAction::SourceManagement(SourceUiAction::SaveAutoFallback(next))) };
        self.draw_ipad_pill_btn(r, RectF::new(x + w - 100.0, ry + 7.0, 82.0, 28.0), "切换", None, false, change);
        ry += row_h;
        Self::draw_ipad_divider(r, x, w, ry);

        r.draw_text("音源优先级（仅启用的自定义音源）", RectF::new(x + 18.0, ry, w - 36.0, 26.0), 11.8, 500, r.theme().text_muted, TextAlign::Left, false, false);
        ry += 27.0;
        let priority = fallback_source_priority(&settings, sources);
        if priority.is_empty() {
            r.draw_text("没有已启用的自定义音源", RectF::new(x + 18.0, ry, w - 36.0, 30.0), 11.8, 400, r.theme().text_muted, TextAlign::Left, false, false);
            ry += 30.0;
        } else {
            for (index, id) in priority.iter().enumerate() {
                let name = sources.iter().find(|source| source.id == *id).map(|source| source.metadata.name.as_str()).unwrap_or(id);
                r.draw_text(&format!("{}. {name}", index + 1), RectF::new(x + 18.0, ry, (w - 124.0).max(50.0), 34.0), 11.8, 400, r.theme().text_primary, TextAlign::Left, true, false);
                let up = (index > 0).then(|| {
                    let mut changed = settings.clone();
                    changed.source_priority = priority.clone();
                    changed.source_priority.swap(index, index - 1);
                    UiAction::SourceManagement(SourceUiAction::SaveAutoFallback(changed))
                });
                let down = (index + 1 < priority.len()).then(|| {
                    let mut changed = settings.clone();
                    changed.source_priority = priority.clone();
                    changed.source_priority.swap(index, index + 1);
                    UiAction::SourceManagement(SourceUiAction::SaveAutoFallback(changed))
                });
                let up_w = 36.0;
                let down_w = 36.0;
                self.draw_ipad_pill_btn(r, RectF::new(x + w - 18.0 - up_w - down_w - 7.0, ry + 3.0, up_w, 27.0), "↑", None, false, if self.source_ui.busy { None } else { up });
                self.draw_ipad_pill_btn(r, RectF::new(x + w - 18.0 - down_w, ry + 3.0, down_w, 27.0), "↓", None, false, if self.source_ui.busy { None } else { down });
                ry += 36.0;
            }
        }
        r.draw_text("软件不提供音源，使用者自行承担责任。", RectF::new(x + 18.0, ry + 2.0, w - 36.0, 30.0), 10.8, 400, r.theme().text_muted, TextAlign::Left, false, true);
    }
}

fn auto_fallback_settings_height(settings: &AutoFallbackSettings, sources: &[InstalledSource]) -> f32 {
    let source_count = fallback_source_priority(settings, sources).len();
    34.0 + 42.0 * 6.0 + 27.0 + if source_count == 0 { 30.0 } else { source_count as f32 * 36.0 } + 34.0
}

fn fallback_source_priority(settings: &AutoFallbackSettings, sources: &[InstalledSource]) -> Vec<String> {
    let mut ordered = Vec::new();
    for id in &settings.source_priority {
        if sources.iter().any(|source| source.enabled && source.id == *id) && !ordered.contains(id) { ordered.push(id.clone()); }
    }
    for source in sources.iter().filter(|source| source.enabled) {
        if !ordered.contains(&source.id) { ordered.push(source.id.clone()); }
    }
    ordered
}

fn fallback_quality_label(quality: &str) -> &'static str {
    match quality { "128k" => "标准 128k", "flac" => "无损", "flac24bit" => "Hi-Res 无损", _ => "高品质 320k" }
}

fn next_fallback_quality(quality: &str) -> &'static str {
    match quality { "128k" => "320k", "320k" => "flac", "flac" => "flac24bit", _ => "128k" }
}

fn source_quality_layout(source: &InstalledSource, width: f32) -> (String, f32) {
    let platforms = source.metadata.platforms.iter()
        .filter(|(_, platform)| platform.actions.iter().any(|action| matches!(action.as_str(), "musicUrl" | "get_song_url")))
        .map(|(id, platform)| {
            let name = match id.as_str() {
                "wy" => "网易云", "tx" | "qq" => "QQ音乐", "kg" => "酷狗",
                "kw" => "酷我", "mg" => "咪咕", "qs" => "汽水", "qsvip" => "汽水VIP",
                "local" => "本地", "native" => "原生", _ => id.as_str(),
            };
            match platform.highest_quality() {
                Some(quality) => format!("{name} 最高 {}", quality.label()),
                None => format!("{name} 音质未声明"),
            }
        }).collect::<Vec<_>>();
    let text = if platforms.is_empty() { "未声明可播放平台音质".to_string() } else { platforms.join("  ·  ") };
    // Reserve a full-width character per UTF-16 unit even for narrow Latin text.
    // Together with native wrapping this keeps every platform visible without
    // overlapping the existing action buttons when the settings card narrows.
    let columns = (((width - 36.0).max(40.0) / 12.0).floor() as usize).max(1);
    let lines = text.encode_utf16().count().max(1).div_ceil(columns);
    (text, lines as f32 * 18.0 + 4.0)
}

fn source_detail_layout(source: &InstalledSource, width: f32) -> (String, f32) {
    let capabilities = source.metadata.capabilities.iter().map(|c| source_capability_label(*c)).collect::<Vec<_>>().join("、");
    let origin = source.origin.as_deref().unwrap_or("本地文件（无自动更新来源）");
    let destinations = if source.metadata.domains.is_empty() { "公网地址（禁止本地网络）".to_string() } else { source.metadata.domains.join(", ") };
    let detail = format!("{}\n能力：{}\n来源：{}\n网络：{}\n{}\nLX 仅解析地址时复用原平台公开目录搜索。", source.metadata.description, capabilities, origin, destinations, source.last_error.as_deref().unwrap_or("缺失能力会返回明确提示；脚本不接收现有平台账号。"));
    // Conservative full-width character budget keeps long metadata in document flow.
    // UTF-16 units account for supplementary characters rather than clipping following controls.
    let columns = (((width - 36.0).max(40.0) / 12.0).floor() as usize).max(1);
    let lines: usize = detail.lines().map(|line| line.encode_utf16().count().max(1).div_ceil(columns) + 1).sum();
    let height = (lines as f32 * 18.0 + 12.0).max(144.0);
    (detail, height)
}

fn source_control_positions(width: f32, widths: &[f32]) -> (Vec<(f32, f32, f32)>, f32) {
    let available = (width - 36.0).max(40.0);
    let mut x = 0.0;
    let mut y = 0.0;
    let mut positions = Vec::with_capacity(widths.len());
    for requested in widths {
        let button_w = requested.min(available);
        if x > 0.0 && x + button_w > available { x = 0.0; y += 35.0; }
        positions.push((x, y, button_w));
        x += button_w + 7.0;
    }
    (positions, y + 28.0)
}

fn source_capability_label(capability: crate::sources::SourceCapability) -> &'static str {
    use crate::sources::SourceCapability::*;
    match capability {
        Search => "搜索", GetSongDetail => "歌曲详情", GetSongUrl => "播放地址",
        GetLyrics => "歌词", GetAlbum => "专辑", GetArtist => "歌手", GetCover => "封面",
    }
}

fn confirm_source_install(hwnd: usize) -> bool {
    confirm_source_message(hwnd, "第三方音源安全提示\n\n脚本来自第三方，可能向外部音乐服务发送搜索、歌曲及网络请求。脚本不会取得 Auralis 的平台 Cookie、Token 或播放器内部对象。\n\n请只安装你信任的来源。是否继续安装或更新？", true)
}

fn confirm_source_message(hwnd: usize, message: &str, warning: bool) -> bool {
    if hwnd == 0 { return false; }
    use windows::Win32::Foundation::HWND;
    use windows::Win32::UI::WindowsAndMessaging::{MessageBoxW, IDYES, MB_DEFBUTTON2, MB_ICONQUESTION, MB_ICONWARNING, MB_YESNO};
    let message: Vec<u16> = message.encode_utf16().chain(std::iter::once(0)).collect();
    let title: Vec<u16> = "Auralis · 第三方音源".encode_utf16().chain(std::iter::once(0)).collect();
    let _modal = crate::watchdog::enter_modal_pause();
    unsafe {
        MessageBoxW(Some(HWND(hwnd as *mut std::ffi::c_void)), windows::core::PCWSTR(message.as_ptr()), windows::core::PCWSTR(title.as_ptr()), MB_YESNO | MB_DEFBUTTON2 | if warning { MB_ICONWARNING } else { MB_ICONQUESTION }) == IDYES
    }
}

fn pick_source_file_dialog(hwnd: usize) -> Option<PathBuf> {
    use windows::Win32::Foundation::HWND;
    use windows::Win32::UI::Controls::Dialogs::{GetOpenFileNameW, OPENFILENAMEW, OFN_FILEMUSTEXIST, OFN_PATHMUSTEXIST, OFN_NOCHANGEDIR};
    let filter: Vec<u16> = "音源脚本 (*.js)\0*.js\0所有文件 (*.*)\0*.*\0\0".encode_utf16().collect();
    let mut buffer = vec![0u16; 32768];
    let mut dialog = OPENFILENAMEW {
        lStructSize: std::mem::size_of::<OPENFILENAMEW>() as u32,
        hwndOwner: HWND(hwnd as *mut std::ffi::c_void),
        lpstrFilter: windows::core::PCWSTR(filter.as_ptr()),
        lpstrFile: windows::core::PWSTR(buffer.as_mut_ptr()),
        nMaxFile: buffer.len() as u32,
        Flags: OFN_FILEMUSTEXIST | OFN_PATHMUSTEXIST | OFN_NOCHANGEDIR,
        ..Default::default()
    };
    if unsafe { GetOpenFileNameW(&mut dialog).as_bool() } {
        let end = buffer.iter().position(|c| *c == 0)?;
        if end > 0 { return Some(PathBuf::from(String::from_utf16_lossy(&buffer[..end]))); }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    fn editor() -> AppUi {
        let mut ui = AppUi::new(0);
        ui.route = PageRoute::Settings;
        ui.source_ui.loaded = true;
        ui.source_ui.url_open = true;
        ui.source_ui.url_focused = true;
        ui
    }

    #[test]
    fn plugin_source_label_does_not_misidentify_local_files_or_other_installed_sources() {
        let mut ui = editor();
        ui.smtc.adam_id = Some("local:fixture".into());
        assert_eq!(ui.plugin_playback_source_label(), None);
        let source: InstalledSource = serde_json::from_value(serde_json::json!({
            "id":"source-a","metadata":{"name":"测试音源","version":"1","kind":"lx"},
            "enabled":true,"origin":null,"last_error":null,
            "revision":"fixture","installed_at":0,"updated_at":0
        })).unwrap();
        ui.source_ui.installed.push(source);
        ui.smtc.adam_id = Some("plugin:source-a:fixture".into());
        assert_eq!(ui.plugin_playback_source_label().as_deref(), Some("第三方音源 · 测试音源"));
        ui.smtc.adam_id = Some("plugin:source-b:fixture".into());
        assert_eq!(ui.plugin_playback_source_label().as_deref(), Some("第三方音源"));
    }

    #[test]
    fn fallback_source_label_keeps_native_track_identity() {
        let mut ui = editor();
        ui.smtc.adam_id = Some("ne:42".into());
        ui.smtc.audio_quality = Some("来源:测试音源 · 320k".into());
        assert_eq!(ui.plugin_playback_source_label().as_deref(), Some("来源:测试音源"));
        assert_eq!(ui.smtc.adam_id.as_deref(), Some("ne:42"));
        ui.smtc.audio_quality = Some("320k".into());
        assert_eq!(ui.plugin_playback_source_label(), None);
    }

    #[test]
    fn source_url_paste_precedes_account_cookie_detection() {
        let mut ui = editor();
        let old_backend = ui.settings.playback_backend;
        let old_cookie = ui.settings.qq_cookie.clone();
        let old_token = ui.settings.user_token.clone();
        let url = "https://example.com/source.js?uin=fixture&qm_keyst=fixture";
        assert!(ui.on_paste_text(url));
        assert_eq!(ui.source_ui.url, url);
        assert_eq!(ui.settings.qq_cookie, old_cookie);
        assert_eq!(ui.settings.user_token, old_token);
        assert_eq!(ui.settings.playback_backend, old_backend);
    }

    #[test]
    fn source_url_editor_bounds_unicode_and_filters_controls() {
        let mut ui = editor();
        ui.source_ui.url = "a".repeat(4095);
        assert!(ui.source_char_input('界'));
        assert_eq!(ui.source_ui.url.len(), 4095);
        assert!(ui.source_char_input('b'));
        assert_eq!(ui.source_ui.url.len(), 4096);
        assert!(ui.source_paste_input("more"));
        assert_eq!(ui.source_ui.url.len(), 4096);
        assert!(ui.source_char_input('\u{08}'));
        assert_eq!(ui.source_ui.url.len(), 4095);
        ui.source_ui.url.clear();
        assert!(ui.source_paste_input(" https://example.com/\nsource.js\t "));
        assert_eq!(ui.source_ui.url, "https://example.com/source.js");
    }

    #[test]
    fn source_editor_is_scoped_to_settings_and_focus() {
        let mut ui = editor();
        assert!(ui.source_char_input('x'));
        assert!(ui.source_char_input('\u{1b}'));
        assert!(!ui.source_char_input('y'));
        ui.source_ui.url_focused = true;
        ui.route = PageRoute::Home;
        assert!(!ui.source_paste_input("https://example.com"));
        assert!(!ui.source_char_input('z'));
        assert_eq!(ui.source_ui.url, "x");
    }

    #[test]
    fn source_worker_disconnect_is_recoverable_without_looping() {
        let mut ui = editor();
        let (sender, receiver) = mpsc::channel();
        ui.source_ui.busy = true;
        ui.source_ui.receiver = Some(receiver);
        drop(sender);
        assert!(ui.poll_source_ui());
        assert!(!ui.source_ui.busy);
        assert!(ui.source_ui.error);
        assert!(ui.source_ui.loaded);
        assert!(!ui.poll_source_ui());
    }

    #[test]
    fn source_busy_operations_do_not_start_duplicate_workers() {
        let mut ui = editor();
        let (sender, receiver) = mpsc::channel();
        ui.source_ui.busy = true;
        ui.source_ui.receiver = Some(receiver);
        ui.execute_source_action(SourceUiAction::Refresh);
        sender.send(SourceUiResult {
            snapshot: Ok((vec![], None, AutoFallbackSettings::default())),
            message: Ok("existing worker completed".to_string()),
        }).unwrap();
        assert!(ui.poll_source_ui());
        assert_eq!(ui.source_ui.status, "existing worker completed");
        assert!(!ui.source_ui.busy);
    }

    #[test]
    fn source_install_confirmation_fails_closed_without_window() {
        assert!(!confirm_source_install(0));
    }

    #[test]
    fn source_controls_wrap_within_narrow_settings_cards() {
        for width in [260.0, 320.0, 400.0, 700.0] {
            let (positions, height) = source_control_positions(width, &[58.0,110.0,58.0,58.0,58.0]);
            assert_eq!(positions.len(), 5);
            for (x, y, w) in positions {
                assert!(x >= 0.0 && x + w <= width - 36.0);
                assert!(y >= 0.0 && y + 28.0 <= height);
            }
            if width < 400.0 { assert!(height > 28.0); }
        }
    }

    #[test]
    fn source_quality_rows_show_each_playable_platform_without_guessing() {
        let source: InstalledSource = serde_json::from_value(serde_json::json!({
            "id":"source-quality","metadata":{"name":"测试音源","version":"1","kind":"lx",
                "platforms":{
                    "wy":{"actions":["musicUrl"],"qualitys":["flac","128k","320k"]},
                    "kg":{"actions":["musicUrl"],"qualitys":["320k","flac24bit","flac"]},
                    "tx":{"actions":["get_song_url"],"qualitys":["320k"]},
                    "custom":{"actions":["musicUrl"],"qualitys":["future-quality"]},
                    "local":{"actions":["musicUrl"],"qualitys":[]},
                    "searchonly":{"actions":["search"],"qualitys":["flac24bit"]}
                }},
            "enabled":false,"origin":null,"last_error":null,
            "revision":"fixture","installed_at":0,"updated_at":0
        })).unwrap();
        let (text, wide_h) = source_quality_layout(&source, 700.0);
        assert!(text.contains("网易云 最高 无损"));
        assert!(text.contains("酷狗 最高 Hi-Res 无损"));
        assert!(text.contains("QQ音乐 最高 高品质 320k"));
        assert!(text.contains("custom 音质未声明"));
        assert!(text.contains("本地 音质未声明"));
        assert!(!text.contains("searchonly"));
        let (narrow_text, narrow_h) = source_quality_layout(&source, 260.0);
        assert_eq!(text, narrow_text);
        assert!(narrow_h > wide_h);
        assert!(narrow_h >= (text.encode_utf16().count().div_ceil(18) as f32) * 18.0);
    }

    #[test]
    fn source_quality_rows_identify_absent_platforms_without_inventing_quality() {
        let source: InstalledSource = serde_json::from_value(serde_json::json!({
            "id":"source-empty","metadata":{"name":"空音源","version":"1","kind":"lx"},
            "enabled":true,"origin":null,"last_error":null,
            "revision":"fixture","installed_at":0,"updated_at":0
        })).unwrap();
        let (text, height) = source_quality_layout(&source, 260.0);
        assert_eq!(text, "未声明可播放平台音质");
        assert_eq!(height, 22.0);
    }

    #[test]
    fn automatic_fallback_settings_default_to_opt_in_off() {
        let settings = AutoFallbackSettings::default();
        assert!(!settings.enabled);
        assert!(settings.enabled_backends.is_empty());
        assert!(!settings.include_kugou_uncertain);
        assert!(settings.source_priority.is_empty());
        assert_eq!(settings.preferred_quality, "320k");
    }

    #[test]
    fn fallback_quality_picker_cycles_supported_tiers() {
        assert_eq!(next_fallback_quality("128k"), "320k");
        assert_eq!(next_fallback_quality("320k"), "flac");
        assert_eq!(next_fallback_quality("flac"), "flac24bit");
        assert_eq!(next_fallback_quality("flac24bit"), "128k");
    }

    #[test]
    fn fallback_priority_preserves_user_order_and_skips_disabled_sources() {
        let source = |id: &str, enabled: bool| serde_json::from_value(serde_json::json!({
            "id": id,
            "metadata": {"name": id, "version": "1", "kind": "lx"},
            "enabled": enabled, "origin": null, "last_error": null,
            "revision": "fixture", "installed_at": 0, "updated_at": 0
        })).unwrap();
        let sources = vec![source("first", true), source("disabled", false), source("last", true)];
        let settings = AutoFallbackSettings { source_priority: vec!["last".into()], ..Default::default() };
        assert_eq!(fallback_source_priority(&settings, &sources), vec!["last", "first"]);
    }
}
