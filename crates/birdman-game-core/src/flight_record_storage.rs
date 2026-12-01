#[cfg(verus_only)]
use vstd::prelude::*;

use alloc::vec::Vec;

/// Invalid lifecycle operations or inconsistent bounded-record input.
#[cfg_attr(verus_only, verus_verify)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FlightRecordError {
    /// The header violates the physics or version contract.
    InvalidHeader,
    /// The record has already been initialized.
    AlreadyStarted,
    /// No initial sample has been recorded.
    NotStarted,
    /// The record has already been finalized.
    AlreadyFinalized,
    /// The sample buffer could not grow to hold another sample.
    CapacityExceeded,
    /// The requested buffer could not be reserved during preparation.
    AllocationFailed,
    /// The supplied tick or fraction is invalid or non-monotonic.
    InvalidTime,
    /// Derived telemetry contains a non-finite value or a negative speed.
    InvalidTelemetry,
    /// Finalization time does not match the latest stored sample.
    FinalizationMismatch,
    /// Imported record samples violate the core record invariants.
    InvalidArchive,
    /// The original failure disagrees with the terminal reason.
    IncompatibleFailure,
}

impl core::fmt::Display for FlightRecordError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            Self::InvalidHeader => {
                f.write_str("flight record header violates the physics or version contract")
            }
            Self::AlreadyStarted => f.write_str("flight record has already started"),
            Self::NotStarted => f.write_str("flight record has not started"),
            Self::AlreadyFinalized => f.write_str("flight record has already been finalized"),
            Self::CapacityExceeded => f.write_str("flight record sample buffer could not grow"),
            Self::AllocationFailed => f.write_str("flight record buffer reservation failed"),
            Self::InvalidTime => f.write_str("flight record time is invalid or non-monotonic"),
            Self::InvalidTelemetry => {
                f.write_str("flight telemetry is non-finite or has negative speed")
            }
            Self::FinalizationMismatch => {
                f.write_str("flight record terminal time differs from its latest sample")
            }
            Self::InvalidArchive => f.write_str("flight record archive violates sample invariants"),
            Self::IncompatibleFailure => {
                f.write_str("flight record failure differs from its terminal reason")
            }
        }
    }
}

impl core::error::Error for FlightRecordError {}

#[cfg_attr(verus_only, verus_verify)]
pub struct FlightRecordStorage<Header, Sample, Finalization> {
    pub(super) header: Header,
    pub(super) samples: Vec<Sample>,
    pub(super) finalization: Option<Finalization>,
}

impl<Header, Sample, Finalization> FlightRecordStorage<Header, Sample, Finalization> {
    #[cfg_attr(verus_only, verus_spec(outcome =>
        ensures
            final(self).header == old(self).header,
            final(self).finalization == old(self).finalization,
            match outcome {
                Ok(()) => old(self).samples@.len() < usize::MAX
                    && final(self).samples@ == old(self).samples@.push(sample)
                    && final(self).samples@.len() == old(self).samples@.len() + 1,
                Err(error) => error == FlightRecordError::CapacityExceeded
                    && final(self).samples@ == old(self).samples@,
            },
    ))]
    pub(super) fn push(&mut self, sample: Sample) -> Result<(), FlightRecordError> {
        if self.samples.len() == usize::MAX {
            return Err(FlightRecordError::CapacityExceeded);
        }
        if self.samples.try_reserve(1).is_err() {
            return Err(FlightRecordError::CapacityExceeded);
        }
        self.samples.push(sample);
        Ok(())
    }
}

impl<Header, Sample, Finalization: Copy> FlightRecordStorage<Header, Sample, Finalization> {
    #[cfg_attr(verus_only, verus_spec(outcome =>
        requires
            old(self).finalization.is_none() && old(self).samples@.len() > 0
                ==> validate.requires((&old(self).samples@.last(),)),
        ensures
            final(self).header == old(self).header,
            final(self).samples@ == old(self).samples@,
            match outcome {
                Ok(finalized) => old(self).finalization.is_none()
                    && old(self).samples@.len() > 0
                    && final(self).finalization == Some(finalized)
                    && validate.ensures((&old(self).samples@.last(),), Ok(finalized)),
                Err(error) => *final(self) == *old(self)
                    && if old(self).finalization.is_some() {
                        error == FlightRecordError::AlreadyFinalized
                    } else if old(self).samples@.len() == 0 {
                        error == FlightRecordError::NotStarted
                    } else {
                        validate.ensures((&old(self).samples@.last(),), Err(error))
                    },
            },
    ))]
    pub(super) fn finalize_with(
        &mut self,
        validate: impl FnOnce(&Sample) -> Result<Finalization, FlightRecordError>,
    ) -> Result<Finalization, FlightRecordError> {
        if self.finalization.is_some() {
            return Err(FlightRecordError::AlreadyFinalized);
        }
        let latest = self.samples.last().ok_or(FlightRecordError::NotStarted)?;
        let finalized = validate(latest)?;
        self.finalization = Some(finalized);
        Ok(finalized)
    }
}
