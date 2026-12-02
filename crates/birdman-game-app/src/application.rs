//! Shared execution and ownership of platform-independent application operations.

mod archive;
pub(crate) mod commands;
mod controller;
mod flight;

pub use archive::{ArchiveError, ArchiveMetadata};
pub use commands::{ApplicationError, PreparedFlight, RecordCommand, SessionCommand};
pub use flight::{FlightFrameError, FlightFrameReport};

use birdman_game_core::{
    AircraftModel, BriefingFailure, ControlMode, CountdownProgress, FlightRecord, GameSession,
    GameSessionError, Gravity, HybridLimits, PauseReason, SessionPhase, SessionSnapshot,
    TailFlightTickInput,
};
use birdman_game_format::{
    DifficultyPreset, DifficultySettings, FlightRecordTailIdentityDocument, InformationLevel,
    WeatherClass,
};

/// Readiness of resources owned by the platform adapter.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BackendReadiness {
    /// Resource preparation is still in progress.
    Preparing,
    /// Required platform resources are available.
    Ready,
    /// Resource preparation failed with an existing classified cause.
    Failed(BriefingFailure),
}

/// External availability causes; user-requested Manual pause is a command.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ExternalPauseReason {
    /// The platform window or document is not active.
    DocumentHidden,
    /// The presentation backend cannot provide valid tracking.
    TrackingSuspended,
    /// The platform missed its existing processing budget.
    ProcessingDelay,
}

impl ExternalPauseReason {
    const fn core_reason(self) -> PauseReason {
        match self {
            Self::DocumentHidden => PauseReason::DocumentHidden,
            Self::TrackingSuspended => PauseReason::TrackingSuspended,
            Self::ProcessingDelay => PauseReason::ProcessingDelay,
        }
    }

    /// Returns the bit identifying this cause in the playback suspension set.
    const fn bit(self) -> u8 {
        match self {
            Self::DocumentHidden => 1,
            Self::TrackingSuspended => 2,
            Self::ProcessingDelay => 4,
        }
    }
}

/// Playback stopped by external availability loss, awaiting recovery.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct PlaybackSuspension {
    /// Bit set of causes that have not yet recovered.
    reasons: u8,
    /// Whether playback was playing when the first cause stopped it.
    resume: bool,
}

/// Metadata of the existing independent Title demonstration.
struct AttractMetadata {
    /// Demonstration model and controller identity.
    record_identity: FlightRecordTailIdentityDocument,
    /// Display configuration of the demonstration, independent of player selections.
    difficulty: DifficultySettings,
}

/// Runtime visibility observed independently of input focus and tracking.
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "snake_case")]
pub enum XrVisibility {
    /// The application imagery is visible.
    Visible,
    /// Imagery remains visible behind runtime-owned UI.
    Blurred,
    /// The runtime hides application imagery.
    Hidden,
}

/// Same-session XR resource observations supplied by a platform adapter.
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
pub struct XrAvailability {
    /// Runtime visibility.
    pub visibility: XrVisibility,
    /// Whether the runtime grants application input focus.
    pub input_focused: bool,
    /// Whether the current frame has a usable head pose.
    pub tracking_valid: bool,
}

/// Resource observations that jointly determine presentation admission.
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum PresentationObservation {
    /// Completion or suspension of the active backend transition.
    Backend {
        /// Whether the selected backend is ready to present the application.
        ready: bool,
    },
    /// Current XR session, or None after its adapter releases the session.
    Xr {
        /// Retained observation; None releases the adapter's XR session.
        observation: Option<XrAvailability>,
    },
}

/// Opaque record-source identity within one application owner's lifetime.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RecordSourceId(u64);

/// Sole application owner of the game, player selection and sealed preparation metadata.
pub struct ApplicationSession {
    session: GameSession,
    aircraft: Result<crate::SelectedAircraft, birdman_game_content::AircraftDefinitionError>,
    controller:
        Result<crate::SelectedController, birdman_game_format::controller::ControllerFormatError>,
    controller_execution: crate::controller::execution::ControllerExecutionState,
    controller_observed_ms: f64,
    controller_pair:
        Result<birdman_game_core::TailControlProfile, crate::ControllerPreparationError>,
    difficulty: DifficultySettings,
    seed: u64,
    keyboard_controls: crate::flight_input::KeyboardControlSettings,
    display_settings: crate::display_settings::DisplaySettings,
    prepared: Option<PreparedFlight>,
    attract: Option<AttractMetadata>,
    archived: Option<ArchiveMetadata>,
    record_source_id: Option<RecordSourceId>,
    flight_clock: crate::flight_clock::FlightFrameClock,
    flight_input: crate::flight_input::FlightInputState,
    flight_failure: Option<FlightFrameError>,
    backend_ready: bool,
    xr_availability: Option<XrAvailability>,
    playback_suspension: Option<PlaybackSuspension>,
}

impl Default for ApplicationSession {
    fn default() -> Self {
        Self::with_difficulty(
            DifficultySettings::custom(
                InformationLevel::Full,
                crate::DEFAULT_ASSISTANCE,
                crate::DEFAULT_WEATHER,
            ),
            crate::DEFAULT_SESSION_SEED,
        )
    }
}

impl ApplicationSession {
    /// Returns the keyboard settings selected for the next flight preparation.
    pub fn keyboard_controls(&self) -> crate::flight_input::KeyboardControlSettings {
        self.keyboard_controls
    }

    /// Returns the display adjustment selection applied to every surface.
    pub fn display_settings(&self) -> crate::display_settings::DisplaySettings {
        self.display_settings
    }

    /// Creates the existing Title state with explicit reproducible settings.
    pub fn new(control_mode: ControlMode, seed: u64) -> Self {
        Self::with_difficulty(crate::default_difficulty(control_mode), seed)
    }

    fn with_difficulty(difficulty: DifficultySettings, seed: u64) -> Self {
        let aircraft = crate::SelectedAircraft::bundled();
        let controller = crate::SelectedController::bundled();
        let controller_pair = match (&aircraft, &controller) {
            (Ok(aircraft), Ok(controller)) => controller.prepare(aircraft.definition()),
            (Err(cause), _) => Err(crate::ControllerPreparationError::Aircraft(cause.clone())),
            (_, Err(cause)) => Err(crate::ControllerPreparationError::Document(cause.clone())),
        };
        Self {
            session: GameSession::new(),
            aircraft,
            controller,
            controller_pair,
            controller_execution: Default::default(),
            controller_observed_ms: 0.0,
            difficulty,
            seed,
            keyboard_controls: crate::flight_input::KeyboardControlSettings::default(),
            display_settings: crate::display_settings::DisplaySettings::default(),
            prepared: None,
            attract: None,
            archived: None,
            record_source_id: Some(RecordSourceId(0)),
            flight_clock: crate::flight_clock::FlightFrameClock::default(),
            flight_input: crate::flight_input::FlightInputState::default(),
            flight_failure: None,
            backend_ready: true,
            xr_availability: None,
            playback_suspension: None,
        }
    }

    /// Borrows the selected original and validated aircraft definition.
    pub fn aircraft(
        &self,
    ) -> Result<&crate::SelectedAircraft, birdman_game_content::AircraftDefinitionError> {
        self.aircraft.as_ref().map_err(Clone::clone)
    }

    /// Borrows the independently validated controller and its original source.
    pub fn controller(
        &self,
    ) -> Result<&crate::SelectedController, birdman_game_format::controller::ControllerFormatError>
    {
        self.controller.as_ref().map_err(Clone::clone)
    }

    /// Borrows the current pair result, resolved once when either selection changes.
    pub fn controller_pair(
        &self,
    ) -> Result<birdman_game_core::TailControlProfile, crate::ControllerPreparationError> {
        self.controller_pair.clone()
    }

    fn refresh_controller_pair(&mut self) {
        self.controller_pair = match (&self.aircraft, &self.controller) {
            (Ok(aircraft), Ok(controller)) => controller.prepare(aircraft.definition()),
            (Err(cause), _) => Err(crate::ControllerPreparationError::Aircraft(cause.clone())),
            (_, Err(cause)) => Err(crate::ControllerPreparationError::Document(cause.clone())),
        };
    }

    /// Commits an intrinsically valid controller; pair incompatibility blocks preparation.
    pub fn select_controller(
        &mut self,
        controller: crate::SelectedController,
    ) -> Result<(), GameSessionError> {
        if !matches!(
            self.session.snapshot().phase(),
            SessionPhase::Title | SessionPhase::FlightSetup
        ) {
            return Err(GameSessionError::InvalidTransition);
        }
        self.controller = Ok(controller);
        self.refresh_controller_pair();
        self.prepared = None;
        self.attract = None;
        Ok(())
    }

    /// Commits one validated selection while flight configuration is editable.
    pub fn select_aircraft(
        &mut self,
        aircraft: crate::SelectedAircraft,
    ) -> Result<(), GameSessionError> {
        if !matches!(
            self.session.snapshot().phase(),
            SessionPhase::Title | SessionPhase::FlightSetup
        ) {
            return Err(GameSessionError::InvalidTransition);
        }
        self.aircraft = Ok(aircraft);
        self.refresh_controller_pair();
        self.prepared = None;
        self.attract = None;
        Ok(())
    }

    /// Borrows the canonical game for queries without exposing mutation.
    pub fn core_session(&self) -> &GameSession {
        &self.session
    }

    /// Returns the envelope conditions exceeded at the latest tick's published
    /// state, re-evaluated at that state with the prepared load model.
    ///
    /// The tick report derives its set from the same published-state
    /// re-evaluation, so this value matches the report of the tick that
    /// produced the current state. Absent outside a live flight, or when the
    /// prepared load model cannot be rebuilt or evaluated.
    pub fn aerodynamic_limits(&self) -> Option<HybridLimits> {
        let state = self.session.snapshot().tail_flight_state()?;
        let definition = self.aircraft.as_ref().ok()?.definition();
        let surfaces = definition.surfaces().ok()?;
        let prepared = self.prepared.as_ref()?;
        let height_levels = definition.height_levels().ok()?;
        let loads = prepared.loads(definition, &surfaces, &height_levels).ok()?;
        loads
            .evaluate_hybrid(&state.flight_state(), state.incidence())
            .ok()
            .map(|evaluation| evaluation.limits())
    }

    /// Identifies the retained record source; exhaustion makes further source IDs unavailable.
    pub const fn record_source_id(&self) -> Option<RecordSourceId> {
        self.record_source_id
    }

    /// Returns the retained player selection.
    pub fn difficulty(&self) -> DifficultySettings {
        self.difficulty
    }

    /// Returns demonstration settings only while its independent record is displayed.
    pub fn display_difficulty(&self) -> DifficultySettings {
        if self.session.snapshot().phase() == SessionPhase::Attract {
            self.attract
                .as_ref()
                .map_or(self.difficulty, |metadata| metadata.difficulty)
        } else if let Some(archive) = &self.archived {
            archive.settings()
        } else {
            self.difficulty
        }
    }

    /// Returns the recorded/sealed mode, or the current editable selection's mode.
    pub fn display_control_mode(&self) -> Option<ControlMode> {
        match self.session.snapshot().phase() {
            SessionPhase::FlightRunning
            | SessionPhase::FlightPaused { .. }
            | SessionPhase::Result
            | SessionPhase::Replay
            | SessionPhase::Attract => self
                .session
                .playback_record()
                .and_then(|record| record.header().execution.and_then(|e| e.builtin_mode())),
            SessionPhase::BriefingPreparing
            | SessionPhase::BriefingReady
            | SessionPhase::BriefingFailed { .. }
            | SessionPhase::Countdown { .. } => self
                .prepared
                .as_ref()
                .and_then(|prepared| prepared.execution.builtin_mode()),
            _ if !self.controller_execution.selected.is_builtin() => None,
            _ => self.controller().ok().and_then(|selected| {
                commands::control_mode(
                    self.difficulty.assistance(),
                    selected.document().shared_authority,
                )
                .ok()
            }),
        }
    }

    /// Returns the saved preset when displaying an archive, retaining player selections separately.
    pub fn display_preset(&self) -> DifficultyPreset {
        self.archived.as_ref().map_or_else(
            || self.display_difficulty().preset_label(),
            ArchiveMetadata::preset,
        )
    }

    /// Borrows metadata of the currently opened external record.
    pub fn archive(&self) -> Option<&ArchiveMetadata> {
        self.archived.as_ref()
    }

    /// Returns the input seed, independent of a displayed demonstration or archive.
    pub fn seed(&self) -> u64 {
        self.seed
    }

    /// Borrows metadata produced by the same successful physical preparation.
    pub fn prepared(&self) -> Option<&PreparedFlight> {
        self.prepared.as_ref()
    }

    /// Borrows model and controller names from the currently displayed record or flight.
    pub fn display_control_identity(&self) -> Option<&FlightRecordTailIdentityDocument> {
        match self.session.snapshot().phase() {
            SessionPhase::Attract => self
                .attract
                .as_ref()
                .map(|metadata| &metadata.record_identity),
            SessionPhase::Replay if self.archived.is_some() => self
                .archived
                .as_ref()
                .map(ArchiveMetadata::control_identity),
            _ => self
                .prepared
                .as_ref()
                .map(|metadata| &metadata.record_identity),
        }
    }

    /// Executes one canonical operation, preserving the core's classified failure semantics.
    pub fn execute(
        &mut self,
        command: SessionCommand,
        readiness: BackendReadiness,
    ) -> Result<(), ApplicationError> {
        if matches!(
            command,
            SessionCommand::Prepare {}
                | SessionCommand::StartCountdown {}
                | SessionCommand::Retry {}
                | SessionCommand::RetryBriefing {}
                | SessionCommand::EnterAttract {}
        ) && self.controller_execution.selected.is_builtin()
        {
            self.controller_pair().map_err(|cause| {
                ApplicationError::Preparation(crate::HybridSessionPreparationError::Controller(
                    cause,
                ))
            })?;
        }
        let previous = self.session.snapshot().phase();
        let result = self.execute_inner(command, readiness);
        self.synchronize_flight_driver(previous);
        if !matches!(
            self.session.snapshot().phase(),
            SessionPhase::Replay | SessionPhase::Attract
        ) {
            self.playback_suspension = None;
        }
        if result.is_ok() && !self.presentation_available() {
            self.observe_external_pause(ExternalPauseReason::TrackingSuspended, false)
                .map_err(ApplicationError::Session)?;
        }
        result
    }

    fn execute_inner(
        &mut self,
        command: SessionCommand,
        readiness: BackendReadiness,
    ) -> Result<(), ApplicationError> {
        if matches!(command, SessionCommand::Resume {}) {
            if let Some(error) = self.flight_failure {
                return Err(ApplicationError::Flight(error));
            }
            if self.flight_clock.processing_delayed()
                && matches!(
                    self.session.snapshot().phase(),
                    SessionPhase::FlightRunning | SessionPhase::FlightPaused { .. }
                )
            {
                self.session
                    .pause(PauseReason::ProcessingDelay)
                    .map_err(ApplicationError::Session)?;
            }
        }
        let result = match command {
            SessionCommand::SetKeyboardControls { settings } => {
                if !matches!(
                    self.session.snapshot().phase(),
                    SessionPhase::Title | SessionPhase::FlightSetup
                ) {
                    return Err(ApplicationError::Session(
                        GameSessionError::InvalidTransition,
                    ));
                }
                if !settings.is_valid() {
                    return Err(ApplicationError::Input(
                        birdman_game_core::TailControlError::InvalidPilotIntent,
                    ));
                }
                self.keyboard_controls = settings;
                return Ok(());
            }
            SessionCommand::SetDisplaySettings { settings } => {
                if !matches!(
                    self.session.snapshot().phase(),
                    SessionPhase::Title
                        | SessionPhase::FlightSetup
                        | SessionPhase::FlightPaused { .. }
                        | SessionPhase::Replay
                ) {
                    return Err(ApplicationError::Session(
                        GameSessionError::InvalidTransition,
                    ));
                }
                if !settings.is_valid() {
                    return Err(ApplicationError::Input(
                        birdman_game_core::TailControlError::InvalidPilotIntent,
                    ));
                }
                self.display_settings = settings;
                return Ok(());
            }
            SessionCommand::OpenSetup {} => self.session.open_setup(),
            SessionCommand::ReturnToTitle {} => self.session.return_to_title(),
            SessionCommand::CancelBriefing {} => {
                if matches!(
                    self.session.snapshot().phase(),
                    SessionPhase::BriefingPreparing
                        | SessionPhase::BriefingReady
                        | SessionPhase::BriefingFailed { .. }
                ) {
                    self.finish_controller(birdman_game_format::external_controller::FinishReason::CancelledBeforeFlight);
                }
                self.session.cancel_briefing()
            }
            SessionCommand::Prepare {} => {
                let mut prepared = commands::prepare_flight(
                    &mut self.session,
                    self.aircraft.as_ref().map_err(|cause| {
                        ApplicationError::Preparation(
                            crate::HybridSessionPreparationError::Aircraft(cause.clone()),
                        )
                    })?,
                    self.controller.as_ref().map_err(|cause| {
                        ApplicationError::Preparation(
                            crate::HybridSessionPreparationError::Controller(
                                crate::ControllerPreparationError::Document(cause.clone()),
                            ),
                        )
                    })?,
                    self.difficulty,
                    self.seed,
                    &mut self.controller_execution,
                    self.controller_observed_ms,
                )?;
                prepared.keyboard_controls = self.keyboard_controls;
                self.prepared = Some(prepared);
                self.advance_record_source();
                return self
                    .observe_readiness(readiness)
                    .map_err(ApplicationError::Session);
            }
            SessionCommand::RetryBriefing {} => {
                self.session
                    .retry_briefing()
                    .map_err(ApplicationError::Session)?;
                self.advance_record_source();
                return self
                    .observe_readiness(readiness)
                    .map_err(ApplicationError::Session);
            }
            SessionCommand::StartCountdown {} => {
                if !self.controller_execution.ready() {
                    return Err(ApplicationError::ControllerExecution(
                        "制御器への接続を準備している。".into(),
                    ));
                }
                self.start_countdown(3)
            }
            SessionCommand::CancelCountdown {} => self.session.cancel_countdown(),
            SessionCommand::Pause {} => self.session.pause(PauseReason::Manual),
            SessionCommand::Resume {} => self.session.resume(),
            SessionCommand::Abort {} => self.session.abort_flight().map(|_| ()),
            SessionCommand::Retry {} => {
                self.session.retry().map_err(ApplicationError::Session)?;
                self.restart_controller()?;
                self.advance_record_source();
                Ok(())
            }
            SessionCommand::EnterReplay {} if !self.replay_available() => {
                Err(GameSessionError::InvalidTransition)
            }
            SessionCommand::EnterReplay {} => self.session.enter_replay(),
            SessionCommand::LeaveReplay {} => self.session.leave_replay(),
            SessionCommand::EnterAttract {} => return self.enter_attract(),
            SessionCommand::LeaveAttract {} => self.session.leave_attract(),
            command @ (SessionCommand::SelectPreset { .. }
            | SessionCommand::SelectInformation { .. }
            | SessionCommand::SelectAssistance { .. }
            | SessionCommand::SelectWeather { .. }
            | SessionCommand::SetCue { .. }) => {
                self.difficulty = commands::resolve_difficulty(
                    &self.session,
                    self.difficulty,
                    &command,
                    self.seed,
                )?;
                self.prepared = None;
                return Ok(());
            }
        };
        result.map_err(ApplicationError::Session)?;
        if matches!(
            self.session.snapshot().phase(),
            SessionPhase::Title | SessionPhase::FlightSetup
        ) {
            self.prepared = None;
            self.archived = None;
        }
        Ok(())
    }

    /// Applies a platform resource observation without duplicating the preparation rules.
    pub fn observe_readiness(
        &mut self,
        readiness: BackendReadiness,
    ) -> Result<(), GameSessionError> {
        if !self.controller_execution.ready() {
            return Ok(());
        }
        match readiness {
            BackendReadiness::Preparing => Ok(()),
            BackendReadiness::Ready => self.session.mark_briefing_ready(),
            BackendReadiness::Failed(cause) => self.session.fail_briefing(cause),
        }
    }

    /// Returns admission from all retained backend and XR observations.
    pub fn presentation_available(&self) -> bool {
        self.backend_ready
            && self.xr_availability.is_none_or(|observation| {
                observation.visibility == XrVisibility::Visible
                    && observation.input_focused
                    && observation.tracking_valid
            })
    }

    /// Updates one resource observation and applies their combined availability.
    pub fn observe_presentation(
        &mut self,
        observation: PresentationObservation,
    ) -> Result<(), ApplicationError> {
        match observation {
            PresentationObservation::Backend { ready } => self.backend_ready = ready,
            PresentationObservation::Xr { observation } => self.xr_availability = observation,
        }
        self.observe_availability(
            ExternalPauseReason::TrackingSuspended,
            self.presentation_available(),
        )
    }

    /// Applies an external pause observation; recovery clears only its observed cause.
    pub fn observe_availability(
        &mut self,
        reason: ExternalPauseReason,
        available: bool,
    ) -> Result<(), ApplicationError> {
        self.observe_external_pause(reason, available)
            .map_err(ApplicationError::Session)
    }

    fn observe_external_pause(
        &mut self,
        reason: ExternalPauseReason,
        available: bool,
    ) -> Result<(), GameSessionError> {
        let previous = self.session.snapshot().phase();
        let core_reason = reason.core_reason();
        if !available {
            self.flight_input.invalidate();
        }
        let result = match previous {
            SessionPhase::Countdown { .. } if !available => self.session.cancel_countdown(),
            SessionPhase::Replay | SessionPhase::Attract if !available => {
                self.suspend_playback(reason)
            }
            SessionPhase::Replay | SessionPhase::Attract => self.resume_playback(reason),
            SessionPhase::FlightRunning | SessionPhase::FlightPaused { .. } if !available => {
                self.session.pause(core_reason)
            }
            SessionPhase::FlightPaused { .. } => self.session.clear_pause_reason(core_reason),
            _ => Ok(()),
        };
        self.synchronize_flight_driver(previous);
        result
    }

    /// Stops playback for an external cause and records whether it was playing.
    fn suspend_playback(&mut self, reason: ExternalPauseReason) -> Result<(), GameSessionError> {
        let was_playing = self
            .session
            .playback_clock()
            .is_some_and(|clock| clock.is_playing());
        match &mut self.playback_suspension {
            Some(suspension) => suspension.reasons |= reason.bit(),
            None => {
                self.playback_suspension = Some(PlaybackSuspension {
                    reasons: reason.bit(),
                    resume: was_playing,
                });
            }
        }
        self.session.set_playback_playing(false)
    }

    /// Resumes playback when the last external cause that stopped it recovers.
    fn resume_playback(&mut self, reason: ExternalPauseReason) -> Result<(), GameSessionError> {
        let Some(suspension) = &mut self.playback_suspension else {
            return Ok(());
        };
        suspension.reasons &= !reason.bit();
        if suspension.reasons != 0 {
            return Ok(());
        }
        let resume = suspension.resume;
        self.playback_suspension = None;
        if resume {
            self.session.set_playback_playing(true)?;
        }
        Ok(())
    }

    /// Starts an explicit presentation duration through the canonical core policy.
    pub fn start_countdown(&mut self, duration_seconds: u32) -> Result<(), GameSessionError> {
        if !self.presentation_available() {
            return Err(GameSessionError::PauseConditionsRemain);
        }
        self.session.start_countdown(duration_seconds)
    }

    /// Observes a single elapsed presentation interval for a specific attempt.
    pub fn observe_countdown(
        &mut self,
        token: u32,
        elapsed_seconds: f64,
        frame_available: bool,
    ) -> Result<CountdownProgress, GameSessionError> {
        let previous = self.session.snapshot().phase();
        let result = self.session.observe_countdown(
            token,
            elapsed_seconds,
            frame_available
                && self.presentation_available()
                && !self.flight_clock.processing_delayed(),
        );
        self.synchronize_flight_driver(previous);
        result
    }

    /// Advances exactly one existing physical tick without intercepting abnormal finalization.
    pub fn advance_tail_flight_tick(
        &mut self,
        input: TailFlightTickInput,
    ) -> Result<SessionSnapshot, GameSessionError> {
        if self
            .prepared
            .as_ref()
            .is_some_and(|prepared| prepared.execution.builtin_mode().is_none())
        {
            return Err(GameSessionError::InvalidTransition);
        }
        let previous = self.session.snapshot().phase();
        let definition = self
            .aircraft
            .as_ref()
            .map_err(|_| GameSessionError::InvalidTransition)?
            .definition();
        let surfaces = definition
            .surfaces()
            .map_err(|_| GameSessionError::InvalidTransition)?;
        let prepared = self
            .prepared
            .as_mut()
            .ok_or(GameSessionError::InvalidTransition)?;
        let height_levels = definition
            .height_levels()
            .map_err(|_| GameSessionError::InvalidTransition)?;
        let loads = prepared.loads(definition, &surfaces, &height_levels)?;
        let result = prepared.advance(&mut self.session, definition, input, &loads);
        self.synchronize_flight_driver(previous);
        result
    }

    /// Opens a validated external record and discards the unrelated sealed live metadata.
    pub(crate) fn open_archived_replay(
        &mut self,
        record: FlightRecord,
    ) -> Result<(), GameSessionError> {
        let previous = self.session.snapshot().phase();
        self.session.open_archived_replay(record)?;
        self.flight_failure = None;
        self.synchronize_flight_driver(previous);
        self.advance_record_source();
        self.prepared = None;
        self.archived = None;
        Ok(())
    }

    /// Validates and installs an external snapshot record with its exact metadata atomically.
    pub fn open_archived_record_json(&mut self, json: &str) -> Result<(), ArchiveError> {
        let (record, metadata) = ArchiveMetadata::decode(json).map_err(ArchiveError::Format)?;
        self.open_archived_replay(record)
            .map_err(ArchiveError::Session)?;
        self.archived = Some(metadata);
        Ok(())
    }

    /// Authorizes recorded aircraft imagery independently of archive/analysis availability.
    pub fn replay_available(&self) -> bool {
        let Some(record) = self.core_session().playback_record() else {
            return true;
        };
        let Some(identity) = self.display_control_identity() else {
            return true;
        };
        let Ok(selected) = self.aircraft() else {
            return false;
        };
        identity.aircraft_configuration_id == selected.definition().document().configuration_id
            && record.header().scenario.aircraft_model_version
                == selected.definition().document().model_version
            && identity
                .aircraft_sha256
                .as_deref()
                .map_or_else(|| selected.is_bundled(), |sha| sha == selected.raw_sha256())
    }

    /// Returns the mass model and gravity of the aircraft that produced the
    /// retained record, for record-derived energy presentation.
    ///
    /// The supply is present only when a record is retained and the record is
    /// positively identified with the selected aircraft under the same rule
    /// as [`Self::replay_available`]; the record itself stores no mass data.
    pub fn record_aircraft(&self) -> Option<(AircraftModel, Gravity)> {
        self.core_session().playback_record()?;
        if !self.replay_available() {
            return None;
        }
        let selected = self.aircraft().ok()?;
        let gravity = Gravity::try_new(selected.definition().document().trim.gravity_mps2).ok()?;
        Some((selected.definition().aircraft(), gravity))
    }

    /// Executes an admitted query or clock effect on the retained record source.
    pub fn execute_record(&mut self, command: RecordCommand) -> Result<(), ApplicationError> {
        match command {
            RecordCommand::SeekAnalysis { time_seconds } => {
                let record = self
                    .session
                    .playback_record()
                    .ok_or(ApplicationError::Session(
                        GameSessionError::InvalidTransition,
                    ))?;
                crate::record_query::validate_record_time(record, time_seconds)
                    .map_err(ApplicationError::Record)
            }
            RecordCommand::SeekReplay { time_seconds } => self
                .seek_playback(time_seconds)
                .map(|_| ())
                .map_err(ApplicationError::Session),
            RecordCommand::ToggleReplayPlaying {} => {
                let playing = self
                    .session
                    .playback_clock()
                    .ok_or(ApplicationError::Session(
                        GameSessionError::InvalidTransition,
                    ))?
                    .is_playing();
                self.set_playback_playing(!playing)
                    .map_err(ApplicationError::Session)
            }
            RecordCommand::SetReplayRate { code } => self
                .set_playback_rate_code(code)
                .map_err(ApplicationError::Session),
        }
    }

    /// Updates the core-owned playback clock without changing record ownership.
    pub fn advance_playback(&mut self, seconds: f64) -> Result<f64, GameSessionError> {
        self.session.advance_playback(seconds)
    }

    /// Seeks the core-owned playback clock.
    pub fn seek_playback(&mut self, seconds: f64) -> Result<f64, GameSessionError> {
        self.playback_suspension = None;
        self.session.seek_playback(seconds)
    }

    /// Changes playback speed through the core's validated rate codes.
    pub fn set_playback_rate_code(&mut self, code: u32) -> Result<(), GameSessionError> {
        self.session.set_playback_rate_code(code)
    }

    /// Changes only the core-owned playback running state.
    pub fn set_playback_playing(&mut self, playing: bool) -> Result<(), GameSessionError> {
        if playing && !self.replay_available() {
            return Err(GameSessionError::InvalidTransition);
        }
        if playing && !self.presentation_available() {
            return Err(GameSessionError::PauseConditionsRemain);
        }
        self.playback_suspension = None;
        self.session.set_playback_playing(playing)
    }

    fn advance_record_source(&mut self) {
        self.record_source_id = self
            .record_source_id
            .and_then(|source| source.0.checked_add(1))
            .map(RecordSourceId);
    }

    fn enter_attract(&mut self) -> Result<(), ApplicationError> {
        if self.session.snapshot().phase() != SessionPhase::Title {
            return Err(ApplicationError::Session(
                GameSessionError::InvalidTransition,
            ));
        }
        if self.attract.is_none() {
            let (record, metadata) = build_demo_record(
                self.aircraft().map_err(|cause| {
                    ApplicationError::Preparation(crate::HybridSessionPreparationError::Aircraft(
                        cause,
                    ))
                })?,
                self.controller().map_err(|cause| {
                    ApplicationError::Preparation(crate::HybridSessionPreparationError::Controller(
                        crate::ControllerPreparationError::Document(cause),
                    ))
                })?,
            )?;
            self.session
                .install_attract_record(record)
                .map_err(ApplicationError::Session)?;
            self.advance_record_source();
            self.attract = Some(metadata);
        }
        self.session
            .enter_attract()
            .map_err(ApplicationError::Session)
    }
}

/// Generation-side bound for the demo record; the demo flight itself ends
/// by water contact long before this bound, which only stops a pathological
/// generation loop. It is not a flight limit.
const DEMO_RECORD_GENERATION_MAX_TICKS: u64 = 30_000;

fn build_demo_record(
    aircraft: &crate::SelectedAircraft,
    controller: &crate::SelectedController,
) -> Result<(FlightRecord, AttractMetadata), ApplicationError> {
    let difficulty = crate::default_difficulty(ControlMode::Automatic)
        .with_information(InformationLevel::Minimal)
        .with_weather(WeatherClass::Calm);
    let mut builder = GameSession::new();
    builder.open_setup().map_err(ApplicationError::Session)?;
    let mut prepared = commands::prepare_flight(
        &mut builder,
        aircraft,
        controller,
        difficulty,
        0xD3A0,
        &mut Default::default(),
        0.0,
    )?;
    builder
        .mark_briefing_ready()
        .map_err(ApplicationError::Session)?;
    builder
        .start_countdown(1)
        .map_err(ApplicationError::Session)?;
    let token = builder.countdown_token().ok_or(ApplicationError::Session(
        GameSessionError::InvalidTransition,
    ))?;
    builder
        .observe_countdown(token, 1.0, true)
        .map_err(ApplicationError::Session)?;
    let surfaces = aircraft.definition().surfaces().map_err(|cause| {
        ApplicationError::Preparation(crate::HybridSessionPreparationError::Aircraft(cause))
    })?;
    let height_levels = aircraft.definition().height_levels().map_err(|cause| {
        ApplicationError::Preparation(crate::HybridSessionPreparationError::Aircraft(cause))
    })?;
    let loads = prepared
        .loads(aircraft.definition(), &surfaces, &height_levels)
        .map_err(ApplicationError::Session)?;
    for tick in 0..DEMO_RECORD_GENERATION_MAX_TICKS {
        let input = demo_flight_input(tick as f64 / f64::from(birdman_game_core::PHYSICS_HZ))?;
        if let Err(error) = prepared.advance(&mut builder, aircraft.definition(), input, &loads)
            && builder.snapshot().phase() != SessionPhase::Result
        {
            return Err(ApplicationError::Session(error));
        }
        if builder.snapshot().phase() == SessionPhase::Result {
            break;
        }
    }
    let record = builder
        .take_finalized_result_record()
        .map_err(ApplicationError::Session)?;
    if record
        .duration_seconds()
        .map_err(ApplicationError::Record)?
        <= 0.0
    {
        return Err(ApplicationError::Session(
            GameSessionError::InvalidTransition,
        ));
    }
    Ok((
        record,
        AttractMetadata {
            record_identity: prepared.record_identity,
            difficulty,
        },
    ))
}

/// Demonstration flight profile flown by the rate autopilot.
///
/// A yaw-rate pulse after departure banks the aircraft into a gentle right
/// arc; the shorter counter pulse then tempers the bank growth. The yaw
/// response builds over several seconds, so the arc keeps developing after
/// the pulses end and the flight still terminates in water contact with a
/// descent profile close to the straight glide. Measured on the bundled
/// aircraft and controller: 24.0 s, heading from -45 degrees to -13 degrees.
fn demo_flight_input(elapsed_seconds: f64) -> Result<TailFlightTickInput, ApplicationError> {
    use birdman_game_core::{TailPilotIntent, TailPilotPositionCommand, TailRateTarget};
    let yaw_rate = if (2.0..6.0).contains(&elapsed_seconds) {
        0.10
    } else if (6.0..8.5).contains(&elapsed_seconds) {
        -0.10
    } else {
        0.0
    };
    Ok(TailFlightTickInput::new(
        TailPilotIntent::try_new(0.0, 0.0).map_err(ApplicationError::Input)?,
        TailRateTarget::try_new(0.0, yaw_rate).map_err(ApplicationError::Input)?,
        TailPilotPositionCommand::Hold,
    ))
}

#[cfg(test)]
mod tests;
