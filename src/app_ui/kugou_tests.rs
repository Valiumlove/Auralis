use super::*;
use windows::core::w;
use windows::Win32::Foundation::HWND;
use windows::Win32::System::Com::{CoInitializeEx, COINIT_APARTMENTTHREADED};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DestroyWindow, WS_EX_TOOLWINDOW, WS_POPUP,
};

struct HiddenWindow(HWND);

impl HiddenWindow {
    fn new(width: u32) -> Self {
        Self(unsafe {
            let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
            CreateWindowExW(
                WS_EX_TOOLWINDOW,
                w!("STATIC"),
                w!("KuGou native UI regression"),
                WS_POPUP,
                -32000,
                -32000,
                width as i32,
                1000,
                None,
                None,
                None,
                None,
            )
            .expect("create hidden KuGou test window")
        })
    }
}

impl Drop for HiddenWindow {
    fn drop(&mut self) {
        unsafe {
            let _ = DestroyWindow(self.0);
        }
    }
}

fn qa_output() -> Option<PathBuf> {
    let output = std::env::var_os("AURALIS_KUGOU_QA_DIR").map(PathBuf::from);
    if let Some(path) = output.as_ref() {
        std::fs::create_dir_all(path).expect("create opted-in KuGou QA directory");
    }
    output
}

fn catalog_fixture() -> HomePageData {
    // A captured anonymous first-party catalogue subset; no account or live QR data.
    serde_json::from_str(include_str!("../kugou_api/home_fixture.json"))
        .expect("decode public KuGou catalogue fixture")
}

fn native_ui(route: PageRoute) -> AppUi {
    // Zero wake HWND prevents startup account/network tasks and user settings I/O.
    let mut ui = AppUi::new(0);
    ui.settings.playback_backend = PlaybackBackend::KuGou;
    ui.settings.motion_artwork_enabled = false;
    ui.settings.reduce_motion = true;
    ui.settings.page_cache_enabled = false;
    ui.settings.sidebar_collapsed = false;
    ui.route = route;
    ui.route_trans = 1.0;
    ui.sidebar_open_spring.snap(1.0);
    ui.mouse_pos = (-100.0, -100.0);
    ui
}

fn settle(ui: &mut AppUi, renderer: &mut D2DRenderer) {
    for _ in 0..4 {
        ui.step_and_render_ex(renderer, 1.0 / 60.0, true);
    }
}

fn is_login_control(action: &UiAction) -> bool {
    matches!(
        action,
        UiAction::StartKugouQrLogin
            | UiAction::RefreshKugouQrLogin
            | UiAction::CancelKugouQrLogin
            | UiAction::PasteKugouCookie
            | UiAction::OpenWebKugou
            | UiAction::ClearKugouAuth
    )
}

#[test]
fn kugou_native_settings_replaces_web_choice_and_keeps_qr_controls_separate() {
    let output = qa_output();
    let fixture = qrcode::QrCode::new(b"auralis-offline-native-qr-fixture")
        .expect("encode offline QR fixture");
    let matrix = fixture
        .to_colors()
        .into_iter()
        .map(|color| color == qrcode::Color::Dark)
        .collect::<Vec<_>>();

    for width in [960, 1280] {
        let window = HiddenWindow::new(width);
        let mut renderer = D2DRenderer::new(window.0, width, 1000, 1.0)
            .expect("create native KuGou settings renderer");
        let mut ui = native_ui(PageRoute::Settings);

        for state in ["collapsed", "generating", "expanded", "expired", "error"] {
            ui.kugou_qr = QQQrLoginUi::default();
            if state != "collapsed" {
                let generation = ui.kugou_qr.begin(false).unwrap();
                if state == "error" {
                    ui.kugou_qr.failed(generation, "离线测试：生成二维码失败，请刷新重试".into());
                } else if state != "generating" {
                    ui.kugou_qr.started(generation, NetEaseQrState {
                        unikey: "offline-fixture".into(),
                        qr_width: fixture.width(),
                        qr_modules: matrix.clone(),
                        status_code: 66,
                        status_text: "等待手机酷狗音乐扫码".into(),
                        ..Default::default()
                    });
                    if state == "expired" {
                        ui.kugou_qr.polled(
                            generation, 65, "二维码已过期，请刷新后重新扫码".into(), None,
                        );
                    }
                }
            }
            ui.scroll_y = 0.0;
            ui.scroll_target_y = 0.0;
            ui.scroll_vel_y = 0.0;
            settle(&mut ui, &mut renderer);

            let choices = ui.hit_regions.iter().filter_map(|region| {
                if let UiAction::SetPlaybackBackend(backend) = region.action {
                    Some((backend, region.rect))
                } else {
                    None
                }
            }).collect::<Vec<_>>();
            assert_eq!(choices.len(), 8, "music chooser lost an existing slot");
            assert!(!choices.iter().any(|(backend, _)| *backend == PlaybackBackend::AppleMusicWeb));
            let choice_rect = |backend| choices.iter()
                .find(|(candidate, _)| *candidate == backend).unwrap().1;
            let am = choice_rect(PlaybackBackend::AppleMusicNative);
            let kg = choice_rect(PlaybackBackend::KuGou);
            let ne = choice_rect(PlaybackBackend::NetEase);
            assert!((am.y - kg.y).abs() < 0.5 && (kg.y - ne.y).abs() < 0.5);
            assert!(am.right() <= kg.x + 0.5 && kg.right() <= ne.x + 0.5,
                "KuGou must occupy the former second Web slot");
            assert!(!ui.hit_regions.iter().any(|region| matches!(region.action,
                UiAction::StartWebAmLogin | UiAction::ToggleWebAmWindow |
                UiAction::SyncWebAmToken | UiAction::ShutdownWebAm
            )), "legacy Web engine card is still visible");

            // Account cards follow a variable-height source management section.
            // Keep the chooser checks above at the page top, then bring the
            // login row into view before checking controls and actual QR pixels.
            let login_y = ui.hit_regions.iter().find(|region|
                matches!(region.action, UiAction::StartKugouQrLogin))
                .expect("KuGou login anchor").rect.y;
            ui.scroll_target_y = (login_y - renderer.logical_height() * 0.25)
                .clamp(0.0, ui.max_scroll_y);
            ui.scroll_y = ui.scroll_target_y;
            ui.scroll_vel_y = 0.0;
            settle(&mut ui, &mut renderer);

            let controls = ui.hit_regions.iter()
                .filter(|region| is_login_control(&region.action)).collect::<Vec<_>>();
            assert_eq!(controls.len(), if state == "collapsed" { 4 } else { 6 },
                "missing KuGou controls at {width}px, {state}");
            for (index, control) in controls.iter().enumerate() {
                assert!(control.rect.x >= 0.0 && control.rect.right() <= width as f32);
                assert!(control.rect.y >= 0.0 && control.rect.bottom() <= 1000.0);
                for other in controls.iter().skip(index + 1) {
                    let overlap_w = control.rect.right().min(other.rect.right())
                        - control.rect.x.max(other.rect.x);
                    let overlap_h = control.rect.bottom().min(other.rect.bottom())
                        - control.rect.y.max(other.rect.y);
                    assert!(overlap_w <= 0.5 || overlap_h <= 0.5,
                        "overlapping KuGou controls at {width}px, {state}: {:?}, {:?}",
                        control.action, other.action);
                }
            }
            if state == "expanded" || state == "expired" {
                let refresh = controls.iter().find(|region|
                    matches!(region.action, UiAction::RefreshKugouQrLogin)).unwrap();
                let qr_box = RectF::new(refresh.rect.x - 162.0, refresh.rect.y - 108.0, 144.0, 144.0);
                let (pixel_width, pixel_height, pixels) = renderer.readback_backbuffer_bgra()
                    .expect("read native KuGou QR pixels");
                assert!(qr_box.bottom() < pixel_height as f32);
                let cell = 124.0 / fixture.width() as f32;
                let mut matched = 0usize;
                for (index, dark) in matrix.iter().enumerate() {
                    let x = (qr_box.x + 10.0 + (index % fixture.width()) as f32 * cell + cell * 0.5) as u32;
                    let y = (qr_box.y + 10.0 + (index / fixture.width()) as f32 * cell + cell * 0.5) as u32;
                    let offset = ((y * pixel_width + x) * 4) as usize;
                    let correct = if *dark {
                        pixels[offset..offset + 3].iter().all(|value| *value < 50)
                    } else {
                        pixels[offset..offset + 3].iter().all(|value| *value > 210)
                    };
                    matched += usize::from(correct);
                }
                assert!(matched as f32 / matrix.len() as f32 > 0.98,
                    "native KuGou QR matrix was damaged at {width}px, {state}");
            }
            if let Some(path) = output.as_ref() {
                renderer.save_backbuffer_to_png(&path.join(format!("kugou-settings-{width}-{state}.png")))
                    .expect("save opted-in KuGou settings QA frame");
            }
        }
    }
}

fn suppress_fixture_artwork_network(ui: &mut AppUi, sections: &[HomeSection]) {
    // Exercise native missing-art fallbacks deterministically, without starting image fetches.
    // These catalogue screenshots validate layout/actions; live artwork is checked separately.
    for section in sections {
        let urls = section.items.iter().filter_map(|card| card.artwork_url.as_deref())
            .chain(section.tracks.iter().filter_map(|track| track.artwork_url.as_deref()));
        for url in urls {
            let stem = am_api::artwork_canonical_stem_ref(url);
            for hero in [false, true] {
                for dim in [128, 256, 384, 512, 720, 1024, 1200, 1536] {
                    ui.failed_art.insert(format!("{hero}:{dim}:{stem}"));
                }
            }
        }
    }
}

#[test]
fn kugou_home_and_browse_reuse_native_sections_with_original_catalog_identities() {
    let output = qa_output();
    let fixture = catalog_fixture();
    assert!(fixture.home_sections.iter().any(|section| section.layout == HomeSectionLayout::HomeTopPicks));
    assert!(fixture.home_sections.iter().any(|section| section.layout == HomeSectionLayout::TrackGrid));
    assert!(fixture.home_sections.iter().any(|section| section.layout == HomeSectionLayout::SquareShelf));

    for width in [960, 1280] {
        let window = HiddenWindow::new(width);
        let mut renderer = D2DRenderer::new(window.0, width, 1000, 1.0)
            .expect("create native KuGou home renderer");
        for from_browse in [false, true] {
            let source = if from_browse { &fixture.browse_sections } else { &fixture.home_sections };
            for section in source {
                // Render each original section above the fold so every card receives hit checks.
                let mut ui = native_ui(if from_browse { PageRoute::Browse } else { PageRoute::Home });
                suppress_fixture_artwork_network(&mut ui, std::slice::from_ref(section));
                ui.tx.send(AsyncMsg::BackendHomeSectionsLoaded {
                    backend: PlaybackBackend::KuGou,
                    data: HomePageData {
                        home_sections: vec![section.clone()],
                        browse_sections: vec![section.clone()],
                        ..Default::default()
                    },
                }).unwrap();
                ui.drain_messages(&mut renderer);
                assert_eq!(ui.home_sections[0].id, section.id);
                assert_eq!(ui.browse_sections[0].id, section.id);
                settle(&mut ui, &mut renderer);

                if section.layout == HomeSectionLayout::TrackGrid {
                    let expected = resolve_section_tracks(section);
                    assert!(!expected.is_empty());
                    for (index, track) in expected.iter().enumerate() {
                        assert!(track.id.starts_with("kg:"));
                        assert_eq!(track.kind.as_deref(), Some("kg-song"));
                        assert!(ui.hit_regions.iter().any(|region| matches!(&region.action,
                            UiAction::PlayShelfTrack { from_browse: browse, section_index: 0, track_index }
                            if *browse == from_browse && *track_index == index
                        )), "native track row lost KuGou mapping at {width}px");
                    }
                } else {
                    for item in &section.items {
                        assert!(matches!(item.kind.as_str(), "kg-playlist" | "kg-toplist"));
                        let card = ui.hit_regions.iter().find(|region| matches!(&region.action,
                            UiAction::OpenContainerFromCard { kind, id, .. }
                            if kind == &item.kind && id == &item.id
                        )).expect("native card must open the original KuGou container");
                        assert!(card.rect.x >= 0.0 && card.rect.right() <= width as f32);
                        assert!(card.rect.h > 0.0 && card.rect.bottom() <= 1000.0);
                        assert!(ui.hit_regions.iter().any(|region| matches!(&region.action,
                            UiAction::PlayContainer { kind, id, .. }
                            if kind == &item.kind && id == &item.id
                        )), "native playlist/rank play button lost KuGou identity");
                    }
                }
                assert!(ui.pending_art.is_empty(), "catalogue UI test unexpectedly started image networking");
                if let Some(path) = output.as_ref() {
                    renderer.save_backbuffer_to_png(&path.join(format!(
                        "kugou-catalog-{width}-{}-{}.png",
                        if from_browse { "browse" } else { "home" }, section.id,
                    ))).expect("save opted-in KuGou catalogue QA frame");
                }
            }
        }
    }
}

#[test]
fn kugou_song_fallback_route_and_queue_keep_native_identity_across_source_changes() {
        let _runtime_guard = crate::test_support::lock_runtime();
    assert_eq!(backend_to_u8(PlaybackBackend::KuGou), 8);
    assert_eq!(backend_from_u8(8), PlaybackBackend::KuGou);
    assert_eq!(native_tag_to_backend("kugou"), PlaybackBackend::KuGou);
    let fixture = catalog_fixture();
    let first = fixture.songs[0].clone();
    let second = fixture.songs[1].clone();
    assert_eq!(track_playback_backend(&first, PlaybackBackend::AppleMusicNative), PlaybackBackend::KuGou);
    assert!(is_direct_song_kind("kg-song"));

    let mut card_only = fixture.home_sections.iter()
        .find(|section| section.layout == HomeSectionLayout::TrackGrid).unwrap().clone();
    card_only.tracks.clear();
    for card in &mut card_only.items {
        card.track_input = None;
    }
    let recovered = resolve_section_tracks(&card_only);
    assert_eq!(recovered.len(), card_only.items.len());
    assert_eq!(recovered[0].id, first.id);
    assert_eq!(recovered[0].kind.as_deref(), Some("kg-song"));

    for kind in ["kg-song", "kg-playlist", "kg-toplist"] {
        let route = PageRoute::ContainerDetail {
            kind: kind.into(), id: "catalog-fixture".into(), title_hint: "KuGou fixture".into(),
        };
        for backend in PlaybackBackend::ALL.into_iter().chain([PlaybackBackend::AppleMusicWeb]) {
            assert_eq!(AppUi::is_route_compatible_with_backend(&route, backend),
                backend == PlaybackBackend::KuGou, "cross-backend detail leak for {kind}");
        }
    }

    let mut ui = native_ui(PageRoute::Home);
    ui.settings.playback_backend = PlaybackBackend::QQMusic;
    ui.playing_backend = Some(PlaybackBackend::KuGou);
    ui.test_base_queue = Some(vec![first.clone(), second.clone()]);
    ui.smtc.adam_id = Some(first.id.clone());
    ui.smtc.title = first.name.clone();
    ui.smtc.artist = first.artist_name.clone();
    let queued = AgentTrackInput {
        id: "kg:FFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFF".into(),
        kind: Some("kg-song".into()),
        name: "Queue identity fixture".into(),
        ..Default::default()
    };
    ui.play_next_queue.push_back(queued.clone());
    ui.play_next_queue_ver = 1;
    assert_eq!(ui.compute_queue_sig().0, 8, "source switch changed the active playback engine");
    let queue = ui.active_queue_tracks_cached();
    assert_eq!(queue.iter().map(|track| track.id.as_str()).collect::<Vec<_>>(),
        vec![first.id.as_str(), queued.id.as_str(), second.id.as_str()]);
    assert!(queue.iter().all(|track| track.kind.as_deref() == Some("kg-song")));
    let unchanged = ui.active_queue_tracks_cached();
    assert!(std::sync::Arc::ptr_eq(&queue, &unchanged), "steady KuGou queue must reuse its existing snapshot");
}

#[test]
fn kugou_playback_handler_preserves_native_timeline_and_releases_loading() {
    let fixture = catalog_fixture();
    let first = &fixture.songs[0];
    let mut ui = native_ui(PageRoute::Home);
    // The browse source may change while KuGou remains the authoritative playing engine.
    ui.settings.playback_backend = PlaybackBackend::QQMusic;
    ui.playing_backend = Some(PlaybackBackend::KuGou);
    ui.smtc = SmtcState {
        active: true,
        title: "Previous KuGou track".into(),
        artist: "Previous artist".into(),
        adam_id: Some("kg:FFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFF".into()),
        status: "Playing".into(),
        backend_mode: "kugou".into(),
        position_sec: 3.0,
        duration_sec: 180.0,
        ..Default::default()
    };
    ui.playhead_anchor_sec = 3.0;
    ui.playhead_anchor_inst = Instant::now();
    let native_tick = |position_sec| SmtcState {
        active: true,
        title: first.name.clone(),
        artist: first.artist_name.clone(),
        adam_id: Some(first.id.clone()),
        status: "Playing".into(),
        backend_mode: "kugou".into(),
        position_sec,
        duration_sec: first.duration_sec,
        position_is_calibrated: true,
        // Native snapshots do not use the operating system's SMTC timeline timestamp.
        timeline_updated_univ: 0,
        ..Default::default()
    };

    // A track change at the same position as the previous track used to enter external-SMTC
    // stale-timeline recovery and zero both the native duration and the position.
    ui.on_playback_state_changed(native_tick(3.0));
    assert_eq!(ui.smtc.backend_mode, "kugou");
    assert_eq!(ui.smtc.adam_id.as_deref(), Some(first.id.as_str()));
    assert_eq!(ui.smtc.duration_sec, first.duration_sec);
    assert!((ui.smtc.position_sec - 3.0).abs() < 0.001);
    assert!(ui.smtc.position_is_calibrated);
    assert!(ui.smtc_stale_prev_univ.is_none());

    // Hash normalization may turn a lower-case requested identity into an upper-case native
    // snapshot. A confirmed native Playing update must release buffering immediately.
    ui.playback_loading = true;
    ui.playback_loading_started = Some(Instant::now());
    ui.playback_loading_track_id = Some(first.id.to_ascii_lowercase());
    ui.playback_loading_container_id = Some("3823475".into());
    ui.on_playback_state_changed(native_tick(3.36));
    assert!(!ui.playback_loading, "native KuGou Playing snapshot kept buffering visible");
    assert!(ui.playback_loading_started.is_none());
    assert!(ui.playback_loading_track_id.is_none());
    assert!(ui.playback_loading_container_id.is_none());

    let mut previous_position = ui.smtc.position_sec;
    for position in [3.72, 4.08, 4.44] {
        ui.on_playback_state_changed(native_tick(position));
        assert_eq!(ui.smtc.duration_sec, first.duration_sec);
        assert!(ui.smtc.position_sec + 0.001 >= previous_position,
            "steady native KuGou timeline moved backwards");
        assert!(ui.smtc.position_sec >= 3.0 && ui.smtc.position_sec < 5.0);
        previous_position = ui.smtc.position_sec;
    }

    let mut foreign_tick = native_tick(80.0);
    foreign_tick.backend_mode = "qqmusic".into();
    foreign_tick.title = "Foreign backend snapshot".into();
    ui.on_playback_state_changed(foreign_tick);
    assert_eq!(ui.smtc.title, first.name);
    assert_eq!(ui.smtc.position_sec, previous_position);
    assert_eq!(ui.smtc.duration_sec, first.duration_sec);
}

#[test]
fn kugou_navigation_rejects_unsupported_routes_and_prunes_cross_source_history() {
        let _runtime_guard = crate::test_support::lock_runtime();
    let unsupported = [
        PageRoute::Radio,
        PageRoute::LibArtists,
        PageRoute::LibAlbums,
        PageRoute::ContainerDetail {
            kind: "artists".into(), id: "offline-artist".into(), title_hint: String::new(),
        },
        PageRoute::ContainerDetail {
            kind: "albums".into(), id: "offline-album".into(), title_hint: String::new(),
        },
    ];
    for route in &unsupported {
        assert!(!AppUi::is_route_compatible_with_backend(route, PlaybackBackend::KuGou));
    }
    for route in [PageRoute::Home, PageRoute::Browse, PageRoute::Settings,
        PageRoute::LibSongs, PageRoute::LibPlaylists] {
        assert!(AppUi::is_route_compatible_with_backend(&route, PlaybackBackend::KuGou));
    }
    // These pages remain supported by the original source; only KuGou has this limitation.
    for route in &unsupported {
        assert!(AppUi::is_route_compatible_with_backend(route, PlaybackBackend::AppleMusicNative));
    }

    let mut ui = native_ui(PageRoute::Radio);
    // Spawned catalogue tasks remain dormant so the real switch/navigation paths stay offline.
    ui.rt = ManagedRuntime::new(tokio::runtime::Builder::new_current_thread()
        .enable_all().build().expect("create dormant navigation test runtime"));
    ui.settings.playback_backend = PlaybackBackend::QQMusic;
    ui.nav_history = [
        PageRoute::Settings, PageRoute::LibAlbums, PageRoute::Home, PageRoute::Radio,
        PageRoute::LibArtists,
        PageRoute::ContainerDetail {
            kind: "qq-playlist".into(), id: "offline-playlist".into(), title_hint: String::new(),
        },
        PageRoute::Browse,
    ].into_iter().enumerate().map(|(index, route)| NavHistoryEntry {
        route, scroll_y: index as f32 * 10.0,
    }).collect();
    ui.scroll_y = 120.0;
    ui.scroll_target_y = 120.0;
    ui.scroll_vel_y = 10.0;
    ui.switch_playback_backend(PlaybackBackend::KuGou);
    assert_eq!(ui.wake_hwnd, 0, "fixture must never persist a real profile");
    assert_eq!(ui.route, PageRoute::Home);
    assert_eq!((ui.scroll_y, ui.scroll_target_y, ui.scroll_vel_y), (0.0, 0.0, 0.0));
    assert_eq!(ui.nav_history.iter().map(|entry| &entry.route).collect::<Vec<_>>(),
        vec![&PageRoute::Settings, &PageRoute::Home, &PageRoute::Browse]);

    for key in ["radio", "lib_artists", "lib_albums"] {
        assert!(!ui.supports_sidebar_key(key));
    }
    let history = ui.nav_history.clone();
    for route in unsupported {
        ui.navigate_to(route);
        assert_eq!(ui.route, PageRoute::Home, "unsupported direct entry changed the page");
        assert_eq!(ui.nav_history, history, "rejected entry polluted back navigation");
    }
    ui.navigate_to(PageRoute::Settings);
    assert_eq!(ui.route, PageRoute::Settings);
    for expected in [PageRoute::Home, PageRoute::Browse, PageRoute::Home, PageRoute::Settings] {
        ui.execute_action(UiAction::NavigateBack);
        assert_eq!(ui.route, expected);
        assert!(ui.nav_history.iter().all(|entry|
            AppUi::is_route_compatible_with_backend(&entry.route, PlaybackBackend::KuGou)));
    }
    assert!(ui.nav_history.is_empty());
}

#[test]
fn kugou_qr_handler_ignores_replaced_sessions_and_requires_verified_identity() {
    let window = HiddenWindow::new(960);
    let mut renderer = D2DRenderer::new(window.0, 960, 1000, 1.0)
        .expect("create native KuGou login message renderer");
    let mut ui = native_ui(PageRoute::Settings);
    ui.rt = ManagedRuntime::new(tokio::runtime::Builder::new_current_thread()
        .enable_all().build().expect("create dormant QR test runtime"));
    assert_eq!(ui.wake_hwnd, 0, "fixture must never persist a real profile");
    let old = ui.kugou_qr.begin(false).unwrap();
    let current = ui.kugou_qr.begin(true).unwrap();
    assert_ne!(old, current);
    let offline_cookie = "offline-verified-cookie-fixture".to_string();
    ui.tx.send(AsyncMsg::KugouQrPolled {
        gen: old, code: 0, message: "offline confirmed fixture".into(),
        cookie: Some(offline_cookie.clone()),
        account: Some(kugou_api::KugouAccountInfo {
            logged_in: true, user_id: 42, nickname: "Offline fixture".into(),
            verified_cookie: Some(offline_cookie.clone()), ..Default::default()
        }),
    }).unwrap();
    ui.drain_messages(&mut renderer);
    assert!(ui.settings.kugou_cookie.is_empty());
    assert_eq!(ui.settings.kugou_user_id, 0);
    assert!(ui.settings.kugou_nickname.is_empty());
    assert!(!ui.kugou_account.logged_in);
    assert_eq!(ui.kugou_qr.generation, current);
    assert!(ui.kugou_qr.generating && ui.kugou_qr.active);

    // A provider success code alone must not authenticate or persist an unverified account.
    ui.tx.send(AsyncMsg::KugouQrPolled {
        gen: current, code: 0, message: "offline unverified fixture".into(),
        cookie: Some(offline_cookie), account: None,
    }).unwrap();
    ui.drain_messages(&mut renderer);
    assert!(ui.settings.kugou_cookie.is_empty());
    assert_eq!(ui.settings.kugou_user_id, 0);
    assert!(ui.settings.kugou_nickname.is_empty());
    assert!(!ui.kugou_account.logged_in);
    assert!(ui.kugou_account.verified_cookie.is_none());
    assert!(!ui.kugou_qr.generating && !ui.kugou_qr.active);
    assert!(ui.kugou_qr.error.is_some());
}
