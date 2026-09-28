use std::time::Duration;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ClockError {
    Rewind,
    Overflow,
}
impl std::fmt::Display for ClockError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "runtime clock {self:?}")
    }
}
impl std::error::Error for ClockError {}

pub trait RuntimeClock {
    fn now(&self) -> Duration;
}
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct FakeClock {
    now: Duration,
}
impl FakeClock {
    pub fn new() -> Self {
        Self::default()
    }
    pub fn advance(&mut self, elapsed: Duration) -> Result<(), ClockError> {
        self.now = self.now.checked_add(elapsed).ok_or(ClockError::Overflow)?;
        Ok(())
    }
    pub fn set(&mut self, now: Duration) -> Result<(), ClockError> {
        if now < self.now {
            return Err(ClockError::Rewind);
        }
        self.now = now;
        Ok(())
    }
}
impl RuntimeClock for FakeClock {
    fn now(&self) -> Duration {
        self.now
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn manual_clock_rejects_rewind_and_overflow_without_changing_time() {
        let mut clock = FakeClock::new();
        clock.advance(Duration::from_secs(2)).unwrap();
        assert_eq!(clock.set(Duration::from_secs(1)), Err(ClockError::Rewind));
        assert_eq!(clock.now(), Duration::from_secs(2));
        clock.set(Duration::MAX).unwrap();
        assert_eq!(
            clock.advance(Duration::from_nanos(1)),
            Err(ClockError::Overflow)
        );
        assert_eq!(clock.now(), Duration::MAX);
    }
}
