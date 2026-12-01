//! Let the Metal FIFO release a drawable before processing more cursor motion.
use std::time::{Duration, Instant};

const DRAWABLE_STALL: Duration = Duration::from_millis(3);

#[derive(Default)]
pub(super) struct DrawableRecovery {
    until: Option<Instant>,
    cursor_pending: bool,
}

#[derive(Debug, PartialEq, Eq)]
pub(super) enum CursorWake {
    Idle,
    WaitUntil(Instant),
    Redraw,
}

impl DrawableRecovery {
    pub fn presented(&mut self, acquired_in: Duration, now: Instant, refresh_millihertz: u32) {
        if acquired_in >= DRAWABLE_STALL && refresh_millihertz != 0 {
            let refresh_period = Duration::from_secs_f64(1000.0 / f64::from(refresh_millihertz));
            self.until = Some(now + refresh_period);
        }
    }

    /// Holds only the redraw request. The caller has already queued ordered input.
    pub fn defer_cursor_move(&mut self, now: Instant) -> bool {
        self.cursor_pending = self.until.is_some_and(|until| now < until);
        self.cursor_pending
    }

    /// Button edges, scroll, and platform-requested redraws take their usual path.
    pub fn reset(&mut self) {
        *self = Self::default();
    }

    pub fn service(&mut self, active: bool, now: Instant) -> CursorWake {
        if !active {
            self.reset();
        }
        if !self.cursor_pending {
            return CursorWake::Idle;
        }
        match self.until {
            Some(until) if now < until => CursorWake::WaitUntil(until),
            _ => {
                self.reset();
                CursorWake::Redraw
            }
        }
    }

    pub fn needs_refresh_rate(acquired_in: Duration) -> bool {
        acquired_in >= DRAWABLE_STALL
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fast_drawable_does_not_delay_cursor_requests() {
        let now = Instant::now();
        let mut recovery = DrawableRecovery::default();
        recovery.presented(Duration::from_millis(1), now, 60_000);
        assert!(!recovery.defer_cursor_move(now));
        assert_eq!(recovery.service(true, now), CursorWake::Idle);
    }

    #[test]
    fn drawable_stall_schedules_one_redraw_for_pending_cursor_motion() {
        let now = Instant::now();
        let mut recovery = DrawableRecovery::default();
        recovery.presented(Duration::from_millis(6), now, 60_000);
        assert_eq!(recovery.service(true, now), CursorWake::Idle);
        assert!(recovery.defer_cursor_move(now));
        assert!(recovery.defer_cursor_move(now + Duration::from_millis(10)));
        let until = now + Duration::from_secs_f64(1. / 60.);
        assert_eq!(recovery.service(true, now), CursorWake::WaitUntil(until));
        assert_eq!(recovery.service(true, until), CursorWake::Redraw);
        assert_eq!(recovery.service(true, until), CursorWake::Idle);
    }

    #[test]
    fn immediate_redraw_and_deactivation_cancel_pending_recovery() {
        let now = Instant::now();
        let mut recovery = DrawableRecovery::default();
        recovery.presented(Duration::from_millis(6), now, 60_000);
        assert!(recovery.defer_cursor_move(now));
        recovery.reset();
        assert!(!recovery.defer_cursor_move(now));

        recovery.presented(Duration::from_millis(6), now, 60_000);
        assert!(recovery.defer_cursor_move(now));
        assert_eq!(recovery.service(false, now), CursorWake::Idle);
        assert!(!recovery.defer_cursor_move(now));
    }
}
