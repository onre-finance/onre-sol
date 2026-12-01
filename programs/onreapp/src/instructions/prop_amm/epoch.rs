//! Fixed-boundary volume epochs of the modular Prop AMM tracker. The legacy tracker
//! keeps the deployed, trade-anchored epochs (`pricing::roll_prop_amm_volume_tracker`).
//!
//! The decayed volume itself is computed by `onre-pricing` with the same boundaries;
//! this module classifies the clock and rolls stored state.
//!
//! Epochs of duration `D` stay aligned to the stored `epoch_start`. Within an epoch,
//! current net volume counts at full weight. At the scheduled end of the epoch its net
//! becomes previous-epoch pressure and decays linearly to zero over the next `D`, even
//! when no trade rolled the stored state. Trades advance `epoch_start` by whole
//! multiples of `D`, never to the trade's own timestamp, so late trades cannot extend
//! or restart decay. After two or more elapsed epochs all history has expired.
use crate::OnreError;
use anchor_lang::prelude::*;

/// Position of `now` relative to the stored epoch.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Epoch {
    /// No stored epoch, or a clock before it: no history applies.
    Unstarted,
    /// Inside the stored epoch, `elapsed` seconds after its start.
    Current { elapsed: u64 },
    /// The stored epoch ended; its net decays from the scheduled boundary.
    Previous { elapsed: u64 },
    /// Two or more epochs elapsed; all stored history has expired.
    Expired { elapsed: u64 },
}

/// State changes a recorded trade applies before accumulating its own volume.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Rollover {
    /// New aligned epoch start.
    pub start: i64,
    /// True when the stored current net becomes the previous net; otherwise it is cleared.
    pub carry_current_net: bool,
}

impl Epoch {
    pub(crate) fn at(epoch_start: i64, duration: u64, now: i64) -> Result<Self> {
        require!(duration > 0, OnreError::InvalidAmount);
        require!(now >= 0 && epoch_start >= 0, OnreError::InvalidTimestamp);
        if epoch_start == 0 || now < epoch_start {
            return Ok(Self::Unstarted);
        }
        let elapsed = (now - epoch_start) as u64;
        Ok(if elapsed as u128 >= duration as u128 * 2 {
            Self::Expired { elapsed }
        } else if elapsed >= duration {
            Self::Previous { elapsed }
        } else {
            Self::Current { elapsed }
        })
    }

    /// Cadence counts and current volume apply only inside the stored epoch.
    pub(crate) fn is_current(self) -> bool {
        matches!(self, Self::Current { .. })
    }

    /// Rollover a trade at `now` must apply first; `None` inside the current epoch.
    pub(crate) fn rollover(self, duration: u64, now: i64) -> Option<Rollover> {
        let aligned = |elapsed: u64| now - (elapsed % duration) as i64;
        match self {
            Self::Current { .. } => None,
            Self::Unstarted => Some(Rollover {
                start: now,
                carry_current_net: false,
            }),
            Self::Previous { elapsed } => Some(Rollover {
                start: aligned(elapsed),
                carry_current_net: true,
            }),
            Self::Expired { elapsed } => Some(Rollover {
                start: aligned(elapsed),
                carry_current_net: false,
            }),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const D: u64 = 100;

    /// Effective volume from `onre-pricing`, which both trackers use: decayed previous
    /// net, plus the current net while the stored epoch is current, plus the pending
    /// trade. It must follow the same fixed boundaries as `Epoch`.
    fn volume(start: u64, now: u64, previous_net: u128, current_net: u128, pending: u128) -> u128 {
        onre_pricing::hard_wall::effective_volume(start, D, now, previous_net, current_net, pending)
            .unwrap()
    }

    #[test]
    fn previous_net_decays_from_the_scheduled_boundary() {
        // Net sells of 100 in [100, 200) contribute 100, 50, 1 and 0 at 200, 250, 299 and 300.
        for (now, expected) in [(200, 100), (250, 50), (299, 1), (300, 0)] {
            assert_eq!(volume(100, now, 0, 100, 0), expected);
        }
        // A pending 20 at 299 counts at full weight on top of the decayed history.
        assert_eq!(volume(100, 299, 0, 100, 20), 21);
    }

    #[test]
    fn current_epoch_adds_decayed_previous_and_current_net() {
        let epoch = Epoch::at(100, D, 150).unwrap();
        assert!(epoch.is_current());
        assert_eq!(volume(100, 150, 80, 30, 5), 40 + 30 + 5);
        assert_eq!(epoch.rollover(D, 150), None);
    }

    #[test]
    fn rollover_keeps_boundaries_aligned_to_the_stored_start() {
        let late = Epoch::at(100, D, 299).unwrap();
        assert!(!late.is_current());
        assert_eq!(
            late.rollover(D, 299),
            Some(Rollover {
                start: 200,
                carry_current_net: true
            })
        );
        let expired = Epoch::at(100, D, 1_234).unwrap();
        assert_eq!(expired, Epoch::Expired { elapsed: 1_134 });
        assert_eq!(volume(100, 1_234, 9, 9, 7), 7);
        assert_eq!(
            expired.rollover(D, 1_234),
            Some(Rollover {
                start: 1_200,
                carry_current_net: false
            })
        );
    }

    #[test]
    fn unstarted_epoch_has_no_history_and_starts_at_now() {
        for (start, now) in [(0, 500), (600, 500)] {
            let epoch = Epoch::at(start, D, now).unwrap();
            assert_eq!(epoch, Epoch::Unstarted);
            assert_eq!(volume(start as u64, now as u64, 9, 9, 3), 3);
            assert_eq!(
                epoch.rollover(D, now),
                Some(Rollover {
                    start: now,
                    carry_current_net: false
                })
            );
        }
    }

    #[test]
    fn invalid_inputs_are_rejected() {
        assert!(Epoch::at(100, 0, 150).is_err());
        assert!(Epoch::at(100, D, -1).is_err());
        assert!(Epoch::at(-1, D, 150).is_err());
    }

    #[test]
    fn decay_keeps_full_u128_range() {
        let huge = u128::MAX / 2;
        assert_eq!(volume(100, 250, 0, huge, 0), huge / 2);
    }
}
