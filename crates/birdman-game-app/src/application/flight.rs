use birdman_game_core::{
    DynamicsError, GameSessionError, PauseReason, SessionPhase, TailControlError,
    TailFlightTickState,
};

use super::{ApplicationSession, ExternalPauseReason};
use crate::flight_clock::{FlightClockError, FlightFrameAdvance, FlightTickAdmission};
use crate::flight_input::{FlightActionKey, FlightGamepadObservation, FlightKeyObservation};

/// Original cause that stops live frame admission until the flight is replaced.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FlightFrameError {
    /// A presentation timestamp was negative, non-finite or non-monotonic.
    Clock(FlightClockError),
    /// The common input normalizer rejected an intent.
    Input(TailControlError),
    /// The confirmed physical pilot target could not be normalized.
    PilotPosition(DynamicsError),
    /// The prepared session rejected an attempted physical tick.
    Session(GameSessionError),
}
#[cfg(not(verus_only))]
impl core::fmt::Display for FlightFrameError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            Self::Clock(_) => f.write_str("Flight clock observation failed"),
            Self::Input(_) => f.write_str("Flight input was rejected"),
            Self::PilotPosition(_) => f.write_str("Pilot position conversion failed"),
            Self::Session(_) => f.write_str("Flight state update failed"),
        }
    }
}

#[cfg(not(verus_only))]
impl core::error::Error for FlightFrameError {
    fn source(&self) -> Option<&(dyn core::error::Error + 'static)> {
        match self {
            Self::Clock(cause) => Some(cause),
            Self::Input(cause) => Some(cause),
            Self::PilotPosition(cause) => Some(cause),
            Self::Session(cause) => Some(cause),
        }
    }
}

/// Admitted work and the last physical interval's start for render interpolation.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FlightFrameReport {
    /// Whether this observation changed the canonical phase or its pause causes.
    pub phase_changed: bool,
    /// Tick attempts, interpolation remainder or a processing-delay transition.
    pub advance: FlightFrameAdvance,
    /// Start of the final attempted tick; the current state remains owned by the session.
    pub previous_tick: Option<TailFlightTickState>,
}

impl ApplicationSession {
    /// Records a bound key transition and returns live admission for platform event routing.
    pub fn observe_flight_key(&mut self, observation: FlightKeyObservation) -> bool {
        self.flight_input.observe_key(observation);
        self.session.snapshot().phase() == SessionPhase::FlightRunning
            && self.flight_failure.is_none()
    }

    /// Admits an internally normalized touch-channel lifetime without a platform-specific owner.
    pub fn observe_flight_touch(
        &mut self,
        observation: crate::flight_input::FlightTouchObservation,
    ) -> bool {
        self.flight_input.observe_touch(observation)
    }

    /// Current touch-device lease, absent after takeover or retirement.
    pub fn flight_touch_generation(&self) -> Option<u32> {
        self.flight_input.touch_generation()
    }

    /// Allocates the next touch lease above the canonical retired generation floor.
    pub fn next_flight_touch_generation(&self) -> Option<u32> {
        self.flight_input.next_touch_generation()
    }

    /// Retires held keyboard and touch controls while retaining the physical gamepad owner.
    pub fn retire_surface_flight_input(&mut self) {
        self.flight_input.retire_surface();
    }

    /// Retires held controls and rearms gamepad takeover after an input-owner reset.
    pub fn invalidate_flight_input(&mut self) {
        self.flight_input.invalidate();
    }

    /// Records the press or release of an admitted flight action key.
    pub fn observe_flight_action_key(&mut self, key: FlightActionKey, pressed: bool) {
        self.flight_input.observe_action_key(key, pressed);
    }

    /// Returns admitted Up, Down, Left, Right, J, L, C, P, Escape, W, S, A and D states.
    pub fn accepted_flight_keys(&self) -> [bool; 13] {
        self.flight_input.accepted_keys()
    }

    /// Returns the shared physical-time remainder for render interpolation.
    pub fn flight_interpolation_fraction(&self) -> f64 {
        self.flight_clock.interpolation_fraction()
    }

    /// Reports whether the current run has a retained physical interval for display interpolation.
    pub fn flight_interpolation_ready(&self) -> bool {
        self.flight_clock.interpolation_ready()
    }

    /// Returns the original driver failure retained with the current flight or record.
    pub fn flight_failure(&self) -> Option<FlightFrameError> {
        self.flight_failure
    }

    /// Reports explicit Resume eligibility across the domain and live driver.
    pub fn can_resume(&self) -> bool {
        self.flight_failure.is_none()
            && self.presentation_available()
            && !self.flight_clock.processing_delayed()
            && self.session.can_resume()
    }

    /// Observes one presentation timestamp and samples raw devices before each admitted tick.
    ///
    /// Initial and resumed frames admit zero ticks. A terminal result retires the
    /// remaining budget; another failure retains its cause and pauses the flight.
    pub fn advance_flight_frame(
        &mut self,
        timestamp_ms: f64,
        gamepads: &[FlightGamepadObservation],
        frame_available: bool,
    ) -> Result<FlightFrameReport, FlightFrameError> {
        self.controller_execution
            .check_deadline(self.controller_observed_ms);
        self.synchronize_controller_fault();
        if self.controller_execution.hitl()
            && self.controller_fault().is_some()
            && matches!(
                self.session.snapshot().phase(),
                SessionPhase::FlightRunning | SessionPhase::FlightPaused { .. }
            )
        {
            self.session
                .abort_flight()
                .map_err(FlightFrameError::Session)?;
            self.finish_controller_result();
        }
        let phase_before = self.session.snapshot().phase();
        if let Some(error) = self.flight_failure
            && matches!(
                self.session.snapshot().phase(),
                SessionPhase::FlightRunning | SessionPhase::FlightPaused { .. }
            )
        {
            return Err(error);
        }
        self.observe_external_pause(ExternalPauseReason::DocumentHidden, frame_available)
            .map_err(FlightFrameError::Session)?;
        if self.session.snapshot().phase() != SessionPhase::FlightRunning {
            self.flight_clock.suspend();
            self.flight_input.set_active(false);
        }
        let definition = self
            .aircraft
            .as_ref()
            .map_err(|_| FlightFrameError::Session(GameSessionError::InvalidTransition))?
            .definition();
        let surfaces = if self.session.snapshot().phase() == SessionPhase::FlightRunning {
            Some(
                definition
                    .surfaces()
                    .map_err(|_| FlightFrameError::Session(GameSessionError::InvalidTransition))?,
            )
        } else {
            None
        };
        let height_levels = if surfaces.is_some() {
            Some(
                definition
                    .height_levels()
                    .map_err(|_| FlightFrameError::Session(GameSessionError::InvalidTransition))?,
            )
        } else {
            None
        };
        let loads = surfaces
            .as_ref()
            .zip(height_levels.as_ref())
            .map(|(surfaces, height_levels)| {
                self.prepared
                    .as_ref()
                    .ok_or(GameSessionError::InvalidTransition)?
                    .loads(definition, surfaces, height_levels)
            })
            .transpose()
            .map_err(FlightFrameError::Session)?;
        let controller = &mut self.controller_execution;
        let observed_ms = self.controller_observed_ms;
        let lockstep = controller.native() && !controller.hitl();
        let transport_waiting = controller.waiting();
        let session = &mut self.session;
        let prepared = &mut self.prepared;
        let input = &mut self.flight_input;
        let mut failure = None;
        let mut previous_tick = None;
        let advance =
            self.flight_clock
                .advance_frame(timestamp_ms, lockstep, transport_waiting, || {
                    if controller.waiting() {
                        return FlightTickAdmission::Waiting;
                    }
                    let tick = session.snapshot().tail_flight_state();
                    let result = (|| {
                        let previous = tick.ok_or(FlightFrameError::Session(
                            GameSessionError::InvalidTransition,
                        ))?;
                        let mapping = session.tail_pilot_position_mapping().ok_or(
                            FlightFrameError::Session(GameSessionError::InvalidTransition),
                        )?;
                        let stop_target = previous
                            .pilot_stopping_target()
                            .filter(|_| previous.pilot_motion_limited());
                        input.observe_pilot_stop(stop_target.is_some());
                        let held = mapping
                            .normalized_target(crate::flight_input::pilot_position_pickup_target(
                                previous,
                            ))
                            .map_err(FlightFrameError::PilotPosition)?;
                        let prepared = prepared.as_mut().ok_or(FlightFrameError::Session(
                            GameSessionError::InvalidTransition,
                        ))?;
                        let demand = if let Some(demand) = controller.ready_demand() {
                            demand
                        } else {
                            input
                                .tick_input(
                                    prepared.body_rate_bounds,
                                    gamepads,
                                    held.value(),
                                    prepared.keyboard_controls,
                                    |step| {
                                        let position =
                                            birdman_game_core::PilotPositionTarget::try_new(
                                                &prepared.aircraft,
                                                (previous.pilot_position_demand().position_m()
                                                    + step)
                                                    .clamp(
                                                        prepared.aircraft.pilot_position_bounds_m()
                                                            [0],
                                                        prepared.aircraft.pilot_position_bounds_m()
                                                            [1],
                                                    ),
                                            )
                                            .map_err(|_| TailControlError::InvalidPilotIntent)?;
                                        mapping
                                            .normalized_target(position)
                                            .map_err(|_| TailControlError::InvalidPilotIntent)
                                    },
                                )
                                .map_err(FlightFrameError::Input)?
                        };
                        let demand = if prepared.execution.builtin_mode().is_none() {
                            let response = if let Some(response) = controller.take_ready_response()
                            {
                                Some(response)
                            } else {
                                let load = loads.as_ref().ok_or(FlightFrameError::Session(
                                    GameSessionError::InvalidTransition,
                                ))?;
                                let sensors = match birdman_game_core::observe_tail_controller(
                                    &prepared.aircraft,
                                    previous,
                                    load,
                                ) {
                                    Ok(sensors) => sensors,
                                    Err(cause) => {
                                        return session
                                            .fail_tail_flight_observation(cause)
                                            .map(Some)
                                            .map_err(FlightFrameError::Session);
                                    }
                                };
                                let observation = super::controller::controller_observation(
                                    previous,
                                    sensors,
                                    demand,
                                    prepared.execution.requested_mode(),
                                    controller.previous_accepted_seconds(),
                                );
                                controller.evaluate(observation, demand, observed_ms)
                            };
                            let Some((demand, angles)) = response else {
                                return Ok(None);
                            };
                            demand.with_external_request(
                                birdman_game_core::TailIncidenceRequest::try_new(
                                    angles[0], angles[1],
                                )
                                .map_err(FlightFrameError::Input)?,
                            )
                        } else {
                            demand
                        };
                        let result = prepared
                            .advance(
                                session,
                                definition,
                                demand,
                                loads
                                    .as_ref()
                                    .ok_or(GameSessionError::InvalidTransition)
                                    .map_err(FlightFrameError::Session)?,
                            )
                            .map_err(FlightFrameError::Session);
                        let elapsed = result.as_ref().is_ok_and(|snapshot| {
                            snapshot
                                .tail_flight_state()
                                .is_some_and(|state| state.tick_index() > previous.tick_index())
                                || snapshot.result().is_some_and(|result| match result.state {
                                    birdman_game_core::SessionTerminalState::TailTick(state) => {
                                        state.tick_index() > previous.tick_index()
                                    }
                                    birdman_game_core::SessionTerminalState::TailWaterContact(
                                        contact,
                                    ) => {
                                        contact.interval_start_tick() > previous.tick_index()
                                            || contact.fraction() > 0.0
                                    }
                                })
                        });
                        if elapsed {
                            let stopped = result
                                .as_ref()
                                .ok()
                                .and_then(|snapshot| snapshot.tail_flight_state())
                                .is_some_and(|state| state.pilot_motion_limited());
                            input.confirm_tick(demand, stopped);
                        }
                        if result.is_ok() && prepared.execution.builtin_mode().is_none() {
                            let accepted =
                                super::controller::controller_adoption(session, previous)
                                    .map_err(FlightFrameError::Session)?;
                            controller.accepted(accepted, observed_ms);
                        }
                        result.map(Some)
                    })();
                    previous_tick = tick;
                    match result {
                        Ok(None) => FlightTickAdmission::Waiting,
                        Ok(Some(_)) => {
                            if session.snapshot().phase() == SessionPhase::FlightRunning {
                                if controller.waiting() {
                                    FlightTickAdmission::Awaiting
                                } else {
                                    FlightTickAdmission::Advanced
                                }
                            } else {
                                FlightTickAdmission::Stopped
                            }
                        }
                        Err(error) => {
                            if session.snapshot().phase() != SessionPhase::Result {
                                failure = Some(error);
                            }
                            FlightTickAdmission::Stopped
                        }
                    }
                });
        self.synchronize_controller_fault();
        if self.session.snapshot().phase() == SessionPhase::Result {
            self.finish_controller_result();
        }
        let advance = match advance {
            Ok(advance) => advance,
            Err(error) => {
                return Err(self.retain_flight_failure(FlightFrameError::Clock(error)));
            }
        };
        if let Some(error) = failure {
            return Err(self.retain_flight_failure(error));
        }
        if let FlightFrameAdvance::ProcessingDelay { blocked } = advance
            && matches!(
                self.session.snapshot().phase(),
                SessionPhase::Countdown { .. }
                    | SessionPhase::FlightRunning
                    | SessionPhase::FlightPaused { .. }
            )
        {
            self.observe_external_pause(ExternalPauseReason::ProcessingDelay, !blocked)
                .map_err(FlightFrameError::Session)?;
        }
        if self.session.snapshot().phase() != SessionPhase::FlightRunning {
            self.flight_input.set_active(false);
            self.flight_clock.suspend();
        }
        Ok(FlightFrameReport {
            phase_changed: phase_before != self.session.snapshot().phase(),
            advance,
            previous_tick,
        })
    }

    pub(super) fn synchronize_flight_driver(&mut self, previous: SessionPhase) {
        let phase = self.session.snapshot().phase();
        if phase == SessionPhase::FlightRunning {
            if previous != SessionPhase::FlightRunning {
                self.controller_execution
                    .resume(self.controller_observed_ms);
                self.flight_clock.resume();
                self.flight_input.set_active(true);
            }
        } else {
            if previous == SessionPhase::FlightRunning
                && matches!(phase, SessionPhase::FlightPaused { .. })
                && let Some(state) = self.session.snapshot().tail_flight_state()
            {
                self.controller_execution.pause(
                    state.tick_index(),
                    state.tick_index() as f64 / f64::from(birdman_game_core::PHYSICS_HZ),
                    [
                        state.incidence().elevator_rad(),
                        state.incidence().rudder_rad(),
                    ],
                    self.controller_observed_ms,
                );
            }
            if phase == SessionPhase::Result {
                self.finish_controller_result();
            }
            self.flight_clock.suspend();
            self.flight_input.set_active(false);
            if !matches!(phase, SessionPhase::FlightPaused { .. }) {
                self.flight_input.clear_action_keys();
            }
            if matches!(
                phase,
                SessionPhase::Title
                    | SessionPhase::FlightSetup
                    | SessionPhase::BriefingPreparing
                    | SessionPhase::BriefingReady
                    | SessionPhase::BriefingFailed { .. }
                    | SessionPhase::Countdown { .. }
            ) {
                self.flight_failure = None;
            }
        }
    }

    fn retain_flight_failure(&mut self, error: FlightFrameError) -> FlightFrameError {
        let retained = *self.flight_failure.get_or_insert(error);
        self.flight_clock.suspend();
        self.flight_input.set_active(false);
        if self.session.snapshot().phase() == SessionPhase::FlightRunning {
            let _ = self.session.pause(PauseReason::Manual);
        }
        retained
    }
}

#[cfg(test)]
mod tests;
