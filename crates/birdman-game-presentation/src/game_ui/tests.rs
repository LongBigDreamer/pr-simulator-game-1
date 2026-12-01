use super::*;
use birdman_game_app::HybridSessionPreparation;
use birdman_game_app::application::{
    ApplicationError, BackendReadiness, RecordCommand, SessionCommand,
};
use birdman_game_core::{
    AeroError, AerodynamicEvaluationError, AerodynamicStage, BodyVector, ControlMode,
    DynamicsError, FlightState, GameSession, HybridAerodynamicLoad, HybridError, HybridLimit,
    HybridLimits, HybridModel, HybridSite, HybridSurfaceRole, LoadError, NedPoint, NedVector,
    PauseReason, SessionEndReason, SessionPhase, SessionSnapshot, TailFlightTickError,
    TailFlightTickInput, TailIncidence, TailPilotIntent, TailPilotPositionCommand, TailRateTarget,
    UnitQuaternion, WindError, WindField,
};
use birdman_game_format::WaterQuality;
use birdman_game_format::{
    DifficultyPreset, DifficultySettings, HudCue, InformationLevel, WeatherClass,
};

pub(super) fn platform() -> GameUiPlatformInput {
    GameUiPlatformInput {
        viewport: GameUiViewport {
            width: 1280.0,
            height: 720.0,
            root_font_size: 16.0,
        },
        chart_extent: None,
        presentation_mode: GameUiPresentationMode::Screen,
        operation_pending: false,
        hmd_available: false,
        phone_vr_available: false,
        touch_available: false,
        menu_recenter_available: false,
        analysis_available: true,
        replay_available: true,
        stored_records_available: false,
        stored_records_retry_available: false,
        flight_log_available: true,
        water_quality: WaterQuality::High,
        render_quality_confirmed: true,
        water_quality_operation: GameUiWaterQualityOperation::Idle {},
        screen_render_scale: crate::screen_render_auto::ScreenRenderAutoSnapshot::default(),
        notification: String::new(),
        renderer_failure: None,
        head_hud_failure: None,
        stored_records: Default::default(),
    }
}
pub(super) fn difficulty() -> DifficultySettings {
    birdman_game_app::default_difficulty(ControlMode::Manual)
}
pub(super) fn context<'view>(
    session: &'view GameSession,
    difficulty: DifficultySettings,
    platform: &'view GameUiPlatformInput,
) -> GameUiContext<'view> {
    GameUiContext {
        aircraft_replay_available: true,
        representative_position_ned_m: [0.0, 0.0, -10.5],
        controller_name: "既定の制御設定",
        controller_notification: "",
        controller_can_delete: false,
        controller_execution_name: "組み込み制御",
        controller_execution_notification: "",
        controller_execution_can_delete: false,
        controller_execution_status: None,
        controller_fault: None,
        controller_fault_terminal: false,
        controller_pair_diagnostic: None,
        controller_shared_authority: Some(0.5),
        controller_effective_authority: Some(0.0),
        aircraft_name: "既定の機体",
        aircraft_notification: "",
        aircraft_can_delete: false,
        record_notification: None,
        archived_identity: None,
        session,
        aerodynamic_limits: None,
        resume_available: session.can_resume(),
        flight_failure: None,
        presentation_available: true,
        difficulty,
        keyboard_controls: birdman_game_app::flight_input::KeyboardControlSettings::default(),
        keyboard_controls_notification: "",
        display_settings: birdman_game_app::display_settings::DisplaySettings::default(),
        display_settings_notification: "",
        accepted_flight_keys: [false; 13],
        preset: difficulty.preset_label(),
        identity: session.configuration_identity(),
        record: session.playback_record(),
        record_aircraft: None,
        environment_readout: "気象試験値",
        platform: platform.clone(),
    }
}
fn control<'view>(view: &'view GameUiView, id: &str) -> &'view GameUiControl {
    view.panels
        .iter()
        .flat_map(|panel| &panel.controls)
        .find(|control| control.id == id)
        .unwrap()
}

#[test]
fn replay_menu_offers_the_shared_graphics_settings() {
    assert_eq!(
        GameUiScene::Replay.screen_render_scope(),
        crate::screen_render_auto::ScreenRenderScope::FlightSettings
    );
    let mut session = finalized();
    session.enter_replay().unwrap();
    let platform = platform();
    let view = game_ui_view(
        &GameUiState::default(),
        &context(&session, difficulty(), &platform),
    )
    .unwrap();
    assert!(
        view.panels
            .iter()
            .flat_map(|panel| &panel.sections)
            .any(|section| section.id == "graphics-settings" && section.label == "グラフィックス")
    );
    for id in [
        "presentation-render-scale-auto",
        "presentation-render-scale-100",
        "presentation-render-scale-75",
        "presentation-render-scale-50",
        "presentation-render-scale-25",
    ] {
        assert!(control(&view, id).enabled, "{id}");
    }
}

#[test]
fn unknown_archive_metadata_has_bounded_unranked_technical_information() {
    let mut session = finalized();
    session.enter_replay().unwrap();
    let platform = platform();
    let state = GameUiState {
        technical_open: true,
        ..GameUiState::default()
    };
    for metadata in [
        birdman_game_format::FlightRecordIdentityMetadata::Unspecified,
        birdman_game_format::FlightRecordIdentityMetadata::Unrecognized(
            serde_json::json!({"comparison_version": "長".repeat(150_000)}),
        ),
        birdman_game_format::FlightRecordIdentityMetadata::Unrecognized(
            serde_json::json!({"comparison_version": u32::MAX, "extra": "長".repeat(150_000)}),
        ),
    ] {
        let mut context = context(&session, difficulty(), &platform);
        context.archived_identity = Some(&metadata);
        let view = game_ui_view(&state, &context).unwrap();
        let GameUiControlContent::Status { value, .. } =
            &control(&view, "game-replay-technical-content").content
        else {
            panic!("technical status");
        };
        assert!(value.contains("未順位"));
        assert!(value.contains("Build来歴: 不明"));
        assert!(!value.contains("長"));
        assert!(serde_json::to_vec(&view).unwrap().len() < 32_768);
    }
}

fn hud_node<'view>(hud: &'view GameUiHud, id: &str) -> &'view GameUiHudNode {
    hud.groups
        .iter()
        .flat_map(|group| &group.nodes)
        .find(|node| node.id == id)
        .unwrap()
}

fn assert_touch_hud_lower_band(session: &GameSession, protected_cue: Option<&str>) {
    let snapshot = session.snapshot();
    for (width, height, font) in [
        (390.0, 844.0, 16.0),
        (1280.0, 720.0, 16.0),
        (1920.0, 1080.0, 16.0),
        (1920.0, 1080.0, 24.0),
    ] {
        let mut platform = platform();
        platform.touch_available = true;
        platform.viewport = GameUiViewport {
            width,
            height,
            root_font_size: font,
        };
        let full = difficulty().with_information(InformationLevel::Full);
        let state = GameUiState::default();
        let view = game_ui_view(&state, &context(session, full, &platform)).unwrap();
        let hud = view.hud.as_ref().unwrap();
        let left = hud.layout.offset_px[0];
        let bottom = hud.layout.offset_px[1];
        let top = height - bottom - hud.layout.height_px;
        let right = left + hud.layout.width_px;
        assert!(
            top >= if width < height { 0.0 } else { height * 0.5 },
            "{width}x{height}@{font}: top={top}, height={}",
            hud.layout.height_px
        );
        assert!(hud.layout.font_size_px >= 0.875 * font);
        assert!(
            right
                <= if width < height {
                    width
                } else {
                    width - view.layout.width_px
                }
        );
        let bounds = view
            .panels
            .iter()
            .flat_map(|panel| &panel.controls)
            .filter_map(|item| {
                if let GameUiControlContent::FlightTouch { bounds, .. } = item.content {
                    Some(bounds)
                } else {
                    None
                }
            })
            .collect::<Vec<_>>();
        assert_eq!(bounds.len(), 2);
        let [stick, slider]: [GameUiRect; 2] = bounds.clone().try_into().unwrap();
        assert!(stick.x + stick.width < slider.x);
        for region in bounds {
            assert!(region.x >= 0.0 && region.y >= 0.0);
            assert!(region.x + region.width <= width && region.y + region.height <= height);
            assert!(region.width >= 44.0 && region.height >= 44.0);
            if width < height {
                assert!(region.y + region.height < height - view.layout.maximum_height_px);
            }
            assert!(
                right <= region.x
                    || left >= region.x + region.width
                    || height - bottom <= region.y
                    || top >= region.y + region.height
            );
        }
        if let Some(cue) = protected_cue {
            assert!(
                hud_node(hud, "hud-pilot-position")
                    .content
                    .value()
                    .contains(cue)
            );
        }
        platform.touch_available = false;
        let baseline = game_ui_view(&state, &context(session, full, &platform))
            .unwrap()
            .hud
            .unwrap();
        let values = |hud: &GameUiHud| {
            hud.groups
                .iter()
                .flat_map(|group| &group.nodes)
                .map(|node| {
                    (
                        node.id.clone(),
                        node.label.clone(),
                        node.content.value().to_owned(),
                    )
                })
                .collect::<Vec<_>>()
        };
        let hud_values = values(hud);
        let baseline_values = values(&baseline);
        if width < height {
            // Portrait touch folds auxiliary readouts so the rail stays
            // above the center band; every retained node keeps its
            // baseline value, in the baseline order.
            let retained = baseline_values
                .iter()
                .filter(|(id, ..)| hud_values.iter().any(|(kept, ..)| kept == id))
                .cloned()
                .collect::<Vec<_>>();
            assert_eq!(hud_values, retained);
        } else {
            assert_eq!(hud_values, baseline_values);
        }
    }
    assert_eq!(session.snapshot(), snapshot);
}

#[test]
fn portrait_touch_instruments_avoid_the_center_band() {
    let session = launched();
    let mut platform = platform();
    platform.touch_available = true;
    platform.viewport = GameUiViewport {
        width: 390.0,
        height: 844.0,
        root_font_size: 16.0,
    };
    let full = difficulty().with_information(InformationLevel::Full);
    let state = GameUiState::default();
    let view = game_ui_view(&state, &context(&session, full, &platform)).unwrap();
    let hud = view.hud.as_ref().unwrap();
    let rail_top = 844.0 - hud.layout.offset_px[1] - hud.layout.height_px;
    let band = (844.0 * 0.35, 844.0 * 0.65);
    let instruments: Vec<_> = hud
        .groups
        .iter()
        .filter(|group| group.placement == GameUiHudPlacement::Instruments)
        .flat_map(|group| &group.nodes)
        .collect();
    assert!(!instruments.is_empty());
    for node in instruments {
        let top = rail_top + node.bounds.y * hud.layout.height_px;
        let bottom = top + node.bounds.height * hud.layout.height_px;
        assert!(
            bottom <= band.0 || top >= band.1,
            "{}: {top}..{bottom} overlaps the center band {}..{}",
            node.id,
            band.0,
            band.1
        );
    }
}

#[test]
fn portrait_touch_instruments_clear_the_frame_rate_badge() {
    let session = launched();
    let mut platform = platform();
    platform.touch_available = true;
    platform.viewport = GameUiViewport {
        width: 390.0,
        height: 844.0,
        root_font_size: 16.0,
    };
    let full = difficulty().with_information(InformationLevel::Full);
    let state = GameUiState::default();
    let view = game_ui_view(&state, &context(&session, full, &platform)).unwrap();
    let badge_bottom = view.theme.frame_rate_badge_bottom_px();
    let hud = view.hud.as_ref().unwrap();
    let rail_top = 844.0 - hud.layout.offset_px[1] - hud.layout.height_px;
    let instruments: Vec<_> = hud
        .groups
        .iter()
        .filter(|group| group.placement == GameUiHudPlacement::Instruments)
        .flat_map(|group| &group.nodes)
        .collect();
    assert!(!instruments.is_empty());
    for node in instruments {
        let top = rail_top + node.bounds.y * hud.layout.height_px;
        assert!(
            top >= badge_bottom,
            "{}: top {top} overlaps the frame-rate badge ending at {badge_bottom}",
            node.id
        );
    }
}

#[test]
fn portrait_touch_hud_clears_the_center_band() {
    let session = launched();
    let full = difficulty().with_information(InformationLevel::Full);
    for height in [740.0, 844.0] {
        let mut platform = platform();
        platform.touch_available = true;
        platform.viewport = GameUiViewport {
            width: 390.0,
            height,
            root_font_size: 16.0,
        };
        let state = GameUiState::default();
        let view = game_ui_view(&state, &context(&session, full, &platform)).unwrap();
        let hud = view.hud.as_ref().unwrap();
        let rail_top = height - hud.layout.offset_px[1] - hud.layout.height_px;
        let band_top = height * 0.35;
        let nodes: Vec<_> = hud.groups.iter().flat_map(|group| &group.nodes).collect();
        assert!(!nodes.is_empty());
        for node in &nodes {
            let top = rail_top + node.bounds.y * hud.layout.height_px;
            let bottom = top + node.bounds.height * hud.layout.height_px;
            assert!(
                bottom <= band_top,
                "{}: {top}..{bottom} enters the center band starting at {band_top}",
                node.id
            );
        }
        if height == 844.0 {
            // Instruments, primary readouts and the pilot position
            // readout stay on screen at the canonical phone size.
            for id in [
                "hud-attitude",
                "hud-heading",
                "hud-wind",
                "hud-angle-of-attack",
                "hud-accepted-keys",
                "hud-primary-readouts",
                "hud-altitude",
                "hud-groundspeed",
                "hud-distance",
                "hud-elapsed",
                "hud-pilot-position",
            ] {
                assert!(nodes.iter().any(|node| node.id == id), "{id} missing");
            }
        }
    }
    // A viewport tall enough for the complete rail folds nothing.
    let mut platform = platform();
    platform.touch_available = true;
    platform.viewport = GameUiViewport {
        width: 390.0,
        height: 1200.0,
        root_font_size: 16.0,
    };
    let state = GameUiState::default();
    let view = game_ui_view(&state, &context(&session, full, &platform)).unwrap();
    let hud = view.hud.as_ref().unwrap();
    let rail_top = 1200.0 - hud.layout.offset_px[1] - hud.layout.height_px;
    let nodes: Vec<_> = hud.groups.iter().flat_map(|group| &group.nodes).collect();
    assert_eq!(nodes.len(), 16);
    for node in &nodes {
        let bottom = rail_top + (node.bounds.y + node.bounds.height) * hud.layout.height_px;
        assert!(
            bottom <= 1200.0 * 0.35,
            "{} enters the center band",
            node.id
        );
    }
    // At a 24 px root font the instruments and primary readouts alone
    // exceed the space above the band, so the rail is scaled down after
    // folding. Every displayed node still clears the band, and the
    // instruments and primary readouts stay on screen.
    platform.viewport = GameUiViewport {
        width: 390.0,
        height: 844.0,
        root_font_size: 24.0,
    };
    let state = GameUiState::default();
    let view = game_ui_view(&state, &context(&session, full, &platform)).unwrap();
    let hud = view.hud.as_ref().unwrap();
    let rail_top = 844.0 - hud.layout.offset_px[1] - hud.layout.height_px;
    let band_top = 844.0 * 0.35;
    let nodes: Vec<_> = hud.groups.iter().flat_map(|group| &group.nodes).collect();
    assert!(!nodes.is_empty());
    for node in &nodes {
        let top = rail_top + node.bounds.y * hud.layout.height_px;
        let bottom = top + node.bounds.height * hud.layout.height_px;
        assert!(
            bottom <= band_top,
            "{}: {top}..{bottom} enters the center band starting at {band_top}",
            node.id
        );
    }
    for id in [
        "hud-attitude",
        "hud-heading",
        "hud-wind",
        "hud-angle-of-attack",
        "hud-primary-readouts",
        "hud-altitude",
        "hud-groundspeed",
        "hud-distance",
        "hud-elapsed",
    ] {
        assert!(nodes.iter().any(|node| node.id == id), "{id} missing");
    }
}

#[test]
fn bottom_hud_preserves_all_information_and_shared_nonoverlapping_rows() {
    let session = launched();
    assert_touch_hud_lower_band(&session, None);
    let snapshot = session.snapshot();
    let mut expected_ids = None;
    for (width, height, font) in [
        (1280.0, 720.0, 16.0),
        (1920.0, 1080.0, 16.0),
        (1600.0, 900.0, 20.0),
        (1920.0, 1080.0, 24.0),
        (600.0, 800.0, 16.0),
        (360.0, 640.0, 16.0),
    ] {
        let mut platform = platform();
        platform.viewport = GameUiViewport {
            width,
            height,
            root_font_size: font,
        };
        let view = game_ui_view(
            &GameUiState::default(),
            &context(&session, difficulty(), &platform),
        )
        .unwrap();
        let hud = view.hud.unwrap();
        let nodes = hud
            .groups
            .iter()
            .flat_map(|group| &group.nodes)
            .collect::<Vec<_>>();
        let ids = nodes
            .iter()
            .map(|node| node.id.as_str())
            .collect::<Vec<_>>();
        if let Some(expected) = &expected_ids {
            assert_eq!(&ids, expected);
        } else {
            expected_ids = Some(ids.iter().map(|id| (*id).to_owned()).collect::<Vec<_>>());
        }
        assert!(hud.layout.font_size_px >= 14.0);
        assert!(hud.layout.offset_px[0] + hud.layout.width_px <= width);
        if width * 16.0 / font >= 1280.0 && height * 16.0 / font >= 720.0 {
            assert!(height - hud.layout.offset_px[1] - hud.layout.height_px >= height * 0.5);
        }
        assert!(nodes.iter().all(|node| node.id != "hud-map-attribution"));
        for (index, node) in nodes.iter().enumerate() {
            let rect = node.bounds;
            assert!(rect.x >= 0.0 && rect.y >= 0.0 && rect.width > 0.0 && rect.height > 0.0);
            assert!(rect.x + rect.width <= 1.0 + 1.0e-12 && rect.y + rect.height <= 1.0 + 1.0e-12);
            for other in &nodes[..index] {
                let other = other.bounds;
                assert!(
                    rect.x + rect.width <= other.x + 1.0e-12
                        || other.x + other.width <= rect.x + 1.0e-12
                        || rect.y + rect.height <= other.y + 1.0e-12
                        || other.y + other.height <= rect.y + 1.0e-12
                );
            }
        }
    }
    assert_eq!(session.snapshot(), snapshot);
}

#[test]
fn screen_hud_information_profiles_fit_hd_with_overlays_and_enlarged_text() {
    let running = launched();
    let observed_hud = |settings| {
        game_ui_view(
            &GameUiState::default(),
            &context(&running, settings, &platform()),
        )
        .unwrap()
        .hud
        .unwrap()
    };
    let full = difficulty().with_information(InformationLevel::Full);
    let custom = full.with_information(InformationLevel::Custom);
    assert_eq!(observed_hud(full), observed_hud(custom));
    assert_eq!(
        observed_hud(full),
        observed_hud(custom.with_hud_cue(HudCue::Warnings, false))
    );
    let standard = full.with_information(InformationLevel::Standard);
    assert_ne!(
        observed_hud(standard),
        observed_hud(standard.with_information(InformationLevel::Custom))
    );
    let minimal = full.with_information(InformationLevel::Minimal);
    assert_ne!(
        observed_hud(minimal),
        observed_hud(
            minimal.with_hud_profile(birdman_game_format::HudProfile::new(
                false, false, false, false, false, false
            ))
        )
    );
    let mut paused = launched();
    paused.pause(PauseReason::Manual).unwrap();
    let mut replay = finalized();
    replay.enter_replay().unwrap();
    let mut configurations = [
        InformationLevel::Full,
        InformationLevel::Standard,
        InformationLevel::Minimal,
        InformationLevel::Realistic,
    ]
    .map(|information| difficulty().with_information(information))
    .to_vec();
    configurations.extend((0..64).map(|mask| {
        [
            HudCue::Telemetry,
            HudCue::Attitude,
            HudCue::Wind,
            HudCue::FlightPath,
            HudCue::AngleOfAttack,
            HudCue::Warnings,
        ]
        .into_iter()
        .enumerate()
        .fold(
            difficulty().with_information(InformationLevel::Custom),
            |settings, (index, cue)| settings.with_hud_cue(cue, mask & (1 << index) != 0),
        )
    }));
    for (width, height, font) in [
        (1280.0, 720.0, 16.0),
        (1920.0, 1080.0, 16.0),
        (1600.0, 900.0, 20.0),
        (1920.0, 1080.0, 24.0),
    ] {
        let mut platform = platform();
        platform.viewport = GameUiViewport {
            width,
            height,
            root_font_size: font,
        };
        for settings in &configurations {
            for (session, state) in [
                (&running, GameUiState::default()),
                (&paused, GameUiState::default()),
                (
                    &paused,
                    GameUiState {
                        pause_overlay: GameUiPauseOverlay::Settings,
                        ..GameUiState::default()
                    },
                ),
                (
                    &paused,
                    GameUiState {
                        pause_overlay: GameUiPauseOverlay::Help,
                        ..GameUiState::default()
                    },
                ),
                (
                    &replay,
                    GameUiState {
                        replay_view: GameUiReplayView::Telemetry,
                        ..GameUiState::default()
                    },
                ),
            ] {
                let context = context(session, *settings, &platform);
                let view = game_ui_view(&state, &context).unwrap();
                let hud = view.hud.as_ref().unwrap();
                assert!(hud.layout.font_size_px >= 0.875 * font);
                assert!(hud.layout.offset_px[0] + hud.layout.width_px <= width);
                assert!(hud.layout.offset_px[1] + hud.layout.height_px <= height);
                if session.snapshot().phase() == SessionPhase::FlightRunning {
                    assert!(
                        height - hud.layout.offset_px[1] - hud.layout.height_px >= height * 0.5
                    );
                    let menu_left = width - view.layout.width_px - 0.75 * font;
                    assert!(
                        hud.layout.offset_px[0] + hud.layout.width_px <= menu_left
                            || hud.layout.offset_px[1] > view.layout.maximum_height_px
                    );
                }
                let nodes = hud
                    .groups
                    .iter()
                    .flat_map(|group| &group.nodes)
                    .collect::<Vec<_>>();
                for (index, node) in nodes.iter().enumerate() {
                    let rect = node.bounds;
                    assert!(
                        rect.x >= 0.0 && rect.y >= 0.0 && rect.width > 0.0 && rect.height > 0.0
                    );
                    assert!(rect.x + rect.width <= 1.0 + 1.0e-12);
                    assert!(rect.y + rect.height <= 1.0 + 1.0e-12);
                    for other in &nodes[..index] {
                        let other = other.bounds;
                        assert!(
                            rect.x + rect.width <= other.x + 1.0e-12
                                || other.x + other.width <= rect.x + 1.0e-12
                                || rect.y + rect.height <= other.y + 1.0e-12
                                || other.y + other.height <= rect.y + 1.0e-12
                        );
                    }
                }
            }
        }
    }
}

#[test]
fn head_hud_fits_complete_shared_rows_in_lower_band_before_using_upper_space() {
    use crate::xr::*;
    let session = launched();
    let platform = platform();
    let state = GameUiState::default();
    let context = context(&session, difficulty(), &platform);
    let view = game_ui_view(&state, &context).unwrap();
    let hud = view.hud.as_ref().unwrap();
    let frame = game_ui_frame(&state, &context, &view, view.view_revision).unwrap();
    let paint = |view: &GameUiView, frame: &GameUiFrame| {
        prepare_game_ui_head_hud(
            view,
            frame,
            HeadHudPreparationInput {
                view_revision: view.view_revision,
                viewer: &crate::xr::tests::viewer(XrDepthRange::NegativeOneToOne),
                profile: XrHeadHudProfile::default(),
                font: &MenuFont {
                    family: "sans-serif".into(),
                    weight: 400,
                    style: MenuFontStyle::Normal,
                    generation: 0,
                },
                locale: "ja",
                frame_rate_label: None,
            },
            &mut SurfaceFontCache::default(),
            |request, _, value| {
                let advance = value.chars().count() as f64 * request.font_meters * 0.5;
                Ok(MenuGlyphMetrics {
                    advance,
                    left: 0.0,
                    right: advance,
                    ascent: request.font_meters * 0.8,
                    descent: request.font_meters * 0.2,
                })
            },
        )
    };
    let HeadHudPaintReply::Ready { projection } = paint(&view, &frame) else {
        panic!("head HUD paint did not fit")
    };
    let (north_label, arrow) = hud
        .groups
        .iter()
        .flat_map(|group| &group.nodes)
        .find_map(|node| {
            if let GameUiHudNodeContent::Direction {
                north_label, arrow, ..
            } = &node.content
            {
                Some((north_label, arrow))
            } else {
                None
            }
        })
        .unwrap();
    let wind = projection.items.iter().find_map(|item| match item {
        SurfacePaintItem::Plot { items, .. }
            if items.iter().any(|item| matches!(item, SurfacePaintItem::Text { value, .. } if value == north_label))
            && items.iter().any(|item| matches!(item, SurfacePaintItem::RoundedOutline { .. })) => Some(items),
        _ => None,
    }).unwrap();
    assert_eq!(
        wind.iter()
            .any(|item| matches!(item, SurfacePaintItem::Triangle { .. })),
        arrow.is_some()
    );
    let expected = hud
        .groups
        .iter()
        .flat_map(|group| &group.nodes)
        .map(|node| node.id.clone())
        .collect::<Vec<_>>();
    for (width, bottom_height, upper_used) in [(2.0, 0.8, false), (0.9, 0.28, true)] {
        let space = GameUiHeadHudSpace {
            size_m: [width, 2.4],
            top_band_m: [0.05, 0.7],
            bottom_band_m: [1.5, bottom_height],
            text_height_m: 0.025,
        };
        let GameUiHeadHudFit::Fitted { nodes } = fit_game_ui_head_hud(hud, space) else {
            panic!("complete head HUD did not fit")
        };
        assert_eq!(
            nodes.iter().map(|node| node.id.clone()).collect::<Vec<_>>(),
            expected
        );
        assert_eq!(
            nodes.iter().any(|node| node.bounds.y < 1.5 / 2.4),
            upper_used
        );
        for node in nodes {
            let top = node.bounds.y * 2.4;
            let bottom = (node.bounds.y + node.bounds.height) * 2.4;
            assert!(
                (top >= 0.05 && bottom <= 0.75 + 1.0e-9)
                    || (top >= 1.5 && bottom <= 1.5 + bottom_height + 1.0e-9)
            );
        }
    }
    assert_eq!(
        fit_game_ui_head_hud(
            hud,
            GameUiHeadHudSpace {
                size_m: [0.2, 2.4],
                top_band_m: [0.05, 0.01],
                bottom_band_m: [1.5, 0.01],
                text_height_m: 0.025
            }
        ),
        GameUiHeadHudFit::Unavailable
    );
    let valid_space = GameUiHeadHudSpace {
        size_m: [2.0, 2.4],
        top_band_m: [0.05, 0.7],
        bottom_band_m: [1.5, 0.8],
        text_height_m: 0.025,
    };
    for value in [f64::NAN, f64::INFINITY, -1.0, f64::MAX] {
        let mut invalid = hud.clone();
        invalid.layout.gap_px[0] = value;
        assert_eq!(
            fit_game_ui_head_hud(&invalid, valid_space),
            GameUiHeadHudFit::Unavailable
        );
    }
    for tiny_height in [f64::from_bits(1), f64::MIN_POSITIVE] {
        assert_eq!(
            fit_game_ui_head_hud(
                hud,
                GameUiHeadHudSpace {
                    text_height_m: tiny_height,
                    ..valid_space
                }
            ),
            GameUiHeadHudFit::Unavailable
        );
    }
    let mut themed_view = view.clone();
    themed_view.theme.muted_text = "#123456".into();
    themed_view.theme.warning_text = "#654321".into();
    themed_view.theme.flight_path_marker = "#abcdef".into();
    for tone in [GameUiHudTone::Muted, GameUiHudTone::Warning] {
        let mut themed_frame = frame.clone();
        let text = themed_frame
            .hud
            .as_mut()
            .unwrap()
            .groups
            .iter_mut()
            .flat_map(|group| &mut group.nodes)
            .find_map(|node| match &mut node.content {
                GameUiHudNodeContent::Text { tone, .. } => Some(tone),
                _ => None,
            })
            .unwrap();
        *text = tone;
        let HeadHudPaintReply::Ready { projection } = paint(&themed_view, &themed_frame) else {
            panic!("themed head HUD paint did not fit")
        };
        let expected = match tone {
            GameUiHudTone::Muted => &themed_view.theme.muted_text,
            GameUiHudTone::Warning => &themed_view.theme.warning_text,
            GameUiHudTone::Normal => unreachable!(),
        };
        assert!(
            projection
                .items
                .iter()
                .filter_map(|item| match item {
                    SurfacePaintItem::Plot { items, .. } => Some(items),
                    _ => None,
                })
                .flatten()
                .any(
                    |item| matches!(item, SurfacePaintItem::Text { color, .. } if color == expected)
                )
        );
        assert!(projection.items.iter().filter_map(|item| match item {
            SurfacePaintItem::Plot { items, .. } => Some(items),
            _ => None,
        }).flatten().any(|item| matches!(item,
            SurfacePaintItem::RoundedOutline { color, .. } if color == &themed_view.theme.flight_path_marker)));
        assert_eq!(
            paint(&themed_view, &themed_frame),
            HeadHudPaintReply::Ready { projection }
        );
    }
}

#[test]
fn dynamic_providers_follow_typed_sources_after_control_identities_are_renamed() {
    let mut session = finalized();
    session.enter_replay().unwrap();
    let platform = platform();
    for replay_view in [GameUiReplayView::Telemetry, GameUiReplayView::Analysis] {
        let state = GameUiState {
            replay_view,
            ..GameUiState::default()
        };
        let context = context(&session, difficulty(), &platform);
        let mut view = game_ui_view(&state, &context).unwrap();
        let before = game_ui_frame(&state, &context, &view, view.view_revision).unwrap();
        let original_labels = view
            .panels
            .iter()
            .flat_map(|panel| &panel.controls)
            .map(|control| (control.id.clone(), control.label.clone()))
            .collect::<std::collections::BTreeMap<_, _>>();
        for control in view.panels.iter_mut().flat_map(|panel| &mut panel.controls) {
            control.id.insert_str(0, "renamed:");
            control.label = "異なる表示名".to_owned();
        }
        let after = game_ui_frame(&state, &context, &view, view.view_revision).unwrap();
        assert_eq!(after.readouts.len(), before.readouts.len());
        for (after, before) in after.readouts.iter().zip(&before.readouts) {
            assert_eq!(after.id, format!("renamed:{}", before.id));
            let label = &original_labels[&before.id];
            let semantic_value = if label.is_empty() {
                before.value.as_str()
            } else {
                before.value.strip_prefix(&format!("{label}: ")).unwrap()
            };
            assert_eq!(
                after.value,
                game_ui_readout_label(
                    "\u{7570}\u{306a}\u{308b}\u{8868}\u{793a}\u{540d}",
                    semantic_value
                )
            );
        }
        for value in &after.ranges {
            assert!(value.id.starts_with("renamed:"));
        }
        for value in &after.button_labels {
            assert!(value.id.starts_with("renamed:"));
        }
        if let Some(cursor) = after.chart_cursor {
            assert!(cursor.id.starts_with("renamed:"));
        }
    }
}

#[test]
fn ordinary_warning_capability_is_explicit_and_keeps_the_configured_flag() {
    let mut session = GameSession::new();
    session.open_setup().unwrap();
    let platform = platform();
    for visible in [false, true] {
        let difficulty = difficulty().with_hud_cue(HudCue::Warnings, visible);
        let view = game_ui_view(
            &GameUiState::default(),
            &context(&session, difficulty, &platform),
        )
        .unwrap();
        let warning = control(&view, "game-setup-information-warnings");
        assert!(!warning.enabled);
        assert!(warning.label.contains("未対応"));
        assert!(
            matches!(warning.content, GameUiControlContent::Toggle { cue: HudCue::Warnings, value } if value == visible)
        );
    }
}

#[test]
fn stored_record_preview_bounds_the_rows_projected_by_the_shared_owner() {
    let records = (1..=2000)
        .map(|id| GameUiStoredRecord {
            id,
            saved_at: "🛩日本語".repeat(200),
            personal_best: id == 1,
        })
        .collect::<Vec<_>>();
    let preview = GameUiStoredRecordPreview::from(records);
    assert_eq!(preview.iter().count(), GAME_UI_STORED_RECORD_LIMIT);
    assert_eq!(
        preview.iter().next().unwrap().saved_at.chars().count(),
        GAME_UI_SAVED_AT_CHARACTERS
    );
}
fn launched() -> GameSession {
    let mut session = GameSession::new();
    session.open_setup().unwrap();
    prepare_manual_flight(&mut session, WeatherClass::Calm, 3, 42).unwrap();
    session.mark_briefing_ready().unwrap();
    session.start_countdown(1).unwrap();
    session
        .observe_countdown(session.countdown_token().unwrap(), 1.0, true)
        .unwrap();
    session
}
fn aircraft_fixture() -> (
    birdman_game_app::SelectedAircraft,
    birdman_game_content::AircraftContactBuffer,
) {
    let selected = birdman_game_app::SelectedAircraft::bundled().unwrap();
    let contact = birdman_game_content::AircraftContactBuffer::try_new(
        selected.definition(),
        selected.definition().contact_points().to_vec(),
    )
    .unwrap();
    (selected, contact)
}
fn prepare_manual_flight(
    session: &mut GameSession,
    weather: WeatherClass,
    maximum_ticks: u64,
    seed: u64,
) -> Result<(), birdman_game_core::GameSessionError> {
    let (fixture_aircraft, mut contact) = aircraft_fixture();
    let (configuration, _) = HybridSessionPreparation::try_new_for_weather(
        &fixture_aircraft,
        &birdman_game_app::SelectedController::bundled().unwrap(),
        ControlMode::Manual,
        maximum_ticks,
        seed,
        weather,
    )
    .unwrap()
    .into_parts();

    let configuration = configuration
        .with_contact_shape(&mut contact.bind(fixture_aircraft.definition()))
        .unwrap();
    session.prepare_flight(configuration)
}
fn advance_fixture(
    session: &mut GameSession,
    selected: &birdman_game_app::SelectedAircraft,
    contact: &mut birdman_game_content::AircraftContactBuffer,
    input: TailFlightTickInput,
) -> Result<SessionSnapshot, birdman_game_core::GameSessionError> {
    let definition = selected.definition();
    let surfaces = definition.surfaces().unwrap();
    let version = session
        .playback_record()
        .unwrap()
        .header()
        .scenario
        .environment_version;
    let wind = if version == 6 {
        birdman_game_app::bundled_environment()
            .unwrap()
            .wind_field()
            .unwrap()
    } else {
        let [n, e, d] = birdman_game_app::preset_wind_for_version(version).unwrap();
        birdman_game_core::WindField::uniform(
            birdman_game_core::NedVector::try_new(n, e, d).unwrap(),
        )
    };
    let loads = birdman_game_core::HybridAerodynamicLoad::try_new(
        birdman_game_core::HybridModel::try_new(definition.polar().unwrap(), &surfaces).unwrap(),
        definition.document().trim.air_density_kg_m3,
        wind,
    )
    .unwrap();
    session.advance_tail_flight_tick_with_shape_provider(
        input,
        &mut contact.bind(definition),
        &loads,
    )
}

fn finalized() -> GameSession {
    let (fixture_aircraft, mut fixture_contact) = aircraft_fixture();

    let mut session = launched();
    let input = TailFlightTickInput::new(
        TailPilotIntent::try_new(0.0, 0.0).unwrap(),
        TailRateTarget::try_new(0.0, 0.0).unwrap(),
        TailPilotPositionCommand::Hold,
    );
    for _tick in 0..3 {
        advance_fixture(&mut session, &fixture_aircraft, &mut fixture_contact, input).unwrap();
    }
    session
}

fn revision(
    cache: &mut GameUiStructureCache,
    application: &birdman_game_app::application::ApplicationSession,
    state: &GameUiState,
    platform: &GameUiPlatformInput,
) -> u32 {
    let mut context = context(
        application.core_session(),
        application.display_difficulty(),
        platform,
    );
    context.resume_available = application.can_resume();
    let key = GameUiStructureKey::new(state, &context);
    cache.observe(key, application.record_source_id()).unwrap()
}

#[test]
fn shared_revision_covers_view_inputs_and_retains_dynamic_analysis_time() {
    let fixture_aircraft = birdman_game_app::SelectedAircraft::bundled().unwrap();
    let application = birdman_game_app::application::ApplicationSession::default();
    let mut cache = GameUiStructureCache::default();
    let mut state = GameUiState::default();
    let mut platform = platform();
    let initial = revision(&mut cache, &application, &state, &platform);
    assert_eq!(initial, 1);
    state.analysis_time_seconds = 2.0;
    assert_eq!(
        revision(&mut cache, &application, &state, &platform),
        initial
    );
    state.technical_open = true;
    let selected = revision(&mut cache, &application, &state, &platform);
    assert!(selected > initial);
    platform.notification = "通知が変化した".to_owned();
    let notified = revision(&mut cache, &application, &state, &platform);
    assert!(notified > selected);
    platform.viewport.width = 500.0;
    assert!(revision(&mut cache, &application, &state, &platform) > notified);
    let mut context = context(
        application.core_session(),
        application.display_difficulty(),
        &platform,
    );
    let original = GameUiStructureKey::new(&state, &context);
    context.preset = DifficultyPreset::Expert;
    assert_ne!(GameUiStructureKey::new(&state, &context), original);
    context.preset = application.display_difficulty().preset_label();
    context.environment_readout = "別の環境説明";
    assert_ne!(GameUiStructureKey::new(&state, &context), original);
    context.environment_readout = "気象試験値";
    context.identity = Some(birdman_game_app::identity_for_selection(
        birdman_game_app::HybridSessionPreparation::select_scenario(
            WeatherClass::Calm,
            42,
            fixture_aircraft.definition().document().model_version,
        )
        .unwrap(),
    ));
    assert_ne!(GameUiStructureKey::new(&state, &context), original);
}

#[test]
fn countdown_ticks_live_telemetry_and_pause_observations_share_one_revision_policy() {
    use birdman_game_app::application::{
        ApplicationSession, BackendReadiness, ExternalPauseReason,
    };
    let mut application = ApplicationSession::new(ControlMode::Manual, 3, 42);
    let mut cache = GameUiStructureCache::default();
    for command in [
        SessionCommand::OpenSetup {},
        SessionCommand::SelectWeather {
            weather: WeatherClass::Calm,
        },
        SessionCommand::Prepare {},
    ] {
        application
            .execute(command, BackendReadiness::Ready)
            .unwrap();
    }
    let state = GameUiState::default();
    let platform = platform();
    let briefing = game_ui_view(
        &state,
        &context(
            application.core_session(),
            application.difficulty(),
            &platform,
        ),
    )
    .unwrap();
    assert!(!briefing.layout.passthrough);
    // The briefing keeps its preparation progress line; only the countdown
    // drops it.
    assert!(
        briefing.panels[0]
            .controls
            .iter()
            .any(|control| control.id == "game-preparation-progress")
    );
    application
        .execute(SessionCommand::StartCountdown {}, BackendReadiness::Ready)
        .unwrap();
    let countdown = revision(&mut cache, &application, &state, &platform);
    let view = game_ui_view(
        &state,
        &context(
            application.core_session(),
            application.difficulty(),
            &platform,
        ),
    )
    .unwrap();
    // The countdown view keeps the shared theme: no phase-specific override.
    assert_eq!(view.theme, briefing.theme);
    // The shell paints no panel background behind the countdown.
    assert!(view.layout.passthrough);
    // The countdown carries no heading or description text.
    assert!(view.title.is_empty());
    assert!(view.description.is_empty());
    // The seconds are a game-side display, not a menu readout: the view
    // carries them outside the panels, sized from the viewport by the shared
    // derivation (1280x720: the height quotient binds at 500 px).
    let overlay = view.countdown.as_ref().unwrap();
    assert_eq!(overlay.digits, "3");
    assert_eq!(overlay.unit, "秒");
    assert_eq!(overlay.digit_text.font_size_px, 500.0);
    assert_eq!(overlay.anchor, GameUiAnchor::Head);
    assert_eq!(overlay.unit_text.font_size_px, 175.0);
    assert_eq!(
        overlay.digit_text.font_weight,
        view.theme.body_text.font_weight
    );
    assert_eq!(overlay.gap_px, 35.0);
    // The panel uses the flight bar shell, so the cancel button and the
    // build-version line render exactly as on the flight screen.
    assert_eq!(view.layout.shell, GameUiShell::FlightBar);
    let order: Vec<&str> = view.panels[0]
        .controls
        .iter()
        .map(|control| control.id.as_str())
        .collect();
    // The countdown screen's panel consists of the cancel button alone: no
    // preparation progress, no caption and no feedback line.
    assert_eq!(order, ["game-countdown-cancel"]);
    // A pending notification adds no feedback line to the countdown.
    let mut notified = platform.clone();
    notified.notification = "試験通知".to_owned();
    let notified_view = game_ui_view(
        &state,
        &context(
            application.core_session(),
            application.difficulty(),
            &notified,
        ),
    )
    .unwrap();
    let notified_order: Vec<&str> = notified_view.panels[0]
        .controls
        .iter()
        .map(|control| control.id.as_str())
        .collect();
    assert_eq!(notified_order, order);
    // The cancel button shares the flight-actions row with the in-flight
    // session buttons and keeps the common normal emphasis.
    let cancel = control(&view, "game-countdown-cancel");
    assert_eq!(cancel.section, "flight-actions");
    assert!(matches!(
        cancel.content,
        GameUiControlContent::Button {
            presentation: GameUiButtonPresentation::Action {
                emphasis: GameUiEmphasis::Normal,
            },
            ..
        }
    ));
    // The spatial menu paint carries the cancel button alone: the seconds
    // are a game-side display and never enter the menu surface.
    {
        use crate::xr::*;
        let viewer = crate::xr::tests::viewer(XrDepthRange::NegativeOneToOne);
        let frame = game_ui_frame(
            &state,
            &context(
                application.core_session(),
                application.difficulty(),
                &platform,
            ),
            &view,
            view.view_revision,
        )
        .unwrap();
        // The frame carries the seconds on the game-side countdown display,
        // with the same viewport-derived size as the view.
        let frame_countdown = frame.countdown.as_ref().unwrap();
        assert_eq!(frame_countdown.digits, overlay.digits);
        assert_eq!(frame_countdown.unit, overlay.unit);
        assert_eq!(
            frame_countdown.digit_text.font_size_px,
            overlay.digit_text.font_size_px
        );
        let font = MenuFont {
            family: "test-font".into(),
            weight: 400,
            style: MenuFontStyle::Normal,
            generation: 1,
        };
        let head = prepare_game_ui_head_hud(
            &view,
            &frame,
            HeadHudPreparationInput {
                view_revision: view.view_revision,
                viewer: &viewer,
                profile: XrHeadHudProfile::default(),
                font: &font,
                locale: "ja",
                frame_rate_label: None,
            },
            &mut SurfaceFontCache::default(),
            |request, _, value| {
                let advance = value.chars().count() as f64 * request.font_meters * 0.5;
                Ok(MenuGlyphMetrics {
                    advance,
                    left: 0.0,
                    right: advance,
                    ascent: request.font_meters * 0.8,
                    descent: request.font_meters * 0.2,
                })
            },
        );
        let HeadHudPaintReply::Ready { projection: head } = head else {
            panic!("both eyes must retain the complete head-anchored countdown: {head:?}");
        };
        assert!(head.local_pose.position.z < 0.0);
        assert_eq!(head.clear_region.width, 0.0);
        for expected in [&overlay.digits, &overlay.unit] {
            assert!(head.items.iter().any(|item| matches!(item,
                SurfacePaintItem::Text { value, color, .. }
                if value == expected && color == &view.theme.text
            )));
        }
        let reply = prepare_game_ui_menu(
            &view,
            &frame,
            MenuPreparationInput {
                progress: 0.0,
                generation: 1,
                view_revision: view.view_revision,
                panel_id: &view.panels[0].id,
                viewer: &viewer,
                font: &MenuFont {
                    family: "test-font".into(),
                    weight: 400,
                    style: MenuFontStyle::Normal,
                    generation: 1,
                },
                locale: "ja",
                font_scale: 1.0,
            },
            &mut SurfaceFontCache::default(),
            |request, _, value| {
                let advance = value.chars().count() as f64 * request.font_meters * 0.5;
                Ok(MenuGlyphMetrics {
                    advance,
                    left: 0.0,
                    right: advance,
                    ascent: request.font_meters * 0.8,
                    descent: request.font_meters * 0.2,
                })
            },
        );
        let MenuLayoutReply::Ready { projection } = reply else {
            panic!("countdown menu paint must fit: {reply:?}")
        };
        assert_eq!(projection.opacity, 0.0);
        assert!(projection.frame.is_empty());
        // The only reserved control is the cancel button; no status control
        // exists for the seconds.
        let reserved_ids: Vec<&str> = projection
            .geometry_key
            .controls
            .iter()
            .map(|control| control.identity[0].as_str())
            .collect();
        assert_eq!(reserved_ids, ["game-countdown-cancel"]);
        // The cancel caption is painted, and no text item carries the
        // seconds in either their digit or labelled form.
        let cancel_label = &control(&view, "game-countdown-cancel").display_label;
        let painted_texts: Vec<&str> = projection
            .content
            .items
            .iter()
            .filter_map(|item| match item {
                SurfacePaintItem::Text { value, .. } => Some(value.as_str()),
                _ => None,
            })
            .collect();
        assert!(painted_texts.contains(&cancel_label.as_str()));
        assert!(!painted_texts.iter().any(|value| {
            value.contains(overlay.digits.as_str()) || value.contains(overlay.unit.as_str())
        }));
    }
    let actions = view.panels[0]
        .sections
        .iter()
        .find(|section| section.id == "flight-actions")
        .unwrap();
    assert_eq!(actions.layout, GameUiSectionLayout::Row);
    let token = application.core_session().countdown_token().unwrap();
    let description = game_ui_view(
        &state,
        &context(
            application.core_session(),
            application.difficulty(),
            &platform,
        ),
    )
    .unwrap()
    .description;
    for _ in 0..2 {
        application.observe_countdown(token, 1.0, true).unwrap();
        assert_eq!(
            revision(&mut cache, &application, &state, &platform),
            countdown
        );
        assert_eq!(
            game_ui_view(
                &state,
                &context(
                    application.core_session(),
                    application.difficulty(),
                    &platform
                )
            )
            .unwrap()
            .description,
            description
        );
    }
    application.observe_countdown(token, 1.0, true).unwrap();
    let running = revision(&mut cache, &application, &state, &platform);
    assert!(running > countdown);
    let running_view = game_ui_view(
        &state,
        &context(
            application.core_session(),
            application.difficulty(),
            &platform,
        ),
    )
    .unwrap();
    assert_eq!(view.layout, running_view.layout);

    application
        .advance_tail_flight_tick(TailFlightTickInput::new(
            TailPilotIntent::try_new(0.0, 0.0).unwrap(),
            TailRateTarget::try_new(0.0, 0.0).unwrap(),
            TailPilotPositionCommand::Hold,
        ))
        .unwrap();
    assert_eq!(
        revision(&mut cache, &application, &state, &platform),
        running
    );
    application
        .execute(SessionCommand::Pause {}, BackendReadiness::Ready)
        .unwrap();
    application
        .observe_availability(ExternalPauseReason::ProcessingDelay, false)
        .unwrap();
    let paused = revision(&mut cache, &application, &state, &platform);
    application
        .observe_availability(ExternalPauseReason::DocumentHidden, false)
        .unwrap();
    assert!(!application.core_session().can_resume());
    let hidden = revision(&mut cache, &application, &state, &platform);
    assert!(hidden > paused);
    assert!(
        application
            .execute(SessionCommand::Resume {}, BackendReadiness::Ready)
            .is_err()
    );
    assert!(revision(&mut cache, &application, &state, &platform) > hidden);
}

#[test]
fn flight_setup_keeps_progress_and_feedback_lines() {
    let mut session = GameSession::new();
    session.open_setup().unwrap();
    let mut platform = platform();
    platform.notification = "試験通知".to_owned();
    let view = game_ui_view(
        &GameUiState::default(),
        &context(&session, difficulty(), &platform),
    )
    .unwrap();
    assert!(matches!(
        &control(&view, "game-preparation-progress").content,
        GameUiControlContent::Status { value, .. } if value == "● 設定 ─ ○ 確認 ─ ○ 発進"
    ));
    assert!(matches!(
        &control(&view, "game-preparation-feedback").content,
        GameUiControlContent::Status { value, .. } if value == "試験通知"
    ));
}

#[test]
fn record_replacement_changes_structure_while_rejected_commands_retain_it() {
    let (fixture_aircraft, mut fixture_contact) = aircraft_fixture();

    use birdman_game_app::application::{ApplicationSession, BackendReadiness};
    let mut record = |nose_up| {
        let mut session = launched();
        for _ in 0..3 {
            advance_fixture(
                &mut session,
                &fixture_aircraft,
                &mut fixture_contact,
                TailFlightTickInput::new(
                    TailPilotIntent::try_new(nose_up, 0.0).unwrap(),
                    TailRateTarget::try_new(0.0, 0.0).unwrap(),
                    TailPilotPositionCommand::Hold,
                ),
            )
            .unwrap();
        }
        let record = session.playback_record().unwrap();
        birdman_game_core::FlightRecord::try_from_finalized_samples(
            record.header(),
            record.samples().to_vec(),
            record.finalization().unwrap(),
        )
        .unwrap()
    };
    let mut application = ApplicationSession::default();
    let mut cache = GameUiStructureCache::default();
    let state = GameUiState::default();
    let platform = platform();
    let first = record(0.0);
    let second = record(0.1);
    assert_eq!(first.header(), second.header());
    assert_ne!(first.samples(), second.samples());
    let archive_json = |record: &birdman_game_core::FlightRecord| {
        let (_, identity) = HybridSessionPreparation::try_new_for_weather(
            &fixture_aircraft,
            &birdman_game_app::SelectedController::bundled().unwrap(),
            ControlMode::Manual,
            3,
            42,
            WeatherClass::Calm,
        )
        .unwrap()
        .into_parts();
        let document = birdman_game_format::TailFlightRecordDocument::from_record(
            record,
            birdman_game_format::DifficultySettings::custom(
                birdman_game_format::InformationLevel::Full,
                birdman_game_format::AssistanceLevel::Manual,
                WeatherClass::Calm,
            ),
            identity,
        )
        .unwrap();
        String::from_utf8(document.encode_json().unwrap()).unwrap()
    };
    application
        .open_archived_record_json(&archive_json(&first))
        .unwrap();
    let original = revision(&mut cache, &application, &state, &platform);
    application
        .execute_record(RecordCommand::SeekAnalysis {
            time_seconds: 0.005,
        })
        .unwrap();
    application
        .execute_record(RecordCommand::SeekReplay {
            time_seconds: 0.005,
        })
        .unwrap();
    application
        .execute_record(RecordCommand::ToggleReplayPlaying {})
        .unwrap();
    application
        .execute_record(RecordCommand::SetReplayRate { code: 2 })
        .unwrap();
    application.advance_playback(0.001).unwrap();
    assert_eq!(
        revision(&mut cache, &application, &state, &platform),
        original
    );
    application
        .execute(SessionCommand::LeaveReplay {}, BackendReadiness::Ready)
        .unwrap();
    application
        .open_archived_record_json(&archive_json(&second))
        .unwrap();
    let replaced = revision(&mut cache, &application, &state, &platform);
    assert!(replaced > original);
    assert!(
        application
            .execute(SessionCommand::Retry {}, BackendReadiness::Ready)
            .is_err()
    );
    assert_eq!(
        revision(&mut cache, &application, &state, &platform),
        replaced
    );
    let mut player = finalized();
    player.enter_replay().unwrap();
    assert_ne!(
        GameUiStructureKey::new(&state, &context(&player, difficulty(), &platform)),
        GameUiStructureKey::new(
            &state,
            &context(application.core_session(), difficulty(), &platform)
        )
    );
    let mut title = GameSession::new();
    let title_key = GameUiStructureKey::new(&state, &context(&title, difficulty(), &platform));
    title.install_attract_record(record(0.0)).unwrap();
    title.enter_attract().unwrap();
    assert_ne!(
        GameUiStructureKey::new(&state, &context(&title, difficulty(), &platform)),
        title_key
    );
}

#[test]
fn web_setup_candidates_groups_order_and_primary_action_are_shared() {
    let mut session = GameSession::new();
    session.open_setup().unwrap();
    let platform = platform();
    let view = game_ui_view(
        &GameUiState::default(),
        &context(&session, difficulty(), &platform),
    )
    .unwrap();
    let controls = &view.panels[0].controls;
    for (group, count) in [
        ("preset", 4),
        ("information", 5),
        ("assistance", 3),
        ("weather", 5),
    ] {
        assert_eq!(controls.iter().filter(|control| matches!(&control.content, GameUiControlContent::Button { presentation: GameUiButtonPresentation::Choice { group: value, .. }, .. } if value == group)).count(), count);
    }
    let start = control(&view, "game-setup-start");
    assert_eq!(start.label, "飛行準備へ進む");
    assert!(matches!(
        start.content,
        GameUiControlContent::Button {
            presentation: GameUiButtonPresentation::Action {
                emphasis: GameUiEmphasis::Primary
            },
            ..
        }
    ));
    assert_eq!(start.section, "flight-actions");
    let actions_section = &view.panels[0].sections[0];
    assert_eq!(actions_section.id, "flight-actions");
    assert_eq!(actions_section.layout, GameUiSectionLayout::Row);
    assert_eq!(controls[0].id, "game-setup-start");
    assert_eq!(controls[1].id, "game-setup-back");
    for control in &controls[2..] {
        assert_ne!(control.section, "flight-actions");
    }
    for (index, control) in controls.iter().enumerate() {
        if matches!(
            control.content,
            GameUiControlContent::Button {
                presentation: GameUiButtonPresentation::Choice { .. },
                ..
            }
        ) {
            assert!(index > 0, "choice {} precedes the start action", control.id);
        }
    }
    for group in [
        "preset",
        "information",
        "assistance",
        "weather",
        "keyboard-pitch",
        "keyboard-ramp",
        "keyboard-curve",
        "keyboard-sensitivity",
        "keyboard-pilot-rate",
    ] {
        let section = view.panels[0]
            .sections
            .iter()
            .find(|section| section.id == group)
            .unwrap();
        assert!(!section.label.is_empty());
        assert_eq!(section.layout, GameUiSectionLayout::ChoiceGrid);
        let mut choices = controls
            .iter()
            .filter(|control| control.section == group)
            .peekable();
        assert!(choices.peek().is_some());
        for choice in choices {
            let GameUiControlContent::Button {
                action,
                presentation:
                    GameUiButtonPresentation::Choice {
                        selected,
                        description,
                        group_label,
                        ..
                    },
            } = &choice.content
            else {
                panic!("missing direct choice");
            };
            assert!(choice.enabled);
            assert_eq!(&section.label, group_label);
            assert_eq!(
                view.control_input_action(&GameUiControlInput::Activate {
                    control_id: choice.id.clone()
                })
                .unwrap(),
                Some(action.clone()),
            );
            assert!(
                update_game_ui(
                    &GameUiState::default(),
                    action.clone(),
                    &context(&session, difficulty(), &platform)
                )
                .is_ok()
            );
            assert!(description.chars().count() <= 30);
            assert!(*selected || description.is_empty());
        }
    }
    assert!(view.layout.scroll_y);
    assert!(view.layout.maximum_height_px <= platform.viewport.height);
}

#[test]
fn credits_are_reachable_from_title_and_pause_without_advancing_the_session() {
    let title = GameSession::new();
    let mut paused = launched();
    paused.pause(PauseReason::Manual).unwrap();
    let mut platform = platform();
    for mode in [
        GameUiPresentationMode::Screen,
        GameUiPresentationMode::Hmd,
        GameUiPresentationMode::PhoneVr,
    ] {
        platform.presentation_mode = mode;
        for session in [&title, &paused] {
            let before = session.snapshot();
            let context = context(session, difficulty(), &platform);
            let state = GameUiState::default();
            let open =
                update_game_ui(&state, GameUiAction::SetCredits { open: true }, &context).unwrap();
            assert!(open.effects.is_empty());
            let credits = game_ui_view(&open.state, &context).unwrap();
            assert_eq!(
                credits.back_action,
                Some(GameUiAction::SetCredits { open: false })
            );
            assert!(credits.hud.is_none());
            assert!(credits.layout.scroll_y);
            assert_eq!(credits.active_overlay, Some(GameUiOverlay::Credits));
            assert_ne!(
                credits.interaction_scope,
                game_ui_view(&state, &context).unwrap().interaction_scope
            );
            for id in ["osm", "jaxa", "copernicus", "jma", "font", "dependencies"] {
                assert!(matches!(
                    control(&credits, &format!("game-credits-{id}")).content,
                    GameUiControlContent::Status { .. }
                ));
            }
            let copernicus = &control(&credits, "game-credits-copernicus").content;
            assert!(
                matches!(copernicus, GameUiControlContent::Status { value, .. } if value.contains("produced using Copernicus WorldDEM-30") && value.contains("do not incur any liability") && value.contains("DLR e.V."))
            );
            let closed = update_game_ui(
                &open.state,
                GameUiAction::SetCredits { open: false },
                &context,
            )
            .unwrap();
            assert_eq!(closed.state, state);
            assert!(closed.effects.is_empty());
            assert_eq!(session.snapshot(), before);
            assert_ne!(
                game_ui_view(&closed.state, &context)
                    .unwrap()
                    .active_overlay,
                credits.active_overlay
            );
            assert!(
                control(
                    &game_ui_view(&closed.state, &context).unwrap(),
                    "game-credits-open"
                )
                .enabled
            );
        }
    }
}

#[test]
fn title_projects_saved_timestamps_without_rewriting_platform_metadata() {
    let session = GameSession::new();
    let mut platform = platform();
    platform.stored_records_available = true;
    platform.stored_records = GameUiStoredRecordPreview::from(vec![GameUiStoredRecord {
        id: 7,
        saved_at: "2026-01-01T00:20:45+09:00".to_owned(),
        personal_best: true,
    }]);
    let before = platform.clone();
    let view = game_ui_view(
        &GameUiState::default(),
        &context(&session, difficulty(), &platform),
    )
    .unwrap();
    let record = control(&view, "game-title-open-record-7");
    assert!(record.label.contains("2025/12/31 15:20 UTC"));
    assert!(record.enabled);
    assert!(matches!(
        record.content,
        GameUiControlContent::Button {
            action: GameUiAction::Platform {
                command: GameUiPlatformCommand::OpenStoredRecord { id: 7 }
            },
            ..
        }
    ));
    assert_eq!(platform, before);
}

#[test]
fn hmd_selection_and_menu_recenter_follow_adapter_capabilities() {
    let session = GameSession::new();
    let state = GameUiState::default();
    let mut platform = platform();
    let enter = GameUiAction::Platform {
        command: GameUiPlatformCommand::SetPresentation {
            mode: GameUiPresentationMode::Hmd,
        },
    };
    assert_eq!(
        update_game_ui(
            &state,
            enter.clone(),
            &context(&session, difficulty(), &platform)
        ),
        Err(GameUiError::ActionUnavailable)
    );
    platform.hmd_available = true;
    assert_eq!(
        update_game_ui(
            &state,
            enter.clone(),
            &context(&session, difficulty(), &platform)
        )
        .unwrap()
        .effects,
        vec![GameUiEffect::Platform {
            command: GameUiPlatformCommand::SetPresentation {
                mode: GameUiPresentationMode::Hmd
            }
        }]
    );
    platform.presentation_mode = GameUiPresentationMode::Hmd;
    let recenter = GameUiAction::Platform {
        command: GameUiPlatformCommand::RecenterMenu {},
    };
    assert_eq!(
        update_game_ui(
            &state,
            recenter.clone(),
            &context(&session, difficulty(), &platform)
        ),
        Err(GameUiError::ActionUnavailable)
    );
    platform.menu_recenter_available = true;
    assert_eq!(
        update_game_ui(
            &state,
            recenter,
            &context(&session, difficulty(), &platform)
        )
        .unwrap()
        .effects,
        vec![GameUiEffect::Platform {
            command: GameUiPlatformCommand::RecenterMenu {}
        }]
    );
}

#[test]
fn pure_update_admits_actual_visible_actions_and_emits_domain_effects() {
    let session = GameSession::new();
    let platform = platform();
    let state = GameUiState::default();
    let before = session.snapshot();
    let action = GameUiAction::Session {
        command: SessionCommand::OpenSetup {},
    };
    let result = update_game_ui(
        &state,
        action.clone(),
        &context(&session, difficulty(), &platform),
    )
    .unwrap();
    assert_eq!(
        result.effects,
        vec![GameUiEffect::Session {
            command: SessionCommand::OpenSetup {}
        }]
    );
    assert_eq!(session.snapshot(), before);
    assert_eq!(
        update_game_ui(
            &state,
            GameUiAction::ToggleTechnical {},
            &context(&session, difficulty(), &platform)
        ),
        Err(GameUiError::ActionUnavailable)
    );
    let mut pending = platform;
    pending.operation_pending = true;
    assert_eq!(
        update_game_ui(&state, action, &context(&session, difficulty(), &pending)),
        Err(GameUiError::ActionUnavailable)
    );
}

#[test]
fn custom_cues_and_native_selection_use_the_same_existing_settings_resolver() {
    let mut application =
        birdman_game_app::application::ApplicationSession::new(ControlMode::Manual, 3, 42);
    application
        .execute(SessionCommand::OpenSetup {}, BackendReadiness::Ready)
        .unwrap();
    application
        .execute(
            SessionCommand::SelectPreset {
                preset: DifficultyPreset::Expert,
            },
            BackendReadiness::Ready,
        )
        .unwrap();
    let selected = application.difficulty();
    assert_eq!(
        selected,
        DifficultySettings::preset(DifficultyPreset::Expert).unwrap()
    );
    application
        .execute(
            SessionCommand::SetCue {
                cue: HudCue::Wind,
                visible: true,
            },
            BackendReadiness::Ready,
        )
        .unwrap();
    let custom = application.difficulty();
    assert_eq!(custom.preset_label(), DifficultyPreset::Custom);
    assert_eq!(custom.information(), InformationLevel::Custom);
    assert!(custom.hud_profile().wind());
    assert_eq!(
        GameUiControlContent::Toggle {
            cue: HudCue::Wind,
            value: custom.hud_profile().wind(),
        }
        .activation_action(),
        Some(GameUiAction::Session {
            command: SessionCommand::SetCue {
                cue: HudCue::Wind,
                visible: false,
            },
        })
    );
    assert_eq!(
        application.execute(
            SessionCommand::SelectPreset {
                preset: DifficultyPreset::Custom
            },
            BackendReadiness::Ready,
        ),
        Err(ApplicationError::Configuration(
            birdman_game_format::ConfigurationError::CustomRequiresExplicitAxes
        ))
    );
    let platform = platform();
    let view = game_ui_view(
        &GameUiState::default(),
        &context(application.core_session(), custom, &platform),
    )
    .unwrap();
    assert_eq!(
        view.panels[0]
            .controls
            .iter()
            .filter(|control| matches!(control.content, GameUiControlContent::Toggle { .. }))
            .count(),
        6
    );
    let toggle = view.panels[0]
        .controls
        .iter()
        .find(|control| matches!(control.content, GameUiControlContent::Toggle { .. }))
        .unwrap();
    for input in [
        GameUiControlInput::Activate {
            control_id: toggle.id.clone(),
        },
        GameUiControlInput::ControlKeys {
            control_id: toggle.id.clone(),
            keys: vec![KeyboardKey::Enter, KeyboardKey::Space],
        },
    ] {
        assert_eq!(
            view.control_input_action(&input),
            Ok(toggle.content.activation_action())
        );
    }
    if let GameUiControlContent::Toggle { cue, value } = toggle.content {
        assert_eq!(
            view.control_input_action(&GameUiControlInput::SetToggle {
                control_id: toggle.id.clone(),
                value,
            }),
            Ok(Some(GameUiAction::Session {
                command: SessionCommand::SetCue {
                    cue,
                    visible: value,
                },
            }))
        );
    }
}

#[test]
fn briefing_technical_disclosure_is_ui_only_and_countdown_admission_is_domain_derived() {
    let mut session = GameSession::new();
    session.open_setup().unwrap();
    prepare_manual_flight(&mut session, difficulty().weather(), 3, 42).unwrap();
    let platform = platform();
    let state = GameUiState::default();
    assert_eq!(
        update_game_ui(
            &state,
            GameUiAction::Session {
                command: SessionCommand::StartCountdown {}
            },
            &context(&session, difficulty(), &platform)
        ),
        Err(GameUiError::ActionUnavailable)
    );
    session.mark_briefing_ready().unwrap();
    let before = session.snapshot();
    let update = update_game_ui(
        &state,
        GameUiAction::ToggleTechnical {},
        &context(&session, difficulty(), &platform),
    )
    .unwrap();
    assert!(update.state.technical_open);
    assert!(update.effects.is_empty());
    assert_eq!(session.snapshot(), before);
    let view = game_ui_view(&update.state, &context(&session, difficulty(), &platform)).unwrap();
    assert_eq!(
        control(&view, "game-briefing-start").label,
        "発進カウントダウンを開始"
    );
    assert!(control(&view, "game-briefing-start").enabled);
    assert!(
        matches!(&control(&view, "game-briefing-technical-content").content, GameUiControlContent::Status { value, .. } if value.contains("Seed: 0:42"))
    );
}

#[test]
fn processing_delay_description_and_resume_follow_the_authoritative_reason() {
    let mut session = launched();
    let before = session.flight_record().unwrap().samples().to_vec();
    session.pause(PauseReason::ProcessingDelay).unwrap();
    let platform = platform();
    let state = GameUiState::default();
    let blocked = game_ui_view(&state, &context(&session, difficulty(), &platform)).unwrap();
    let GameUiControlContent::Status {
        value: pause_description,
        ..
    } = &control(&blocked, "game-state").content
    else {
        panic!("missing pause description")
    };
    assert!(blocked.description.is_empty());
    assert!(pause_description.contains("処理に時間がかかった"));
    assert!(!pause_description.contains("ProcessingDelay"));
    assert!(!pause_description.contains("Resume"));
    let mut notified_platform = platform.clone();
    notified_platform.notification = "保存処理の案内".to_owned();
    let notified =
        game_ui_view(&state, &context(&session, difficulty(), &notified_platform)).unwrap();
    assert_eq!(&notified.description, pause_description);
    assert!(matches!(&control(&notified, "game-state").content,
        GameUiControlContent::Status { value, .. } if value == &notified_platform.notification));
    assert!(control(&blocked, "game-state").label.is_empty());
    assert!(!control(&blocked, "game-flight-resume").enabled);
    session
        .clear_pause_reason(PauseReason::ProcessingDelay)
        .unwrap();
    let recovered = game_ui_view(&state, &context(&session, difficulty(), &platform)).unwrap();
    assert!(control(&recovered, "game-flight-resume").enabled);
    assert!(matches!(
        session.snapshot().phase(),
        SessionPhase::FlightPaused { .. }
    ));
    assert_eq!(session.flight_record().unwrap().samples(), before);
}

#[test]
fn pause_conditions_and_overlay_states_share_admission_without_resuming_physics() {
    let mut session = launched();
    session.pause(PauseReason::DocumentHidden).unwrap();
    let platform = platform();
    let state = GameUiState::default();
    let view = game_ui_view(&state, &context(&session, difficulty(), &platform)).unwrap();
    assert!(!control(&view, "game-flight-resume").enabled);
    assert_eq!(view.back_action(), None);
    let update = update_game_ui(
        &state,
        GameUiAction::SetPauseOverlay {
            overlay: GameUiPauseOverlay::Settings,
        },
        &context(&session, difficulty(), &platform),
    )
    .unwrap();
    assert_eq!(update.state.pause_overlay, GameUiPauseOverlay::Settings);
    assert!(update.effects.is_empty());
    let settings =
        game_ui_view(&update.state, &context(&session, difficulty(), &platform)).unwrap();
    let back = settings.back_action().unwrap();
    assert_eq!(
        back,
        GameUiAction::SetPauseOverlay {
            overlay: GameUiPauseOverlay::Menu
        }
    );
    let returned = update_game_ui(
        &update.state,
        back,
        &context(&session, difficulty(), &platform),
    )
    .unwrap();
    assert_eq!(returned.state.pause_overlay, GameUiPauseOverlay::Menu);
    assert!(returned.effects.is_empty());
    assert!(matches!(
        session.snapshot().phase(),
        SessionPhase::FlightPaused { .. }
    ));

    let mut application =
        birdman_game_app::application::ApplicationSession::new(ControlMode::Manual, 100, 42);
    for command in [
        SessionCommand::OpenSetup {},
        SessionCommand::SelectWeather {
            weather: WeatherClass::Calm,
        },
        SessionCommand::Prepare {},
        SessionCommand::StartCountdown {},
    ] {
        application
            .execute(command, BackendReadiness::Ready)
            .unwrap();
    }
    let token = application.core_session().countdown_token().unwrap();
    application.observe_countdown(token, 3.0, true).unwrap();
    application.advance_flight_frame(1000.0, &[], true).unwrap();
    let failure = application
        .advance_flight_frame(999.0, &[], true)
        .unwrap_err();
    assert_eq!(application.flight_failure(), Some(failure));
    let mut platform = platform.clone();
    platform.notification = "保存処理の案内".to_owned();
    for mode in [
        GameUiPresentationMode::Screen,
        GameUiPresentationMode::PhoneVr,
        GameUiPresentationMode::Hmd,
    ] {
        platform.presentation_mode = mode;
        let mut observed = context(
            application.core_session(),
            application.difficulty(),
            &platform,
        );
        observed.resume_available = application.can_resume();
        let before = GameUiStructureKey::new(&state, &observed);
        observed.flight_failure = application.flight_failure();
        assert_ne!(GameUiStructureKey::new(&state, &observed), before);
        let view = game_ui_view(&state, &observed).unwrap();
        assert!(!control(&view, "game-flight-resume").enabled);
        assert!(view.description.is_empty());
        assert!(matches!(&control(&view, "game-flight-recovery").content,
            GameUiControlContent::Status { value, .. } if value.contains(&control(&view, "game-paused-abort").label)));
        assert!(
            matches!(&control(&view, "game-flight-failure-cause").content,
            GameUiControlContent::Status { value, .. } if !value.is_empty())
        );
        assert!(matches!(&control(&view, "game-state").content,
            GameUiControlContent::Status { value, .. } if value == &platform.notification));
    }
    assert!(matches!(
        application.execute(SessionCommand::Resume {}, BackendReadiness::Ready),
        Err(ApplicationError::Flight(error)) if error == failure
    ));
    for id in ["game-paused-abort", "game-result-retry"] {
        let mut observed = context(
            application.core_session(),
            application.difficulty(),
            &platform,
        );
        observed.resume_available = application.can_resume();
        observed.flight_failure = application.flight_failure();
        let view = game_ui_view(&state, &observed).unwrap();
        if id == "game-result-retry" {
            assert!(control(&view, "game-result-setup").enabled);
        }
        let Some(GameUiAction::Session { command }) = view
            .control_input_action(&GameUiControlInput::Activate {
                control_id: id.to_owned(),
            })
            .unwrap()
        else {
            panic!("missing published recovery action")
        };
        application
            .execute(command, BackendReadiness::Ready)
            .unwrap();
    }
    assert_eq!(application.flight_failure(), None);
}

#[test]
fn full_chart_projection_matches_record_queries_and_preserves_the_finalized_record() {
    let session = finalized();
    let platform = platform();
    let mut state = GameUiState {
        result_tab: GameUiResultTab::Analysis,
        ..GameUiState::default()
    };
    let before = session.flight_record().unwrap().samples().to_vec();
    for chart in [
        GameUiAnalysisChart::Map,
        GameUiAnalysisChart::Altitude,
        GameUiAnalysisChart::Speed,
    ] {
        state.analysis_chart = chart;
        state.analysis_time_seconds = 0.015;
        let view = game_ui_view(&state, &context(&session, difficulty(), &platform)).unwrap();
        let GameUiControlContent::Chart { plot, .. } =
            &control(&view, "game-analysis-plot").content
        else {
            panic!("expected shared plot");
        };
        assert!(plot.x_maximum > plot.x_minimum && plot.y_maximum > plot.y_minimum);
        let queried = session
            .flight_record()
            .unwrap()
            .sample_at_seconds(0.015)
            .unwrap();
        let [_, top, _, bottom] = plot.presentation.plot;
        let expected_y = |value| {
            bottom - (value - plot.y_minimum) / (plot.y_maximum - plot.y_minimum) * (bottom - top)
        };
        if chart == GameUiAnalysisChart::Map {
            assert!(plot.equal_axis_scale);
            assert!(plot.markers.iter().any(|marker| {
                marker.label
                    == game_ui_result_reason_label(
                        session
                            .flight_record()
                            .unwrap()
                            .finalization()
                            .unwrap()
                            .reason,
                    )
            }));
            assert_eq!(plot.vectors[0].label, "選択地点の水平風: 0.0 m/s");
            assert_eq!(
                plot.cursor_points[0].point.y,
                expected_y(queried.telemetry.composite_cg_position_ned_m.components()[0])
            );
        }
        if chart == GameUiAnalysisChart::Altitude {
            assert!(!plot.equal_axis_scale);
            assert_eq!(
                plot.cursor_points[0].point.y,
                expected_y(queried.telemetry.altitude_m)
            );
            assert_eq!(plot.reference_lines[0].position_y_px, expected_y(0.0));
        }
        if chart == GameUiAnalysisChart::Speed {
            assert_eq!(plot.series.len(), 2);
            assert_eq!(
                plot.cursor_points[0].point.y,
                expected_y(queried.telemetry.airspeed_mps)
            );
            assert_eq!(
                plot.cursor_points[1].point.y,
                expected_y(queried.telemetry.groundspeed_mps)
            );
        }
        for (cursor, series) in plot.cursor_points.iter().zip(&plot.series) {
            assert_eq!(cursor.color, series.color);
        }
        assert_eq!(plot.series[0].points.len(), before.len());
    }
    assert_eq!(session.flight_record().unwrap().samples(), before);
}

#[test]
fn shared_chart_layout_preserves_the_web_pixel_policy_and_observed_extent() {
    let session = finalized();
    let before = session.flight_record().unwrap().samples().to_vec();
    let mut platform = platform();
    for (width, height) in [
        (1144.0, 190.0),
        (298.0, 160.0),
        (1144.0, 160.0),
        (140.0, 100.0),
    ] {
        platform.chart_extent = Some(GameUiChartExtent { width, height });
        for kind in [
            GameUiAnalysisChart::Map,
            GameUiAnalysisChart::Altitude,
            GameUiAnalysisChart::Speed,
        ] {
            let state = GameUiState {
                result_tab: GameUiResultTab::Analysis,
                analysis_chart: kind,
                ..GameUiState::default()
            };
            let view = game_ui_view(&state, &context(&session, difficulty(), &platform)).unwrap();
            let GameUiControlContent::Chart { plot, .. } =
                &control(&view, "game-analysis-plot").content
            else {
                panic!("expected chart");
            };
            let presentation = &plot.presentation;
            let [left, top, right, bottom] = presentation.plot;
            assert_eq!(presentation.viewport, GameUiChartExtent { width, height });
            assert_eq!(presentation.tick_font_size, 14.0);
            assert_eq!(presentation.axis_font_size, 16.0);
            assert!(presentation.scroll_overflow);
            assert!(left > 0.0 && top > 0.0 && right < width && bottom < height);
            if kind == GameUiAnalysisChart::Map {
                assert_eq!(right - left, bottom - top);
                let guides = presentation.map_guides.as_ref().unwrap();
                assert!(
                    guides.scale_distance_m > 0.0
                        && guides.scale_distance_m <= plot.x_maximum - plot.x_minimum
                );
                assert_eq!(guides.north_label.label, "N");
                for segment in guides.scale_segments.iter().chain(&guides.north_segments) {
                    for point in segment {
                        assert!(
                            point.x >= 0.0 && point.x <= width && point.y >= 0.0 && point.y < top
                        );
                    }
                }
            } else {
                assert_eq!(presentation.plot, [64.0, 26.0, width - 20.0, height - 48.0]);
                assert!(presentation.map_guides.is_none());
                let rect = [100.0, 200.0, width, height];
                let midpoint = [100.0 + (left + right) / 2.0, 200.0 + (top + bottom) / 2.0];
                assert_eq!(
                    plot.pointer_time(midpoint, rect, true),
                    Some((plot.x_minimum + plot.x_maximum) / 2.0)
                );
                assert_eq!(plot.pointer_time([100.0, midpoint[1]], rect, true), None);
                assert_eq!(
                    plot.pointer_time([0.0, midpoint[1]], rect, false),
                    Some(plot.x_minimum)
                );
                assert_eq!(
                    plot.pointer_time([f64::NAN, midpoint[1]], rect, false),
                    None
                );
            }
            assert!((2..=5).contains(&presentation.x_ticks.len()));
            assert!((2..=5).contains(&presentation.y_ticks.len()));
            assert_eq!(presentation.x_ticks.first().unwrap().value, plot.x_minimum);
            assert_eq!(presentation.x_ticks.last().unwrap().value, plot.x_maximum);
            assert_eq!(presentation.y_ticks.first().unwrap().value, plot.y_minimum);
            assert_eq!(presentation.y_ticks.last().unwrap().value, plot.y_maximum);
            assert_eq!(presentation.grid_lines.len(), 3);
            assert_eq!(presentation.x_axis.position.y, height - 8.0);
            assert_eq!(presentation.y_axis.position.x, (left - 48.0).max(16.0));
            assert_eq!(presentation.y_axis.rotation_degrees, -90.0);
            assert_eq!(presentation.marker_labels.len(), plot.markers.len());
            assert_eq!(
                presentation.time_marker_labels.len(),
                plot.time_markers.len()
            );
            assert_eq!(
                presentation.reference_labels.len(),
                plot.reference_lines.len()
            );
            for label in presentation
                .marker_labels
                .iter()
                .chain(&presentation.time_marker_labels)
            {
                assert!(
                    label.position.x >= 4.0
                        && label.position.y >= 16.0
                        && label.position.y <= height - 4.0
                );
            }
            let colors: Vec<_> = plot
                .series
                .iter()
                .map(|series| series.color.as_str())
                .chain(plot.markers.iter().map(|marker| marker.color.as_str()))
                .chain(
                    plot.vectors
                        .iter()
                        .filter(|vector| !vector.label.is_empty())
                        .map(|vector| vector.color.as_str()),
                )
                .collect();
            assert_eq!(
                presentation
                    .legend
                    .iter()
                    .map(|entry| entry.color.as_str())
                    .collect::<Vec<_>>(),
                colors
            );
            assert!(
                presentation
                    .legend
                    .iter()
                    .all(|entry| !entry.label.is_empty())
            );
        }
    }
    assert_eq!(session.flight_record().unwrap().samples(), before);
}

#[test]
fn shared_chart_extent_rejects_invalid_measurements_and_has_one_initial_fallback() {
    let session = finalized();
    let state = GameUiState {
        result_tab: GameUiResultTab::Analysis,
        ..GameUiState::default()
    };
    let mut platform = platform();
    let view = game_ui_view(&state, &context(&session, difficulty(), &platform)).unwrap();
    let GameUiControlContent::Chart { plot, .. } = &control(&view, "game-analysis-plot").content
    else {
        panic!("expected chart");
    };
    assert_eq!(
        plot.presentation.viewport,
        GameUiChartExtent {
            width: 1000.0,
            height: 520.0
        }
    );
    for (width, height) in [
        (f64::NAN, 160.0),
        (298.0, f64::INFINITY),
        (139.0, 160.0),
        (298.0, 99.0),
    ] {
        platform.chart_extent = Some(GameUiChartExtent { width, height });
        assert_eq!(
            game_ui_view(&state, &context(&session, difficulty(), &platform)),
            Err(GameUiError::InvalidViewport)
        );
    }
}

#[test]
fn analysis_sections_preserve_order_and_typed_values_across_targets() {
    let mut session = finalized();
    for replay in [false, true] {
        if replay {
            session.enter_replay().unwrap();
        }
        let snapshot = session.snapshot();
        let state = GameUiState {
            result_tab: GameUiResultTab::Analysis,
            replay_view: GameUiReplayView::Analysis,
            ..GameUiState::default()
        };
        for (width, height) in [(1280.0, 720.0), (1920.0, 1080.0)] {
            let mut platform = platform();
            platform.viewport.width = width;
            platform.viewport.height = height;
            let screen = game_ui_view(&state, &context(&session, difficulty(), &platform)).unwrap();
            let panel = &screen.panels[0];
            for (id, expected) in [
                ("analysis-tabs", GameUiSectionLayout::Row),
                ("analysis-chart", GameUiSectionLayout::Column),
                ("analysis-cursor", GameUiSectionLayout::Column),
            ] {
                assert_eq!(
                    panel
                        .sections
                        .iter()
                        .find(|section| section.id == id)
                        .unwrap()
                        .layout,
                    expected
                );
            }
            let seek = if replay {
                "game-replay-cursor"
            } else {
                "game-analysis-cursor"
            };
            let ids = panel
                .controls
                .iter()
                .map(|control| control.id.as_str())
                .collect::<Vec<_>>();
            for (first, second) in [
                ("game-analysis-speed", "game-analysis-plot"),
                ("game-analysis-plot", seek),
                (seek, "game-analysis-cursor-values"),
            ] {
                assert!(
                    ids.iter().position(|id| *id == first).unwrap()
                        < ids.iter().position(|id| *id == second).unwrap()
                );
            }
            assert!(matches!(
                control(&screen, "game-analysis-cursor-values").content,
                GameUiControlContent::Fields {
                    source: GameUiReadoutSource::AnalysisCursor,
                    ..
                }
            ));
            for mode in [GameUiPresentationMode::PhoneVr, GameUiPresentationMode::Hmd] {
                platform.presentation_mode = mode;
                let spatial =
                    game_ui_view(&state, &context(&session, difficulty(), &platform)).unwrap();
                assert_eq!(spatial.panels, screen.panels);
                assert!(spatial.hud.is_none());
                if !replay && width == 1280.0 && mode == GameUiPresentationMode::PhoneVr {
                    use crate::xr::*;
                    let mut numeric = spatial.clone();
                    let frame = game_ui_frame(
                        &state,
                        &context(&session, difficulty(), &platform),
                        &numeric,
                        numeric.view_revision,
                    )
                    .unwrap();
                    numeric.panels[0].controls.retain(|control| {
                        matches!(control.content, GameUiControlContent::Fields { .. })
                    });
                    let input = MenuPreparationInput {
                        progress: 0.0,
                        generation: 0,
                        view_revision: numeric.view_revision,
                        panel_id: &numeric.panels[0].id,
                        viewer: &crate::xr::tests::viewer(XrDepthRange::NegativeOneToOne),
                        font: &MenuFont {
                            family: "sans-serif".into(),
                            weight: 400,
                            style: MenuFontStyle::Normal,
                            generation: 0,
                        },
                        locale: "ja",
                        font_scale: 1.0,
                    };
                    let measure = |request: &MenuTextRequest, _: MenuSize, value: &str| {
                        let width = value.chars().count() as f64 * request.font_meters * 0.6;
                        Ok(MenuGlyphMetrics {
                            advance: width,
                            left: 0.0,
                            right: width,
                            ascent: if value.is_empty() {
                                0.0
                            } else {
                                request.font_meters * 0.8
                            },
                            descent: if value.is_empty() {
                                0.0
                            } else {
                                request.font_meters * 0.2
                            },
                        })
                    };
                    let result = prepare_game_ui_menu(
                        &numeric,
                        &frame,
                        input,
                        &mut SurfaceFontCache::default(),
                        measure,
                    );
                    let MenuLayoutReply::Ready { projection } = result else {
                        panic!("numeric cards failed: {result:?}")
                    };
                    let rectangles = projection
                        .content
                        .items
                        .iter()
                        .filter_map(|item| match item {
                            SurfacePaintItem::Rectangle { bounds, .. } => Some(bounds),
                            _ => None,
                        })
                        .collect::<Vec<_>>();
                    assert_eq!(rectangles.len(), 10);
                    assert_eq!(rectangles[1].y, rectangles[2].y);
                    assert!(rectangles[4].y > rectangles[1].y);
                    let fields = &frame.fields[0].fields;
                    for field in fields {
                        assert!(projection.content.items.iter().any(|item| matches!(item, SurfacePaintItem::Text { value, font, .. } if value == &field.value && font.family == "monospace")));
                        assert!(projection.content.items.iter().any(|item| matches!(item, SurfacePaintItem::Text { value, .. } if value == &field.label)));
                    }
                    let mut chart_view = spatial.clone();
                    chart_view.panels[0].controls.retain(|control| {
                        matches!(control.content, GameUiControlContent::Chart { .. })
                    });
                    let mut cursor_frame = game_ui_frame(
                        &GameUiState {
                            analysis_time_seconds: 0.015,
                            ..state.clone()
                        },
                        &context(&session, difficulty(), &platform),
                        &chart_view,
                        chart_view.view_revision,
                    )
                    .unwrap();
                    let mut expected_view = chart_view.clone();
                    let cursor = cursor_frame.chart_cursor.as_ref().unwrap();
                    let GameUiControlContent::Chart { plot, .. } =
                        &mut expected_view.panels[0].controls[0].content
                    else {
                        panic!("chart missing")
                    };
                    plot.cursor_x = cursor.cursor_x;
                    plot.cursor_points = cursor.cursor_points.clone();
                    if let Some(vector) = &cursor.selected_wind_vector
                        && let Some(first) = plot.vectors.first_mut()
                    {
                        *first = vector.clone();
                    }
                    let actual = prepare_game_ui_menu(
                        &chart_view,
                        &cursor_frame,
                        input,
                        &mut SurfaceFontCache::default(),
                        measure,
                    );
                    cursor_frame.chart_cursor = None;
                    let expected = prepare_game_ui_menu(
                        &expected_view,
                        &cursor_frame,
                        input,
                        &mut SurfaceFontCache::default(),
                        measure,
                    );
                    let (
                        MenuLayoutReply::Ready { projection: actual },
                        MenuLayoutReply::Ready {
                            projection: expected,
                        },
                    ) = (actual, expected)
                    else {
                        panic!("chart paint failed")
                    };
                    assert_eq!(actual, expected);
                }
            }
            assert_eq!(session.snapshot(), snapshot);
        }
    }
}

#[test]
fn analysis_cursor_is_observational_and_rejects_nonfinite_or_out_of_record_times() {
    let mut session = finalized();
    let platform = platform();
    let state = GameUiState {
        result_tab: GameUiResultTab::Analysis,
        ..GameUiState::default()
    };
    let before = session.snapshot();
    let update = update_game_ui(
        &state,
        GameUiAction::SeekAnalysis { time_seconds: 0.02 },
        &context(&session, difficulty(), &platform),
    )
    .unwrap();
    assert_eq!(update.state.analysis_time_seconds, 0.02);
    assert_eq!(session.snapshot(), before);
    for time in [f64::NAN, f64::INFINITY, -0.001, 1.0] {
        assert_eq!(
            update_game_ui(
                &state,
                GameUiAction::SeekAnalysis { time_seconds: time },
                &context(&session, difficulty(), &platform)
            ),
            Err(GameUiError::InvalidTime)
        );
    }
    let original = session.playback_record().unwrap();
    let mut samples = original.samples()[..2].to_vec();
    samples[1].tick_index = 0;
    samples[1].fraction = 0.5;
    let short = birdman_game_core::FlightRecord::try_from_finalized_samples(
        original.header(),
        samples,
        birdman_game_core::FlightRecordFinalization {
            terminal_tick: 0,
            terminal_fraction: 0.5,
            ..original.finalization().unwrap()
        },
    )
    .unwrap();
    let mut short_context = context(&session, difficulty(), &platform);
    short_context.record = Some(&short);
    for analysis_chart in [GameUiAnalysisChart::Altitude, GameUiAnalysisChart::Speed] {
        let state = GameUiState {
            analysis_chart,
            ..state.clone()
        };
        let view = game_ui_view(&state, &short_context).unwrap();
        let GameUiControlContent::Chart { plot, .. } =
            &control(&view, "game-analysis-plot").content
        else {
            panic!("chart missing")
        };
        let ticks = &plot.presentation.x_ticks;
        assert_eq!(ticks.first().unwrap().value, 0.0);
        assert_eq!(ticks.first().unwrap().text.label, "0");
        assert_eq!(
            ticks.last().unwrap().value,
            short.duration_seconds().unwrap()
        );
        assert_eq!(ticks.last().unwrap().text.label, "0.005");
        assert!(
            ticks
                .windows(2)
                .all(|pair| pair[0].text.label != pair[1].text.label)
        );
        let [_, top, right, bottom] = plot.presentation.plot;
        let time = plot
            .pointer_time(
                [right, (top + bottom) / 2.0],
                [
                    0.0,
                    0.0,
                    plot.presentation.viewport.width,
                    plot.presentation.viewport.height,
                ],
                true,
            )
            .unwrap();
        assert_eq!(time, short.duration_seconds().unwrap());
        let action = view
            .control_input_action(&GameUiControlInput::SetRange {
                control_id: "game-analysis-cursor".into(),
                value: time,
            })
            .unwrap()
            .unwrap();
        update_game_ui(&state, action, &short_context).unwrap();
    }
    let duration = session
        .playback_record()
        .unwrap()
        .duration_seconds()
        .unwrap();
    for replay_view in [
        None,
        Some(GameUiReplayView::Analysis),
        Some(GameUiReplayView::Telemetry),
    ] {
        if replay_view.is_some() && session.playback_clock().is_none() {
            session.enter_replay().unwrap();
        }
        let state = GameUiState {
            replay_view: replay_view.unwrap_or(GameUiReplayView::Cinematic),
            ..state.clone()
        };
        let context = context(&session, difficulty(), &platform);
        let view = game_ui_view(&state, &context).unwrap();
        let prefix = if replay_view == Some(GameUiReplayView::Telemetry) {
            "game-replay"
        } else {
            "game-analysis"
        };
        for (suffix, time_seconds) in [("first", 0.0), ("last", duration)] {
            let action = view
                .control_input_action(&GameUiControlInput::Activate {
                    control_id: format!("{prefix}-{suffix}"),
                })
                .unwrap()
                .unwrap();
            assert_eq!(
                action,
                if replay_view.is_some() {
                    GameUiAction::SeekReplay { time_seconds }
                } else {
                    GameUiAction::SeekAnalysis { time_seconds }
                }
            );
            update_game_ui(&state, action, &context).unwrap();
        }
    }
    let mut zero = launched();
    zero.abort_flight().unwrap();
    for replay in [false, true] {
        if replay {
            zero.enter_replay().unwrap();
        }
        let state = GameUiState {
            replay_view: GameUiReplayView::Analysis,
            analysis_chart: GameUiAnalysisChart::Altitude,
            ..state.clone()
        };
        let view = game_ui_view(&state, &context(&zero, difficulty(), &platform)).unwrap();
        let cursor = control(
            &view,
            if replay {
                "game-replay-cursor"
            } else {
                "game-analysis-cursor"
            },
        );
        assert!(!cursor.enabled);
        let GameUiControlContent::Chart { plot, .. } =
            &control(&view, "game-analysis-plot").content
        else {
            panic!("chart missing")
        };
        assert!(plot.x_maximum > plot.x_minimum);
        assert_eq!(
            plot.pointer_time([0.0, 0.0], [0.0, 0.0, 100.0, 100.0], false),
            None
        );
        assert!(matches!(
            cursor.content,
            GameUiControlContent::Range { maximum: 0.0, .. }
        ));
        for id in ["game-analysis-first", "game-analysis-last"] {
            assert!(!control(&view, id).enabled);
        }
        assert!(
            matches!(&control(&view, "game-analysis-cursor-values").content,
            GameUiControlContent::Fields { fields, .. } if fields.len() == 9)
        );
    }
}

#[test]
fn same_responsive_view_owns_compact_columns_and_scroll_limits_for_both_adapters() {
    let mut session = GameSession::new();
    session.open_setup().unwrap();
    let mut platform = platform();
    platform.viewport.width = 320.0;
    platform.viewport.height = 280.0;
    let view = game_ui_view(
        &GameUiState::default(),
        &context(&session, difficulty(), &platform),
    )
    .unwrap();
    assert!(view.layout.compact && view.layout.scroll_y && view.layout.clip_x);
    assert_eq!(view.layout.choice_columns, 1);
    assert_eq!(view.layout.width_px, 300.8);
    for value in [0.0, f64::NAN, f64::INFINITY, -1.0] {
        platform.viewport.width = value;
        assert_eq!(
            game_ui_view(
                &GameUiState::default(),
                &context(&session, difficulty(), &platform)
            ),
            Err(GameUiError::InvalidViewport)
        );
    }
}

#[test]
fn replay_camera_order_and_clock_effects_are_shared_ui_state_only() {
    let mut session = finalized();
    let record = session.flight_record().unwrap();
    let retained = (
        record.header(),
        record.samples().to_vec(),
        record.finalization(),
    );
    session.enter_replay().unwrap();
    let mut platform = platform();
    let mut state = GameUiState::default();
    let before = session.playback_clock();
    for expected in [
        GameUiReplayCamera::Pilot,
        GameUiReplayCamera::Chase,
        GameUiReplayCamera::Orbit,
        GameUiReplayCamera::Platform,
        GameUiReplayCamera::Shore,
        GameUiReplayCamera::Overhead,
        GameUiReplayCamera::Side,
        GameUiReplayCamera::Front,
        GameUiReplayCamera::Telephoto,
        GameUiReplayCamera::Auto,
    ] {
        let update = update_game_ui(
            &state,
            GameUiAction::CycleReplayCamera {},
            &context(&session, difficulty(), &platform),
        )
        .unwrap();
        assert_eq!(update.state.replay_camera, expected);
        assert!(update.effects.is_empty());
        assert_eq!(
            game_ui_view(&update.state, &context(&session, difficulty(), &platform))
                .unwrap()
                .selections
                .replay_camera,
            expected
        );
        assert_eq!(session.playback_clock(), before);
        state = update.state;
    }
    let update = update_game_ui(
        &state,
        GameUiAction::ToggleReplayPlaying {},
        &context(&session, difficulty(), &platform),
    )
    .unwrap();
    assert_eq!(
        update.effects,
        vec![GameUiEffect::Record {
            action: RecordCommand::ToggleReplayPlaying {}
        }]
    );
    platform.replay_available = false;
    let context = context(&session, difficulty(), &platform);
    let view = game_ui_view(&state, &context).unwrap();
    assert!(!control(&view, "game-replay-camera").enabled);
    assert_eq!(
        update_game_ui(&state, GameUiAction::CycleReplayCamera {}, &context),
        Err(GameUiError::ActionUnavailable)
    );
    session.leave_replay().unwrap();
    let record = session.flight_record().unwrap();
    assert_eq!(
        (record.header(), record.samples(), record.finalization()),
        (retained.0, retained.1.as_slice(), retained.2)
    );
    session.retry().unwrap();
    let record = session.flight_record().unwrap();
    assert!(record.samples().is_empty());
    assert!(record.finalization().is_none());
}

#[test]
fn structured_boundary_rejects_unknown_fields_and_exclusive_variant_payloads() {
    assert!(
        serde_json::from_str::<GameUiAction>(r#"{"kind":"toggle_technical","extra":true}"#)
            .is_err()
    );
    assert!(
        serde_json::from_str::<SessionCommand>(r#"{"kind":"open_setup","extra":true}"#).is_err()
    );
    assert!(
        serde_json::from_str::<GameUiPlatformCommand>(r#"{"kind":"recenter_menu","extra":true}"#)
            .is_err()
    );
    assert_eq!(
        serde_json::from_str::<GameUiAction>(r#"{"kind":"toggle_technical"}"#).unwrap(),
        GameUiAction::ToggleTechnical {}
    );
    assert!(serde_json::from_str::<GameUiAction>(r#"{"kind":"session","command":{"kind":"select_weather","weather":"typical","information":"full"}}"#).is_err());
    let session = GameSession::new();
    let platform = platform();
    let view = game_ui_view(
        &GameUiState::default(),
        &context(&session, difficulty(), &platform),
    )
    .unwrap();
    let encoded = serde_json::to_string(&view).unwrap();
    assert!(
        serde_json::from_str::<serde_json::Value>(&encoded)
            .unwrap()
            .get("selections")
            .is_none()
    );
    assert_eq!(serde_json::from_str::<GameUiView>(&encoded).unwrap(), view);
}

#[test]
fn retained_preflight_and_initial_flight_frames_do_not_query_record_duration() {
    for phase_code in [2, 4, 5] {
        let mut session = GameSession::new();
        session.open_setup().unwrap();
        prepare_manual_flight(&mut session, difficulty().weather(), 3, 42).unwrap();
        if phase_code >= 4 {
            session.mark_briefing_ready().unwrap();
            session.start_countdown(1).unwrap();
        }
        if phase_code == 5 {
            session
                .observe_countdown(session.countdown_token().unwrap(), 1.0, true)
                .unwrap();
        }
        let platform = platform();
        let state = GameUiState::default();
        let retained = game_ui_view(&state, &context(&session, difficulty(), &platform)).unwrap();
        let sample_count = session.playback_record().unwrap().samples().len();
        let frame = game_ui_frame(
            &state,
            &context(&session, difficulty(), &platform),
            &retained,
            retained.view_revision,
        )
        .unwrap();
        assert_eq!(frame.hud, retained.hud);
        assert_eq!(
            session.playback_record().unwrap().samples().len(),
            sample_count
        );
        assert!(frame.ranges.is_empty());
        assert!(frame.chart_cursor.is_none());
        if phase_code == 4 {
            assert_eq!(frame.countdown.as_ref().unwrap().digits, "1");
        } else {
            assert!(frame.countdown.is_none());
        }
    }
}

#[test]
fn unknown_archived_environment_remains_explicit_in_full_and_lightweight_readouts() {
    let original = finalized();
    let record = original.playback_record().unwrap();
    let mut header = record.header();
    header.scenario.environment_version = 99;
    header.scenario.scenario_id = 999;
    let archive = birdman_game_core::FlightRecord::try_from_finalized_samples(
        header,
        record.samples().to_vec(),
        record.finalization().unwrap(),
    )
    .unwrap();
    let mut session = GameSession::new();
    session.open_archived_replay(archive).unwrap();
    let platform = platform();
    let state = GameUiState {
        replay_view: GameUiReplayView::Analysis,
        ..GameUiState::default()
    };
    let retained = game_ui_view(&state, &context(&session, difficulty(), &platform)).unwrap();
    session.seek_playback(0.015).unwrap();
    let frame = game_ui_frame(
        &state,
        &context(&session, difficulty(), &platform),
        &retained,
        retained.view_revision,
    )
    .unwrap();
    let fresh = game_ui_view(&state, &context(&session, difficulty(), &platform)).unwrap();
    for view in [&retained, &fresh] {
        let GameUiControlContent::Fields { fields, .. } =
            &control(view, "game-analysis-cursor-values").content
        else {
            panic!("missing archived wind readout")
        };
        assert!(
            matches!(&control(view, "game-analysis-wind-availability").content, GameUiControlContent::Status { value, .. } if value.contains("周辺の風場データを取得できない"))
        );
        assert!(
            fields
                .iter()
                .filter(|field| field.id.starts_with("wind-"))
                .all(|field| field.value == "0.0" && field.unit == "m/s")
        );
    }
    let GameUiControlContent::Fields { fields, .. } =
        &control(&fresh, "game-analysis-cursor-values").content
    else {
        panic!("missing current archived wind readout")
    };
    assert_eq!(
        &frame
            .fields
            .iter()
            .find(|readout| readout.id == "game-analysis-cursor-values")
            .unwrap()
            .fields,
        fields
    );
    assert_eq!(session.playback_record().unwrap().header(), header);
}

#[test]
fn lightweight_frame_matches_fresh_full_view_without_record_series() {
    let session = finalized();
    let mut platform = platform();
    platform.viewport.root_font_size = 24.0;
    let mut state = GameUiState {
        result_tab: GameUiResultTab::Analysis,
        ..GameUiState::default()
    };
    for chart in [
        GameUiAnalysisChart::Map,
        GameUiAnalysisChart::Altitude,
        GameUiAnalysisChart::Speed,
    ] {
        state.analysis_chart = chart;
        state.analysis_time_seconds = 0.0;
        let mut retained =
            game_ui_view(&state, &context(&session, difficulty(), &platform)).unwrap();
        retained.view_revision = 7;
        state.analysis_time_seconds = 0.015;
        let frame = game_ui_frame(
            &state,
            &context(&session, difficulty(), &platform),
            &retained,
            retained.view_revision,
        )
        .unwrap();
        let full = game_ui_view(&state, &context(&session, difficulty(), &platform)).unwrap();
        let GameUiControlContent::Chart { plot, .. } =
            &control(&full, "game-analysis-plot").content
        else {
            panic!("missing plot")
        };
        let cursor = frame.chart_cursor.as_ref().unwrap();
        assert_eq!(plot.presentation.tick_font_size, 21.0);
        assert_eq!(plot.presentation.axis_font_size, 24.0);
        if chart == GameUiAnalysisChart::Map {
            assert_eq!(
                plot.presentation
                    .map_guides
                    .as_ref()
                    .unwrap()
                    .scale_segments[0][0]
                    .y,
                63.0
            );
        } else {
            assert_eq!(plot.presentation.plot[0], 96.0);
            assert_eq!(plot.presentation.plot[1], 39.0);
        }
        assert_eq!(frame.view_revision, 7);
        assert_eq!(cursor.cursor_x, plot.cursor_x);
        assert_eq!(cursor.cursor_points, plot.cursor_points);
        for (cursor, series) in cursor.cursor_points.iter().zip(&plot.series) {
            assert_eq!(cursor.color, series.color);
        }
        assert_eq!(
            cursor.selected_wind_vector.as_ref(),
            if chart == GameUiAnalysisChart::Map {
                plot.vectors.first()
            } else {
                None
            }
        );
        assert_eq!(frame.hud, full.hud);
        let GameUiControlContent::Fields { fields, .. } =
            &control(&full, "game-analysis-cursor-values").content
        else {
            panic!("missing readout")
        };
        assert_eq!(
            &frame
                .fields
                .iter()
                .find(|readout| readout.id == "game-analysis-cursor-values")
                .unwrap()
                .fields,
            fields
        );
        if chart == GameUiAnalysisChart::Map {
            let GameUiControlContent::Chart { plot: original, .. } =
                &control(&retained, "game-analysis-plot").content
            else {
                panic!("missing retained plot");
            };
            assert_eq!(original.presentation.legend, plot.presentation.legend);
            assert!(
                !plot
                    .presentation
                    .legend
                    .iter()
                    .any(|entry| entry.label.contains(" m/(m/s)"))
            );
            let selected = cursor.selected_wind_vector.as_ref().unwrap();
            assert_eq!(
                plot.presentation
                    .legend
                    .iter()
                    .find(|entry| entry.source == GameUiReadoutSource::AnalysisCursor)
                    .unwrap()
                    .label,
                selected.label
            );
            assert!(
                plot.presentation
                    .legend
                    .iter()
                    .any(|entry| entry.label.contains(&selected.label))
            );
            assert_eq!(plot.vectors.first().unwrap().label, selected.label);
        }
        assert!(
            !serde_json::to_string(&frame)
                .unwrap()
                .contains("\"series\"")
        );
        state.result_tab = GameUiResultTab::Summary;
        assert_eq!(
            game_ui_frame(
                &state,
                &context(&session, difficulty(), &platform),
                &retained,
                retained.view_revision + 1,
            ),
            Err(GameUiError::StaleView)
        );
        state.result_tab = GameUiResultTab::Analysis;
    }
}

#[test]
fn range_display_text_matches_initial_and_retained_views_at_rounding_boundaries() {
    let (fixture_aircraft, mut fixture_contact) = aircraft_fixture();

    let range = GameUiControlContent::Range {
        target: GameUiRangeTarget::Replay,
        value: 0.0,
        display_value: "0.0".into(),
        minimum: 0.0,
        maximum: 1.0,
        step: 0.25,
    };
    for (ratio, time_seconds) in [
        (-1.0, 0.0),
        (0.124, 0.0),
        (0.125, 0.25),
        (0.375, 0.5),
        (2.0, 1.0),
    ] {
        assert_eq!(range_value(0.0, 1.0, 0.25, ratio), Some(time_seconds));
    }
    assert_eq!(range_value(0.0, 1.0, 0.25, f64::NAN), None);
    assert_eq!(range_value(0.0, 0.0125, 0.01, 1.0), Some(0.0125));
    assert_eq!(range_value(0.0, 0.0125, 0.01, 0.5), Some(0.01));
    assert_eq!(range.activation_action(), None);
    for (value, expected) in [
        (0.0, "0.00"),
        (0.01, "0.01"),
        (0.02, "0.02"),
        (0.12499999999999999, "0.12"),
        (0.125, "0.13"),
        (0.12500000000000003, "0.13"),
        (2.55, "2.55"),
    ] {
        assert_eq!(super::frame::range_display_value(value), expected);
    }
    let mut session = GameSession::new();
    session.open_setup().unwrap();
    prepare_manual_flight(&mut session, difficulty().weather(), 100, 42).unwrap();
    session.mark_briefing_ready().unwrap();
    session.start_countdown(1).unwrap();
    session
        .observe_countdown(session.countdown_token().unwrap(), 1.0, true)
        .unwrap();
    let input = TailFlightTickInput::new(
        TailPilotIntent::try_new(0.0, 0.0).unwrap(),
        TailRateTarget::try_new(0.0, 0.0).unwrap(),
        TailPilotPositionCommand::Hold,
    );
    for _ in 0..30 {
        advance_fixture(&mut session, &fixture_aircraft, &mut fixture_contact, input).unwrap();
    }
    session.abort_flight().unwrap();
    {
        let state = GameUiState {
            result_tab: GameUiResultTab::Analysis,
            ..GameUiState::default()
        };
        let platform = platform();
        let context = context(&session, difficulty(), &platform);
        let mut view = game_ui_view(&state, &context).unwrap();
        let selected = view
            .panels
            .iter_mut()
            .flat_map(|panel| &mut panel.controls)
            .find(|control| control.id == "game-analysis-cursor")
            .unwrap();
        selected.content = range;
        if let GameUiControlContent::Range { value, maximum, .. } = &mut selected.content {
            *value = 0.13;
            *maximum = 1.12;
        }
        let id = selected.id.clone();
        assert_eq!(
            view.control_input_action(&GameUiControlInput::SetRangeRatio {
                control_id: id.clone(),
                ratio: 0.125
            }),
            Ok(Some(GameUiAction::SeekReplay { time_seconds: 0.25 }))
        );
        for (keys, expected) in [
            (
                vec![KeyboardKey::Right, KeyboardKey::End, KeyboardKey::Home],
                Some(0.0),
            ),
            (vec![KeyboardKey::End], Some(1.12)),
            (vec![KeyboardKey::Right], Some(0.38)),
            (vec![KeyboardKey::A], None),
        ] {
            let input = GameUiControlInput::ControlKeys {
                control_id: id.clone(),
                keys,
            };
            assert_eq!(
                view.control_input_action(&input),
                Ok(expected.map(|time_seconds| GameUiAction::SeekReplay { time_seconds }))
            );
        }
        let unknown = GameUiControlInput::ControlKeys {
            control_id: "game-analysis-cursor".into(),
            keys: vec![KeyboardKey::A],
        };
        let unchanged = update_game_ui(
            &state,
            GameUiAction::ControlInput {
                input: unknown.clone(),
            },
            &context,
        )
        .unwrap();
        assert_eq!(unchanged.state, state);
        assert!(unchanged.effects.is_empty());
        let range_control = view
            .panels
            .iter_mut()
            .flat_map(|panel| &mut panel.controls)
            .find(|control| control.id == "game-analysis-cursor")
            .unwrap();
        range_control.enabled = false;
        assert_eq!(
            view.control_input_action(&unknown),
            Err(GameUiError::ActionUnavailable)
        );
        assert_eq!(
            view.control_input_action(&GameUiControlInput::ControlKeys {
                control_id: "missing".into(),
                keys: vec![KeyboardKey::A]
            }),
            Err(GameUiError::ActionUnavailable)
        );
        let button = view
            .panels
            .iter()
            .flat_map(|panel| &panel.controls)
            .find(|control| {
                control.enabled && matches!(control.content, GameUiControlContent::Button { .. })
            })
            .unwrap();
        let button_id = button.id.clone();
        for code in [KeyboardKey::Enter, KeyboardKey::Space] {
            assert_eq!(
                view.control_input_action(&GameUiControlInput::ControlKeys {
                    control_id: button_id.clone(),
                    keys: vec![code],
                }),
                Ok(button.content.activation_action())
            );
        }
        assert_eq!(
            view.control_input_action(&GameUiControlInput::ControlKeys {
                control_id: button_id,
                keys: vec![KeyboardKey::A]
            }),
            Ok(None)
        );
        let noninteractive = view
            .panels
            .iter_mut()
            .flat_map(|panel| &mut panel.controls)
            .find(|control| {
                !matches!(
                    control.content,
                    GameUiControlContent::Button { .. }
                        | GameUiControlContent::Toggle { .. }
                        | GameUiControlContent::Range { .. }
                )
            })
            .unwrap();
        noninteractive.enabled = true;
        let noninteractive_id = noninteractive.id.clone();
        assert_eq!(
            view.control_input_action(&GameUiControlInput::ControlKeys {
                control_id: noninteractive_id,
                keys: vec![KeyboardKey::Enter]
            }),
            Err(GameUiError::ActionUnavailable)
        );
    }
    for replay_view in [
        None,
        Some(GameUiReplayView::Analysis),
        Some(GameUiReplayView::Telemetry),
    ] {
        if replay_view.is_some() && session.snapshot().phase() == SessionPhase::Result {
            session.enter_replay().unwrap();
        }
        let mut state = GameUiState {
            result_tab: GameUiResultTab::Analysis,
            replay_view: replay_view.unwrap_or(GameUiReplayView::Cinematic),
            ..GameUiState::default()
        };
        let id = if replay_view.is_some() {
            "game-replay-cursor"
        } else {
            "game-analysis-cursor"
        };
        for mode in [
            GameUiPresentationMode::Screen,
            GameUiPresentationMode::PhoneVr,
            GameUiPresentationMode::Hmd,
        ] {
            let mut platform = platform();
            platform.presentation_mode = mode;
            let retained =
                game_ui_view(&state, &context(&session, difficulty(), &platform)).unwrap();
            for (time, expected) in [
                (0.0, "0.00"),
                (0.01, "0.01"),
                (0.02, "0.02"),
                (0.24999999999999997, "0.25"),
                (0.25, "0.25"),
                (0.25000000000000006, "0.25"),
            ] {
                if replay_view.is_some() {
                    session.seek_playback(time).unwrap();
                } else {
                    state.analysis_time_seconds = time;
                }
                let before = session.snapshot();
                let context = context(&session, difficulty(), &platform);
                let full = game_ui_view(&state, &context).unwrap();
                let frame =
                    game_ui_frame(&state, &context, &retained, retained.view_revision).unwrap();
                let GameUiControlContent::Range {
                    value,
                    display_value,
                    step,
                    ..
                } = &control(&full, id).content
                else {
                    panic!("missing range");
                };
                let range = frame.ranges.iter().find(|range| range.id == id).unwrap();
                assert_eq!(*value, time);
                assert_eq!(*step, 0.01);
                assert_eq!(display_value, expected);
                assert_eq!(range.value, *value);
                assert_eq!(range.display_value, control(&full, id).display_label);
                if time == 0.01 {
                    let action = full
                        .control_input_action(&GameUiControlInput::ControlKeys {
                            control_id: id.into(),
                            keys: vec![KeyboardKey::Right],
                        })
                        .unwrap()
                        .unwrap();
                    let expected_action = if replay_view.is_some() {
                        GameUiAction::SeekReplay { time_seconds: 0.02 }
                    } else {
                        GameUiAction::SeekAnalysis { time_seconds: 0.02 }
                    };
                    assert_eq!(action, expected_action);
                    let update = update_game_ui(&state, action, &context).unwrap();
                    let [GameUiEffect::Record { action }] = update.effects.as_slice() else {
                        panic!("missing seek effect");
                    };
                    match action {
                        birdman_game_app::application::RecordCommand::SeekReplay {
                            time_seconds,
                        }
                        | birdman_game_app::application::RecordCommand::SeekAnalysis {
                            time_seconds,
                        } => assert_eq!(*time_seconds, 0.02),
                        _ => panic!("unexpected record effect"),
                    }
                    if replay_view.is_none() {
                        assert_eq!(update.state.analysis_time_seconds, 0.02);
                    }
                }
                assert_eq!(session.snapshot(), before);
            }
        }
    }
}

#[test]
fn replay_request_preserves_view_state_until_session_admission() {
    let session = finalized();
    let platform = platform();
    let state = GameUiState {
        replay_view: GameUiReplayView::Analysis,
        replay_camera: GameUiReplayCamera::Chase,
        flight_camera: GameUiFlightCamera::Chase,
        analysis_time_seconds: 0.015,
        technical_open: true,
        ..GameUiState::default()
    };
    let update = update_game_ui(
        &state,
        GameUiAction::Session {
            command: SessionCommand::EnterReplay {},
        },
        &context(&session, difficulty(), &platform),
    )
    .unwrap();
    assert_eq!(update.state, state);
    assert_eq!(
        session.snapshot().phase(),
        birdman_game_core::SessionPhase::Result
    );
    assert_eq!(
        update.effects,
        vec![GameUiEffect::Session {
            command: SessionCommand::EnterReplay {}
        }]
    );
}

#[test]
fn leaving_replay_retains_the_authoritative_clock_as_the_analysis_cursor() {
    let mut session = finalized();
    session.enter_replay().unwrap();
    session.seek_playback(0.015).unwrap();
    let before = session.playback_clock();
    let platform = platform();
    let state = GameUiState {
        analysis_time_seconds: 0.005,
        result_tab: GameUiResultTab::Analysis,
        ..GameUiState::default()
    };
    let update = update_game_ui(
        &state,
        GameUiAction::Session {
            command: SessionCommand::LeaveReplay {},
        },
        &context(&session, difficulty(), &platform),
    )
    .unwrap();
    assert_eq!(update.state.analysis_time_seconds, 0.015);
    assert_eq!(update.state.result_tab, state.result_tab);
    assert_eq!(session.playback_clock(), before);
    assert_eq!(
        update.effects,
        vec![GameUiEffect::Session {
            command: SessionCommand::LeaveReplay {}
        }]
    );
    session.leave_replay().unwrap();
    let view = game_ui_view(&update.state, &context(&session, difficulty(), &platform)).unwrap();
    let GameUiControlContent::Range { value, .. } = &control(&view, "game-analysis-cursor").content
    else {
        panic!("missing analysis cursor")
    };
    assert_eq!(*value, 0.015);
}

#[test]
fn admitted_keyboard_state_is_visible_in_live_hud_across_information_and_modes() {
    let session = launched();
    let state = GameUiState::default();
    for mode in [
        GameUiPresentationMode::Screen,
        GameUiPresentationMode::PhoneVr,
        GameUiPresentationMode::Hmd,
    ] {
        let mut platform = platform();
        platform.presentation_mode = mode;
        for information in [
            InformationLevel::Full,
            InformationLevel::Minimal,
            InformationLevel::Custom,
        ] {
            let mut context = context(
                &session,
                difficulty().with_information(information),
                &platform,
            );
            context.accepted_flight_keys = [
                true, false, false, true, true, false, true, false, true, true, false, true, false,
            ];
            let view = game_ui_view(&state, &context).unwrap();
            let hud = view.hud.as_ref().unwrap();
            assert_eq!(
                hud_node(hud, "hud-accepted-keys").content.value(),
                "↑● ↓○ ←○ →● J● L○ C● P○ Esc● W● S○ A● D○"
            );
            let frame = game_ui_frame(&state, &context, &view, view.view_revision).unwrap();
            assert_eq!(
                hud_node(frame.hud.as_ref().unwrap(), "hud-accepted-keys")
                    .content
                    .value(),
                "↑● ↓○ ←○ →● J● L○ C● P○ Esc● W● S○ A● D○"
            );
        }
    }
    let mut replay = finalized();
    replay.enter_replay().unwrap();
    let platform = platform();
    let state = GameUiState {
        replay_view: GameUiReplayView::Telemetry,
        ..GameUiState::default()
    };
    let mut context = context(&replay, difficulty(), &platform);
    context.accepted_flight_keys = [true; 13];
    let view = game_ui_view(&state, &context).unwrap();
    assert!(
        view.hud
            .unwrap()
            .groups
            .into_iter()
            .flat_map(|group| group.nodes)
            .all(|node| node.id != "hud-accepted-keys")
    );
}

#[test]
fn renderer_failure_preserves_last_valid_hud_and_exposes_reload_across_scenes() {
    for mode in [
        GameUiPresentationMode::Screen,
        GameUiPresentationMode::PhoneVr,
        GameUiPresentationMode::Hmd,
    ] {
        let mut session = launched();
        let before = session.snapshot();
        let mut platform = platform();
        platform.presentation_mode = mode;
        platform.touch_available = true;
        platform.renderer_failure = Some("renderer submission failed".to_owned());
        let state = GameUiState::default();
        let settings = difficulty().with_information(InformationLevel::Minimal);
        let assert_recovery = |session: &GameSession, state: &GameUiState| {
            let context = context(session, settings, &platform);
            let before = session.snapshot();
            let view = game_ui_view(state, &context).unwrap();
            assert!(
                !view
                    .panels
                    .iter()
                    .flat_map(|panel| &panel.controls)
                    .any(|control| {
                        matches!(control.content, GameUiControlContent::FlightTouch { .. })
                    })
            );
            assert!(
                game_ui_frame(state, &context, &view, view.view_revision)
                    .unwrap()
                    .flight_touch
                    .is_empty()
            );
            assert!(matches!(&control(&view, "game-renderer-stopped").content,
                GameUiControlContent::Status { value, .. } if value == "renderer submission failed"));
            assert!(control(&view, "game-renderer-reload").enabled);
            if view.layout.shell == GameUiShell::FlightBar
                && matches!(
                    before.phase(),
                    SessionPhase::FlightRunning | SessionPhase::FlightPaused { .. }
                )
            {
                assert_eq!(
                    view.layout.maximum_height_px,
                    platform.viewport.height - 2.0 * platform.viewport.root_font_size
                );
                assert!(view.layout.scroll_y);
            }
            let update = update_game_ui(
                state,
                GameUiAction::ControlInput {
                    input: GameUiControlInput::Activate {
                        control_id: "game-renderer-reload".into(),
                    },
                },
                &context,
            )
            .unwrap();
            assert_eq!(
                update.effects,
                vec![GameUiEffect::Platform {
                    command: GameUiPlatformCommand::ReloadApplication {},
                }]
            );
            assert_eq!(session.snapshot(), before);
        };
        let mut setup = GameSession::new();
        assert_recovery(&setup, &state);
        assert_recovery(
            &setup,
            &GameUiState {
                credits_open: true,
                ..state.clone()
            },
        );
        setup.open_setup().unwrap();
        assert_recovery(&setup, &state);
        prepare_manual_flight(&mut setup, settings.weather(), 100, 42).unwrap();
        assert_recovery(&setup, &state);
        setup.mark_briefing_ready().unwrap();
        setup.start_countdown(1).unwrap();
        assert_recovery(&setup, &state);
        assert_recovery(&session, &state);
        for (width, height, font) in [
            (1280.0, 720.0, 16.0),
            (1920.0, 1080.0, 16.0),
            (1280.0, 720.0, 24.0),
        ] {
            let mut recovery_platform = platform.clone();
            recovery_platform.viewport = GameUiViewport {
                width,
                height,
                root_font_size: font,
            };
            let recovery =
                game_ui_view(&state, &context(&session, settings, &recovery_platform)).unwrap();
            recovery_platform.renderer_failure = None;
            let normal =
                game_ui_view(&state, &context(&session, settings, &recovery_platform)).unwrap();
            assert_eq!(normal.layout.maximum_height_px, 8.0 * font);
            assert!(!normal.layout.scroll_y);
            assert_eq!(recovery.layout.maximum_height_px, height - 2.0 * font);
            // Padding, action row, section gaps and reload alone require 8.5 font units.
            assert!(recovery.layout.maximum_height_px > 8.5 * font);
            assert!(recovery.layout.scroll_y);
            assert_eq!(recovery.layout.shell, normal.layout.shell);
            assert_eq!(recovery.layout.width_px, normal.layout.width_px);
            assert_eq!(recovery.layout.padding_px, normal.layout.padding_px);
            assert_eq!(recovery.layout.passthrough, normal.layout.passthrough);
            assert!(control(&recovery, "game-renderer-reload").enabled);
            assert_eq!(
                normal
                    .panels
                    .iter()
                    .flat_map(|panel| &panel.controls)
                    .filter(|control| matches!(
                        control.content,
                        GameUiControlContent::FlightTouch { .. }
                    ))
                    .count(),
                if mode == GameUiPresentationMode::Screen {
                    2
                } else {
                    0
                }
            );
            assert_eq!(
                recovery
                    .panels
                    .iter()
                    .flat_map(|panel| &panel.controls)
                    .filter(|control| matches!(
                        control.content,
                        GameUiControlContent::FlightTouch { .. }
                    ))
                    .count(),
                0
            );
        }
        let view = game_ui_view(&state, &context(&session, settings, &platform)).unwrap();
        assert!(control(&view, "game-flight-abort").enabled);
        let GameUiControlContent::Status { value, .. } =
            &control(&view, "game-renderer-stopped").content
        else {
            panic!("missing renderer failure")
        };
        assert_eq!(value, "renderer submission failed");
        let hud = view.hud.unwrap();
        let primary = hud_node(&hud, "hud-primary-readouts");
        assert_eq!(
            primary.content.value(),
            format!("{:.1} m/s", session.telemetry().unwrap().airspeed_mps)
        );
        assert!(matches!(&hud_node(&hud, "hud-renderer-failure").content,
            GameUiHudNodeContent::Text { value, tone: GameUiHudTone::Warning } if value == "停止理由: renderer submission failed"));
        assert!(
            hud_node(&hud, "hud-last-valid-state").label == "最後の有効状態"
                && hud_node(&hud, "hud-last-valid-state").content.value() == "0.00 s"
        );
        assert_eq!(session.snapshot(), before);
        session.pause(PauseReason::Manual).unwrap();
        for pause_overlay in [
            GameUiPauseOverlay::Menu,
            GameUiPauseOverlay::Settings,
            GameUiPauseOverlay::Help,
        ] {
            let paused_state = GameUiState {
                pause_overlay,
                ..state.clone()
            };
            assert_recovery(&session, &paused_state);
            for (width, height, font) in [
                (1280.0, 720.0, 16.0),
                (1920.0, 1080.0, 16.0),
                (1920.0, 1080.0, 24.0),
            ] {
                let mut recovery_platform = platform.clone();
                recovery_platform.viewport = GameUiViewport {
                    width,
                    height,
                    root_font_size: font,
                };
                let recovery = game_ui_view(
                    &paused_state,
                    &context(&session, difficulty(), &recovery_platform),
                )
                .unwrap();
                assert_eq!(recovery.layout.shell, GameUiShell::PauseSettings);
                if let Some(hud) = recovery.hud {
                    let layout = hud.layout;
                    assert!(layout.offset_px[0] >= 0.0 && layout.offset_px[1] >= 0.0);
                    assert!(layout.offset_px[1] + layout.height_px <= height);
                    assert!(
                        layout.offset_px[0] + layout.width_px
                            <= width - recovery.layout.width_px - 0.75 * font
                    );
                }
            }
        }
        assert_recovery(
            &session,
            &GameUiState {
                credits_open: true,
                ..state.clone()
            },
        );
        let view = game_ui_view(&state, &context(&session, settings, &platform)).unwrap();
        assert!(view.hud.is_some());
        assert!(!control(&view, "game-flight-resume").enabled);
        assert!(control(&view, "game-paused-abort").enabled);
        assert_eq!(
            update_game_ui(
                &state,
                GameUiAction::Session {
                    command: SessionCommand::Resume {}
                },
                &context(&session, settings, &platform)
            ),
            Err(GameUiError::ActionUnavailable)
        );
        let mut result = finalized();
        assert_recovery(&result, &state);
        result.enter_replay().unwrap();
        assert_recovery(&result, &state);
        result.leave_replay().unwrap();
        let record = result.take_finalized_result_record().unwrap();
        let mut attract = GameSession::new();
        attract.install_attract_record(record).unwrap();
        attract.enter_attract().unwrap();
        assert_recovery(&attract, &state);
        platform.operation_pending = true;
        let title = GameSession::new();
        let pending = context(&title, settings, &platform);
        let view = game_ui_view(&state, &pending).unwrap();
        assert!(control(&view, "game-renderer-reload").enabled);
        assert!(!control(&view, "game-title-start").enabled);
        update_game_ui(
            &state,
            GameUiAction::ControlInput {
                input: GameUiControlInput::Activate {
                    control_id: "game-renderer-reload".into(),
                },
            },
            &pending,
        )
        .unwrap();
        platform.operation_pending = false;
        platform.renderer_failure = None;
        assert!(
            control(
                &game_ui_view(&state, &context(&session, settings, &platform)).unwrap(),
                "game-flight-resume"
            )
            .enabled
        );
    }
}

#[test]
fn head_hud_resource_failure_is_independent_of_controller_and_session() {
    let session = launched();
    let before = session.snapshot();
    let mut platform = platform();
    platform.presentation_mode = GameUiPresentationMode::PhoneVr;
    let normal = game_ui_view(
        &GameUiState::default(),
        &context(&session, difficulty(), &platform),
    )
    .unwrap();
    platform.head_hud_failure = Some("insufficient-view-area".to_owned());
    let state = GameUiState::default();
    let view = game_ui_view(&state, &context(&session, difficulty(), &platform)).unwrap();
    assert_eq!(normal.panels[0].size, [0.62, 0.25]);
    assert_eq!(view.panels[0].size, [0.62, 0.50]);
    let normal_upper = normal.panels[0].local_position[1] + normal.panels[0].size[1] / 2.0;
    let expanded_upper = view.panels[0].local_position[1] + view.panels[0].size[1] / 2.0;
    assert!((normal_upper - expanded_upper).abs() < 1e-12);
    let GameUiControlContent::Status { value, .. } =
        &control(&view, "game-head-hud-unavailable").content
    else {
        panic!("missing head HUD failure")
    };
    assert!(value.contains("insufficient-view-area"));
    assert_eq!(
        hud_node(&view.hud.unwrap(), "hud-primary-readouts").label,
        "対気"
    );
    assert_eq!(session.snapshot(), before);
    assert!(
        update_game_ui(
            &state,
            GameUiAction::Session {
                command: SessionCommand::Pause {}
            },
            &context(&session, difficulty(), &platform)
        )
        .is_ok()
    );
    platform.presentation_mode = GameUiPresentationMode::Screen;
    let view = game_ui_view(&state, &context(&session, difficulty(), &platform)).unwrap();
    assert!(
        view.panels
            .iter()
            .flat_map(|panel| &panel.controls)
            .any(|control| control.id == "game-head-hud-unavailable")
    );
}

#[test]
fn vr_resource_failure_panels_preserve_all_controls_without_overlap() {
    for mode in [GameUiPresentationMode::PhoneVr, GameUiPresentationMode::Hmd] {
        for (head_failed, controller_failed, height) in
            [(true, false, 0.50), (false, true, 0.65), (true, true, 0.80)]
        {
            let session = launched();
            let before = session.snapshot();
            let state = GameUiState::default();
            let mut platform = platform();
            platform.presentation_mode = mode;
            let normal = game_ui_view(&state, &context(&session, difficulty(), &platform)).unwrap();
            if head_failed {
                platform.head_hud_failure =
                    Some("情報板の文字を読み取れる大きさで配置できない。".to_owned());
            }
            if controller_failed {
                platform.renderer_failure = Some("input disposal failed".to_owned());
            }
            let view = game_ui_view(&state, &context(&session, difficulty(), &platform)).unwrap();
            assert_eq!(normal.panels[0].size, [0.62, 0.25]);
            assert_eq!(view.panels[0].size, [0.62, height]);
            let normal_upper = normal.panels[0].local_position[1] + normal.panels[0].size[1] / 2.0;
            let expanded_upper = view.panels[0].local_position[1] + view.panels[0].size[1] / 2.0;
            assert!((normal_upper - expanded_upper).abs() < 1e-12);
            let mut ids = Vec::new();
            if !controller_failed {
                ids.push("game-flight-pause");
            } else {
                assert!(
                    !view.panels[0]
                        .controls
                        .iter()
                        .any(|control| control.id == "game-flight-pause")
                );
                assert_eq!(
                    update_game_ui(
                        &state,
                        GameUiAction::Session {
                            command: SessionCommand::Pause {}
                        },
                        &context(&session, difficulty(), &platform)
                    ),
                    Err(GameUiError::ActionUnavailable)
                );
            }
            if head_failed {
                ids.push("game-head-hud-unavailable");
            }
            if controller_failed {
                ids.extend(["game-renderer-stopped", "game-flight-abort"]);
            }
            for id in ids {
                let control = control(&view, id);
                if matches!(control.content, GameUiControlContent::Button { .. }) {
                    assert!(control.enabled);
                }
            }
            for (id, cause) in [
                (
                    "game-head-hud-unavailable",
                    platform.head_hud_failure.as_deref(),
                ),
                (
                    "game-renderer-stopped",
                    platform.renderer_failure.as_deref(),
                ),
            ] {
                if let Some(cause) = cause {
                    let GameUiControlContent::Status { value, .. } = &control(&view, id).content
                    else {
                        panic!("missing resource failure cause")
                    };
                    assert!(value.contains(cause));
                }
            }
            assert_eq!(session.snapshot(), before);
        }
    }
}

#[test]
fn result_summary_keeps_ordered_navigation_across_targets() {
    let session = finalized();
    let snapshot = session.snapshot();
    for (width, height) in [(1280.0, 720.0), (1920.0, 1080.0)] {
        for mode in [
            GameUiPresentationMode::Screen,
            GameUiPresentationMode::PhoneVr,
            GameUiPresentationMode::Hmd,
        ] {
            let mut platform = platform();
            platform.viewport.width = width;
            platform.viewport.height = height;
            platform.presentation_mode = mode;
            platform.notification = "保存と自己ベストの更新を確認した。".to_owned();
            for tab in [GameUiResultTab::Summary, GameUiResultTab::Analysis] {
                for technical_open in [false, true] {
                    let state = GameUiState {
                        result_tab: tab,
                        technical_open,
                        ..GameUiState::default()
                    };
                    let context = context(&session, difficulty(), &platform);
                    let view = game_ui_view(&state, &context).unwrap();
                    let panel = &view.panels[0];
                    assert!(
                        panel
                            .sections
                            .iter()
                            .position(|section| section.id == "record-notification")
                            .unwrap()
                            < panel
                                .sections
                                .iter()
                                .position(|section| section.id == "result-tabs")
                                .unwrap()
                    );
                    let other = GameUiState {
                        result_tab: if tab == GameUiResultTab::Summary {
                            GameUiResultTab::Analysis
                        } else {
                            GameUiResultTab::Summary
                        },
                        ..state.clone()
                    };
                    assert_ne!(
                        view.interaction_scope,
                        game_ui_view(&other, &context).unwrap().interaction_scope
                    );
                    let disclosure = GameUiState {
                        technical_open: !technical_open,
                        ..state.clone()
                    };
                    assert_eq!(
                        view.interaction_scope,
                        game_ui_view(&disclosure, &context)
                            .unwrap()
                            .interaction_scope
                    );
                    let back = view.back_action.clone().unwrap();
                    assert_eq!(
                        back,
                        if tab == GameUiResultTab::Analysis {
                            GameUiAction::SetResultTab {
                                tab: GameUiResultTab::Summary,
                            }
                        } else {
                            GameUiAction::Session {
                                command: SessionCommand::ReturnToTitle {},
                            }
                        }
                    );
                    assert!(update_game_ui(&state, back, &context).is_ok());
                    assert_eq!(panel.sections.last().unwrap().id, "result-navigation");
                    let notices = panel
                        .controls
                        .iter()
                        .map(|control| match &control.content {
                            GameUiControlContent::Status { value, .. } => {
                                value.matches(&platform.notification).count()
                            }
                            _ => 0,
                        })
                        .sum::<usize>();
                    assert_eq!(notices, 1);
                    for (id, command) in [
                        ("game-result-replay", SessionCommand::EnterReplay {}),
                        ("game-result-retry", SessionCommand::Retry {}),
                        ("game-result-setup", SessionCommand::OpenSetup {}),
                        ("game-result-title", SessionCommand::ReturnToTitle {}),
                    ] {
                        let action = GameUiAction::Session { command };
                        assert!(control(&view, id).enabled);
                        assert_eq!(control(&view, id).section, "result-navigation");
                        assert!(update_game_ui(&state, action, &context).is_ok());
                    }
                    let visible_logs = panel
                        .controls
                        .iter()
                        .any(|control| control.id == "game-flight-log-json");
                    assert_eq!(
                        visible_logs,
                        tab == GameUiResultTab::Summary && technical_open
                    );
                    for next in [GameUiResultTab::Summary, GameUiResultTab::Analysis] {
                        let update = update_game_ui(
                            &state,
                            GameUiAction::SetResultTab { tab: next },
                            &context,
                        )
                        .unwrap();
                        assert_eq!(update.state.result_tab, next);
                        assert!(update.effects.is_empty());
                    }
                    if tab == GameUiResultTab::Summary {
                        let toggled =
                            update_game_ui(&state, GameUiAction::ToggleTechnical {}, &context)
                                .unwrap();
                        assert_eq!(toggled.state.technical_open, !technical_open);
                        let GameUiControlContent::Status { value: primary, .. } =
                            &control(&view, "game-result-analysis").content
                        else {
                            panic!("missing primary result")
                        };
                        let GameUiControlContent::Status {
                            value: secondary, ..
                        } = &control(&view, "game-result-metrics").content
                        else {
                            panic!("missing secondary metrics")
                        };
                        assert!(primary.contains("飛行時間") && !primary.contains("最大"));
                        assert!(
                            secondary.contains("最大対気速度") && !secondary.contains("飛行時間")
                        );
                    }
                    assert_eq!(view.theme.button_min_height_px, 44.0);
                    assert_eq!(session.snapshot(), snapshot);
                }
            }
        }
    }
}

#[test]
fn attract_keeps_ordered_sources_and_does_not_mutate_playback_across_targets() {
    let mut session = finalized();
    let record = session.take_finalized_result_record().unwrap();
    session.install_attract_record(record).unwrap();
    session.enter_attract().unwrap();
    let snapshot = session.snapshot();
    let clock = session.playback_clock();
    for mode in [
        GameUiPresentationMode::Screen,
        GameUiPresentationMode::PhoneVr,
        GameUiPresentationMode::Hmd,
    ] {
        let mut platform = platform();
        platform.presentation_mode = mode;
        let view = game_ui_view(
            &GameUiState::default(),
            &context(&session, difficulty(), &platform),
        )
        .unwrap();
        assert_eq!(
            view.panels[0]
                .controls
                .iter()
                .map(|control| control.id.as_str())
                .collect::<Vec<_>>(),
            [
                "game-attract-status",
                "game-attract-time",
                "game-attract-distance",
                "game-attract-return"
            ]
        );
        assert!(matches!(
            control(&view, "game-attract-time").content,
            GameUiControlContent::Status {
                source: GameUiReadoutSource::PlaybackTime,
                ..
            }
        ));
        assert!(matches!(
            control(&view, "game-attract-distance").content,
            GameUiControlContent::Status {
                source: GameUiReadoutSource::PlaybackSummary,
                ..
            }
        ));
        assert_eq!(view.layout.shell, GameUiShell::Cinematic);
        assert_eq!(session.snapshot(), snapshot);
        assert_eq!(session.playback_clock(), clock);
    }
}

#[test]
fn attract_status_reports_whether_playback_is_playing() {
    let mut session = finalized();
    let record = session.take_finalized_result_record().unwrap();
    session.install_attract_record(record).unwrap();
    session.enter_attract().unwrap();
    let status = |session: &GameSession| {
        let view = game_ui_view(
            &GameUiState::default(),
            &context(session, difficulty(), &platform()),
        )
        .unwrap();
        let GameUiControlContent::Status { value, .. } =
            &control(&view, "game-attract-status").content
        else {
            panic!("attract status must be a status control");
        };
        value.clone()
    };
    assert_eq!(status(&session), "自動再生中");
    session.set_playback_playing(false).unwrap();
    assert_eq!(status(&session), "一時停止中");
}

#[test]
fn replay_sections_keep_typed_controls_and_readout_sources_across_targets() {
    let mut session = finalized();
    session.enter_replay().unwrap();
    let snapshot = session.snapshot();
    let clock = session.playback_clock();
    for (width, height) in [(360.0, 300.0), (1280.0, 720.0)] {
        for mode in [
            GameUiPresentationMode::Screen,
            GameUiPresentationMode::PhoneVr,
            GameUiPresentationMode::Hmd,
        ] {
            let mut platform = platform();
            platform.viewport.width = width;
            platform.viewport.height = height;
            platform.presentation_mode = mode;
            for replay_view in [
                GameUiReplayView::Cinematic,
                GameUiReplayView::Telemetry,
                GameUiReplayView::Analysis,
            ] {
                let state = GameUiState {
                    replay_view,
                    ..GameUiState::default()
                };
                let context = context(&session, difficulty(), &platform);
                let view = game_ui_view(&state, &context).unwrap();
                for control in &view.panels[0].controls {
                    let section = view.panels[0]
                        .sections
                        .iter()
                        .find(|section| section.id == control.section)
                        .unwrap();
                    if matches!(
                        control.content,
                        GameUiControlContent::Status { .. }
                            | GameUiControlContent::Range { .. }
                            | GameUiControlContent::Chart { .. }
                    ) {
                        assert_eq!(section.layout, GameUiSectionLayout::Column);
                    }
                }
                assert_eq!(
                    view.hud.is_some(),
                    replay_view == GameUiReplayView::Telemetry
                );
                if let Some(hud) = &view.hud {
                    if width == 360.0 {
                        assert!(hud.layout.offset_px[1] > view.layout.maximum_height_px);
                    } else {
                        assert!(
                            hud.layout.offset_px[0] + hud.layout.width_px
                                < width - 12.0 - view.layout.width_px
                        );
                    }
                }
                let GameUiControlContent::Button { action, .. } =
                    &control(&view, "game-replay-view-mode").content
                else {
                    panic!("missing replay view selector")
                };
                assert!(update_game_ui(&state, action.clone(), &context).is_ok());
                assert!(game_ui_frame(&state, &context, &view, view.view_revision).is_ok());
                assert_eq!(session.snapshot(), snapshot);
                assert_eq!(session.playback_clock(), clock);
            }
        }
    }
}

#[test]
fn registered_weather_briefing_is_shared_and_unknown_identity_has_explicit_absence() {
    let fixture_aircraft = birdman_game_app::SelectedAircraft::bundled().unwrap();
    let selected = birdman_game_app::HybridSessionPreparation::select_scenario(
        WeatherClass::Calm,
        42,
        fixture_aircraft.definition().document().model_version,
    )
    .unwrap();
    let mut identity = birdman_game_app::identity_for_selection(selected);
    let readout = game_ui_environment_readout(Some(identity), [0.0, 0.0, -10.5]).unwrap();
    assert!(readout.contains("0.00 m/s") && readout.contains("10.5 m"));
    assert!(!readout.contains("N/E/D") && !readout.contains("未定義"));
    let technical =
        super::environment::game_ui_environment_diagnostics(Some(identity), [0.0, 0.0, -10.5])
            .unwrap();
    assert!(technical.contains("N/E/D") && technical.contains("仮定した合成環境"));
    identity.environment_version = 99;
    assert!(
        game_ui_environment_readout(Some(identity), [0.0, 0.0, -10.5])
            .unwrap()
            .contains("準備完了後")
    );
}

#[test]
fn screen_pause_sections_and_scroll_regions_keep_hud_and_navigation_disjoint() {
    let mut session = launched();
    session.pause(PauseReason::Manual).unwrap();
    let snapshot = session.snapshot();
    for (width, height, font) in [
        (1280.0, 720.0, 16.0),
        (1920.0, 1080.0, 16.0),
        (1600.0, 900.0, 20.0),
        (1920.0, 1080.0, 24.0),
    ] {
        let mut platform = platform();
        platform.viewport.width = width;
        platform.viewport.height = height;
        platform.viewport.root_font_size = font;
        for information in [
            InformationLevel::Full,
            InformationLevel::Standard,
            InformationLevel::Minimal,
            InformationLevel::Realistic,
            InformationLevel::Custom,
        ] {
            for overlay in [
                GameUiPauseOverlay::Menu,
                GameUiPauseOverlay::Settings,
                GameUiPauseOverlay::Help,
            ] {
                let state = GameUiState {
                    pause_overlay: overlay,
                    ..GameUiState::default()
                };
                let context = context(
                    &session,
                    difficulty().with_information(information),
                    &platform,
                );
                let view = game_ui_view(&state, &context).unwrap();
                let frame = game_ui_frame(&state, &context, &view, view.view_revision).unwrap();
                let hud = view.hud.as_ref().unwrap();
                assert!(
                    hud_node(hud, "hud-primary-readouts")
                        .content
                        .value()
                        .contains("m")
                );
                assert_eq!(frame.hud, view.hud);
                assert!(view.layout.scroll_y && !view.layout.passthrough);
                assert!(view.layout.maximum_height_px > 0.0);
                assert!(view.layout.maximum_height_px <= height);
                assert!(hud.layout.height_px > 0.0);
                assert!(hud.layout.offset_px[0] + hud.layout.width_px <= width);
                assert!(hud.layout.offset_px[1] + hud.layout.height_px <= height);
                let panel = &view.panels[0];
                let actions = panel
                    .sections
                    .iter()
                    .find(|section| section.id == "flight-actions")
                    .unwrap();
                assert_eq!(actions.layout, GameUiSectionLayout::Row);
                for control in &panel.controls {
                    let section = panel
                        .sections
                        .iter()
                        .find(|section| section.id == control.section)
                        .unwrap();
                    if matches!(control.content, GameUiControlContent::Status { .. }) {
                        assert_eq!(section.layout, GameUiSectionLayout::Column);
                    }
                }
                if view.layout.shell == GameUiShell::PauseSettings {
                    assert_eq!(overlay, GameUiPauseOverlay::Settings);
                    let menu_left =
                        width - 0.75 * platform.viewport.root_font_size - view.layout.width_px;
                    assert!(hud.layout.offset_px[0] + hud.layout.width_px < menu_left);
                } else {
                    assert_eq!(view.layout.shell, GameUiShell::FlightBar);
                    assert!(hud.layout.offset_px[1] > view.layout.maximum_height_px);
                }
                assert_eq!(session.snapshot(), snapshot);
            }
        }
    }
    let running = launched();
    let platform = platform();
    let view = game_ui_view(
        &GameUiState::default(),
        &context(&running, difficulty(), &platform),
    )
    .unwrap();
    assert!(view.layout.passthrough);
    assert_eq!(view.panels[0].sections[0].layout, GameUiSectionLayout::Row);
}

#[test]
fn hud_scene_policy_is_shared_by_full_and_frame_projection_in_screen_and_vr() {
    let (fixture_aircraft, mut fixture_contact) = aircraft_fixture();

    for mode in [
        GameUiPresentationMode::Screen,
        GameUiPresentationMode::PhoneVr,
        GameUiPresentationMode::Hmd,
    ] {
        let mut platform = platform();
        platform.presentation_mode = mode;
        let assert_presence = |session: &GameSession, state: &GameUiState, expected| {
            let snapshot = session.snapshot();
            let clock = session.playback_clock();
            let context = context(session, difficulty(), &platform);
            let view = game_ui_view(state, &context).unwrap();
            let frame = game_ui_frame(state, &context, &view, view.view_revision).unwrap();
            assert_eq!(view.hud.is_some(), expected);
            assert_eq!(frame.hud, view.hud);
            assert_eq!(session.snapshot(), snapshot);
            assert_eq!(session.playback_clock(), clock);
        };
        let mut session = launched();
        let mut state = GameUiState::default();
        assert_presence(&session, &state, true);
        advance_fixture(
            &mut session,
            &fixture_aircraft,
            &mut fixture_contact,
            TailFlightTickInput::new(
                TailPilotIntent::try_new(0.0, 0.0).unwrap(),
                TailRateTarget::try_new(0.0, 0.0).unwrap(),
                TailPilotPositionCommand::Hold,
            ),
        )
        .unwrap();
        session.pause(PauseReason::Manual).unwrap();
        assert_presence(&session, &state, true);
        session.abort_flight().unwrap();
        for tab in [GameUiResultTab::Summary, GameUiResultTab::Analysis] {
            state.result_tab = tab;
            assert_presence(&session, &state, false);
        }
        state.result_tab = GameUiResultTab::Summary;
        state.technical_open = true;
        let result = game_ui_view(&state, &context(&session, difficulty(), &platform)).unwrap();
        let SessionSnapshot::Result(outcome) = session.snapshot() else {
            panic!("missing result snapshot")
        };
        let reason = game_ui_result_reason_label(outcome.reason);
        assert!(matches!(
            &control(&result, "game-result-analysis").content,
            GameUiControlContent::Status { value, .. } if value.contains(reason)
        ));
        assert!(matches!(
            &control(&result, "game-result-technical-content").content,
            GameUiControlContent::Status { value, .. } if value.contains(reason)
        ));
        session.enter_replay().unwrap();
        for view in [
            GameUiReplayView::Cinematic,
            GameUiReplayView::Telemetry,
            GameUiReplayView::Analysis,
        ] {
            state.replay_view = view;
            assert_presence(&session, &state, view == GameUiReplayView::Telemetry);
        }
        session.leave_replay().unwrap();
        let record = session.take_finalized_result_record().unwrap();
        let mut attract = GameSession::new();
        attract.install_attract_record(record).unwrap();
        attract.enter_attract().unwrap();
        assert_presence(&attract, &state, false);
    }
}

#[test]
fn legacy_replay_hud_uses_the_recorded_pilot_target_and_marks_unrecorded_loads() {
    let source = finalized();
    let record = source.flight_record().unwrap();
    let mut samples = record.samples().to_vec();
    for sample in &mut samples {
        sample.tail_wrenches = None;
    }
    let last = samples.last_mut().unwrap();
    last.controls.input_from_previous = Some(
        birdman_game_core::FlightRecordTailInput::try_from_recorded(
            TailFlightTickInput::new(
                TailPilotIntent::try_new(0.0, 0.0).unwrap(),
                TailRateTarget::try_new(0.0, 0.0).unwrap(),
                TailPilotPositionCommand::Set(
                    birdman_game_core::TailPilotPositionIntent::try_new(0.5).unwrap(),
                ),
            ),
            0.2,
            last.controls.incidence,
            last.controls.incidence,
            last.controls.incidence,
        )
        .unwrap(),
    );
    let record = birdman_game_core::FlightRecord::try_from_finalized_samples(
        record.header(),
        samples,
        record.finalization().unwrap(),
    )
    .unwrap();
    let mut session = GameSession::new();
    session.open_archived_replay(record).unwrap();
    session.seek_playback(0.025).unwrap();
    let state = GameUiState {
        replay_view: GameUiReplayView::Telemetry,
        ..GameUiState::default()
    };
    let platform = platform();
    let view = game_ui_view(&state, &context(&session, difficulty(), &platform)).unwrap();
    let hud = view.hud.unwrap();
    assert!(
        hud_node(&hud, "hud-pilot-position")
            .content
            .value()
            .contains("(+0.20)")
    );
    assert_eq!(
        hud_node(&hud, "hud-tail-incidence-rate").content.value(),
        "— rad/s"
    );
    assert_eq!(hud_node(&hud, "hud-tail-force").content.value(), "— / — N");
    assert_eq!(
        hud_node(&hud, "hud-pilot-position").label,
        "パイロット位置（適用目標）"
    );
}

#[test]
fn hud_uses_the_authoritative_telemetry_and_existing_information_cue_policy() {
    let (fixture_aircraft, mut fixture_contact) = aircraft_fixture();

    let session = launched();
    let platform = platform();
    let full = game_ui_view(
        &GameUiState::default(),
        &context(&session, difficulty(), &platform),
    )
    .unwrap();
    let telemetry = session.telemetry().unwrap();
    let hud = full.hud.unwrap();
    assert_eq!(
        hud_node(&hud, "hud-tail-incidence-rate").content.value(),
        "— rad/s"
    );
    let expected = session
        .flight_record()
        .unwrap()
        .samples()
        .last()
        .unwrap()
        .tail_wrenches
        .unwrap();
    let magnitudes = expected.map(|load| {
        load.and_then(|load| load.force_body_newtons().norm().ok())
            .map_or_else(|| "—".to_owned(), |value| format!("{value:.1}"))
    });
    assert_eq!(
        hud_node(&hud, "hud-tail-force").content.value(),
        format!("{} / {} N", magnitudes[0], magnitudes[1])
    );
    let GameUiHudNodeContent::Attitude { geometry, value } =
        &hud_node(&hud, "hud-attitude").content
    else {
        panic!("missing typed ADI")
    };
    assert_eq!(
        geometry.horizon.unwrap().label_rotation_degrees,
        -telemetry.roll_rad.to_degrees()
    );
    assert!(geometry.flight_path_center.is_some());
    assert_eq!(
        value,
        &format!(
            "ピッチ{:.0}°\nロール{:.0}°",
            telemetry.pitch_rad.to_degrees(),
            telemetry.roll_rad.to_degrees()
        )
    );
    let GameUiHudNodeContent::HeadingTape { ticks, .. } = &hud_node(&hud, "hud-heading").content
    else {
        panic!("missing heading tape")
    };
    assert_eq!(ticks.len(), 13);
    let GameUiHudNodeContent::LinearGauge {
        value,
        marker,
        ticks: gauge_ticks,
        canvas_size,
        label_anchors,
        ..
    } = &hud_node(&hud, "hud-angle-of-attack").content
    else {
        panic!("missing angle gauge")
    };
    assert!(marker.is_some());
    assert_eq!(gauge_ticks.len(), 7);
    assert_eq!(*canvas_size, [200.0, 44.0]);
    assert_eq!(label_anchors[1], GameUiChartPoint { x: 190.0, y: 39.0 });
    assert_eq!(
        value,
        &format!(
            "{:.1}°",
            telemetry.angle_of_attack_rad.unwrap().to_degrees()
        )
    );
    let airspeed = format!("{:.1} m/s", telemetry.airspeed_mps);
    let primary = hud_node(&hud, "hud-primary-readouts").content.value();
    assert!(primary.contains(&airspeed));
    assert!(!primary.contains("IAS"));
    assert_eq!(
        hud_node(&hud, "hud-groundspeed").content.value(),
        format!("{:.1} m/s", telemetry.groundspeed_mps)
    );
    assert!(matches!(
        hud_node(&hud, "hud-wind").content,
        GameUiHudNodeContent::Direction { .. }
    ));
    assert_eq!(
        hud_node(&hud, "hud-angular-rates").label,
        "ロール/ピッチ/ヨー"
    );
    assert_eq!(hud_node(&hud, "hud-tail-incidence").label, "水平/垂直尾翼");
    assert_eq!(
        hud_node(&hud, "hud-pilot-position").label,
        "パイロット位置（目標）"
    );
    assert_eq!(
        hud.groups
            .iter()
            .flat_map(|group| &group.nodes)
            .filter(|node| node.id == "hud-pilot-position")
            .count(),
        1
    );
    let minimal = game_ui_view(
        &GameUiState::default(),
        &context(
            &session,
            difficulty().with_information(InformationLevel::Minimal),
            &platform,
        ),
    )
    .unwrap()
    .hud
    .unwrap();
    assert!(
        minimal
            .groups
            .iter()
            .all(|group| group.placement != GameUiHudPlacement::Instruments)
    );
    assert_eq!(hud_node(&minimal, "hud-primary-readouts").label, "高度");
    assert!(
        hud_node(&minimal, "hud-elapsed")
            .content
            .value()
            .ends_with(" s")
    );
    assert!(
        hud_node(&minimal, "hud-distance")
            .content
            .value()
            .ends_with(" m")
    );
    let custom_settings = difficulty()
        .with_information(InformationLevel::Custom)
        .with_hud_cue(HudCue::Attitude, false)
        .with_hud_cue(HudCue::Wind, false);
    let custom = game_ui_view(
        &GameUiState::default(),
        &context(&session, custom_settings, &platform),
    )
    .unwrap()
    .hud
    .unwrap();
    assert!(
        custom
            .groups
            .iter()
            .flat_map(|group| &group.nodes)
            .all(|node| !matches!(
                node.content,
                GameUiHudNodeContent::HeadingTape { .. } | GameUiHudNodeContent::Direction { .. }
            ))
    );
    let GameUiHudNodeContent::Attitude { geometry, .. } =
        &hud_node(&custom, "hud-attitude").content
    else {
        panic!("missing flight path region")
    };
    assert!(geometry.horizon.is_none());
    assert!(geometry.flight_path_center.is_some());
    assert!(matches!(
        hud_node(&custom, "hud-angle-of-attack").content,
        GameUiHudNodeContent::LinearGauge {
            marker: Some(_),
            ..
        }
    ));
    let primary = hud_node(&custom, "hud-primary-readouts").content.value();
    assert!(primary.contains(&airspeed) && !primary.contains("ピッチ"));
    let realistic = game_ui_view(
        &GameUiState::default(),
        &context(
            &session,
            difficulty().with_information(InformationLevel::Realistic),
            &platform,
        ),
    )
    .unwrap()
    .hud
    .unwrap();
    let primary = hud_node(&realistic, "hud-primary-readouts").content.value();
    assert!(primary.contains(&airspeed));
    assert!(!primary.contains("実機構成"));

    let mut moving = launched();
    let retained = game_ui_view(
        &GameUiState::default(),
        &context(&moving, difficulty(), &platform),
    )
    .unwrap();
    advance_fixture(
        &mut moving,
        &fixture_aircraft,
        &mut fixture_contact,
        TailFlightTickInput::new(
            TailPilotIntent::try_new(0.5, -0.25).unwrap(),
            TailRateTarget::try_new(0.0, 0.0).unwrap(),
            TailPilotPositionCommand::Set(
                birdman_game_core::TailPilotPositionIntent::try_new(0.5).unwrap(),
            ),
        ),
    )
    .unwrap();
    let physical = moving.snapshot().tail_flight_state().unwrap();
    assert!(physical.flight_state().pilot_velocity_mps() > 0.0);
    let observed = game_ui_frame(
        &GameUiState::default(),
        &context(&moving, difficulty(), &platform),
        &retained,
        retained.view_revision,
    )
    .unwrap()
    .hud
    .unwrap();
    let rates = hud_node(&observed, "hud-tail-incidence-rate")
        .content
        .value();
    assert_eq!(rates, "-1.00/+1.00 rad/s");
    assert_eq!(
        hud_node(&observed, "hud-pilot-velocity").content.value(),
        format!("{:+.2} m/s", physical.flight_state().pilot_velocity_mps())
    );
    moving.pause(PauseReason::Manual).unwrap();
    let paused = game_ui_view(
        &GameUiState::default(),
        &context(&moving, difficulty(), &platform),
    )
    .unwrap()
    .hud
    .unwrap();
    assert_eq!(
        hud_node(&paused, "hud-tail-incidence-rate").content.value(),
        rates
    );
    let assert_pickup_indicator = |session: &GameSession, expected| {
        let mut touch_platform = platform.clone();
        touch_platform.touch_available = true;
        let context = context(session, difficulty(), &touch_platform);
        let view = game_ui_view(&GameUiState::default(), &context).unwrap();
        let GameUiControlContent::FlightTouch {
            control: kind,
            bounds,
            position,
            radius,
            ..
        } = control(&view, "game-flight-pilot-slider").content
        else {
            panic!("missing pilot slider")
        };
        let observed = super::touch::flight_touch_axes(
            kind,
            [bounds.x + position[0], bounds.y + position[1]],
            [0.0; 2],
            bounds,
            radius,
        )
        .unwrap()[0];
        let normalized = session
            .tail_pilot_position_mapping()
            .unwrap()
            .normalized_target(expected)
            .unwrap()
            .value();
        assert!((observed - normalized).abs() < 1e-12);
        let frame =
            game_ui_frame(&GameUiState::default(), &context, &view, view.view_revision).unwrap();
        assert_eq!(
            frame
                .flight_touch
                .iter()
                .find(|item| item.id == "game-flight-pilot-slider")
                .unwrap()
                .position,
            position
        );
    };
    moving.resume().unwrap();
    advance_fixture(
        &mut moving,
        &fixture_aircraft,
        &mut fixture_contact,
        TailFlightTickInput::new(
            TailPilotIntent::try_new(0.0, 0.0).unwrap(),
            TailRateTarget::try_new(0.0, 0.0).unwrap(),
            TailPilotPositionCommand::Set(
                birdman_game_core::TailPilotPositionIntent::try_new(-0.5).unwrap(),
            ),
        ),
    )
    .unwrap();
    let reversing = moving.snapshot().tail_flight_state().unwrap();
    assert!(!reversing.pilot_motion_limited());
    assert_ne!(
        reversing.pilot_position_target(),
        reversing.pilot_position_demand()
    );
    assert_eq!(
        birdman_game_app::flight_input::pilot_position_pickup_target(reversing),
        reversing.pilot_position_demand()
    );
    assert_pickup_indicator(&moving, reversing.pilot_position_demand());
    let mut stopped = GameSession::new();
    stopped.open_setup().unwrap();
    prepare_manual_flight(&mut stopped, WeatherClass::Typical, 300, 42).unwrap();
    stopped.mark_briefing_ready().unwrap();
    stopped.start_countdown(1).unwrap();
    stopped
        .observe_countdown(stopped.countdown_token().unwrap(), 1.0, true)
        .unwrap();
    let command = TailFlightTickInput::new(
        TailPilotIntent::try_new(0.0, 0.0).unwrap(),
        TailRateTarget::try_new(0.0, 0.0).unwrap(),
        TailPilotPositionCommand::Set(
            birdman_game_core::TailPilotPositionIntent::try_new(-1.0).unwrap(),
        ),
    );
    let mut braking_layout_checked = false;
    for _ in 0..250 {
        advance_fixture(
            &mut stopped,
            &fixture_aircraft,
            &mut fixture_contact,
            command,
        )
        .unwrap();
        let body = stopped.snapshot().tail_flight_state().unwrap();
        if !braking_layout_checked
            && body.pilot_motion_limited()
            && body.flight_state().pilot_velocity_mps() != 0.0
        {
            assert_touch_hud_lower_band(&stopped, Some("保護制動"));
            braking_layout_checked = true;
        }
        if body.pilot_motion_limited() && body.flight_state().pilot_velocity_mps() == 0.0 {
            break;
        }
    }
    let body = stopped.snapshot().tail_flight_state().unwrap();
    assert!(body.pilot_motion_limited());
    assert_eq!(body.flight_state().pilot_velocity_mps(), 0.0);
    assert_touch_hud_lower_band(&stopped, Some("保護停止"));
    assert_eq!(
        birdman_game_app::flight_input::pilot_position_pickup_target(body),
        body.pilot_stopping_target().unwrap()
    );
    assert_pickup_indicator(&stopped, body.pilot_stopping_target().unwrap());
    let protected = game_ui_view(
        &GameUiState::default(),
        &context(&stopped, difficulty(), &platform),
    )
    .unwrap()
    .hud
    .unwrap();
    assert!(
        hud_node(&protected, "hud-pilot-position")
            .content
            .value()
            .contains("保護停止")
    );
}

#[test]
fn cached_replay_labels_match_fresh_view_for_clock_rate_and_playing() {
    let mut session = finalized();
    session.enter_replay().unwrap();
    let platform = platform();
    let state = GameUiState {
        replay_view: GameUiReplayView::Telemetry,
        ..GameUiState::default()
    };
    let retained = game_ui_view(&state, &context(&session, difficulty(), &platform)).unwrap();
    for code in 0..3 {
        session.set_playback_rate_code(code).unwrap();
        session.set_playback_playing(code != 1).unwrap();
        let clock = session.playback_clock();
        let frame = game_ui_frame(
            &state,
            &context(&session, difficulty(), &platform),
            &retained,
            retained.view_revision,
        )
        .unwrap();
        let fresh = game_ui_view(&state, &context(&session, difficulty(), &platform)).unwrap();
        for id in [
            "game-replay-speed-0_5",
            "game-replay-speed-1",
            "game-replay-speed-2",
            "game-replay-play-pause",
        ] {
            assert_eq!(
                frame
                    .button_labels
                    .iter()
                    .find(|button| button.id == id)
                    .unwrap()
                    .label,
                control(&fresh, id).label
            );
        }
        assert_eq!(
            frame
                .button_labels
                .iter()
                .filter(|button| button.label.starts_with("● "))
                .count(),
            1
        );
        assert_eq!(session.playback_clock(), clock);
    }
}

#[test]
fn render_scale_choices_follow_actual_target_constraints_in_all_modes() {
    use crate::screen_render_scale::ScreenRenderScale;
    let mut setup = GameSession::new();
    setup.open_setup().unwrap();
    let mut paused = launched();
    paused.pause(PauseReason::Manual).unwrap();
    let record = paused.flight_record().unwrap().samples().to_vec();
    let state = GameUiState {
        pause_overlay: GameUiPauseOverlay::Settings,
        ..GameUiState::default()
    };
    for session in [&setup, &paused] {
        let before = session.snapshot();
        for mode in [
            GameUiPresentationMode::Screen,
            GameUiPresentationMode::Hmd,
            GameUiPresentationMode::PhoneVr,
        ] {
            for scale in ScreenRenderScale::ALL {
                let mut platform = platform();
                platform.presentation_mode = mode;
                platform.screen_render_scale =
                    crate::screen_render_auto::ScreenRenderAutoSnapshot::manual(scale);
                platform.screen_render_scale.resolution_adjustable =
                    mode != GameUiPresentationMode::Hmd;
                let inputs = context(session, difficulty(), &platform);
                let view = game_ui_view(&state, &inputs).unwrap();
                for choice in ScreenRenderScale::ALL {
                    let control = control(
                        &view,
                        &format!("presentation-render-scale-{}", choice.percent()),
                    );
                    assert_eq!(control.label, choice.label());
                    assert_eq!(
                        control.enabled,
                        platform.screen_render_scale.resolution_adjustable
                    );
                    let GameUiControlContent::Button {
                        action,
                        presentation: GameUiButtonPresentation::Choice { selected, .. },
                    } = &control.content
                    else {
                        panic!("missing shared scale choice")
                    };
                    assert_eq!(*selected, scale == choice);
                    let admitted = update_game_ui(&state, action.clone(), &inputs);
                    assert_eq!(
                        admitted.is_ok(),
                        platform.screen_render_scale.resolution_adjustable
                    );
                    if let Ok(update) = admitted {
                        assert_eq!(
                            update.effects,
                            vec![GameUiEffect::Platform {
                                command: GameUiPlatformCommand::SetScreenRenderScale {
                                    scale: choice
                                }
                            }]
                        );
                    }
                }
                platform.operation_pending = true;
                assert!(
                    update_game_ui(
                        &state,
                        GameUiAction::Platform {
                            command: GameUiPlatformCommand::SetScreenRenderScale { scale }
                        },
                        &context(session, difficulty(), &platform)
                    )
                    .is_err()
                );
            }
        }
        assert_eq!(session.snapshot(), before);
    }
    assert_eq!(paused.flight_record().unwrap().samples(), record);
    let running = launched();
    assert!(
        update_game_ui(
            &state,
            GameUiAction::Platform {
                command: GameUiPlatformCommand::SetScreenRenderScale {
                    scale: ScreenRenderScale::Half
                }
            },
            &context(&running, difficulty(), &platform())
        )
        .is_err()
    );
}

#[test]
fn screen_render_auto_projects_selection_applied_status_and_admission() {
    use crate::screen_render_auto::{
        ScreenRenderAutoSnapshot, ScreenRenderAutoStatus, ScreenRenderSelection, ScreenShadowMap,
    };
    use crate::screen_render_scale::ScreenRenderScale;
    let mut session = GameSession::new();
    session.open_setup().unwrap();
    let state = GameUiState::default();
    let mut platform = platform();
    platform.screen_render_scale = ScreenRenderAutoSnapshot {
        resolution_adjustable: true,
        selection: ScreenRenderSelection::Auto {
            manual_scale: ScreenRenderScale::Full,
            manual_shadow: ScreenShadowMap::Full,
            manual_water_quality: WaterQuality::High,
        },
        applied: ScreenRenderScale::ThreeQuarters,
        shadow: ScreenShadowMap::Off,
        water_quality: WaterQuality::Low,
        status: ScreenRenderAutoStatus::Unsupported {
            cause: "missing GPU timer".to_owned(),
        },
        initial_observation_epoch: None,
    };
    platform.water_quality = WaterQuality::Low;
    for mode in [
        GameUiPresentationMode::Screen,
        GameUiPresentationMode::Hmd,
        GameUiPresentationMode::PhoneVr,
    ] {
        platform.presentation_mode = mode;
        let inputs = context(&session, difficulty(), &platform);
        let action = GameUiAction::Platform {
            command: GameUiPlatformCommand::SetScreenRenderAuto { enabled: false },
        };
        let update = update_game_ui(&state, action.clone(), &inputs);
        let view = game_ui_view(&state, &inputs).unwrap();
        let choice = control(&view, "presentation-render-scale-auto");
        assert!(
            matches!(&choice.content, GameUiControlContent::Button { action: actual, presentation: GameUiButtonPresentation::Choice { selected: true, .. } } if actual == &action)
        );
        let status = control(&view, "presentation-render-scale-status");
        assert!(
            matches!(&status.content, GameUiControlContent::Status { value, .. } if value.contains("Auto") && value.contains("75%") && value.contains("影 なし") && value.contains("missing GPU timer"))
        );
        let water = control(&view, "presentation-water-quality-status");
        assert!(
            matches!(&water.content, GameUiControlContent::Status { value, .. }
            if value.contains("High") && value.contains("Low"))
        );
        assert!(matches!(
            &control(&view, "presentation-water-quality-high").content,
            GameUiControlContent::Button {
                presentation: GameUiButtonPresentation::Choice { selected: true, .. },
                ..
            }
        ));
        assert_eq!(
            update.unwrap().effects,
            vec![GameUiEffect::Platform {
                command: GameUiPlatformCommand::SetScreenRenderAuto { enabled: false }
            }]
        );
    }
    platform.presentation_mode = GameUiPresentationMode::Screen;
    platform.render_quality_confirmed = false;
    let waiting = game_ui_view(&state, &context(&session, difficulty(), &platform)).unwrap();
    assert!(!control(&waiting, "presentation-render-scale-auto").enabled);
    assert!(
        matches!(&control(&waiting, "presentation-render-scale-status").content,
        GameUiControlContent::Status { value, .. } if !value.contains("使用中") && value.contains("missing GPU timer"))
    );
}

#[test]
fn water_quality_operation_retains_applied_selection_and_original_failure() {
    let mut session = GameSession::new();
    session.open_setup().unwrap();
    let before = session.snapshot();
    let state = GameUiState::default();
    let mut platform = platform();
    for (operation, expected, enabled) in [
        (GameUiWaterQualityOperation::Idle {}, ["High", "上限"], true),
        (
            GameUiWaterQualityOperation::Applying {
                requested: WaterQuality::Low,
            },
            ["High", "Low"],
            false,
        ),
        (
            GameUiWaterQualityOperation::Failed {
                requested: WaterQuality::Low,
                cause: "prepare-cause".to_owned(),
            },
            ["Low", "prepare-cause"],
            true,
        ),
        (
            GameUiWaterQualityOperation::CleanupFailed {
                cause: "cleanup-cause".to_owned(),
            },
            ["High", "cleanup-cause"],
            true,
        ),
    ] {
        platform.water_quality_operation = operation;
        let inputs = context(&session, difficulty(), &platform);
        let view = game_ui_view(&state, &inputs).unwrap();
        let GameUiControlContent::Status { value, .. } =
            &control(&view, "presentation-water-quality-status").content
        else {
            panic!("missing quality status")
        };
        for expected in expected {
            assert!(value.contains(expected));
        }
        for suffix in ["low", "medium", "high"] {
            assert_eq!(
                control(&view, &format!("presentation-water-quality-{suffix}")).enabled,
                enabled
            );
        }
        assert!(matches!(
            control(&view, "presentation-water-quality-high").content,
            GameUiControlContent::Button {
                presentation: GameUiButtonPresentation::Choice { selected: true, .. },
                ..
            }
        ));
        let action = GameUiAction::Platform {
            command: GameUiPlatformCommand::SetWaterQuality {
                quality: WaterQuality::Low,
            },
        };
        assert_eq!(update_game_ui(&state, action, &inputs).is_ok(), enabled);
        assert_eq!(session.snapshot(), before);
        platform.render_quality_confirmed = false;
        let waiting = game_ui_view(&state, &context(&session, difficulty(), &platform)).unwrap();
        let GameUiControlContent::Status { value, .. } =
            &control(&waiting, "presentation-water-quality-status").content
        else {
            unreachable!()
        };
        assert!(!value.contains("使用中"));
        if let GameUiWaterQualityOperation::Failed { cause, .. }
        | GameUiWaterQualityOperation::CleanupFailed { cause } =
            &platform.water_quality_operation
        {
            assert!(value.contains(cause));
        }
        assert!(!control(&waiting, "presentation-water-quality-high").enabled);
        assert!(!control(&waiting, "presentation-render-scale-auto").enabled);
        assert!(waiting.back_action().is_some());
        platform.render_quality_confirmed = true;
    }
    use crate::screen_render_auto::{ScreenRenderAutoStatus, ScreenShadowMap};
    use crate::screen_render_scale::ScreenRenderScale;
    for (status, busy) in [
        (
            ScreenRenderAutoStatus::Applying {
                requested: ScreenRenderScale::Half,
                shadow: ScreenShadowMap::Off,
                water_quality: WaterQuality::High,
            },
            true,
        ),
        (
            ScreenRenderAutoStatus::Failed {
                cause: "shadow-prepare-cause".to_owned(),
            },
            false,
        ),
    ] {
        platform.water_quality_operation = GameUiWaterQualityOperation::Idle {};
        platform.screen_render_scale.status = status;
        let inputs = context(&session, difficulty(), &platform);
        let view = game_ui_view(&state, &inputs).unwrap();
        let GameUiControlContent::Status { value: water, .. } =
            &control(&view, "presentation-water-quality-status").content
        else {
            unreachable!()
        };
        assert!(!water.contains("失敗") && !water.contains("適用中"));
        let GameUiControlContent::Status {
            value: graphics, ..
        } = &control(&view, "presentation-render-scale-status").content
        else {
            unreachable!()
        };
        if !busy {
            assert!(graphics.contains("shadow-prepare-cause"));
        }
        for suffix in ["low", "medium", "high"] {
            assert_eq!(
                control(&view, &format!("presentation-water-quality-{suffix}")).enabled,
                !busy
            );
        }
        assert_eq!(
            update_game_ui(
                &state,
                GameUiAction::Platform {
                    command: GameUiPlatformCommand::SetWaterQuality {
                        quality: WaterQuality::Low
                    }
                },
                &inputs
            )
            .is_ok(),
            !busy
        );
    }
    assert!(
        serde_json::from_str::<GameUiWaterQualityOperation>(r#"{"kind":"idle","requested":"low"}"#)
            .is_err()
    );
    assert!(
        serde_json::from_str::<GameUiWaterQualityOperation>(
            r#"{"kind":"applying","requested":"low","cause":"surplus"}"#
        )
        .is_err()
    );
}

#[test]
fn synchronous_log_actions_preserve_navigation_record_and_feedback() {
    let mut session = finalized();
    let state = GameUiState {
        technical_open: true,
        ..GameUiState::default()
    };
    let mut platform = platform();
    for replay in [false, true] {
        if replay {
            session.enter_replay().unwrap();
        }
        let before = session.snapshot();
        let view = game_ui_view(&state, &context(&session, difficulty(), &platform)).unwrap();
        for id in ["game-flight-log-csv", "game-flight-log-json"] {
            assert!(control(&view, id).enabled);
        }
        let navigation = if replay {
            "game-replay-return"
        } else {
            "game-result-retry"
        };
        assert!(control(&view, navigation).enabled);
        for command in [
            GameUiPlatformCommand::DownloadFlightCsv {},
            GameUiPlatformCommand::DownloadRecordJson {},
        ] {
            assert!(
                update_game_ui(
                    &state,
                    GameUiAction::Platform { command },
                    &context(&session, difficulty(), &platform)
                )
                .is_ok()
            );
        }
        for notification in [
            "飛行ログのダウンロードを要求した。",
            "飛行ログを出力できない: original-cause",
        ] {
            platform.notification = notification.to_owned();
            let view = game_ui_view(&state, &context(&session, difficulty(), &platform)).unwrap();
            assert!(control(&view, "game-flight-log-csv").enabled);
            let GameUiControlContent::Status { value, .. } = &control(&view, "game-state").content
            else {
                panic!("missing shared notification")
            };
            assert_eq!(value, notification);
        }
        assert_eq!(session.snapshot(), before);
    }
}

#[test]
fn shared_result_diagnostics_preserve_reason_site_limit_stage_and_raw_cause() {
    {
        let session = finalized();
        let platform = platform();
        let mut context = context(&session, difficulty(), &platform);
        let fault = birdman_game_app::ControllerExecutionFault {
            fault: birdman_game_format::external_controller::ControllerFault::DeadlineMissed,
            tick: 17,
            cause: "serial deadline".to_owned(),
        };
        context.controller_fault = Some(&fault);
        context.controller_fault_terminal = true;
        let view = game_ui_view(&GameUiState::default(), &context).unwrap();
        assert!(matches!(&control(&view, "game-result-analysis").content,
            GameUiControlContent::Status {value,..}
                if value.contains("制御器の異常") && value.contains("tick 17") && value.contains("serial deadline")));
    }
    for (reason, expected) in [
        (SessionEndReason::WaterContact, "着水した"),
        (
            SessionEndReason::OutOfValidEnvelope,
            "モデルの適用範囲を超えたため終了した",
        ),
        (SessionEndReason::ManualAbort, "操作により飛行を終了した"),
        (
            SessionEndReason::FatalSimulationError,
            "計算処理のエラーにより終了した",
        ),
        (SessionEndReason::TimeLimit, "飛行時間の上限に達した"),
    ] {
        assert_eq!(game_ui_result_reason_label(reason), expected);
    }
    for (site, limit, expected) in [
        (
            HybridSite::StaticPolar,
            HybridLimit::StaticAlpha,
            "機体の迎角",
        ),
        (HybridSite::Datum, HybridLimit::GlobalBeta, "横滑り角"),
        (
            HybridSite::TailIncidence,
            HybridLimit::ElevatorIncidence,
            "水平尾翼の取付角",
        ),
        (
            HybridSite::TailIncidence,
            HybridLimit::RudderIncidence,
            "垂直尾翼の取付角",
        ),
        (
            HybridSite::Surface(HybridSurfaceRole::HorizontalTail),
            HybridLimit::ControlledAlphaDifference,
            "水平尾翼の局所迎角差",
        ),
        (
            HybridSite::Proxy {
                surface: HybridSurfaceRole::VerticalTail,
                index: 1,
            },
            HybridLimit::ControlledAlphaDifference,
            "垂直尾翼の局所迎角差",
        ),
        (
            HybridSite::Surface(HybridSurfaceRole::MainWing),
            HybridLimit::LocalSpeed,
            "局所的な気流",
        ),
    ] {
        let original = HybridError::try_from_recorded(
            site,
            AeroError::OutsideEnvelope,
            Some(limit),
            Some(AerodynamicStage::Second),
        )
        .unwrap();
        let failure = TailFlightTickError::Dynamics(DynamicsError::Load(LoadError::Aerodynamic(
            AerodynamicEvaluationError::Hybrid(original),
        )));
        assert!(game_ui_failure_summary(Some(failure)).contains(expected));
        assert_eq!(original.site(), site);
        assert_eq!(original.limit(), Some(limit));
        assert_eq!(original.stage(), Some(AerodynamicStage::Second));
        assert_eq!(original.cause(), AeroError::OutsideEnvelope);
        assert!(format!("{failure:#?}").contains("Second"));
    }
    let original = HybridError::try_from_recorded(
        HybridSite::Datum,
        AeroError::Wind(WindError::OutsideGrid),
        None,
        None,
    )
    .unwrap();
    let failure = TailFlightTickError::Dynamics(DynamicsError::Load(LoadError::Aerodynamic(
        AerodynamicEvaluationError::Hybrid(original),
    )));
    assert_eq!(
        game_ui_failure_summary(Some(failure)),
        "機体が風データの有効領域を離れた。"
    );
    assert_eq!(game_ui_failure_summary(None), "");
    let session = finalized();
    let platform = platform();
    let mut state = GameUiState::default();
    let view = game_ui_view(&state, &context(&session, difficulty(), &platform)).unwrap();
    assert!(
        !view
            .panels
            .iter()
            .flat_map(|panel| &panel.controls)
            .any(|control| control.id == "game-result-technical-content")
    );
    state = update_game_ui(
        &state,
        GameUiAction::ToggleTechnical {},
        &context(&session, difficulty(), &platform),
    )
    .unwrap()
    .state;
    let view = game_ui_view(&state, &context(&session, difficulty(), &platform)).unwrap();
    let SessionSnapshot::Result(outcome) = session.snapshot() else {
        panic!("missing result snapshot")
    };
    assert!(
        matches!(&control(&view, "game-result-technical-content").content, GameUiControlContent::Status { value, .. }
        if value.contains(game_ui_result_reason_label(outcome.reason)) && value.contains("失敗したtickの診断:"))
    );
}

#[test]
fn title_preserves_platform_fault_notification_after_screen_recovery() {
    let session = GameSession::new();
    let before = session.snapshot();
    let mut platform = platform();
    for backend in ["webxr", "phone-vr"] {
        platform.notification =
            format!("{backend} tracking failed; restoring Screen; Screen is active");
        let view = game_ui_view(
            &GameUiState::default(),
            &context(&session, difficulty(), &platform),
        )
        .unwrap();
        assert!(matches!(&control(&view, "game-state").content,
            GameUiControlContent::Status { value, .. } if value == &platform.notification));
        assert_eq!(
            view.panels
                .iter()
                .flat_map(|panel| &panel.controls)
                .filter(|control| matches!(&control.content,
                    GameUiControlContent::Status { value, .. } if value == &platform.notification))
                .count(),
            1
        );
        assert!(!view.description.contains(&platform.notification));
        assert_eq!(session.snapshot(), before);
    }
}

#[test]
fn flight_camera_choices_share_selection_and_admission_in_all_modes() {
    let mut session = GameSession::new();
    session.open_setup().unwrap();
    let mut platform = platform();
    let state = GameUiState::default();
    let update = update_game_ui(
        &state,
        GameUiAction::SetFlightCamera {
            camera: GameUiFlightCamera::Chase,
        },
        &context(&session, difficulty(), &platform),
    )
    .unwrap();
    assert_eq!(update.state.flight_camera, GameUiFlightCamera::Chase);
    assert!(update.effects.is_empty());
    let retained = update_game_ui(
        &update.state,
        GameUiAction::Session {
            command: SessionCommand::Prepare {},
        },
        &context(&session, difficulty(), &platform),
    )
    .unwrap();
    assert_eq!(retained.state.flight_camera, GameUiFlightCamera::Chase);
    let finished = finalized();
    let retry = update_game_ui(
        &retained.state,
        GameUiAction::Session {
            command: SessionCommand::Retry {},
        },
        &context(&finished, difficulty(), &platform),
    )
    .unwrap();
    assert_eq!(retry.state.flight_camera, GameUiFlightCamera::Chase);
    let view = game_ui_view(&retained.state, &context(&session, difficulty(), &platform)).unwrap();
    assert!(matches!(
        &control(&view, "game-flight-camera-chase").content,
        GameUiControlContent::Button {
            presentation: GameUiButtonPresentation::Choice { selected: true, .. },
            ..
        }
    ));
    for mode in [GameUiPresentationMode::Hmd, GameUiPresentationMode::PhoneVr] {
        platform.presentation_mode = mode;
        let view =
            game_ui_view(&retained.state, &context(&session, difficulty(), &platform)).unwrap();
        assert!(matches!(
            &control(&view, "game-flight-camera-chase").content,
            GameUiControlContent::Button {
                presentation: GameUiButtonPresentation::Choice { selected: true, .. },
                ..
            }
        ));
        let selected = update_game_ui(
            &retained.state,
            GameUiAction::SetFlightCamera {
                camera: GameUiFlightCamera::Pilot,
            },
            &context(&session, difficulty(), &platform),
        )
        .unwrap();
        assert_eq!(selected.state.flight_camera, GameUiFlightCamera::Pilot);
        assert!(selected.effects.is_empty());
    }
}

#[test]
fn spatial_menu_frame_and_disabled_fill_follow_the_shared_theme() {
    use crate::xr::*;
    let font = MenuFont {
        family: "sans-serif".into(),
        weight: 400,
        style: MenuFontStyle::Normal,
        generation: 0,
    };
    let session = GameSession::new();
    let platform = platform();
    let state = GameUiState::default();
    let menu_context = context(&session, difficulty(), &platform);
    let mut view = game_ui_view(&state, &menu_context).unwrap();
    let frame = game_ui_frame(&state, &menu_context, &view, view.view_revision).unwrap();
    let viewer = crate::xr::tests::viewer(XrDepthRange::NegativeOneToOne);
    let prepare = |view: &GameUiView| {
        let reply = prepare_game_ui_menu(
            view,
            &frame,
            MenuPreparationInput {
                progress: 0.0,
                generation: 1,
                view_revision: view.view_revision,
                panel_id: &view.panels[0].id,
                viewer: &viewer,
                font: &font,
                locale: "ja",
                font_scale: 1.0,
            },
            &mut SurfaceFontCache::default(),
            |request, _, value| {
                let advance = value.chars().count() as f64 * request.font_meters * 0.5;
                Ok(MenuGlyphMetrics {
                    advance,
                    left: 0.0,
                    right: advance,
                    ascent: request.font_meters * 0.8,
                    descent: request.font_meters * 0.2,
                })
            },
        );
        let MenuLayoutReply::Ready { projection } = reply else {
            panic!("spatial menu did not fit: {reply:?}")
        };
        projection
    };
    let dimmed = |projection: &MenuProjection| {
        projection
            .content
            .items
            .iter()
            .filter(|item| {
                matches!(item, SurfacePaintItem::Rectangle { opacity, .. } if (*opacity - 0.55).abs() < 1.0e-12)
            })
            .count()
    };
    let baseline = prepare(&view);
    // Disable the first button so its painted fill must dim like Screen.
    let disabled_id = view.panels[0]
        .controls
        .iter()
        .find(|control| matches!(control.content, GameUiControlContent::Button { .. }))
        .map(|control| control.id.clone())
        .expect("the menu view has a button");
    for control in &mut view.panels[0].controls {
        if control.id == disabled_id {
            control.enabled = false;
        }
    }
    let projection = prepare(&view);
    assert_eq!(dimmed(&projection), dimmed(&baseline) + 1);
    assert_eq!(projection.frame.len(), 1);
    let SurfacePaintItem::RoundedOutline {
        radius,
        color,
        width_px,
        opacity,
        ..
    } = &projection.frame[0]
    else {
        panic!(
            "the panel frame is a rounded outline: {:?}",
            projection.frame
        );
    };
    assert_eq!(color, &view.theme.panel_border);
    assert_eq!(*opacity, view.theme.panel_border_opacity);
    assert_eq!(*width_px, view.theme.panel_border_width_px);
    let scale = MENU_FONT_METERS / view.theme.body_text.font_size_px;
    assert!((radius - view.layout.frame_radius_px * scale).abs() < 1.0e-12);
}

#[test]
fn ui_scale_enlarges_spatial_menu_and_head_hud_text() {
    use crate::xr::*;
    let font = MenuFont {
        family: "sans-serif".into(),
        weight: 400,
        style: MenuFontStyle::Normal,
        generation: 0,
    };
    let make_measure = || {
        |request: &MenuTextRequest, _: MenuSize, value: &str| {
            let advance = value.chars().count() as f64 * request.font_meters * 0.5;
            Ok(MenuGlyphMetrics {
                advance,
                left: 0.0,
                right: advance,
                ascent: request.font_meters * 0.8,
                descent: request.font_meters * 0.2,
            })
        }
    };
    fn collect_text_sizes(
        items: &[SurfacePaintItem],
        sizes: &mut std::collections::BTreeMap<String, f64>,
    ) {
        for item in items {
            match item {
                SurfacePaintItem::Text {
                    value, font_meters, ..
                } => {
                    sizes.insert(value.clone(), *font_meters);
                }
                SurfacePaintItem::Plot { items, .. } => collect_text_sizes(items, sizes),
                _ => {}
            }
        }
    }
    let text_sizes = |items: &[SurfacePaintItem]| {
        let mut sizes = std::collections::BTreeMap::new();
        collect_text_sizes(items, &mut sizes);
        sizes
    };

    // Spatial menu: font_scale multiplies every painted text size.
    let session = GameSession::new();
    let platform = platform();
    let state = GameUiState::default();
    let menu_context = context(&session, difficulty(), &platform);
    let view = game_ui_view(&state, &menu_context).unwrap();
    let frame = game_ui_frame(&state, &menu_context, &view, view.view_revision).unwrap();
    let viewer = crate::xr::tests::viewer(XrDepthRange::NegativeOneToOne);
    let menu_sizes = |font_scale: f64| {
        let reply = prepare_game_ui_menu(
            &view,
            &frame,
            MenuPreparationInput {
                progress: 0.0,
                generation: 1,
                view_revision: view.view_revision,
                panel_id: &view.panels[0].id,
                viewer: &viewer,
                font: &font,
                locale: "ja",
                font_scale,
            },
            &mut SurfaceFontCache::default(),
            make_measure(),
        );
        let MenuLayoutReply::Ready { projection } = reply else {
            panic!("spatial menu did not fit at font_scale {font_scale}: {reply:?}")
        };
        text_sizes(&projection.content.items)
    };
    let standard = menu_sizes(1.0);
    let enlarged = menu_sizes(2.0);
    assert!(!standard.is_empty());
    let mut compared = 0;
    for (value, size) in &standard {
        if let Some(enlarged_size) = enlarged.get(value) {
            assert!(
                (enlarged_size - size * 2.0).abs() < 1.0e-9,
                "menu text {value:?}: {size} -> {enlarged_size}"
            );
            compared += 1;
        }
    }
    assert!(compared > 0);

    // Head HUD: the same factor on the profile text angle scales its text.
    let session = launched();
    let hud_context = context(&session, difficulty(), &platform);
    let view = game_ui_view(&state, &hud_context).unwrap();
    let frame = game_ui_frame(&state, &hud_context, &view, view.view_revision).unwrap();
    let hud_sizes = |text_height_degrees: f64| {
        let reply = prepare_game_ui_head_hud(
            &view,
            &frame,
            HeadHudPreparationInput {
                view_revision: view.view_revision,
                viewer: &viewer,
                profile: XrHeadHudProfile {
                    text_height_degrees,
                    ..XrHeadHudProfile::default()
                },
                font: &font,
                locale: "ja",
                frame_rate_label: Some("FPS: 60"),
            },
            &mut SurfaceFontCache::default(),
            make_measure(),
        );
        let HeadHudPaintReply::Ready { projection } = reply else {
            panic!("head HUD did not fit at text height {text_height_degrees}: {reply:?}")
        };
        text_sizes(&projection.items)
    };
    let standard = hud_sizes(XrHeadHudProfile::default().text_height_degrees);
    let enlarged = hud_sizes(XrHeadHudProfile::default().text_height_degrees * 2.0);
    let standard_fps = standard["FPS: 60"];
    // The complete HUD still fits at twice the requested text height by
    // stepping the effective height down (0.9 steps, 0.5 floor), so the
    // painted size grows but never reaches the full factor here.
    assert!(
        enlarged["FPS: 60"] > standard_fps * 1.5
            && enlarged["FPS: 60"] <= standard_fps * 2.0 + 1.0e-9,
        "head HUD frame rate text: {standard_fps} -> {}",
        enlarged["FPS: 60"]
    );
}

#[test]
fn display_settings_choices_show_the_current_selection_in_setup_and_pause_settings() {
    use birdman_game_app::display_settings::{
        DISPLAY_SETTING_STEPS, DisplaySettings, UI_SCALE_STEPS,
    };
    let selected = DisplaySettings {
        brightness: 1.25,
        contrast: 0.75,
        saturation: 1.5,
        ui_scale: 1.5,
    };
    let platform = platform();
    let assert_choices = |view: &GameUiView| {
        for (group, group_label, value, steps) in [
            (
                "display-brightness",
                "明るさ",
                selected.brightness,
                DISPLAY_SETTING_STEPS.as_slice(),
            ),
            (
                "display-contrast",
                "コントラスト",
                selected.contrast,
                DISPLAY_SETTING_STEPS.as_slice(),
            ),
            (
                "display-saturation",
                "彩度",
                selected.saturation,
                DISPLAY_SETTING_STEPS.as_slice(),
            ),
            (
                "display-ui-scale",
                "UIスケール",
                selected.ui_scale,
                UI_SCALE_STEPS.as_slice(),
            ),
        ] {
            for (code, step) in steps.iter().enumerate() {
                let found = control(view, &format!("game-setup-select-{group}-{code}"));
                assert!(!found.label.is_empty());
                let GameUiControlContent::Button {
                    action,
                    presentation,
                } = &found.content
                else {
                    panic!("display setting choice must be a button");
                };
                let GameUiButtonPresentation::Choice {
                    group: actual_group,
                    group_label: actual_label,
                    selected: is_selected,
                    ..
                } = presentation
                else {
                    panic!("display setting choice must use choice presentation");
                };
                assert_eq!(actual_group, group);
                assert_eq!(actual_label, group_label);
                assert_eq!(*is_selected, *step == value);
                let GameUiAction::Session {
                    command: SessionCommand::SetDisplaySettings { settings },
                } = action
                else {
                    panic!("display setting choice must carry the session command");
                };
                let expected = match group {
                    "display-brightness" => DisplaySettings {
                        brightness: *step,
                        ..selected
                    },
                    "display-contrast" => DisplaySettings {
                        contrast: *step,
                        ..selected
                    },
                    "display-ui-scale" => DisplaySettings {
                        ui_scale: *step,
                        ..selected
                    },
                    _ => DisplaySettings {
                        saturation: *step,
                        ..selected
                    },
                };
                assert_eq!(*settings, expected);
            }
        }
    };
    let mut session = GameSession::new();
    session.open_setup().unwrap();
    let mut setup_context = context(&session, difficulty(), &platform);
    setup_context.display_settings = selected;
    setup_context.display_settings_notification = "保存済み";
    let view = game_ui_view(&GameUiState::default(), &setup_context).unwrap();
    assert_choices(&view);
    let GameUiControlContent::Status { value, .. } =
        &control(&view, "game-display-settings-storage").content
    else {
        panic!("display settings storage status");
    };
    assert_eq!(value, "保存済み");
    assert!(
        view.panels
            .iter()
            .flat_map(|panel| &panel.sections)
            .any(|section| section.id == "graphics-settings")
    );

    let mut session = launched();
    session.pause(PauseReason::Manual).unwrap();
    let state = GameUiState {
        pause_overlay: GameUiPauseOverlay::Settings,
        ..GameUiState::default()
    };
    let mut pause_context = context(&session, difficulty(), &platform);
    pause_context.display_settings = selected;
    let view = game_ui_view(&state, &pause_context).unwrap();
    assert_choices(&view);
}

#[test]
fn analysis_series_charts_build_for_always_available_kinds() {
    let session = finalized();
    let platform = platform();
    for (chart, series_count) in [
        (GameUiAnalysisChart::Attitude, 3),
        (GameUiAnalysisChart::AngularVelocity, 3),
        (GameUiAnalysisChart::Acceleration, 6),
        (GameUiAnalysisChart::FlowAngles, 2),
        (GameUiAnalysisChart::InputHistory, 9),
        (GameUiAnalysisChart::CenterOfGravity, 4),
        (GameUiAnalysisChart::SinkAndGlide, 2),
        (GameUiAnalysisChart::Wind, 3),
    ] {
        let state = GameUiState {
            result_tab: GameUiResultTab::Analysis,
            analysis_chart: chart,
            analysis_time_seconds: 0.015,
            ..GameUiState::default()
        };
        let view = game_ui_view(&state, &context(&session, difficulty(), &platform)).unwrap();
        let GameUiControlContent::Chart { chart: shown, plot } =
            &control(&view, "game-analysis-plot").content
        else {
            panic!("expected shared plot");
        };
        assert_eq!(*shown, chart);
        assert_eq!(plot.series.len(), series_count, "chart {chart:?}");
        assert!(plot.y_maximum > plot.y_minimum, "chart {chart:?}");
        assert!(
            !plot.cursor_points.is_empty(),
            "chart {chart:?} has cursor points"
        );
        for (cursor, series) in plot.cursor_points.iter().zip(&plot.series) {
            assert_eq!(cursor.color, series.color);
        }
    }
}

#[test]
fn analysis_conditional_charts_follow_record_diagnostics_and_aircraft_supply() {
    let session = finalized();
    let platform = platform();
    let record = session.flight_record().unwrap();
    assert!(
        record
            .samples()
            .iter()
            .all(|sample| sample.tail_wrenches.is_some() && sample.drag_breakdown.is_some())
    );
    let has_button = |view: &GameUiView, id: &str| {
        view.panels
            .iter()
            .flat_map(|panel| &panel.controls)
            .any(|control| control.id == id)
    };
    // The flown record carries tail wrenches and the drag decomposition, but
    // the default context supplies no identified aircraft parameters.
    let state = GameUiState {
        result_tab: GameUiResultTab::Analysis,
        analysis_chart: GameUiAnalysisChart::DragBreakdown,
        analysis_time_seconds: 0.015,
        ..GameUiState::default()
    };
    let view = game_ui_view(&state, &context(&session, difficulty(), &platform)).unwrap();
    assert!(has_button(&view, "game-analysis-tail-torque"));
    assert!(has_button(&view, "game-analysis-drag-breakdown"));
    assert!(!has_button(&view, "game-analysis-kinetic-energy"));
    let GameUiControlContent::Chart { plot, .. } = &control(&view, "game-analysis-plot").content
    else {
        panic!("expected shared plot");
    };
    assert_eq!(plot.series.len(), 3);
    assert_eq!(plot.series[0].points.len(), record.samples().len());

    // Without an aircraft supply, an energy selection falls back to the map.
    let state = GameUiState {
        result_tab: GameUiResultTab::Analysis,
        analysis_chart: GameUiAnalysisChart::KineticEnergy,
        ..GameUiState::default()
    };
    let view = game_ui_view(&state, &context(&session, difficulty(), &platform)).unwrap();
    let GameUiControlContent::Chart { chart: shown, .. } =
        &control(&view, "game-analysis-plot").content
    else {
        panic!("expected shared plot");
    };
    assert_eq!(*shown, GameUiAnalysisChart::Map);

    // With an identified aircraft supply, the energy charts appear and build.
    let model = birdman_game_core::AircraftModel::try_new(
        4.0,
        birdman_game_core::InertiaTensor::diagonal(2.0, 3.0, 4.0).unwrap(),
        1.0,
        -0.2,
        -0.5,
        0.5,
        1.0,
        2.0,
        [0.0; 3],
        [birdman_game_core::TailActuatorLimits::try_new([-0.2, 0.2], 1.0).unwrap(); 2],
    )
    .unwrap();
    let mut supplied = context(&session, difficulty(), &platform);
    supplied.record_aircraft = Some(GameUiRecordAircraft {
        model,
        gravity: birdman_game_core::Gravity::try_new(9.80665).unwrap(),
    });
    for (chart, series_count) in [
        (GameUiAnalysisChart::KineticEnergy, 1),
        (GameUiAnalysisChart::EnergyBalance, 4),
        (GameUiAnalysisChart::EnergyLossRate, 1),
        (GameUiAnalysisChart::LoadFactor, 2),
        (GameUiAnalysisChart::TailTorque, 6),
    ] {
        let state = GameUiState {
            result_tab: GameUiResultTab::Analysis,
            analysis_chart: chart,
            analysis_time_seconds: 0.015,
            ..GameUiState::default()
        };
        let view = game_ui_view(&state, &supplied).unwrap();
        let GameUiControlContent::Chart { chart: shown, plot } =
            &control(&view, "game-analysis-plot").content
        else {
            panic!("expected shared plot");
        };
        assert_eq!(*shown, chart);
        assert_eq!(plot.series.len(), series_count, "chart {chart:?}");
        assert!(plot.y_maximum > plot.y_minimum, "chart {chart:?}");
    }
}

fn out_of_envelope_limits() -> HybridLimits {
    let selected = birdman_game_app::SelectedAircraft::bundled().unwrap();
    let definition = selected.definition();
    let surfaces = definition.surfaces().unwrap();
    let loads = HybridAerodynamicLoad::try_new(
        HybridModel::try_new(definition.polar().unwrap(), &surfaces).unwrap(),
        definition.document().trim.air_density_kg_m3,
        WindField::uniform(NedVector::zero()),
    )
    .unwrap();
    // A velocity directed 0.5 rad below the body axis puts the datum angle
    // of attack outside the static table, as in the core report tests.
    let state = FlightState::try_new(
        NedPoint::try_new(0.0, 0.0, -10.0).unwrap(),
        NedVector::try_new(10.0 * 0.5f64.cos(), 0.0, 10.0 * 0.5f64.sin()).unwrap(),
        UnitQuaternion::IDENTITY,
        BodyVector::try_new(0.0, 0.0, 0.0).unwrap(),
        0.0,
        0.0,
    )
    .unwrap();
    let limits = loads
        .evaluate_hybrid(&state, TailIncidence::neutral())
        .unwrap()
        .limits();
    assert!(limits.contains(HybridLimit::StaticAlpha));
    limits
}

#[test]
fn envelope_limit_subjects_follow_declaration_order_without_duplicates() {
    assert!(game_ui_envelope_limit_subjects(HybridLimits::empty()).is_empty());
    let subjects = game_ui_envelope_limit_subjects(out_of_envelope_limits());
    assert_eq!(subjects.first(), Some(&"迎角"));
    let mut deduped = subjects.clone();
    deduped.dedup();
    assert_eq!(subjects, deduped);
}

#[test]
fn hud_warns_only_while_the_published_state_is_outside_the_validated_envelope() {
    let session = launched();
    let platform = platform();
    let state = GameUiState::default();
    let has_notice = |context: &GameUiContext<'_>| {
        game_ui_view(&state, context)
            .unwrap()
            .hud
            .unwrap()
            .groups
            .iter()
            .flat_map(|group| &group.nodes)
            .any(|node| node.id == "hud-envelope-limit")
    };
    let mut context = context(&session, difficulty(), &platform);
    assert!(!has_notice(&context));
    context.aerodynamic_limits = Some(HybridLimits::empty());
    assert!(!has_notice(&context));
    context.aerodynamic_limits = Some(out_of_envelope_limits());
    assert!(has_notice(&context));
    let view = game_ui_view(&state, &context).unwrap();
    let notice = hud_node(view.hud.as_ref().unwrap(), "hud-envelope-limit");
    assert_eq!(notice.label, "飛行モデル");
    let GameUiHudNodeContent::Text { value, tone } = &notice.content else {
        panic!("envelope notice must be a text node");
    };
    assert_eq!(*tone, GameUiHudTone::Warning);
    assert!(value.starts_with("検証域外（"), "{value}");
    assert!(value.contains("迎角"), "{value}");
}
