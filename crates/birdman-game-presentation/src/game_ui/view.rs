use super::timestamps::saved_at_label;
use super::{catalog, types::*};
use birdman_game_app::application::{FlightFrameError, SessionCommand};
use birdman_game_core::{SessionPhase, SessionReplaySource, SessionSnapshot};
use birdman_game_format::WaterQuality;
use birdman_game_format::{
    AssistanceLevel, DifficultyPreset, HudCue, InformationLevel, WeatherClass,
};

mod result;

const PLAYBACK_TIME_LABEL: &str = "再生時間";
const TITLE_RETURN_LABEL: &str = "タイトルへ戻る";

/// Projects shared menu content, action admission, groups, layout and record charts.
pub fn game_ui_view(
    state: &GameUiState,
    context: &GameUiContext<'_>,
) -> Result<GameUiView, GameUiError> {
    let phase = context.session.snapshot().phase();
    let scene = scene(phase);
    let can_resume = context.resume_available
        && context.flight_failure.is_none()
        && context.platform.renderer_failure.is_none();
    let mut menu = Menu::default();
    let credits_open = state.credits_open
        && matches!(
            phase,
            SessionPhase::Title | SessionPhase::FlightPaused { .. }
        );
    let description = if credits_open {
        "使用しているデータとソフトウェアの出典・利用条件。".to_owned()
    } else {
        description(phase, can_resume, context.flight_failure)
    };
    let pause_description_in_body = matches!(phase, SessionPhase::FlightPaused { .. })
        && !credits_open
        && state.pause_overlay == GameUiPauseOverlay::Menu
        && (context.flight_failure.is_some() || context.platform.notification.is_empty());
    if matches!(phase, SessionPhase::FlightPaused { .. }) && !credits_open {
        flight_camera_choices(&mut menu, state);
    }
    match phase {
        SessionPhase::Title | SessionPhase::FlightPaused { .. } if credits_open => {
            credits(&mut menu, context)
        }
        SessionPhase::Title => {
            notification(&mut menu, context);
            menu.section("title-actions", "", GameUiSectionLayout::Row);
            menu.session(
                "game-title-start",
                "飛行を設定",
                SessionCommand::OpenSetup {},
                GameUiEmphasis::Primary,
                true,
            );
            menu.session(
                "game-title-demo",
                "デモ飛行を見る",
                SessionCommand::EnterAttract {},
                GameUiEmphasis::Normal,
                context.platform.replay_available,
            );
            if context.platform.stored_records_available {
                menu.section("stored-records", "保存記録", GameUiSectionLayout::Column);
                if context.platform.stored_records_retry_available {
                    menu.status(
                        "game-title-records-failed",
                        "",
                        "保存記録の一覧を読み込めない。",
                    );
                    menu.platform(
                        "game-title-retry-records",
                        "保存記録の一覧を再試行",
                        GameUiPlatformCommand::RetryStoredRecords {},
                        true,
                    );
                }
                for record in context.platform.stored_records.iter() {
                    menu.platform(
                        &format!("game-title-open-record-{}", record.id),
                        &format!(
                            "{}記録 #{} · {}",
                            if record.personal_best {
                                "自己ベスト · "
                            } else {
                                ""
                            },
                            record.id,
                            saved_at_label(&record.saved_at)
                        ),
                        GameUiPlatformCommand::OpenStoredRecord { id: record.id },
                        true,
                    );
                }
                menu.automatic_sections();
            }
            menu.section("presentation-actions", "VR", GameUiSectionLayout::Row);
            menu.platform(
                "boot-enter-hmd",
                if context.platform.hmd_available {
                    "VRヘッドセットで表示"
                } else {
                    "VRヘッドセットは利用できない"
                },
                GameUiPlatformCommand::SetPresentation {
                    mode: GameUiPresentationMode::Hmd,
                },
                context.platform.hmd_available,
            );
            menu.platform(
                "boot-enter-phone-vr",
                if context.platform.phone_vr_available {
                    "スマートフォンVRで表示"
                } else {
                    "スマートフォンVRは利用できない"
                },
                GameUiPlatformCommand::SetPresentation {
                    mode: GameUiPresentationMode::PhoneVr,
                },
                context.platform.phone_vr_available,
            );
            if context.platform.presentation_mode == GameUiPresentationMode::PhoneVr {
                menu.platform(
                    "boot-recenter-phone-tracking",
                    "頭部追跡を再設定",
                    GameUiPlatformCommand::RecenterPhoneTracking {},
                    context.platform.phone_vr_available,
                );
            }
            if context.platform.presentation_mode != GameUiPresentationMode::Screen {
                menu.platform(
                    "boot-recenter-menu",
                    "メニューを正面に配置",
                    GameUiPlatformCommand::RecenterMenu {},
                    context.platform.menu_recenter_available,
                );
                menu.platform(
                    "boot-exit-vr",
                    "VRを終了",
                    GameUiPlatformCommand::SetPresentation {
                        mode: GameUiPresentationMode::Screen,
                    },
                    true,
                );
            }
            menu.section("credits-navigation", "", GameUiSectionLayout::Row);
            menu.action(
                "game-credits-open",
                "クレジット・利用条件",
                GameUiAction::SetCredits { open: true },
                true,
            );
        }
        SessionPhase::FlightSetup => {
            menu.section("flight-actions", "", GameUiSectionLayout::Row);
            menu.session(
                "game-setup-start",
                "飛行準備へ進む",
                SessionCommand::Prepare {},
                GameUiEmphasis::Primary,
                context.controller_pair_diagnostic.is_none(),
            );
            menu.session(
                "game-setup-back",
                "← タイトルへ",
                SessionCommand::ReturnToTitle {},
                GameUiEmphasis::Secondary,
                true,
            );
            menu.automatic_sections();
            setup(&mut menu, context);
            flight_camera_choices(&mut menu, state);
            feedback(&mut menu, context);
        }
        SessionPhase::BriefingPreparing
        | SessionPhase::BriefingReady
        | SessionPhase::BriefingFailed { .. } => {
            briefing(&mut menu, context, phase);
            match phase {
                SessionPhase::BriefingReady => menu.session(
                    "game-briefing-start",
                    "発進カウントダウンを開始",
                    SessionCommand::StartCountdown {},
                    GameUiEmphasis::Primary,
                    context.presentation_available,
                ),
                SessionPhase::BriefingFailed { .. } => menu.session(
                    "game-briefing-retry",
                    "準備を再試行",
                    SessionCommand::RetryBriefing {},
                    GameUiEmphasis::Primary,
                    true,
                ),
                _ => {}
            }
            menu.session(
                if matches!(phase, SessionPhase::BriefingFailed { .. }) {
                    "game-failed-setup"
                } else {
                    "game-briefing-cancel"
                },
                if matches!(phase, SessionPhase::BriefingFailed { .. }) {
                    "設定へ戻る"
                } else {
                    "← 設定を変更"
                },
                SessionCommand::CancelBriefing {},
                GameUiEmphasis::Secondary,
                true,
            );
            menu.disclosure(state.technical_open);
            if state.technical_open {
                menu.status(
                    "game-briefing-technical-content",
                    "技術情報",
                    &technical_configuration(context),
                );
            }
            if !matches!(phase, SessionPhase::BriefingFailed { .. }) {
                feedback(&mut menu, context);
            }
        }
        SessionPhase::Countdown { .. } => {
            menu.section("flight-actions", "", GameUiSectionLayout::Row);
            menu.session(
                "game-countdown-cancel",
                "発進を取消",
                SessionCommand::CancelCountdown {},
                GameUiEmphasis::Normal,
                true,
            );
        }
        SessionPhase::FlightRunning => {
            if super::touch::available(&context.platform, phase) {
                menu.section("flight-touch", "", GameUiSectionLayout::Column);
                menu.controls.extend(super::touch::controls(
                    context,
                    &layout(state, context, phase)?,
                )?);
            }
            menu.section("flight-actions", "", GameUiSectionLayout::Row);
            menu.action(
                "game-flight-camera-toggle",
                &format!("視点: {}", state.flight_camera.label()),
                GameUiAction::SetFlightCamera {
                    camera: state.flight_camera.toggled(),
                },
                true,
            );
            if context.platform.renderer_failure.is_none() {
                menu.session(
                    "game-flight-pause",
                    "一時停止",
                    SessionCommand::Pause {},
                    GameUiEmphasis::Normal,
                    true,
                );
            }
            menu.session(
                "game-flight-abort",
                "飛行を終了",
                SessionCommand::Abort {},
                GameUiEmphasis::Normal,
                true,
            );
        }
        SessionPhase::FlightPaused { .. } => match state.pause_overlay {
            GameUiPauseOverlay::Menu => {
                menu.section("flight-status", "", GameUiSectionLayout::Column);
                menu.status(
                    if context.flight_failure.is_some() {
                        "game-flight-recovery"
                    } else {
                        "game-state"
                    },
                    "",
                    if pause_description_in_body {
                        &description
                    } else {
                        &context.platform.notification
                    },
                );
                if context.flight_failure.is_some() && !context.platform.notification.is_empty() {
                    menu.status("game-state", "", &context.platform.notification);
                }
                menu.section("flight-actions", "", GameUiSectionLayout::Row);
                menu.session(
                    "game-flight-resume",
                    "飛行を再開",
                    SessionCommand::Resume {},
                    GameUiEmphasis::Normal,
                    can_resume,
                );
                menu.action(
                    "game-pause-open-settings",
                    "描画設定",
                    GameUiAction::SetPauseOverlay {
                        overlay: GameUiPauseOverlay::Settings,
                    },
                    true,
                );
                menu.action(
                    "game-pause-open-help",
                    "操作方法",
                    GameUiAction::SetPauseOverlay {
                        overlay: GameUiPauseOverlay::Help,
                    },
                    true,
                );
                menu.session(
                    "game-paused-abort",
                    "飛行を終了",
                    SessionCommand::Abort {},
                    GameUiEmphasis::Normal,
                    true,
                );
                menu.action(
                    "game-credits-open",
                    "クレジット・利用条件",
                    GameUiAction::SetCredits { open: true },
                    true,
                );
            }
            GameUiPauseOverlay::Settings => {
                menu.status(
                    "game-pause-settings-info",
                    "描画設定",
                    "画質を調整する。飛行条件を変更する場合は、飛行を終了して設定画面へ戻る。",
                );
                water_quality(&mut menu, context);
                screen_render_scale(&mut menu, context);
                display_settings(&mut menu, context);
                menu.section("flight-actions", "", GameUiSectionLayout::Row);
                menu.action(
                    "game-pause-settings-back",
                    "一時停止メニューへ戻る",
                    GameUiAction::SetPauseOverlay {
                        overlay: GameUiPauseOverlay::Menu,
                    },
                    true,
                );
            }
            GameUiPauseOverlay::Help => {
                menu.status(
                    "game-pause-help-info",
                    "操縦方法",
                    &catalog::flight_control_instructions(context.keyboard_controls.invert_pitch),
                );
                menu.section("flight-actions", "", GameUiSectionLayout::Row);
                menu.action(
                    "game-pause-help-back",
                    "一時停止メニューへ戻る",
                    GameUiAction::SetPauseOverlay {
                        overlay: GameUiPauseOverlay::Menu,
                    },
                    true,
                );
            }
        },
        SessionPhase::Result => result::result(&mut menu, state, context)?,
        SessionPhase::Replay => {
            notification(&mut menu, context);
            if !context.aircraft_replay_available {
                menu.status(
                    "game-replay-aircraft-required",
                    "",
                    "この記録の機体JSONを読み込むと映像を再生できる。",
                );
            }
            replay(&mut menu, state, context)?;
            graphics_settings(&mut menu, context);
            logs(&mut menu, context);
        }
        SessionPhase::Attract => {
            menu.status(
                "game-attract-status",
                "再生状態",
                if !context.platform.notification.is_empty() {
                    context.platform.notification.as_str()
                } else if context
                    .session
                    .playback_clock()
                    .is_some_and(|clock| clock.is_playing())
                {
                    "自動再生中"
                } else {
                    "一時停止中"
                },
            );
            if let (Some(clock), Some(record)) = (context.session.playback_clock(), context.record)
            {
                let duration = record.duration_seconds().map_err(GameUiError::Record)?;
                menu.live_status(
                    "game-attract-time",
                    PLAYBACK_TIME_LABEL,
                    &format!("{:.2} / {duration:.2} s", clock.time_seconds()),
                    GameUiReadoutSource::PlaybackTime,
                );
                let summary = record.summary().map_err(GameUiError::Record)?;
                menu.live_status(
                    "game-attract-distance",
                    "確定距離 / 保存時刻",
                    &format!(
                        "{} · t {:.2} s",
                        summary.score.map_or_else(
                            || "距離未記録".to_owned(),
                            |score| format!("{:.1} m", score.course_parallel_m())
                        ),
                        clock.time_seconds()
                    ),
                    GameUiReadoutSource::PlaybackSummary,
                );
            }
            menu.session(
                "game-attract-return",
                TITLE_RETURN_LABEL,
                SessionCommand::LeaveAttract {},
                GameUiEmphasis::Normal,
                true,
            );
        }
    }
    if matches!(
        phase,
        SessionPhase::FlightRunning | SessionPhase::FlightPaused { .. }
    ) {
        menu.section("flight-diagnostics", "", GameUiSectionLayout::Column);
        if let Some(failure) = context.flight_failure {
            menu.status(
                "game-flight-failure-cause",
                "停止理由",
                driver_failure_reason(failure),
            );
        }
        if let Some(cause) = &context.platform.head_hud_failure {
            menu.status(
                "game-head-hud-unavailable",
                "Head HUDを表示できない",
                &format!("計器表示用resourceを利用できない。原因: {cause}"),
            );
        }
    }
    if let Some(cause) = &context.platform.renderer_failure {
        menu.section(
            "renderer-recovery",
            "描画の回復",
            GameUiSectionLayout::Column,
        );
        menu.status("game-renderer-stopped", "描画停止", cause);
        menu.platform(
            "game-renderer-reload",
            "ゲームを再読み込み",
            GameUiPlatformCommand::ReloadApplication {},
            true,
        );
    }
    menu.sections.retain(|section| {
        menu.controls
            .iter()
            .any(|control| control.section == section.id)
    });
    if context.platform.operation_pending {
        for control in &mut menu.controls {
            if !matches!(
                control.content,
                GameUiControlContent::Status { .. }
                    | GameUiControlContent::Chart { .. }
                    | GameUiControlContent::Button {
                        action: GameUiAction::Platform {
                            command: GameUiPlatformCommand::ReloadApplication {},
                        },
                        ..
                    }
            ) {
                control.enabled = false;
            }
        }
    }
    let flight_panel = phase == SessionPhase::FlightRunning;
    let expanded_head_failure = flight_panel && context.platform.head_hud_failure.is_some();
    let expanded_renderer_failure = flight_panel && context.platform.renderer_failure.is_some();
    let spatial_height = match (expanded_head_failure, expanded_renderer_failure) {
        (true, true) => 0.80,
        (false, true) => 0.65,
        (true, false) => 0.50,
        (false, false) => 0.25,
    };
    let layout = layout(state, context, phase)?;
    let mut view = GameUiView {
        interaction_scope: String::new(),
        schema_version: GAME_UI_SCHEMA_VERSION,
        view_revision: 0,
        selections: state.clone(),
        scene,
        title: if credits_open {
            "クレジット・利用条件"
        } else if phase == SessionPhase::Attract {
            "デモ飛行"
        } else {
            title(scene)
        }
        .to_owned(),
        description: if pause_description_in_body {
            String::new()
        } else {
            description
        },
        active_overlay: if credits_open {
            Some(GameUiOverlay::Credits)
        } else if matches!(phase, SessionPhase::FlightPaused { .. }) {
            Some(match state.pause_overlay {
                GameUiPauseOverlay::Menu => GameUiOverlay::Pause,
                GameUiPauseOverlay::Settings => GameUiOverlay::PauseSettings,
                GameUiPauseOverlay::Help => GameUiOverlay::PauseHelp,
            })
        } else {
            None
        },
        back_action: None,
        panels: vec![GameUiPanel {
            id: "game-flow".to_owned(),
            title: String::new(),
            anchor: GameUiAnchor::Menu,
            local_position: if flight_panel {
                [0.0, -0.995 - spatial_height / 2.0, 0.0]
            } else {
                [0.0; 3]
            },
            size: if flight_panel {
                [0.62, spatial_height]
            } else {
                [2.4, 1.8]
            },
            sections: menu.sections,
            controls: menu.controls,
        }],
        layout,
        theme: theme(context.platform.viewport.root_font_size),
        hud: if credits_open {
            None
        } else {
            super::hud::game_ui_hud(state, context)?
        },
        countdown: super::hud::game_ui_countdown(context),
    };
    view.back_action = view.resolve_back_action();
    view.interaction_scope = match scene {
        GameUiScene::Result => format!(
            "{scene:?}:{:?}:{:?}:{:?}",
            view.active_overlay, state.result_tab, state.analysis_chart
        ),
        GameUiScene::Replay => format!(
            "{scene:?}:{:?}:{:?}:{:?}",
            view.active_overlay, state.replay_view, state.analysis_chart
        ),
        _ => format!("{scene:?}:{:?}", view.active_overlay),
    };
    Ok(view)
}

#[derive(Default)]
struct Menu {
    controls: Vec<GameUiControl>,
    sections: Vec<GameUiSection>,
    active_section: Option<String>,
}

impl Menu {
    fn section(&mut self, id: &str, label: &str, layout: GameUiSectionLayout) {
        if !self.sections.iter().any(|section| section.id == id) {
            self.sections.push(GameUiSection {
                id: id.to_owned(),
                label: label.to_owned(),
                layout,
            });
        }
        self.active_section = Some(id.to_owned());
    }

    fn automatic_sections(&mut self) {
        self.active_section = None;
    }

    fn push(
        &mut self,
        id: &str,
        label: &str,
        enabled: bool,
        section: &str,
        content: GameUiControlContent,
    ) {
        let section = self.active_section.as_deref().unwrap_or(section);
        if !self.sections.iter().any(|existing| existing.id == section) {
            let (heading, layout) = match &content {
                GameUiControlContent::Button {
                    presentation: GameUiButtonPresentation::Choice { group_label, .. },
                    ..
                } => (group_label.clone(), GameUiSectionLayout::ChoiceGrid),
                _ => (String::new(), GameUiSectionLayout::Column),
            };
            self.sections.push(GameUiSection {
                id: section.to_owned(),
                label: heading,
                layout,
            });
        }
        self.controls.push(GameUiControl {
            id: id.to_owned(),
            label: label.to_owned(),
            display_label: game_ui_display_label(label, &content),
            enabled,
            section: section.to_owned(),
            content,
        });
    }
    fn status(&mut self, id: &str, label: &str, value: &str) {
        self.live_status(id, label, value, GameUiReadoutSource::Static);
    }

    fn live_status(&mut self, id: &str, label: &str, value: &str, source: GameUiReadoutSource) {
        self.push(
            id,
            label,
            false,
            id,
            GameUiControlContent::Status {
                emphasis: GameUiEmphasis::Normal,
                source,
                value: value.to_owned(),
            },
        );
    }
    fn action(&mut self, id: &str, label: &str, action: GameUiAction, enabled: bool) {
        self.push(
            id,
            label,
            enabled,
            id,
            GameUiControlContent::Button {
                action,
                presentation: GameUiButtonPresentation::Action {
                    emphasis: GameUiEmphasis::Normal,
                },
            },
        );
    }
    fn session(
        &mut self,
        id: &str,
        label: &str,
        command: SessionCommand,
        emphasis: GameUiEmphasis,
        enabled: bool,
    ) {
        self.push(
            id,
            label,
            enabled,
            id,
            GameUiControlContent::Button {
                action: GameUiAction::Session { command },
                presentation: GameUiButtonPresentation::Action { emphasis },
            },
        );
    }
    fn platform(&mut self, id: &str, label: &str, command: GameUiPlatformCommand, enabled: bool) {
        self.action(id, label, GameUiAction::Platform { command }, enabled);
    }
    fn choice(
        &mut self,
        group: &str,
        group_label: &str,
        definition: (&str, u32, &str),
        command: SessionCommand,
        selected: bool,
    ) {
        let (label, code, description) = definition;
        self.push(
            &format!("game-setup-select-{group}-{code}"),
            label,
            true,
            group,
            GameUiControlContent::Button {
                action: GameUiAction::Session { command },
                presentation: GameUiButtonPresentation::Choice {
                    group: group.to_owned(),
                    group_label: group_label.to_owned(),
                    selected,
                    description: if selected {
                        description.chars().take(30).collect()
                    } else {
                        String::new()
                    },
                },
            },
        );
    }
    fn disclosure(&mut self, expanded: bool) {
        self.push(
            "game-briefing-technical",
            "技術情報",
            true,
            "technical",
            GameUiControlContent::Button {
                action: GameUiAction::ToggleTechnical {},
                presentation: GameUiButtonPresentation::Disclosure { expanded },
            },
        );
    }
}

fn flight_camera_choices(menu: &mut Menu, state: &GameUiState) {
    menu.section("flight-camera", "視点", GameUiSectionLayout::ChoiceGrid);
    for (id, camera) in [
        ("pilot", GameUiFlightCamera::Pilot),
        ("chase", GameUiFlightCamera::Chase),
    ] {
        menu.push(
            &format!("game-flight-camera-{id}"),
            camera.label(),
            true,
            "flight-camera",
            GameUiControlContent::Button {
                action: GameUiAction::SetFlightCamera { camera },
                presentation: GameUiButtonPresentation::Choice {
                    group: "flight-camera".to_owned(),
                    group_label: "視点".to_owned(),
                    selected: state.flight_camera == camera,
                    description: String::new(),
                },
            },
        );
    }
    menu.automatic_sections();
}

fn setup(menu: &mut Menu, context: &GameUiContext<'_>) {
    menu.section("aircraft", "機体", GameUiSectionLayout::Column);
    menu.status("game-setup-aircraft", "選択中", context.aircraft_name);
    if !context.aircraft_notification.is_empty() {
        menu.status(
            "game-setup-aircraft-notification",
            "",
            context.aircraft_notification,
        );
    }
    menu.platform(
        "game-setup-load-aircraft",
        "機体JSONを読み込む",
        GameUiPlatformCommand::LoadConfiguration {
            document: birdman_game_format::ConfigurationDocumentKind::Aircraft,
        },
        true,
    );
    menu.platform(
        "game-setup-delete-aircraft",
        "読み込んだ機体を削除する",
        GameUiPlatformCommand::DeleteConfiguration {
            document: birdman_game_format::ConfigurationDocumentKind::Aircraft,
        },
        context.aircraft_can_delete,
    );
    menu.automatic_sections();
    menu.section("controller", "制御設定", GameUiSectionLayout::Column);
    menu.status("game-setup-controller", "選択中", context.controller_name);
    if !context.controller_notification.is_empty() {
        menu.status(
            "game-setup-controller-notification",
            "",
            context.controller_notification,
        );
    }
    menu.platform(
        "game-setup-load-controller",
        "制御設定JSONを読み込む",
        GameUiPlatformCommand::LoadConfiguration {
            document: birdman_game_format::ConfigurationDocumentKind::Controller,
        },
        true,
    );
    menu.platform(
        "game-setup-delete-controller",
        "読み込んだ制御設定を削除する",
        GameUiPlatformCommand::DeleteConfiguration {
            document: birdman_game_format::ConfigurationDocumentKind::Controller,
        },
        context.controller_can_delete,
    );
    menu.status(
        "game-setup-controller-execution",
        "実行方式",
        context.controller_execution_name,
    );
    if !context.controller_execution_notification.is_empty() {
        menu.status(
            "game-setup-controller-execution-notification",
            "",
            context.controller_execution_notification,
        );
    }
    menu.platform(
        "game-setup-load-controller-execution",
        "制御プログラム・接続設定を読み込む",
        GameUiPlatformCommand::LoadConfiguration {
            document: birdman_game_format::ConfigurationDocumentKind::ControllerExecution,
        },
        true,
    );
    menu.platform(
        "game-setup-delete-controller-execution",
        "組み込み制御に戻す",
        GameUiPlatformCommand::DeleteConfiguration {
            document: birdman_game_format::ConfigurationDocumentKind::ControllerExecution,
        },
        context.controller_execution_can_delete,
    );
    if let Some(diagnostic) = &context.controller_pair_diagnostic {
        menu.status("game-setup-controller-pair", "開始条件", diagnostic);
    }
    if let Some(status) = &context.controller_execution_status {
        menu.status("game-controller-execution-status", "制御器", status);
    }
    menu.automatic_sections();
    let difficulty = context.difficulty;
    progress(menu, SessionPhase::FlightSetup);
    menu.section(
        "flight-settings",
        "フライト条件",
        GameUiSectionLayout::Column,
    );
    menu.status(
        "game-setup-flight-settings",
        "",
        if difficulty.preset_label() == DifficultyPreset::Custom {
            "カスタム · プリセットから変更済み"
        } else {
            "プリセットでまとめて設定するか、各項目を選択する。"
        },
    );
    menu.automatic_sections();
    for preset in [
        DifficultyPreset::Beginner,
        DifficultyPreset::Standard,
        DifficultyPreset::Expert,
        DifficultyPreset::Realistic,
    ] {
        menu.choice(
            "preset",
            "プリセット",
            catalog::preset(preset),
            SessionCommand::SelectPreset { preset },
            difficulty.preset_label() == preset,
        );
    }
    for information in [
        InformationLevel::Full,
        InformationLevel::Standard,
        InformationLevel::Minimal,
        InformationLevel::Realistic,
        InformationLevel::Custom,
    ] {
        menu.choice(
            "information",
            "表示情報",
            catalog::information(information),
            SessionCommand::SelectInformation { information },
            difficulty.information() == information,
        );
    }
    if difficulty.information() == InformationLevel::Custom {
        let profile = difficulty.hud_profile();
        for (id, label, cue, value) in [
            (
                "telemetry",
                "速度・高度・距離・時間",
                HudCue::Telemetry,
                profile.telemetry(),
            ),
            (
                "attitude",
                "姿勢・方位",
                HudCue::Attitude,
                profile.attitude(),
            ),
            ("wind", "風", HudCue::Wind, profile.wind()),
            (
                "flight-path",
                "飛行経路指示",
                HudCue::FlightPath,
                profile.flight_path(),
            ),
            (
                "angle-of-attack",
                "迎角",
                HudCue::AngleOfAttack,
                profile.angle_of_attack(),
            ),
            (
                "warnings",
                "通常警告（未対応）",
                HudCue::Warnings,
                profile.warnings(),
            ),
        ] {
            menu.push(
                &format!("game-setup-information-{id}"),
                label,
                cue != HudCue::Warnings,
                "information-cues",
                GameUiControlContent::Toggle { cue, value },
            );
        }
    }
    for assistance in [
        AssistanceLevel::Strong,
        AssistanceLevel::Assisted,
        AssistanceLevel::Manual,
    ] {
        let (base, code, description) = catalog::assistance(assistance);
        let label = if assistance == AssistanceLevel::Assisted {
            context.controller_shared_authority.map_or_else(
                || base.to_owned(),
                |authority| format!("混合（FBW {:.0}%）", authority * 100.0),
            )
        } else {
            base.to_owned()
        };
        menu.choice(
            "assistance",
            "操縦支援",
            (&label, code, description),
            SessionCommand::SelectAssistance { assistance },
            difficulty.assistance() == assistance
                || assistance == AssistanceLevel::Assisted
                    && difficulty.assistance() == AssistanceLevel::Light,
        );
    }
    for weather in [
        WeatherClass::Calm,
        WeatherClass::Mild,
        WeatherClass::Typical,
        WeatherClass::Challenging,
        WeatherClass::NearLimit,
    ] {
        menu.choice(
            "weather",
            "気象条件",
            catalog::weather(weather),
            SessionCommand::SelectWeather { weather },
            difficulty.weather() == weather,
        );
    }
    menu.status(
        "game-weather-conditions",
        "気象",
        context.environment_readout,
    );
    let keyboard = context.keyboard_controls;
    for (inverted, label) in [
        (false, "直接（↑ / Wで機首上げ）"),
        (true, "反転（↓ / Sで機首上げ）"),
    ] {
        menu.choice(
            "keyboard-pitch",
            "キーボードの上下軸",
            (label, u32::from(inverted), ""),
            SessionCommand::SetKeyboardControls {
                settings: birdman_game_app::flight_input::KeyboardControlSettings {
                    invert_pitch: inverted,
                    ..keyboard
                },
            },
            keyboard.invert_pitch == inverted,
        );
    }
    if !context.keyboard_controls_notification.is_empty() {
        menu.status(
            "game-keyboard-controls-storage",
            "設定の保存",
            context.keyboard_controls_notification,
        );
    }
    for (code, seconds) in [(0, 0.1), (1, 0.25), (2, 0.5), (3, 1.0), (4, 2.0)] {
        menu.choice(
            "keyboard-ramp",
            "キーボード操縦の応答時間",
            (&format!("{seconds} 秒"), code, ""),
            SessionCommand::SetKeyboardControls {
                settings: birdman_game_app::flight_input::KeyboardControlSettings {
                    ramp_seconds: seconds,
                    ..keyboard
                },
            },
            keyboard.ramp_seconds == seconds,
        );
    }
    for (curve, label) in [
        (
            birdman_game_app::flight_input::KeyboardResponseCurve::Linear,
            "線形",
        ),
        (
            birdman_game_app::flight_input::KeyboardResponseCurve::Smoothstep,
            "滑らか",
        ),
    ] {
        menu.choice(
            "keyboard-curve",
            "応答曲線",
            (
                label,
                u32::from(
                    curve == birdman_game_app::flight_input::KeyboardResponseCurve::Smoothstep,
                ),
                "",
            ),
            SessionCommand::SetKeyboardControls {
                settings: birdman_game_app::flight_input::KeyboardControlSettings {
                    curve,
                    ..keyboard
                },
            },
            keyboard.curve == curve,
        );
    }
    for (code, sensitivity) in [(0, 0.25), (1, 0.5), (2, 0.75), (3, 1.0)] {
        menu.choice(
            "keyboard-sensitivity",
            "舵要求の上限",
            (&format!("{:.0}%", sensitivity * 100.0), code, ""),
            SessionCommand::SetKeyboardControls {
                settings: birdman_game_app::flight_input::KeyboardControlSettings {
                    sensitivity,
                    ..keyboard
                },
            },
            keyboard.sensitivity == sensitivity,
        );
    }
    for (code, rate) in [(0, 0.1), (1, 0.2), (2, 0.4), (3, 0.8)] {
        menu.choice(
            "keyboard-pilot-rate",
            "パイロット目標位置の移動速度",
            (&format!("{rate} m/s"), code, ""),
            SessionCommand::SetKeyboardControls {
                settings: birdman_game_app::flight_input::KeyboardControlSettings {
                    pilot_target_rate_mps: rate,
                    ..keyboard
                },
            },
            keyboard.pilot_target_rate_mps == rate,
        );
    }
    graphics_settings(menu, context);
}

/// Shared graphics settings section used by flight setup and replay.
fn graphics_settings(menu: &mut Menu, context: &GameUiContext<'_>) {
    menu.section(
        "graphics-settings",
        "グラフィックス",
        GameUiSectionLayout::Column,
    );
    menu.status(
        "game-setup-graphics-info",
        "",
        "画質を自動調整するか、好みの品質を選択する。",
    );
    water_quality(menu, context);
    screen_render_scale(menu, context);
    display_settings(menu, context);
}

fn briefing(menu: &mut Menu, context: &GameUiContext<'_>, phase: SessionPhase) {
    progress(menu, phase);
    menu.status(
        "game-briefing-conditions",
        "飛行条件",
        &format!(
            "プリセット: {}\n表示情報: {}\n操縦支援: {}\n気象: {}",
            catalog::preset(context.preset).0,
            catalog::information(context.difficulty.information()).0,
            assistance_description(context),
            catalog::weather(context.difficulty.weather()).0
        ),
    );
    menu.status(
        "game-weather-conditions",
        "気象",
        context.environment_readout,
    );
    menu.status(
        "game-briefing-controls",
        "操縦",
        &catalog::flight_control_instructions(context.keyboard_controls.invert_pitch),
    );
    menu.status(
        "game-briefing-readiness",
        "",
        match phase {
            SessionPhase::BriefingReady => "✓ 発進準備完了",
            SessionPhase::BriefingFailed { .. } if !context.platform.notification.is_empty() => {
                &context.platform.notification
            }
            SessionPhase::BriefingFailed { .. } => {
                "準備に失敗した。再試行または設定変更を選択する。"
            }
            _ => "飛行条件を確認し、必要なデータを準備している。",
        },
    );
}

fn progress(menu: &mut Menu, phase: SessionPhase) {
    menu.status(
        "game-preparation-progress",
        "発進までの手順",
        match phase {
            SessionPhase::FlightSetup => "● 設定 ─ ○ 確認 ─ ○ 発進",
            _ => "✓ 設定 ─ ● 確認 ─ ○ 発進",
        },
    );
}

fn feedback(menu: &mut Menu, context: &GameUiContext<'_>) {
    if !context.platform.notification.is_empty() {
        menu.status(
            "game-preparation-feedback",
            "通知",
            &context.platform.notification,
        );
    }
}

fn credits(menu: &mut Menu, context: &GameUiContext<'_>) {
    menu.section("credits-navigation", "", GameUiSectionLayout::Row);
    menu.action(
        "game-credits-close",
        "← メニューへ戻る",
        GameUiAction::SetCredits { open: false },
        true,
    );
    for (id, label, value) in [
        (
            "project",
            "ソースコード",
            "pr-simulator-game-1 · MIT License\nhttps://github.com/tokutori/pr-simulator-game-1\n第三者のデータ・ソフトウェアには、それぞれの利用条件を適用する。",
        ),
        (
            "osm",
            "湖岸・島・地物",
            "© OpenStreetMap contributors · ODbL 1.0\n琵琶湖の湖岸・島・陸水区分・周辺地物を抽出し、簡略化して使用している。\nhttps://www.openstreetmap.org/copyright",
        ),
        (
            "jaxa",
            "地形標高",
            "AW3D30 v3.2 · JAXA\n研究データを加工して描画用地形を作成した。測量・航法には使用しない。商用利用にはJAXAへの事前通知が必要である。\nhttps://earth.jaxa.jp/en/data/policy/",
        ),
        (
            "copernicus",
            "標高の欠測補完",
            "produced using Copernicus WorldDEM-30 © DLR e.V. 2010-2014 and © Airbus Defence and Space GmbH 2014-2018 provided under COPERNICUS by the European Union and ESA; all rights reserved.\n元の標高データを抽出・補間し、位置合わせを行って、描画用地形の欠測補完に使用した。\nThe organisations in charge of the Copernicus programme by law or by delegation do not incur any liability for any use of the Copernicus WorldDEM-30.\nhttps://documentation.dataspace.copernicus.eu/APIs/SentinelHub/Data/DEM/resources/license/License-COPDEM-30.pdf",
        ),
        (
            "jma",
            "標準気象の参考資料",
            "出典：気象庁ホームページ。\n彦根の月平年値を加工し、pr-simulator-game-1が仮定に基づくゲーム用環境を作成した。実測の湖上気象や波浪ではない。\nhttps://www.jma.go.jp/jma/kishou/info/coment.html",
        ),
        (
            "shiraishi",
            "沖の白石",
            "高島市が公開した岩の個数と高さの情報を、描画用形状の参考にした。個々の岩の高さは視覚上の推定である。写真は使用していない。\nhttps://www.city.takashima.lg.jp/",
        ),
        (
            "font",
            "日本語フォント",
            include_str!("../../../../assets/fonts/MPLUS1p-OFL.txt"),
        ),
        (
            "dependencies",
            "その他のソフトウェア",
            "共有Rustライブラリの利用条件はHTMLとして保存できる。\nWeb: Three.js・Snabbdom（MIT）\nNative: BevyとNative専用依存の完全な利用条件は配布物のTHIRD-PARTY-LICENSES.htmlを参照する。\nデータ・画像・フォントの一覧と出典:\nhttps://github.com/tokutori/pr-simulator-game-1/blob/main/THIRD_PARTY_DATA.md",
        ),
    ] {
        menu.section(&format!("credits-{id}"), label, GameUiSectionLayout::Column);
        menu.status(&format!("game-credits-{id}"), "", value);
    }
    menu.platform(
        "game-credits-save-rust-licenses",
        "共有Rustライブラリの利用条件を保存",
        GameUiPlatformCommand::DownloadSoftwareLicenses {},
        context.platform.flight_log_available,
    );
}

fn display_settings(menu: &mut Menu, context: &GameUiContext<'_>) {
    use birdman_game_app::display_settings::{DISPLAY_SETTING_STEPS, UI_SCALE_STEPS};
    let current = context.display_settings;
    if !context.display_settings_notification.is_empty() {
        menu.status(
            "game-display-settings-storage",
            "表示設定の保存",
            context.display_settings_notification,
        );
    }
    for (index, (group, group_label, value)) in [
        ("display-brightness", "明るさ", current.brightness),
        ("display-contrast", "コントラスト", current.contrast),
        ("display-saturation", "彩度", current.saturation),
    ]
    .into_iter()
    .enumerate()
    {
        for (code, step) in DISPLAY_SETTING_STEPS.iter().enumerate() {
            let mut settings = current;
            match index {
                0 => settings.brightness = *step,
                1 => settings.contrast = *step,
                _ => settings.saturation = *step,
            }
            menu.choice(
                group,
                group_label,
                (display_setting_step_label(*step), code as u32, ""),
                SessionCommand::SetDisplaySettings { settings },
                value == *step,
            );
        }
    }
    for (code, step) in UI_SCALE_STEPS.iter().enumerate() {
        let mut settings = current;
        settings.ui_scale = *step;
        menu.choice(
            "display-ui-scale",
            "UIスケール",
            (ui_scale_step_label(*step), code as u32, ""),
            SessionCommand::SetDisplaySettings { settings },
            current.ui_scale == *step,
        );
    }
}

fn ui_scale_step_label(step: f64) -> &'static str {
    match step {
        0.75 => "75%",
        1.0 => "標準",
        1.25 => "125%",
        1.5 => "150%",
        1.75 => "175%",
        _ => "200%",
    }
}

fn display_setting_step_label(step: f64) -> &'static str {
    match step {
        0.5 => "50%",
        0.75 => "75%",
        1.0 => "標準",
        1.25 => "125%",
        _ => "150%",
    }
}

fn water_quality(menu: &mut Menu, context: &GameUiContext<'_>) {
    menu.automatic_sections();
    use crate::screen_render_auto::{ScreenRenderAutoStatus, ScreenRenderSelection};
    let confirmed = context.platform.render_quality_confirmed;
    let current = context.platform.water_quality;
    let retained = match context.platform.screen_render_scale.selection {
        ScreenRenderSelection::Manual { water_quality, .. } => water_quality,
        ScreenRenderSelection::Auto {
            manual_water_quality,
            ..
        } => manual_water_quality,
    };
    let automatic = matches!(
        context.platform.screen_render_scale.selection,
        ScreenRenderSelection::Auto { .. }
    );
    menu.status(
        "presentation-water-quality-status",
        "水面画質",
        &if confirmed {
            match &context.platform.water_quality_operation {
                GameUiWaterQualityOperation::Idle {} => format!(
                    "{}{} · 使用中 {}",
                    retained.label(),
                    if automatic {
                        "（自動調整の上限）"
                    } else {
                        ""
                    },
                    current.label()
                ),
                GameUiWaterQualityOperation::Applying { requested } => {
                    format!("{} · {}を適用中", current.label(), requested.label())
                }
                GameUiWaterQualityOperation::Failed { requested, cause } => format!(
                    "{}を保持する。{}の適用に失敗した: {cause}",
                    current.label(),
                    requested.label()
                ),
                GameUiWaterQualityOperation::CleanupFailed { cause } => format!(
                    "{}を適用した。以前の描画資源の解放に失敗した: {cause}",
                    current.label()
                ),
            }
        } else {
            match &context.platform.water_quality_operation {
                GameUiWaterQualityOperation::Idle {} => format!("{}を準備中", retained.label()),
                GameUiWaterQualityOperation::Applying { requested } => {
                    format!("{}を適用中", requested.label())
                }
                GameUiWaterQualityOperation::Failed { requested, cause } => {
                    format!("{}の適用に失敗した: {cause}", requested.label())
                }
                GameUiWaterQualityOperation::CleanupFailed { cause } => {
                    format!("以前の描画資源の解放に失敗した: {cause}")
                }
            }
        },
    );
    for (quality, suffix, description) in [
        (WaterQuality::Low, "low", "負荷を抑える"),
        (WaterQuality::Medium, "medium", "負荷と密度の均衡"),
        (WaterQuality::High, "high", "波面の密度を優先"),
    ] {
        menu.push(
            &format!("presentation-water-quality-{suffix}"),
            quality.label(),
            confirmed
                && !matches!(
                    context.platform.water_quality_operation,
                    GameUiWaterQualityOperation::Applying { .. }
                )
                && !matches!(
                    context.platform.screen_render_scale.status,
                    ScreenRenderAutoStatus::Applying { .. }
                )
                && context.platform.renderer_failure.is_none(),
            "water-quality",
            GameUiControlContent::Button {
                action: GameUiAction::Platform {
                    command: GameUiPlatformCommand::SetWaterQuality { quality },
                },
                presentation: GameUiButtonPresentation::Choice {
                    group: "water-quality".to_owned(),
                    group_label: "水面画質".to_owned(),
                    selected: retained == quality,
                    description: if retained == quality {
                        description.to_owned()
                    } else {
                        String::new()
                    },
                },
            },
        );
    }
}

fn screen_render_scale(menu: &mut Menu, context: &GameUiContext<'_>) {
    menu.automatic_sections();
    use crate::screen_render_auto::{
        ScreenRenderAutoStatus, ScreenRenderSelection, ScreenShadowMap,
    };
    use crate::screen_render_scale::ScreenRenderScale;
    let render = &context.platform.screen_render_scale;
    let automatic = matches!(render.selection, ScreenRenderSelection::Auto { .. });
    let confirmed = context.platform.render_quality_confirmed;
    let enabled = confirmed
        && context.platform.renderer_failure.is_none()
        && !matches!(render.status, ScreenRenderAutoStatus::Applying { .. });
    let status = match &render.status {
        ScreenRenderAutoStatus::Manual => "手動設定".to_owned(),
        ScreenRenderAutoStatus::Measuring => "負荷を計測中".to_owned(),
        ScreenRenderAutoStatus::Ready => "自動調整中".to_owned(),
        ScreenRenderAutoStatus::CoverageLimited => "有効な計測が揃うまで画質を維持する".to_owned(),
        ScreenRenderAutoStatus::Unsupported { cause } => format!("GPU計測非対応: {cause}"),
        ScreenRenderAutoStatus::Interrupted => "中断後のGPU計測待ち".to_owned(),
        ScreenRenderAutoStatus::Applying {
            requested,
            shadow,
            water_quality,
        } => {
            format!(
                "{}・影 {}・水面{}へ変更中",
                requested.label(),
                shadow.label(),
                water_quality.label()
            )
        }
        ScreenRenderAutoStatus::Failed { cause } => format!("描画資源処理失敗: {cause}"),
    };
    let status = if render.resolution_adjustable {
        status
    } else {
        format!("{status} · 解像度は出力機器の寸法を使用")
    };
    menu.status(
        "presentation-render-scale-status",
        "3D描画品質",
        &if confirmed {
            format!(
                "{} · 使用中 {} · 影 {} · {status}",
                if automatic {
                    "自動（Auto）"
                } else {
                    "手動"
                },
                render.applied.label(),
                render.shadow.label()
            )
        } else {
            format!(
                "{} · 描画資源を準備中 · {status}",
                if automatic {
                    "自動（Auto）"
                } else {
                    "手動"
                }
            )
        },
    );
    menu.push(
        "presentation-render-scale-auto",
        "Auto",
        enabled,
        "render-scale",
        GameUiControlContent::Button {
            action: GameUiAction::Platform {
                command: GameUiPlatformCommand::SetScreenRenderAuto {
                    enabled: !automatic,
                },
            },
            presentation: GameUiButtonPresentation::Choice {
                group: "render-scale".to_owned(),
                group_label: "3D描画品質".to_owned(),
                selected: automatic,
                description: if automatic {
                    "負荷に応じて調整".to_owned()
                } else {
                    String::new()
                },
            },
        },
    );
    for scale in ScreenRenderScale::ALL {
        menu.push(
            &format!("presentation-render-scale-{}", scale.percent()),
            scale.label(),
            enabled && render.resolution_adjustable,
            "render-scale",
            GameUiControlContent::Button {
                action: GameUiAction::Platform {
                    command: GameUiPlatformCommand::SetScreenRenderScale { scale },
                },
                presentation: GameUiButtonPresentation::Choice {
                    group: "render-scale".to_owned(),
                    group_label: "3D描画品質".to_owned(),
                    selected: matches!(render.selection, ScreenRenderSelection::Manual { scale: selected, .. } if selected == scale),
                    description: String::new(),
                },
            },
        );
    }
    let retained_shadow = match render.selection {
        ScreenRenderSelection::Manual { shadow, .. } => shadow,
        ScreenRenderSelection::Auto { manual_shadow, .. } => manual_shadow,
    };
    for shadow in ScreenShadowMap::ALL {
        menu.push(
            &format!(
                "presentation-shadow-map-{}",
                if shadow.enabled() {
                    shadow.size().to_string()
                } else {
                    "off".to_owned()
                }
            ),
            shadow.label(),
            enabled,
            "shadow-map",
            GameUiControlContent::Button {
                action: GameUiAction::Platform {
                    command: GameUiPlatformCommand::SetShadowMap { shadow },
                },
                presentation: GameUiButtonPresentation::Choice {
                    group: "shadow-map".to_owned(),
                    group_label: "影".to_owned(),
                    selected: !automatic && retained_shadow == shadow,
                    description: String::new(),
                },
            },
        );
    }
}

fn technical_configuration(context: &GameUiContext<'_>) -> String {
    let mut description = match context.identity {
        Some(identity) => format!(
            "Catalog: v{}\nScenario: {} / v{}\nAircraft: v{}\nEnvironment: v{}\nController: {}\nSeed: {}:{}",
            identity.catalog_version,
            identity.scenario_id,
            identity.scenario_version,
            identity.aircraft_model_version,
            identity.environment_version,
            identity
                .controller_identity
                .map(digest_hex)
                .unwrap_or_else(|| "未記録".to_owned()),
            identity.seed >> 32,
            identity.seed as u32
        ),
        None => "解決済み設定metadataを取得できない".to_owned(),
    };
    let current_build = context
        .archived_identity
        .is_none()
        .then(birdman_game_app::record_archive::record_build_provenance);
    let (comparison, build) = match context.archived_identity {
        None => (
            format!(
                "v{}（新規保存時に適格性を検証）",
                birdman_game_format::PERSONAL_BEST_COMPARISON_VERSION
            ),
            current_build.as_ref(),
        ),
        Some(birdman_game_format::FlightRecordIdentityMetadata::Resolved(identity)) => (
            format!(
                "v{}（保存条件を検証済み）",
                birdman_game_format::PERSONAL_BEST_COMPARISON_VERSION
            ),
            Some(&identity.build),
        ),
        Some(birdman_game_format::FlightRecordIdentityMetadata::Unspecified) => {
            ("未記録・未順位".to_owned(), None)
        }
        Some(birdman_game_format::FlightRecordIdentityMetadata::Unrecognized(_)) => (
            format!(
                "未対応または情報不足・未順位（方式: {}）",
                context
                    .archived_identity
                    .and_then(|identity| identity.comparison_version())
                    .map_or_else(|| "不明".to_owned(), |version| version.to_string())
            ),
            None,
        ),
    };
    description.push_str(&format!("\nPersonal Best比較方式: {comparison}"));
    if let Some(build) = build {
        description.push_str(&format!("\nBuild rustc: {}\nTarget: {}\nProfile: {}\n宣言されたsource commit: {}\nCargo.lock SHA-256: {}",
            build.rustc_version.as_deref().unwrap_or("不明"), build.target.as_deref().unwrap_or("不明"),
            build.profile.as_deref().unwrap_or("不明"), build.declared_source_commit.as_deref().unwrap_or("不明"),
            digest_hex(build.cargo_lock_sha256)));
        for (name, digest) in [
            ("Scenario", build.source_fingerprints.scenario),
            ("Aircraft", build.source_fingerprints.aircraft),
            ("Environment", build.source_fingerprints.environment),
            ("Physics build", build.source_fingerprints.physics_build),
        ] {
            description.push_str(&format!("\n{name} SHA-256: {}", digest_hex(digest)));
        }
    } else {
        description.push_str("\nBuild来歴: 不明（保存情報を現在の値で補完しない）");
    }
    match super::environment::game_ui_environment_diagnostics(
        context.identity,
        context.representative_position_ned_m,
    ) {
        Ok(environment) => description.push_str(&format!("\n\n気象の詳細\n{environment}")),
        Err(error) => description.push_str(&format!(
            "\n気象の詳細を取得できない: {}",
            birdman_game_app::technical_error_text(&error)
        )),
    }
    description
}

fn digest_hex(digest: [u8; 32]) -> String {
    digest.iter().map(|byte| format!("{byte:02x}")).collect()
}

fn assistance_description(context: &GameUiContext<'_>) -> String {
    let label = catalog::assistance(context.difficulty.assistance()).0;
    let mut description = context.controller_effective_authority.map_or_else(
        || label.to_owned(),
        |authority| format!("{label}（FBW {:.0}%）", authority * 100.0),
    );
    if context.archived_identity.is_none() {
        description.push_str("・迎角保護: 有効");
    }
    description
}

fn configuration(context: &GameUiContext<'_>) -> String {
    format!(
        "{} / {} / {} / {}",
        catalog::preset(context.preset).0,
        catalog::information(context.difficulty.information()).0,
        assistance_description(context),
        catalog::weather(context.difficulty.weather()).0
    )
}

fn notification(menu: &mut Menu, context: &GameUiContext<'_>) {
    let mut message = context.platform.notification.clone();
    if let Some(notification) = context.record_notification {
        if !message.is_empty() {
            message.push('\n');
        }
        message.push_str(notification);
    }
    if context.session.snapshot().phase() == SessionPhase::Replay
        && context.identity.is_some_and(|identity| {
            matches!(
                birdman_game_app::HybridSessionPreparation::weather_for_environment_identity(
                    identity.into()
                ),
                Ok(None)
            )
        })
    {
        if !message.is_empty() {
            message.push('\n');
        }
        message.push_str("この記録の環境は未登録のため、直前の背景を表示している。環境の識別情報は技術情報で確認できる。");
    }
    if !message.is_empty() {
        menu.section("record-notification", "", GameUiSectionLayout::Column);
        menu.status("game-state", "", &message);
    }
}

fn logs(menu: &mut Menu, context: &GameUiContext<'_>) {
    menu.section("flight-log-actions", "飛行ログ", GameUiSectionLayout::Row);
    let enabled = context.platform.flight_log_available && context.record.is_some();
    menu.platform(
        "game-flight-log-csv",
        "CSVを保存",
        GameUiPlatformCommand::DownloadFlightCsv {},
        enabled,
    );
    menu.platform(
        "game-flight-log-json",
        "元のJSONを保存",
        GameUiPlatformCommand::DownloadRecordJson {},
        enabled,
    );
    let notice = if context.platform.flight_log_available {
        "CSVの加速度には速度差からの推定値を含む。".to_owned()
    } else {
        "この表示環境では飛行ログのダウンロードに対応していない。".to_owned()
    };
    menu.section("flight-log-notice", "", GameUiSectionLayout::Column);
    menu.status("game-flight-log-notice", "", &notice);
}

fn analysis(
    menu: &mut Menu,
    state: &GameUiState,
    context: &GameUiContext<'_>,
    replay: bool,
) -> Result<(), GameUiError> {
    let available: Vec<(GameUiAnalysisChart, &str, &str)> = [
        (GameUiAnalysisChart::Map, "game-analysis-map", "軌跡"),
        (
            GameUiAnalysisChart::Altitude,
            "game-analysis-altitude",
            "高度",
        ),
        (GameUiAnalysisChart::Speed, "game-analysis-speed", "速度"),
        (
            GameUiAnalysisChart::Attitude,
            "game-analysis-attitude",
            "姿勢角",
        ),
        (
            GameUiAnalysisChart::AngularVelocity,
            "game-analysis-angular-velocity",
            "角速度",
        ),
        (
            GameUiAnalysisChart::Acceleration,
            "game-analysis-acceleration",
            "加速度",
        ),
        (
            GameUiAnalysisChart::FlowAngles,
            "game-analysis-flow-angles",
            "迎え角・横滑り角",
        ),
        (
            GameUiAnalysisChart::TailTorque,
            "game-analysis-tail-torque",
            "尾翼トルク",
        ),
        (
            GameUiAnalysisChart::InputHistory,
            "game-analysis-input-history",
            "入力履歴",
        ),
        (
            GameUiAnalysisChart::CenterOfGravity,
            "game-analysis-center-of-gravity",
            "重心位置",
        ),
        (
            GameUiAnalysisChart::DragBreakdown,
            "game-analysis-drag-breakdown",
            "抗力内訳",
        ),
        (
            GameUiAnalysisChart::KineticEnergy,
            "game-analysis-kinetic-energy",
            "運動エネルギー",
        ),
        (
            GameUiAnalysisChart::EnergyBalance,
            "game-analysis-energy-balance",
            "エネルギー収支",
        ),
        (
            GameUiAnalysisChart::EnergyLossRate,
            "game-analysis-energy-loss-rate",
            "エネルギー損失率",
        ),
        (
            GameUiAnalysisChart::SinkAndGlide,
            "game-analysis-sink-and-glide",
            "沈降・滑空比",
        ),
        (
            GameUiAnalysisChart::LoadFactor,
            "game-analysis-load-factor",
            "荷重倍数",
        ),
        (GameUiAnalysisChart::Wind, "game-analysis-wind", "風"),
    ]
    .into_iter()
    .filter(|(chart, _, _)| {
        super::chart::analysis_chart_available(*chart, context.record, context.record_aircraft)
    })
    .collect();
    let effective = if available
        .iter()
        .any(|(chart, _, _)| *chart == state.analysis_chart)
    {
        state.analysis_chart
    } else {
        GameUiAnalysisChart::Map
    };
    menu.section("analysis-tabs", "", GameUiSectionLayout::Row);
    for (chart, id, label) in &available {
        menu.push(
            id,
            label,
            context.platform.analysis_available,
            "analysis",
            GameUiControlContent::Button {
                action: GameUiAction::SetAnalysisChart { chart: *chart },
                presentation: GameUiButtonPresentation::Choice {
                    group: "analysis-chart".to_owned(),
                    group_label: String::new(),
                    selected: effective == *chart,
                    description: String::new(),
                },
            },
        );
    }
    if let Some(record) = context.record {
        let duration = record.duration_seconds().map_err(GameUiError::Record)?;
        let time = if replay {
            context
                .session
                .playback_clock()
                .map_or(0.0, |clock| clock.time_seconds())
        } else {
            state.analysis_time_seconds.min(duration)
        };
        let mut plot = super::chart::record_chart(
            record,
            effective,
            time,
            context.platform.chart_extent,
            context.platform.viewport.root_font_size,
            context.record_aircraft,
        )?;
        let sample = record
            .sample_at_seconds(time)
            .map_err(GameUiError::Record)?;
        plot.seek_target =
            (duration > 0.0 && effective != GameUiAnalysisChart::Map).then_some(if replay {
                GameUiRangeTarget::Replay
            } else {
                GameUiRangeTarget::Analysis
            });
        plot.presentation.target_height_px = (context.platform.viewport.height * 0.52).clamp(
            20.0 * context.platform.viewport.root_font_size,
            36.0 * context.platform.viewport.root_font_size,
        );
        menu.section("analysis-chart", "", GameUiSectionLayout::Column);
        menu.push(
            "game-analysis-plot",
            match effective {
                GameUiAnalysisChart::Map => "水平軌跡",
                GameUiAnalysisChart::Altitude => "高度の推移",
                GameUiAnalysisChart::Speed => "対気速度・対地速度",
                GameUiAnalysisChart::Attitude => "姿勢角の推移",
                GameUiAnalysisChart::AngularVelocity => "角速度の推移",
                GameUiAnalysisChart::Acceleration => "加速度の推移（推定）",
                GameUiAnalysisChart::FlowAngles => "迎え角・横滑り角の推移",
                GameUiAnalysisChart::TailTorque => "尾翼モーメントの推移",
                GameUiAnalysisChart::InputHistory => "入力履歴",
                GameUiAnalysisChart::CenterOfGravity => "重心位置の推移",
                GameUiAnalysisChart::DragBreakdown => "抗力内訳の推移",
                GameUiAnalysisChart::KineticEnergy => "運動エネルギーの推移",
                GameUiAnalysisChart::EnergyBalance => "エネルギー収支の推移",
                GameUiAnalysisChart::EnergyLossRate => "エネルギー損失率の推移",
                GameUiAnalysisChart::SinkAndGlide => "沈降速度・滑空比の推移",
                GameUiAnalysisChart::LoadFactor => "荷重倍数の推移",
                GameUiAnalysisChart::Wind => "風の推移",
            },
            false,
            "analysis",
            GameUiControlContent::Chart {
                chart: effective,
                plot: Box::new(plot),
            },
        );
        menu.section("analysis-cursor", "", GameUiSectionLayout::Column);
        menu.push(
            if replay {
                "game-replay-cursor"
            } else {
                "game-analysis-cursor"
            },
            if replay {
                "再生時刻 (s)"
            } else {
                "飛行時間 (s)"
            },
            context.platform.analysis_available && duration > 0.0,
            "analysis",
            GameUiControlContent::Range {
                target: if replay {
                    GameUiRangeTarget::Replay
                } else {
                    GameUiRangeTarget::Analysis
                },
                value: time,
                display_value: super::frame::range_display_value(time),
                minimum: 0.0,
                maximum: duration,
                step: 0.01,
            },
        );
        menu.push(
            "game-analysis-cursor-values",
            "選択地点の値",
            false,
            "analysis-cursor",
            GameUiControlContent::Fields {
                source: GameUiReadoutSource::AnalysisCursor,
                fields: super::frame::analysis_cursor_fields(sample, time),
            },
        );
        if !super::environment::registered(record.header().scenario) {
            menu.status(
                "game-analysis-wind-availability",
                "",
                "周辺の風場データを取得できない",
            );
        }
        menu.section("analysis-time-navigation", "", GameUiSectionLayout::Row);
        for (id, label, time_seconds) in [
            ("game-analysis-first", "先頭へ", 0.0),
            ("game-analysis-last", "末尾へ", duration),
        ] {
            menu.action(
                id,
                label,
                if replay {
                    GameUiAction::SeekReplay { time_seconds }
                } else {
                    GameUiAction::SeekAnalysis { time_seconds }
                },
                context.platform.analysis_available && duration > 0.0,
            );
        }
    } else {
        menu.section("analysis-chart", "", GameUiSectionLayout::Column);
        menu.status(
            "game-analysis-loading",
            "飛行の分析",
            "飛行記録を読み込んでいる",
        );
    }
    Ok(())
}

fn replay(
    menu: &mut Menu,
    state: &GameUiState,
    context: &GameUiContext<'_>,
) -> Result<(), GameUiError> {
    if state.replay_view == GameUiReplayView::Analysis {
        analysis(menu, state, context, true)?;
    }
    let next = match state.replay_view {
        GameUiReplayView::Cinematic => GameUiReplayView::Telemetry,
        GameUiReplayView::Telemetry => GameUiReplayView::Analysis,
        GameUiReplayView::Analysis => GameUiReplayView::Cinematic,
    };
    menu.section("replay-view", "", GameUiSectionLayout::Row);
    menu.action(
        "game-replay-view-mode",
        &format!(
            "表示: {}",
            match state.replay_view {
                GameUiReplayView::Cinematic => "映像",
                GameUiReplayView::Telemetry => "計器",
                GameUiReplayView::Analysis => "分析",
            }
        ),
        GameUiAction::SetReplayView { view: next },
        if next == GameUiReplayView::Analysis {
            context.platform.analysis_available
        } else {
            context.platform.replay_available
        },
    );
    if let Some(clock) = context.session.playback_clock() {
        if state.replay_view != GameUiReplayView::Analysis
            && let Some(record) = context.record
        {
            let duration = record.duration_seconds().map_err(GameUiError::Record)?;
            menu.section("replay-status", "", GameUiSectionLayout::Column);
            menu.live_status(
                "game-replay-time",
                PLAYBACK_TIME_LABEL,
                &format!("{:.2} / {duration:.2} s", clock.time_seconds()),
                GameUiReadoutSource::PlaybackTime,
            );
            if state.replay_view == GameUiReplayView::Telemetry {
                menu.section("replay-cursor", "", GameUiSectionLayout::Column);
                menu.push(
                    "game-replay-cursor",
                    "再生時刻 (s)",
                    context.platform.replay_available && duration > 0.0,
                    "replay",
                    GameUiControlContent::Range {
                        target: GameUiRangeTarget::Replay,
                        value: clock.time_seconds(),
                        display_value: super::frame::range_display_value(clock.time_seconds()),
                        minimum: 0.0,
                        maximum: duration,
                        step: 0.01,
                    },
                );
                menu.section("replay-time-navigation", "", GameUiSectionLayout::Row);
                for (id, label, time_seconds) in [
                    ("game-replay-first", "先頭へ", 0.0),
                    ("game-replay-last", "末尾へ", duration),
                ] {
                    menu.action(
                        id,
                        label,
                        GameUiAction::SeekReplay { time_seconds },
                        context.platform.replay_available && duration > 0.0,
                    );
                }
            }
        }
        menu.section("replay-actions", "", GameUiSectionLayout::Row);
        menu.action(
            "game-replay-play-pause",
            replay_playing_label(clock.is_playing()),
            GameUiAction::ToggleReplayPlaying {},
            context.platform.replay_available && context.presentation_available,
        );
        if state.replay_view == GameUiReplayView::Telemetry {
            for (code, suffix, label) in [(0, "0_5", "0.5×"), (1, "1", "1×"), (2, "2", "2×")] {
                menu.action(
                    &format!("game-replay-speed-{suffix}"),
                    &replay_rate_label(code, clock.rate().code(), label),
                    GameUiAction::SetReplayRate { code },
                    true,
                );
            }
        }
    }
    let camera = state.replay_camera.label();
    menu.action(
        "game-replay-camera",
        &format!("視点: {camera}"),
        GameUiAction::CycleReplayCamera {},
        context.platform.replay_available,
    );
    let title_return = matches!(
        context.session.snapshot(),
        SessionSnapshot::Replay {
            source: SessionReplaySource::ArchivedRecord,
            ..
        }
    );
    menu.section("replay-technical", "", GameUiSectionLayout::Column);
    menu.push(
        "game-replay-technical",
        "技術情報",
        true,
        "technical",
        GameUiControlContent::Button {
            action: GameUiAction::ToggleTechnical {},
            presentation: GameUiButtonPresentation::Disclosure {
                expanded: state.technical_open,
            },
        },
    );
    if state.technical_open {
        menu.status(
            "game-replay-technical-content",
            "",
            &technical_configuration(context),
        );
    }
    menu.section("replay-navigation", "", GameUiSectionLayout::Row);
    menu.session(
        "game-replay-return",
        if title_return {
            TITLE_RETURN_LABEL
        } else {
            "結果へ戻る"
        },
        SessionCommand::LeaveReplay {},
        GameUiEmphasis::Normal,
        true,
    );
    Ok(())
}

pub(super) fn replay_playing_label(is_playing: bool) -> &'static str {
    if is_playing { "一時停止" } else { "再生" }
}

pub(super) fn replay_rate_label(code: u32, current: u32, label: &str) -> String {
    format!("{}{label}", if code == current { "● " } else { "" })
}

/// Projects the domain phase to its shared presentation scene.
pub fn scene(phase: SessionPhase) -> GameUiScene {
    match phase {
        SessionPhase::Title | SessionPhase::Attract => GameUiScene::Title,
        SessionPhase::FlightSetup => GameUiScene::FlightSetup,
        SessionPhase::BriefingPreparing
        | SessionPhase::BriefingReady
        | SessionPhase::BriefingFailed { .. } => GameUiScene::Briefing,
        SessionPhase::Countdown { .. } => GameUiScene::Countdown,
        SessionPhase::FlightRunning | SessionPhase::FlightPaused { .. } => GameUiScene::Flight,
        SessionPhase::Result => GameUiScene::Result,
        SessionPhase::Replay => GameUiScene::Replay,
    }
}

fn title(scene: GameUiScene) -> &'static str {
    match scene {
        GameUiScene::Boot | GameUiScene::Title => "鳥人間滑空ゲーム",
        GameUiScene::FlightSetup => "飛行設定",
        GameUiScene::Briefing => "発進前の確認",
        GameUiScene::Countdown => "",
        GameUiScene::Flight => "飛行",
        GameUiScene::Result => "飛行結果",
        GameUiScene::Replay => "飛行リプレイ",
    }
}

fn driver_failure_reason(failure: FlightFrameError) -> &'static str {
    match failure {
        FlightFrameError::Clock(
            birdman_game_app::flight_clock::FlightClockError::InvalidTimestamp,
        ) => "描画時刻に有効な数値を取得できなかった。",
        FlightFrameError::Clock(
            birdman_game_app::flight_clock::FlightClockError::NonMonotonicTimestamp,
        ) => "描画時刻が前回の観測より前になった。",
        FlightFrameError::Input(_) => "操縦入力の処理に失敗した。",
        FlightFrameError::PilotPosition(_) => "パイロット位置の変換に失敗した。",
        FlightFrameError::Session(_) => "飛行状態の更新に失敗した。",
    }
}

fn description(
    phase: SessionPhase,
    can_resume: bool,
    flight_failure: Option<FlightFrameError>,
) -> String {
    match phase {
        SessionPhase::Title => "琵琶湖を舞台に、人力飛行機で滑空する。".to_owned(),
        SessionPhase::FlightSetup => "飛行条件と描画品質を選択する。".to_owned(),
        SessionPhase::BriefingPreparing | SessionPhase::BriefingReady | SessionPhase::BriefingFailed { .. } => {
            "飛行条件と操縦方法を確認する。".to_owned()
        }
        SessionPhase::Countdown { .. } => String::new(),
        SessionPhase::FlightRunning => "機体を操縦して、できるだけ遠くまで滑空する。".to_owned(),
        SessionPhase::FlightPaused { .. } if flight_failure.is_some() => {
            "飛行処理の障害により一時停止した。この飛行は再開できない。「飛行を終了」で結果へ進み、「同じ条件で再試行」または「設定を変更」を選択する。".to_owned()
        }
        SessionPhase::FlightPaused { reasons }
            if reasons.contains(birdman_game_core::PauseReason::ProcessingDelay) =>
        {
            "処理に時間がかかったため一時停止した。処理が安定すると再開できる。".to_owned()
        }
        SessionPhase::FlightPaused { .. } if can_resume => {
            "一時停止中。「飛行を再開」で続ける。".to_owned()
        }
        SessionPhase::FlightPaused { .. } => {
            "一時停止中。画面を操作できる状態になると再開できる。".to_owned()
        }
        SessionPhase::Result => "飛行結果を確認し、再試行や記録再生を選択する。".to_owned(),
        SessionPhase::Replay => "保存した飛行を再生している。".to_owned(),
        SessionPhase::Attract => String::new(),
    }
}

pub(super) fn layout(
    state: &GameUiState,
    context: &GameUiContext<'_>,
    phase: SessionPhase,
) -> Result<GameUiLayout, GameUiError> {
    layout_for_viewport(
        state,
        context.platform.viewport,
        phase,
        context.platform.renderer_failure.is_some(),
    )
}

fn layout_for_viewport(
    state: &GameUiState,
    viewport: GameUiViewport,
    phase: SessionPhase,
    renderer_failed: bool,
) -> Result<GameUiLayout, GameUiError> {
    if [viewport.width, viewport.height, viewport.root_font_size]
        .iter()
        .any(|value| !value.is_finite() || *value <= 0.0)
    {
        return Err(GameUiError::InvalidViewport);
    }
    let font = viewport.root_font_size;
    let pause_settings_width = (viewport.width - 1.5 * font).max(1.0).min(30.0 * font);
    let cinematic_width = (viewport.width - 1.5 * font).max(1.0).min(21.0 * font);
    let shell = match phase {
        SessionPhase::Title | SessionPhase::FlightPaused { .. } if state.credits_open => {
            GameUiShell::Center
        }
        SessionPhase::FlightRunning => GameUiShell::FlightBar,
        SessionPhase::Countdown { .. } => GameUiShell::FlightBar,
        SessionPhase::FlightPaused { .. }
            if (state.pause_overlay == GameUiPauseOverlay::Settings || renderer_failed)
                && viewport.width
                    >= super::hud::minimum_hud_width(font) + pause_settings_width + 2.25 * font =>
        {
            GameUiShell::PauseSettings
        }
        SessionPhase::FlightPaused { .. } => GameUiShell::FlightBar,
        SessionPhase::Result if state.result_tab == GameUiResultTab::Analysis => {
            GameUiShell::Analysis
        }
        SessionPhase::Replay if state.replay_view == GameUiReplayView::Analysis => {
            GameUiShell::Analysis
        }
        SessionPhase::Replay
            if state.replay_view == GameUiReplayView::Telemetry
                && viewport.width
                    < super::hud::minimum_hud_width(font) + cinematic_width + 2.25 * font =>
        {
            GameUiShell::FlightBar
        }
        SessionPhase::Replay | SessionPhase::Attract => GameUiShell::Cinematic,
        _ => GameUiShell::Center,
    };
    let flight_actions_only = matches!(
        phase,
        SessionPhase::Countdown { .. } | SessionPhase::FlightRunning
    );
    let compact = viewport.width <= 600.0;
    let available_width = (viewport.width - if compact { 1.2 } else { 2.0 } * font).max(1.0);
    let width = match shell {
        GameUiShell::Center => available_width.min(42.0 * font),
        GameUiShell::Analysis => available_width.min(72.0 * font),
        GameUiShell::FlightBar if flight_actions_only => available_width.min(26.0 * font),
        GameUiShell::FlightBar => viewport.width,
        GameUiShell::PauseSettings => pause_settings_width,
        GameUiShell::Cinematic => cinematic_width,
    };
    let padding = match shell {
        GameUiShell::Analysis => (viewport.width * 0.025).clamp(font, 2.0 * font),
        GameUiShell::Cinematic => 0.85 * font,
        GameUiShell::FlightBar => 0.75 * font,
        GameUiShell::PauseSettings => font,
        GameUiShell::Center if compact => font,
        GameUiShell::Center => (viewport.width * 0.04).clamp(1.25 * font, 2.5 * font),
    };
    let content = (width - 2.0 * padding - 1.5 * font).max(1.0);
    let flight_bar_renderer_recovery = shell == GameUiShell::FlightBar
        && matches!(
            phase,
            SessionPhase::FlightRunning | SessionPhase::FlightPaused { .. }
        )
        && renderer_failed;
    Ok(GameUiLayout {
        shell,
        width_px: width,
        maximum_height_px: if flight_bar_renderer_recovery {
            (viewport.height - 2.0 * font).max(1.0)
        } else if shell == GameUiShell::FlightBar && flight_actions_only {
            (viewport.height - 2.0 * font).max(1.0).min(8.0 * font)
        } else if shell == GameUiShell::Analysis {
            (viewport.height - 2.0 * font).max(1.0)
        } else if shell == GameUiShell::FlightBar
            && matches!(
                phase,
                SessionPhase::FlightPaused { .. } | SessionPhase::Replay
            )
        {
            ((viewport.height - 1.5 * font).max(1.0) * 0.45)
                .min(14.0 * font)
                .max(1.0)
        } else if shell == GameUiShell::PauseSettings {
            (viewport.height - 1.5 * font).max(1.0)
        } else {
            (viewport.height - 2.0 * font).max(1.0)
        },
        padding_px: padding,
        frame_radius_px: match shell {
            GameUiShell::FlightBar => 0.0,
            GameUiShell::PauseSettings | GameUiShell::Cinematic => 0.75 * font,
            _ => font,
        },
        gap_px: 0.75 * font,
        choice_columns: ((content + 0.5 * font) / (8.0 * font + 0.5 * font))
            .floor()
            .max(1.0) as u32,
        compact,
        scroll_y: !(shell == GameUiShell::FlightBar
            && flight_actions_only
            && !flight_bar_renderer_recovery),
        clip_x: true,
        passthrough: shell == GameUiShell::FlightBar && flight_actions_only,
    })
}

pub(super) fn theme(font: f64) -> GameUiTheme {
    GameUiTheme {
        title_text: GameUiTextStyle {
            font_size_px: 1.75 * font,
            line_height_px: (1.75 * font) * 1.35,
            font_weight: 700,
        },
        body_text: GameUiTextStyle {
            font_size_px: font,
            line_height_px: (font) * 1.35,
            font_weight: 400,
        },
        primary_status_text: GameUiTextStyle {
            font_size_px: 2.0 * font,
            line_height_px: (2.0 * font) * 1.35,
            font_weight: 700,
        },
        secondary_text: GameUiTextStyle {
            font_size_px: 0.9 * font,
            line_height_px: (0.9 * font) * 1.35,
            font_weight: 400,
        },
        section_text: GameUiTextStyle {
            font_size_px: font,
            line_height_px: (font) * 1.35,
            font_weight: 700,
        },
        frame_rate_text: GameUiTextStyle {
            font_size_px: 0.875 * font,
            line_height_px: (0.875 * font) * 1.35,
            font_weight: 600,
        },
        frame_rate_background: "#020a12".into(),
        frame_rate_opacity: 0.75,
        frame_rate_padding_px: [0.5 * font, 0.25 * font],
        frame_rate_inset_px: 0.5 * font,
        control_padding_px: [0.5 * font; 2],
        control_gap_px: 0.35 * font,
        text: "#f3f4e8".to_owned(),
        muted_text: "#c7d7d1".to_owned(),
        warning_text: "#ff9b73".to_owned(),
        flight_path_marker: "#7df4c5".to_owned(),
        panel_background: "#10242b".to_owned(),
        panel_border: "#b9d6cf".to_owned(),
        panel_border_opacity: 0.45,
        panel_border_width_px: 1.0,
        panel_opacity: 0.92,
        hud_opacity: super::hud::HUD_OPACITY,
        normal_background: "#31555a".to_owned(),
        primary_background: "#356d68".to_owned(),
        choice_background: "#183139".to_owned(),
        focus_outline: "#f0d382".to_owned(),
        text_shadow_color: "#10242b".to_owned(),
        text_shadow_offset_px: [1.0, 1.0],
        button_min_height_px: 2.75 * font,
        primary_min_height_px: 3.25 * font,
    }
}

/// Projects the application-independent foundation for initialization and connection views.
pub fn game_ui_boot_view(viewport: GameUiViewport) -> Result<GameUiView, GameUiError> {
    Ok(GameUiView {
        interaction_scope: "boot-initializing".into(),
        schema_version: GAME_UI_SCHEMA_VERSION,
        view_revision: 0,
        selections: GameUiState::default(),
        scene: GameUiScene::Boot,
        title: "鳥人間滑空ゲーム".into(),
        description: String::new(),
        active_overlay: None,
        back_action: None,
        panels: Vec::new(),
        layout: layout_for_viewport(
            &GameUiState::default(),
            viewport,
            SessionPhase::Title,
            false,
        )?,
        theme: theme(viewport.root_font_size),
        hud: None,
        countdown: None,
    })
}
